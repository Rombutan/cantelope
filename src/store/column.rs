use super::IntoF64;
use super::{META_CHUNK_LENGTH, PERIOD_BIN_PRECISION};
use std::sync::Mutex;

/// Per-column period histogram state, folded in incrementally as rows arrive.
#[derive(Default)]
pub struct PeriodState {
    /// (period, count) pairs, kept sorted by period
    hist: Vec<(f64, usize)>,
    /// Rows of this column already consumed into the histogram
    rows_done: usize,
    /// Time of the last valid sample seen
    last_t: Option<f64>,
}

pub struct Column<T> {
    pub values: Vec<T>,
    pub valid: Vec<bool>, // true = valid, false = null
    pub meta_cache: Vec<Meta>,
    pub last_valid: Option<usize>,
    pub period: Mutex<PeriodState>,
}

impl<T: Default + Copy + IntoF64> Column<T> {
    pub fn new() -> Self {
        Self {
            values: Vec::new(),
            valid: Vec::new(),
            meta_cache: Vec::new(),
            last_valid: None,
            period: Mutex::new(PeriodState::default()),
        }
    }

    pub fn push(&mut self, value: Option<T>) {
        let idx = self.values.len();
        let block_start = (idx / META_CHUNK_LENGTH) * META_CHUNK_LENGTH;

        let needs_new_block = match self.meta_cache.last() {
            None => true,
            Some(last) => idx > last.index_end && (idx - last.index_start) >= META_CHUNK_LENGTH,
        };
        if needs_new_block {
            self.meta_cache.push(Meta::new(block_start));
        }

        match value {
            Some(v) => {
                self.values.push(v);
                self.valid.push(true);
                self.last_valid = Some(idx);
                if let Some(meta) = self.meta_cache.last_mut() {
                    meta.record_valid(idx, v.into_f64());
                }
            }
            None => {
                self.values.push(T::default());
                self.valid.push(false);
                if let Some(meta) = self.meta_cache.last_mut() {
                    meta.record_null(idx);
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns a slice of the last `n` elements.
    /// If the column has fewer than `n` elements, returns all elements.
    pub fn last_n_values(&self, n: usize) -> &[T] {
        let len = self.values.len();
        let start = len.saturating_sub(n);
        &self.values[start..len]
    }

    /// Returns a slice of the last `n` validity flags.
    pub fn last_n_validity(&self, n: usize) -> &[bool] {
        let len = self.valid.len();
        let start = len.saturating_sub(n);
        &self.valid[start..len]
    }

    pub fn start_to_n_values(&self, start: usize, n: usize) -> &[T] {
        &self.values[start..n]
    }

    pub fn start_to_n_validity(&self, start: usize, n: usize) -> &[bool] {
        &self.valid[start..n]
    }

    pub fn get_slice(&self, start: usize, end: usize) -> Option<(&[T], &[bool])> {
        if start <= end && end <= self.values.len() {
            Some((&self.values[start..end], &self.valid[start..end]))
        } else {
            None
        }
    }

    /// Searches backwards from the end of the column to find the most recent
    pub fn last_valid_index_scan(&self) -> Option<usize> {
        let last_valid: Option<usize> = self
            .valid
            .iter()
            .enumerate()
            .rev()
            .find(|&(_, is_valid)| *is_valid)
            .map(|(idx, _)| idx);

        last_valid
    }

    pub fn last_valid_value(&self) -> Option<T> {
        self.last_valid.map(|i| self.values[i])
    }

    /// Owned copy of rows [start..end).
    pub fn clone_range(&self, start: usize, end: usize) -> Column<T> {
        Column {
            values: self.values[start..end].to_vec(),
            valid: self.valid[start..end].to_vec(),
            meta_cache: Vec::new(), // TODO
            last_valid: self.last_valid_index_scan(),
            period: Mutex::new(PeriodState::default()),
        }
    }

    pub fn drop_front(&mut self, n: usize) {
        if n == 0 || self.values.is_empty() {
            return;
        }

        let n = n.min(self.values.len());
        self.values.drain(..n);
        self.valid.drain(..n);
        self.last_valid = self.last_valid.and_then(|i| i.checked_sub(n));

        // Keep the incremental period histogram aligned with the shifted indices
        let mut st = self.period.lock().expect("Mutex poisoned");
        st.rows_done = st.rows_done.saturating_sub(n);

        // Drop blocks completely before the new front (`index_end < n`).
        self.meta_cache.retain(|m| m.index_end >= n);

        // Shift remaining block indices left by `n`.
        for meta in &mut self.meta_cache {
            meta.index_start = meta.index_start.saturating_sub(n);
            meta.index_end = meta.index_end.saturating_sub(n);
        }

        // If the first remaining block now starts at 0 and still spans elements,
        // recompute its stats so dropped front points do not skew min/avg/max.
        if let Some(first) = self.meta_cache.first_mut() {
            if first.index_start == 0 && !self.values.is_empty() {
                let end_idx = first.index_end.min(self.values.len() - 1);
                let mut rebuilt = Meta::new(0);
                for i in 0..=end_idx {
                    if self.valid[i] {
                        rebuilt.record_valid(i, self.values[i].into_f64());
                    } else {
                        rebuilt.record_null(i);
                    }
                }
                *first = rebuilt;
            }
        }
    }

    /// Folds any rows added since the last call into this column's period
    /// histogram, using the supplied time column, and returns a snapshot.
    pub fn period_hist_with(&self, times: &[f64], time_valid: &[bool]) -> Vec<(f64, usize)> {
        let mut st = self.period.lock().expect("Mutex poisoned");
        let end = self.values.len().min(times.len());
        if st.rows_done < end {
            for i in st.rows_done..end {
                if self.valid[i] && time_valid[i] {
                    if let Some(prev) = st.last_t {
                        bump(&mut st.hist, times[i] - prev);
                    }
                    st.last_t = Some(times[i]);
                }
            }
            st.rows_done = end;
        }
        st.hist.clone()
    }

    pub fn recompute_metas(&mut self) {
        self.meta_cache.clear();
        self.last_valid = None;

        if self.values.is_empty() {
            return;
        }

        let len = self.values.len();
        let mut block_start = 0usize;

        while block_start < len {
            let block_end = (block_start + META_CHUNK_LENGTH).min(len) - 1;
            let mut meta = Meta::new(block_start);

            for idx in block_start..=block_end {
                if *self.valid.get(idx).unwrap_or(&false) {
                    self.last_valid = Some(idx);
                    meta.record_valid(idx, self.values[idx].into_f64());
                } else {
                    meta.record_null(idx);
                }
            }

            self.meta_cache.push(meta);
            block_start += META_CHUNK_LENGTH;
        }
    }
}

fn bump(hist: &mut Vec<(f64, usize)>, period: f64) {
    // Snap to the nearest bin. Same arithmetic every time, so equal bins
    // produce bit-identical floats and compare cleanly.
    let snapped = (period / PERIOD_BIN_PRECISION).round() * PERIOD_BIN_PRECISION;
    match hist.binary_search_by(|(p, _)| p.total_cmp(&snapped)) {
        Ok(i) => hist[i].1 += 1,
        Err(i) => hist.insert(i, (snapped, 1)),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub index_start: usize,
    pub index_end: usize,
    pub max: f64,
    pub avg: f64,
    pub min: f64,
    pub num_points: usize,
}

impl Meta {
    fn new(index_start: usize) -> Self {
        Self {
            index_start,
            index_end: index_start,
            max: f64::NEG_INFINITY,
            avg: 0.0,
            min: f64::INFINITY,
            num_points: 0,
        }
    }

    fn record_valid(&mut self, index: usize, val: f64) {
        self.index_end = index;
        if val.is_nan() {
            return;
        }
        self.num_points += 1;
        let n = self.num_points as f64;
        if self.num_points == 1 {
            self.min = val;
            self.max = val;
            self.avg = val;
        } else {
            if val < self.min {
                self.min = val;
            }
            if val > self.max {
                self.max = val;
            }
            self.avg += (val - self.avg) / n;
        }
    }

    fn record_null(&mut self, index: usize) {
        self.index_end = index;
    }
}
