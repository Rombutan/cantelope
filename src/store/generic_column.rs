use super::Column;
use arrow::array::*;
use arrow::buffer::{BooleanBuffer, NullBuffer};
use arrow::datatypes::*;
use std::sync::Arc;

pub enum GenericColumn {
    Bool(Column<bool>),
    F64(Column<f64>),
    F32(Column<f32>),
    //    F16(Column<f16>),
    I8(Column<i8>),
    I16(Column<i16>),
    I32(Column<i32>),
    I64(Column<i64>),
}

impl GenericColumn {
    pub fn push_null(&mut self) {
        match self {
            GenericColumn::Bool(c) => c.push(None),
            GenericColumn::F64(c) => c.push(None),
            GenericColumn::F32(c) => c.push(None),
            GenericColumn::I8(c) => c.push(None),
            GenericColumn::I16(c) => c.push(None),
            GenericColumn::I32(c) => c.push(None),
            GenericColumn::I64(c) => c.push(None),
        }
    }

    pub fn data_type(&self) -> DataType {
        match self {
            GenericColumn::Bool(_) => DataType::Boolean,
            GenericColumn::I8(_) => DataType::Int8,
            GenericColumn::I16(_) => DataType::Int16,
            GenericColumn::I32(_) => DataType::Int32,
            GenericColumn::I64(_) => DataType::Int64,
            GenericColumn::F32(_) => DataType::Float32,
            GenericColumn::F64(_) => DataType::Float64,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            GenericColumn::Bool(c) => c.len(),
            GenericColumn::I8(c) => c.len(),
            GenericColumn::I16(c) => c.len(),
            GenericColumn::I32(c) => c.len(),
            GenericColumn::I64(c) => c.len(),
            GenericColumn::F32(c) => c.len(),
            GenericColumn::F64(c) => c.len(),
        }
    }

    pub fn as_f64_slice(&self, n: usize) -> Option<&[f64]> {
        if let GenericColumn::F64(c) = self {
            Some(c.last_n_values(n))
        } else {
            None
        }
    }

    pub fn finish(self) -> Arc<dyn Array> {
        match self {
            GenericColumn::Bool(c) => {
                // BooleanArray is unique because values are stored as bits, not bytes
                let val_buf = BooleanBuffer::from(c.values);
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(BooleanArray::new(val_buf, Some(null_buf)))
            }
            GenericColumn::I8(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Int8Array::new(c.values.into(), Some(null_buf)))
            }
            GenericColumn::I16(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Int16Array::new(c.values.into(), Some(null_buf)))
            }
            GenericColumn::I32(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Int32Array::new(c.values.into(), Some(null_buf)))
            }
            GenericColumn::I64(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Int64Array::new(c.values.into(), Some(null_buf)))
            }
            GenericColumn::F32(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Float32Array::new(c.values.into(), Some(null_buf)))
            }
            GenericColumn::F64(c) => {
                let null_buf = NullBuffer::from(c.valid);
                Arc::new(Float64Array::new(c.values.into(), Some(null_buf)))
            }
        }
    }

    pub fn clone_to_array(&self) -> Arc<dyn Array> {
        match self {
            GenericColumn::Bool(c) => {
                let val_buf = BooleanBuffer::from(c.values.clone());
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(BooleanArray::new(val_buf, Some(null_buf)))
            }
            GenericColumn::I8(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Int8Array::new(c.values.clone().into(), Some(null_buf)))
            }
            GenericColumn::I16(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Int16Array::new(c.values.clone().into(), Some(null_buf)))
            }
            GenericColumn::I32(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Int32Array::new(c.values.clone().into(), Some(null_buf)))
            }
            GenericColumn::I64(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Int64Array::new(c.values.clone().into(), Some(null_buf)))
            }
            GenericColumn::F32(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Float32Array::new(c.values.clone().into(), Some(null_buf)))
            }
            GenericColumn::F64(c) => {
                let null_buf = NullBuffer::from(c.valid.clone());
                Arc::new(Float64Array::new(c.values.clone().into(), Some(null_buf)))
            }
        }
    }

    pub fn value_at_f64(&self, i: usize) -> Option<(f64, bool)> {
        Some(match self {
            GenericColumn::Bool(c) => (if *c.values.get(i)? { 1.0 } else { 0.0 }, c.valid[i]),
            GenericColumn::I8(c) => (*c.values.get(i)? as f64, c.valid[i]),
            GenericColumn::I16(c) => (*c.values.get(i)? as f64, c.valid[i]),
            GenericColumn::I32(c) => (*c.values.get(i)? as f64, c.valid[i]),
            GenericColumn::I64(c) => (*c.values.get(i)? as f64, c.valid[i]),
            GenericColumn::F32(c) => (*c.values.get(i)? as f64, c.valid[i]),
            GenericColumn::F64(c) => (*c.values.get(i)?, c.valid[i]),
        })
    }

    pub fn iter_as_f64<'a>(
        &'a self,
        start: usize,
        end: usize,
    ) -> Option<Box<dyn Iterator<Item = (f64, bool)> + 'a>> {
        match self {
            GenericColumn::Bool(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (if v { 1.0 } else { 0.0 }, valid)),
                ))
            }
            GenericColumn::I8(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (v as f64, valid)),
                ))
            }
            GenericColumn::I16(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (v as f64, valid)),
                ))
            }
            GenericColumn::I32(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (v as f64, valid)),
                ))
            }
            GenericColumn::I64(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (v as f64, valid)),
                ))
            }
            GenericColumn::F32(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter()
                        .zip(valids)
                        .map(|(&v, &valid)| (v as f64, valid)),
                ))
            }
            GenericColumn::F64(c) => {
                let (vals, valids) = c.get_slice(start, end)?;
                Some(Box::new(
                    vals.iter().zip(valids).map(|(&v, &valid)| (v, valid)),
                ))
            }
        }
    }

    /// Folds any new rows into this column's period histogram using the given
    /// time column, and returns a snapshot of the (period, count) histogram.
    pub fn period_hist(&self, time: &GenericColumn) -> Option<Vec<(f64, usize)>> {
        let (t_vals, t_valid) = match time {
            GenericColumn::F64(c) => c.get_slice(0, c.len()).unwrap_or((&[], &[])),
            _ => return None,
        };
        Some(match self {
            GenericColumn::Bool(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::I8(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::I16(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::I32(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::I64(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::F32(c) => c.period_hist_with(t_vals, t_valid),
            GenericColumn::F64(c) => c.period_hist_with(t_vals, t_valid),
        })
    }

    /// Finds the most recent valid (non-null) value in this column, cast to an f64.
    /// Returns `None` if the column is entirely empty or contains only nulls.
    pub fn last_valid_value_as_f64(&self) -> Option<f64> {
        match self {
            GenericColumn::Bool(c) => c.last_valid_value().map(|v| if v { 1.0 } else { 0.0 }),
            GenericColumn::I8(c) => c.last_valid_value().map(|v| v as f64),
            GenericColumn::I16(c) => c.last_valid_value().map(|v| v as f64),
            GenericColumn::I32(c) => c.last_valid_value().map(|v| v as f64),
            GenericColumn::I64(c) => c.last_valid_value().map(|v| v as f64),
            GenericColumn::F32(c) => c.last_valid_value().map(|v| v as f64),
            GenericColumn::F64(c) => c.last_valid_value(), // No cast needed
        }
    }

    pub fn clone_range(&self, start: usize, end: usize) -> GenericColumn {
        match self {
            GenericColumn::Bool(c) => GenericColumn::Bool(c.clone_range(start, end)),
            GenericColumn::I8(c) => GenericColumn::I8(c.clone_range(start, end)),
            GenericColumn::I16(c) => GenericColumn::I16(c.clone_range(start, end)),
            GenericColumn::I32(c) => GenericColumn::I32(c.clone_range(start, end)),
            GenericColumn::I64(c) => GenericColumn::I64(c.clone_range(start, end)),
            GenericColumn::F32(c) => GenericColumn::F32(c.clone_range(start, end)),
            GenericColumn::F64(c) => GenericColumn::F64(c.clone_range(start, end)),
        }
    }

    pub fn drop_front(&mut self, n: usize) {
        match self {
            GenericColumn::Bool(c) => c.drop_front(n),
            GenericColumn::I8(c) => c.drop_front(n),
            GenericColumn::I16(c) => c.drop_front(n),
            GenericColumn::I32(c) => c.drop_front(n),
            GenericColumn::I64(c) => c.drop_front(n),
            GenericColumn::F32(c) => c.drop_front(n),
            GenericColumn::F64(c) => c.drop_front(n),
        }
    }

    pub fn recompute_metas(&mut self) {
        match self {
            GenericColumn::Bool(c) => c.recompute_metas(),
            GenericColumn::I8(c) => c.recompute_metas(),
            GenericColumn::I16(c) => c.recompute_metas(),
            GenericColumn::I32(c) => c.recompute_metas(),
            GenericColumn::I64(c) => c.recompute_metas(),
            GenericColumn::F32(c) => c.recompute_metas(),
            GenericColumn::F64(c) => c.recompute_metas(),
        }
    }

    /// An empty column of the variant matching an Arrow type, if this store supports it.
    pub fn empty_for(data_type: &DataType) -> Option<GenericColumn> {
        Some(match data_type {
            DataType::Boolean => GenericColumn::Bool(Column::new()),
            DataType::Int8 => GenericColumn::I8(Column::new()),
            DataType::Int16 => GenericColumn::I16(Column::new()),
            DataType::Int32 => GenericColumn::I32(Column::new()),
            DataType::Int64 => GenericColumn::I64(Column::new()),
            DataType::Float32 => GenericColumn::F32(Column::new()),
            DataType::Float64 => GenericColumn::F64(Column::new()),
            _ => return None,
        })
    }

    /// Appends every row of an Arrow array, keeping its null mask.
    /// Errors if the array's type doesn't match this column's variant.
    pub fn append_array(&mut self, array: &ArrayRef) -> Result<(), String> {
        fn extend_primitive<A: ArrowPrimitiveType>(
            col: &mut Column<A::Native>,
            arr: &PrimitiveArray<A>,
        ) {
            let base = col.values.len();
            col.values.extend_from_slice(arr.values());

            // Newest valid row within the appended range, as an absolute index
            let new_last = match arr.nulls() {
                Some(nulls) => {
                    col.valid.extend(nulls.iter());
                    // Scan backward over only the new flags
                    col.valid[base..].iter().rposition(|&v| v).map(|i| base + i)
                }
                None => {
                    col.valid.resize(base + arr.len(), true);
                    (arr.len() > 0).then(|| base + arr.len() - 1)
                }
            };

            // Only overwrite if this batch contained a valid row; otherwise the
            // previous batch's last valid index is still the newest
            if new_last.is_some() {
                col.last_valid = new_last;
            }
        }

        let mismatch = || format!("array type {:?} doesn't match column", array.data_type());
        match self {
            GenericColumn::Bool(c) => {
                let arr = array.as_boolean_opt().ok_or_else(mismatch)?;
                for i in 0..arr.len() {
                    c.push(arr.is_valid(i).then(|| arr.value(i)));
                }
            }
            GenericColumn::I8(c) => extend_primitive(
                c,
                array.as_primitive_opt::<Int8Type>().ok_or_else(mismatch)?,
            ),
            GenericColumn::I16(c) => extend_primitive(
                c,
                array.as_primitive_opt::<Int16Type>().ok_or_else(mismatch)?,
            ),
            GenericColumn::I32(c) => extend_primitive(
                c,
                array.as_primitive_opt::<Int32Type>().ok_or_else(mismatch)?,
            ),
            GenericColumn::I64(c) => extend_primitive(
                c,
                array.as_primitive_opt::<Int64Type>().ok_or_else(mismatch)?,
            ),
            GenericColumn::F32(c) => extend_primitive(
                c,
                array
                    .as_primitive_opt::<Float32Type>()
                    .ok_or_else(mismatch)?,
            ),
            GenericColumn::F64(c) => extend_primitive(
                c,
                array
                    .as_primitive_opt::<Float64Type>()
                    .ok_or_else(mismatch)?,
            ),
        }
        Ok(())
    }
}
