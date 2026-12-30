use arrow::array::*;
use arrow::datatypes::*;
use arrow::record_batch::RecordBatch;
use dbc_rs::Message;

use std::collections::HashMap;

use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::properties::WriterProperties;
use std::fs::File;

use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub mod generic_column;
pub use generic_column::GenericColumn;

pub mod column;
pub use column::Column;
use column::Meta;

pub const PERIOD_BIN_PRECISION: f64 = 5.0;
pub const META_CHUNK_LENGTH: usize = 100;

#[derive(Clone)]
pub struct StridedPoints<'a> {
    col: &'a GenericColumn,
    time: &'a [f64],
    time_valid: &'a [bool],
    base: usize, // start_idx
    pos: usize,  // next bucket start
    n: usize,    // window length
    stride: usize,
}

impl<'a> Iterator for StridedPoints<'a> {
    type Item = (f64, f64);
    fn next(&mut self) -> Option<(f64, f64)> {
        while self.pos < self.n {
            let lo = self.pos;
            let hi = (lo + self.stride).min(self.n);
            self.pos = hi;
            for i in lo..hi {
                if self.time_valid[i] {
                    if let Some((v, true)) = self.col.value_at_f64(self.base + i) {
                        return Some((self.time[i], v));
                    }
                }
            }
        }
        None
    }
}

pub struct Segmenter<'a> {
    inner: std::iter::Peekable<StridedPoints<'a>>,
    gap: f64,
}

impl<'a> Segmenter<'a> {
    pub fn new(points: StridedPoints<'a>, gap: f64) -> Self {
        Self {
            inner: points.peekable(),
            gap,
        }
    }

    pub fn next_segment(&mut self) -> Option<Segment<'_, 'a>> {
        self.inner.peek()?;
        Some(Segment {
            parent: self,
            last_t: None,
        })
    }
}

pub struct Segment<'s, 'a> {
    parent: &'s mut Segmenter<'a>,
    last_t: Option<f64>,
}

impl Iterator for Segment<'_, '_> {
    type Item = (f64, f64);
    fn next(&mut self) -> Option<(f64, f64)> {
        let &(t, _) = self.parent.inner.peek()?;
        if let Some(lt) = self.last_t {
            if t - lt > self.parent.gap {
                return None; // gap: leave the point for the next segment
            }
        }
        self.last_t = Some(t);
        self.parent.inner.next()
    }
}

#[derive(Debug, Clone)]
pub struct MessageSend {
    pub name: String,
    pub content: Vec<(Box<str>, f64)>,
    pub repeat: usize,
}

pub struct PlottableSeries<'a> {
    pub points: StridedPoints<'a>,
    pub gap: f64, // effective split threshold for the sampled points
    pub y_min: f64,
    pub y_max: f64,
    pub downsample: usize,
}

pub struct TableStore {
    // We use RwLock so multiple threads can read simultaneously,
    // but only one thread can mutate at a time.
    pub columns: Arc<RwLock<Vec<GenericColumn>>>,
    pub signalmap: Arc<RwLock<HashMap<String, usize>>>,
    pub nodes: Arc<RwLock<HashMap<String, Vec<Message>>>>,
    pub sends: Arc<RwLock<Vec<MessageSend>>>,
    ready_state: Arc<(Mutex<bool>, Condvar)>, // Ready is set once schema is complete. Once set, cannot be unset.
    converted: Arc<Mutex<usize>>,
}

impl TableStore {
    /// Creates a new TableStore wrapping the columns.
    pub fn new() -> Self {
        Self {
            columns: Arc::new(RwLock::new(Vec::new())),
            ready_state: Arc::new((Mutex::new(false), Condvar::new())),
            nodes: Arc::new(RwLock::new(HashMap::new())),
            signalmap: Arc::new(RwLock::new(HashMap::new())),
            sends: Arc::new(RwLock::new(Vec::new())),
            converted: Arc::new(Mutex::new(0)),
        }
    }

    pub fn set_ready(&self) {
        let (lock, cvar) = &*self.ready_state;
        let mut ready = lock.lock().expect("Mutex poisoned");
        *ready = true;

        // Wake up every thread currently parked on wait_until_ready()
        cvar.notify_all();
    }

    pub fn wait_until_ready(&self) {
        let (lock, cvar) = &*self.ready_state;
        let mut ready = lock.lock().expect("Mutex poisoned");

        // As long as the flag is false, put the thread to sleep efficiently
        while !*ready {
            ready = cvar.wait(ready).expect("Condvar poisoned");
        }
    }

    /// Cheaply clones the atomic reference pointer to the columns
    /// so it can be safely passed to another thread.
    pub fn clone_ref(&self) -> Self {
        Self {
            columns: Arc::clone(&self.columns),
            ready_state: Arc::clone(&self.ready_state),
            nodes: Arc::clone(&self.nodes),
            signalmap: Arc::clone(&self.signalmap),
            sends: Arc::clone(&self.sends),
            converted: Arc::clone(&self.converted),
        }
    }

    /// Read columns (use this *after* wait_until_ready)
    pub fn read_columns(&self) -> RwLockReadGuard<'_, Vec<GenericColumn>> {
        if let Some(read_guard) = self.columns.try_read_for(Duration::from_secs(1)) {
            return read_guard;
        } else {
            println!("Timeout waiting for read lock");
            panic!();
        }
    }

    /// Write columns (used by the initializing thread)
    pub fn write_columns(&self) -> RwLockWriteGuard<'_, Vec<GenericColumn>> {
        if let Some(write_guard) = self.columns.try_write_for(Duration::from_secs(1)) {
            return write_guard;
        } else {
            println!("Timeout waiting for write lock");
            panic!();
        }
    }

    /// Returns the first index in the time column whose value is >= `target`.
    /// - Returns `len` if all samples are earlier than `target` (i.e. "past the end").
    /// - Returns 0 if the table is empty or `target` precedes the first sample.
    /// Assumes the time column is sorted ascending (see TODO below).
    pub fn find_index_by_value(&self, target: f64) -> usize {
        let cols = self.read_columns();
        Self::index_by_value_locked(&cols, target)
    }

    /// Same search, for callers that already hold a read guard
    /// (avoids re-locking and keeps the result consistent with later slicing).
    pub fn index_by_value_locked(cols: &[GenericColumn], target: f64) -> usize {
        let time_col = match cols.first() {
            Some(GenericColumn::F64(c)) => &c.values,
            Some(_) => panic!("Time column must be F64"),
            None => return 0, // schema not populated yet
        };

        // partition_point is a lower-bound binary search: O(log n), no unwrap,
        // and with duplicate timestamps it deterministically returns the FIRST one
        // (binary_search_by returns an arbitrary match among duplicates).
        time_col.partition_point(|&t| t < target)
    }

    pub fn find_index_back_by_period(&self, period: f64) -> usize {
        let cols = self.read_columns();
        let Some(GenericColumn::F64(c)) = cols.first() else {
            return 0;
        };
        let Some(&current_time) = c.values.last() else {
            return 0;
        };
        Self::index_by_value_locked(&cols, current_time - period)
    }

    pub fn get_plot_series<'a>(
        &self,
        cols: &'a [GenericColumn],
        target_col_idx: usize,
        start_idx: usize,
        end_idx: usize,
        separate_threshold: f64,
        max_points: usize,
    ) -> Option<PlottableSeries<'a>> {
        let (time, time_valid) = match &cols[0] {
            GenericColumn::F64(c) => c.get_slice(start_idx, end_idx)?,
            _ => panic!("Time column must be F64"),
        };
        let col = cols.get(target_col_idx)?;

        let n = end_idx - start_idx;
        let max_points = max_points.max(1);
        let mut stride = 1usize;
        while n.div_ceil(stride) > max_points {
            stride *= 2;
        }

        let points = StridedPoints {
            col,
            time,
            time_valid,
            base: start_idx,
            pos: 0,
            n,
            stride,
        };

        let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut any = false;

        let block_meta: Option<&[Meta]> = match col {
            GenericColumn::F64(c) => Some(&c.meta_cache),
            GenericColumn::F32(c) => Some(&c.meta_cache),
            GenericColumn::I8(c) => Some(&c.meta_cache),
            GenericColumn::I16(c) => Some(&c.meta_cache),
            GenericColumn::I32(c) => Some(&c.meta_cache),
            GenericColumn::I64(c) => Some(&c.meta_cache),
            GenericColumn::Bool(_) => None,
        };

        if let Some(metas) = block_meta.filter(|_| n > 10 * META_CHUNK_LENGTH) {
            let range_end = end_idx.saturating_sub(1);
            for meta in metas {
                if meta.index_start > range_end {
                    break;
                }
                if meta.index_end < start_idx {
                    continue;
                }
                if meta.min != f64::INFINITY {
                    any = true;
                    y_min = y_min.min(meta.min);
                }
                if meta.max != f64::NEG_INFINITY {
                    any = true;
                    y_max = y_max.max(meta.max);
                }
            }
        } else {
            for (_, y) in points.clone() {
                // Only ref clone
                any = true;
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }

        if !any {
            return None;
        }

        Some(PlottableSeries {
            points,
            // Sampled points are `stride` rows apart, so scale the threshold
            gap: separate_threshold * stride as f64,
            y_min,
            y_max,
            downsample: stride,
        })
    }

    /// Looks up a column by index and finds the most recent non-null value, cast to f64.
    pub fn get_latest_valid_value_by_index(&self, col_idx: usize) -> Option<f64> {
        let cols = self.read_columns();
        cols.get(col_idx)?.last_valid_value_as_f64()
    }

    /// Copies the next `limit` unconverted rows (or all remaining if `limit` is None)
    /// and advances the cursor. Returns None if there's nothing to take.
    fn take_unconverted(&self, limit: Option<usize>) -> Option<Vec<GenericColumn>> {
        let cols = self.read_columns(); // lock order: columns...
        let mut cursor = self.converted.lock().expect("Mutex poisoned"); // ...then cursor

        let nrows = cols.first().map_or(0, |c| c.len());
        let available = nrows.saturating_sub(*cursor);
        let take = match limit {
            Some(n) if available >= n => n,
            Some(_) => return None, // not enough for a full batch yet
            None => available,
        };
        if take == 0 {
            return None;
        }

        let start = *cursor;
        let end = start + take;
        let owned = cols.iter().map(|c| c.clone_range(start, end)).collect();
        *cursor = end;
        Some(owned)
    } // both locks released here, before Arrow conversion

    /// Returns the next full batch of exactly `n` fresh rows, or None if fewer are available.
    pub fn next_record_batch(&self, n: usize, schema: Arc<Schema>) -> Option<RecordBatch> {
        let owned = self.take_unconverted(Some(n))?;
        Some(finish_record_batch(owned, schema))
    }

    /// Returns whatever unconverted rows remain (for shutdown).
    pub fn flush_record_batch(&self, schema: Arc<Schema>) -> Option<RecordBatch> {
        let owned = self.take_unconverted(None)?;
        Some(finish_record_batch(owned, schema))
    }

    /// Removes the oldest `n` rows (clamped to table length). Returns rows removed.
    /// Shifts the cursor down by the same amount.
    pub fn purge_oldest(&self, n: usize) -> usize {
        let mut cols = self.write_columns();
        let mut cursor = self.converted.lock().expect("Mutex poisoned");
        Self::purge_locked(&mut cols, &mut cursor, n)
    }

    /// Removes only rows that have already been converted.
    pub fn purge_converted(&self) -> usize {
        let mut cols = self.write_columns();
        let mut cursor = self.converted.lock().expect("Mutex poisoned");
        let n = *cursor;
        Self::purge_locked(&mut cols, &mut cursor, n)
    }

    fn purge_locked(cols: &mut [GenericColumn], cursor: &mut usize, n: usize) -> usize {
        let nrows = cols.first().map_or(0, |c| c.len());
        let k = n.min(nrows);
        if k == 0 {
            return 0;
        }
        for c in cols.iter_mut() {
            c.drop_front(k);
        }
        *cursor = cursor.saturating_sub(k);
        k
    }

    pub fn get_period_hist_by_index(
        &self,
        cols: &[GenericColumn],
        index: usize,
    ) -> Option<Vec<(f64, usize)>> {
        let time = cols.first()?;
        cols.get(index)?.period_hist(time)
    }

    pub fn recompute_metas(cols: &mut [GenericColumn]) {
        for col in cols {
            col.recompute_metas();
        }
    }
}

pub trait IntoF64 {
    fn into_f64(self) -> f64;
}

impl IntoF64 for f64 {
    fn into_f64(self) -> f64 {
        self
    }
}

impl IntoF64 for f32 {
    fn into_f64(self) -> f64 {
        self as f64
    }
}

impl IntoF64 for i8 {
    fn into_f64(self) -> f64 {
        self as f64
    }
}

impl IntoF64 for i16 {
    fn into_f64(self) -> f64 {
        self as f64
    }
}

impl IntoF64 for i32 {
    fn into_f64(self) -> f64 {
        self as f64
    }
}

impl IntoF64 for i64 {
    fn into_f64(self) -> f64 {
        self as f64
    }
}

impl IntoF64 for bool {
    fn into_f64(self) -> f64 {
        (self as u8) as f64
    }
}

pub fn finish_record_batch(columns: Vec<GenericColumn>, schema: Arc<Schema>) -> RecordBatch {
    assert!(!columns.is_empty());

    let row_count = columns[0].len();

    for c in &columns {
        assert_eq!(c.len(), row_count, "column length mismatch");
    }

    let arrays: Vec<Arc<dyn Array>> = columns.into_iter().map(|c| c.finish()).collect();

    RecordBatch::try_new(schema, arrays).expect("failed to create RecordBatch")
}

pub fn write_record_batch_to_parquet(
    batch: &RecordBatch,
    path: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let file = File::create(path)?;

    let props = WriterProperties::builder()
        .set_compression(parquet::basic::Compression::SNAPPY)
        .build();

    let mut writer = ArrowWriter::try_new(file, batch.schema(), Some(props))?;

    writer.write(batch)?;
    writer.close()?;

    Ok(())
}

/// Reads an entire parquet file into the store, replacing whatever columns it held.
pub fn load_parquet(
    file: File,
    cols: &mut RwLockWriteGuard<'_, Vec<GenericColumn>>,
) -> Result<Arc<Schema>, Box<dyn std::error::Error>> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
    let schema = builder.schema().clone();
    let reader = builder.build()?;

    let mut new_cols = Vec::with_capacity(schema.fields().len());
    for field in schema.fields() {
        new_cols.push(GenericColumn::empty_for(field.data_type()).ok_or_else(|| {
            format!(
                "unsupported parquet column type {:?} for '{}'",
                field.data_type(),
                field.name()
            )
        })?);
    }
    if !matches!(new_cols.first(), Some(GenericColumn::F64(_))) {
        return Err("first parquet column must be the f64 time column".into());
    }

    for batch in reader {
        let batch = batch?;
        for ((col, array), field) in new_cols
            .iter_mut()
            .zip(batch.columns())
            .zip(schema.fields())
        {
            col.append_array(array)
                .map_err(|e| format!("column '{}': {}", field.name(), e))?;
        }
    }

    **cols = new_cols;

    TableStore::recompute_metas(cols);
    Ok(schema)
}
