//! Arrow conversion + PyO3 boundary.
//!
//! `parse_px_file` reads a .px file, decodes it (BOM / CHARSET / CODEPAGE),
//! parses it, and returns a long-format RecordBatch — one column per
//! dimension plus a `value` column, one row per observation — together
//! with the raw metadata as a Python dict.

use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, StringBuilder};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::pyarrow::PyArrowType;
use arrow::record_batch::RecordBatch;
use encoding_rs::WINDOWS_1252;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::model::PxTable;
use crate::parser::parse_px;

/// Name of the observation column in the output schema.
pub const VALUE_COLUMN: &str = "value";

/// Decode raw PX bytes honouring BOM, then the actual byte content
/// (valid UTF-8 wins over the declared charset — many files lie),
/// then CHARSET/CODEPAGE hints, then windows-1252 (never fails).
pub fn decode_px(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    // If the bytes are already valid UTF-8, trust them over the header.
    // Genuinely windows-1252/latin text fails this check at accented
    // bytes, so nothing is lost.
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    // CHARSET/CODEPAGE sit near the top of the file per the PX spec.
    let head = &bytes[..bytes.len().min(4096)];
    let head_upper = String::from_utf8_lossy(head).to_ascii_uppercase();

    if let Some(cs) = extract_charset(&head_upper, "CHARSET=\"")
        .or_else(|| extract_charset(&head_upper, "CODEPAGE=\""))
    {
        match cs.as_str() {
            "UTF-8" | "UTF8" => String::from_utf8_lossy(bytes).into_owned(),
            // In PCAXIS, "ANSI" means windows-1252 in practice.
            // iso-8859-15 differs from cp1252 in only a few euro-era
            // code points; cp1252 is the pragmatic superset choice.
            _ => decode_windows1252(bytes),
        }
    } else {
        decode_windows1252(bytes)
    }
}

fn extract_charset(haystack: &str, marker: &str) -> Option<String> {
    let start = haystack.find(marker)? + marker.len();
    let rest = &haystack[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn decode_windows1252(bytes: &[u8]) -> String {
    let (cow, _, _) = WINDOWS_1252.decode(bytes);
    cow.into_owned()
}

/// Expand the flat cell vector into a long-format RecordBatch.
///
/// Row order: stub dimensions vary slowest (outermost stub first),
/// the last heading dimension varies fastest — matching PCAXIS DATA order.
fn build_long_batch(t: &PxTable) -> Result<RecordBatch, String> {
    let dims: Vec<&crate::model::PxVariable> =
        t.stub.iter().chain(t.headings.iter()).collect();
    let n_rows = t.n_cells();

    // Odometer strides: the last dimension advances every row.
    let mut strides = vec![1usize; dims.len()];
    for d in (0..dims.len().saturating_sub(1)).rev() {
        strides[d] = strides[d + 1] * dims[d + 1].len();
    }

    let mut fields = Vec::with_capacity(dims.len() + 1);
    let mut columns: Vec<ArrayRef> = Vec::with_capacity(dims.len() + 1);

    for (di, dim) in dims.iter().enumerate() {
        let mut b = StringBuilder::new();
        for row in 0..n_rows {
            let vi = (row / strides[di]) % dim.len();
            b.append_value(&dim.values[vi]);
        }
        fields.push(Field::new(dim.code.clone(), DataType::Utf8, false));
        columns.push(Arc::new(b.finish()));
    }

    // Observation column: f64 with nulls for `..`/`...`.
    fields.push(Field::new(VALUE_COLUMN, DataType::Float64, true));
    columns.push(Arc::new(Float64Array::from_iter(t.data.iter().copied())));

    let schema = Arc::new(Schema::new(fields));
    RecordBatch::try_new(schema, columns)
        .map_err(|e| format!("failed to build Arrow batch: {e}"))
}

/// PyO3 entry point: parse a .px file into (RecordBatch, metadata dict).
#[pyfunction]
pub fn parse_px_file(
    py: Python<'_>,
    path: &str,
) -> PyResult<(PyArrowType<RecordBatch>, Py<PyDict>)> {
    let bytes = std::fs::read(path)
        .map_err(|e| PyRuntimeError::new_err(format!("cannot read {path:?}: {e}")))?;
    let text = decode_px(&bytes);
    let table = parse_px(&text).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
    let batch = build_long_batch(&table)
        .map_err(PyRuntimeError::new_err)?;

    let meta = PyDict::new(py);
    for (kw, entries) in &table.metadata {
        let entry_list = PyList::new(py, entry_values(entries))?;
        meta.set_item(kw, entry_list)?;
    }
    Ok((PyArrowType(batch), meta.into()))
}

/// Entries as Python lists (subkeys currently not exposed — see iter 3 notes).
fn entry_values(entries: &[crate::model::MetaEntry]) -> Vec<Vec<String>> {
    entries.iter().map(|e| e.values.clone()).collect()
}
