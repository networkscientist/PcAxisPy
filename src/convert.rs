//! Arrow conversion + PyO3 boundary.
//!
//! `parse_px_metadata` reads a .px file, decodes it (BOM / CHARSET /
//! CODEPAGE), and parses everything *except* the DATA payload: Python
//! gets the metadata dict, the variable descriptors, and the exact cell
//! count. This is what `PxFile.__init__` calls; it lets users inspect
//! metadata without paying for the data section (issue #1).
//!
//! `parse_px_reader` does the full parse and returns a
//! `RecordBatchReader` yielding long-format RecordBatches — one column
//! per dimension (dictionary-encoded) plus a `value` column, one row
//! per observation per batch. Batches are built lazily inside the
//! reader (chunk-by-chunk) rather than eagerly buffered up front.
//!
//! The parser itself still reads the whole file into memory (metadata
//! sections precede DATA, and subkeyed keywords can appear in any
//! order); truly bounding memory at the chunk level is issue #5.

use arrow::pyarrow::PyArrowType;
use arrow::record_batch::RecordBatchReader;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList};

use crate::model::PxTable;
use encoding_rs::WINDOWS_1252;

/// Name of the observation column in the output schema.
pub const VALUE_COLUMN: &str = "value";

/// Decode raw PX bytes honouring BOM, then the actual byte content
/// (valid UTF-8 wins over the declared charset — many files lie),
/// then CHARSET/CODEPAGE hints, then windows-1252 (never fails).
/// CRLF line endings are normalized to LF so quoted strings and
/// metadata values never carry stray carriage returns.
pub fn decode_px(bytes: &[u8]) -> String {
    let raw = decode_px_bytes(bytes);
    if raw.contains('\r') {
        raw.replace("\r\n", "\n")
    } else {
        raw
    }
}

fn decode_px_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    // If the bytes are already valid UTF-8, trust them over the header.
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

/// PyO3 entry point: parse everything but DATA, streaming.
///
/// Returns (metadata dict, cell count, variable descriptors). The DATA
/// values are streamed, validated and counted, then discarded — no
/// cell vector, no token vector, no whole-file text. `PxFile` calls
/// this in `__init__`; the data itself is only parsed when the user
/// asks for it via `parse_px_reader` (issue #5).
fn stream_err(e: crate::stream::StreamError) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

#[pyfunction]
pub fn parse_px_metadata<'py>(
    py: Python<'py>,
    path: &str,
    language: Option<String>,
) -> PyResult<(Py<PyDict>, i64, Bound<'py, PyList>)> {
    let table =
        crate::stream::parse_px_metadata_stream(path, language.as_deref()).map_err(stream_err)?;
    // Construction-time contract preserved (see #1/#5): a DATA count
    // that disagrees with the dimensions fails at PxFile(), not on
    // first data access.
    if !table.is_consistent() {
        return Err(PyRuntimeError::new_err(format!(
            "DATA has {} values but dimensions imply {} cells (stub {:?}, headings {:?})",
            table.n_data_values,
            table.n_cells(),
            table
                .stub
                .iter()
                .map(|d| d.code.as_str())
                .collect::<Vec<_>>(),
            table
                .headings
                .iter()
                .map(|d| d.code.as_str())
                .collect::<Vec<_>>(),
        )));
    }

    let meta = PyDict::new(py);
    for (kw, entries) in &table.metadata {
        let entry_list = PyList::new(py, entry_dicts(py, entries)?)?;
        meta.set_item(kw, entry_list)?;
    }
    let vars = variable_dicts(py, &table)?;
    Ok((meta.into(), table.n_cells() as i64, vars))
}

/// PyO3 entry point: streaming RecordBatchReader over DATA.
///
/// Yields long-format RecordBatches of `CHUNK_ROWS` rows (last chunk
/// may be short), built one at a time off the chunk-fed token stream.
/// Peak memory is O(metadata + chunk), independent of table size.
#[pyfunction]
pub fn parse_px_reader(
    py: Python<'_>,
    path: &str,
    language: Option<String>,
) -> PyResult<Py<PyAny>> {
    let reader =
        crate::stream::StreamingBatchReader::new(path, language.as_deref()).map_err(stream_err)?;
    let reader: Box<dyn RecordBatchReader + Send> = Box::new(reader);
    let iter_obj = PyArrowType(reader).into_pyobject(py)?;
    Ok(iter_obj.into())
}

/// Dimension descriptors as Python dicts:
/// {"name": ..., "values": [...], "role": "stub"|"heading"}, in
/// declaration order (stubs first). Consumed by pcaxispy.Variable.
fn variable_dicts<'py>(py: Python<'py>, t: &PxTable) -> PyResult<Bound<'py, PyList>> {
    let out = PyList::empty(py);
    for (role, dims) in [("stub", &t.stub), ("heading", &t.headings)] {
        for d in dims.iter() {
            let v = PyDict::new(py);
            v.set_item("name", d.code.clone())?;
            v.set_item("values", d.values.clone())?;
            v.set_item("role", role)?;
            out.append(v)?;
        }
    }
    Ok(out)
}

/// Entries as structured dicts: {"subkeys": [...], "values": [...]}.
/// Nothing from the original keyword=value pair is dropped.
fn entry_dicts<'py>(
    py: Python<'py>,
    entries: &[crate::model::MetaEntry],
) -> PyResult<Vec<Bound<'py, PyDict>>> {
    entries
        .iter()
        .map(|e| {
            let d = PyDict::new(py);
            d.set_item("subkeys", e.subkeys.clone())?;
            d.set_item("values", e.values.clone())?;
            d.set_item("language", e.language.clone().unwrap_or_default())?;
            Ok(d)
        })
        .collect()
}
