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

use std::sync::Arc;

use arrow::array::{ArrayRef, DictionaryArray, Float64Array, Int32Array, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use arrow::error::ArrowError;
use arrow::pyarrow::PyArrowType;
use arrow::record_batch::RecordBatchReader;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList};

use crate::model::PxTable;
use crate::parser::{parse_px_lang, parse_px_metadata as parse_px_head};
use encoding_rs::WINDOWS_1252;

/// Name of the observation column in the output schema.
pub const VALUE_COLUMN: &str = "value";

/// Rows per emitted RecordBatch. 2^18 balances FFI overhead per batch
/// against peak memory (each dimension column costs 4 bytes/row here).
const CHUNK_ROWS: usize = 1 << 18;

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

/// Schema shared by all emitted batches: dictionary-encoded dimension
/// columns (tiny per-dimension string domains repeated over millions
/// of rows compress to 4 bytes/row) plus a nullable f64 value column.
fn long_schema(t: &PxTable) -> SchemaRef {
    let dims: Vec<&crate::model::PxVariable> = t.stub.iter().chain(t.headings.iter()).collect();
    let mut fields: Vec<Field> = dims
        .iter()
        .map(|d| {
            Field::new(
                d.code.clone(),
                DataType::Dictionary(
                    std::boxed::Box::new(DataType::Int32),
                    std::boxed::Box::new(DataType::Utf8),
                ),
                false,
            )
        })
        .collect();
    fields.push(Field::new(VALUE_COLUMN, DataType::Float64, true));
    Arc::new(Schema::new(fields))
}

/// Lazy long-format reader over a fully parsed table.
///
/// Holds an `Arc<PxTable>` and a row cursor; each `next()` builds at
/// most one chunk of `CHUNK_ROWS` rows on demand, so batches are never
/// all materialized up front the way they were with the eager
/// `RecordBatchIterator::new(vec, schema)` construction.
struct LazyChunkReader {
    table: Arc<PxTable>,
    schema: SchemaRef,
    start: usize,
    n_rows: usize,
}

impl LazyChunkReader {
    fn new(table: Arc<PxTable>, schema: SchemaRef) -> Self {
        let n_rows = table.n_cells();
        Self {
            table,
            schema,
            start: 0,
            n_rows,
        }
    }
}

impl Iterator for LazyChunkReader {
    type Item = Result<RecordBatch, ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.start >= self.n_rows {
            return None;
        }
        let take = CHUNK_ROWS.min(self.n_rows - self.start);
        match build_chunk(&self.table, self.schema.clone(), self.start, take) {
            Ok(batch) => {
                self.start += take;
                Some(Ok(batch))
            }
            Err(e) => {
                // Poison the cursor: further next() calls yield None.
                self.start = self.n_rows;
                Some(Err(ArrowError::ExternalError(e.into())))
            }
        }
    }
}

impl RecordBatchReader for LazyChunkReader {
    fn schema(&self) -> SchemaRef {
        self.schema.clone()
    }
}

/// Build one chunk of `CHUNK_ROWS` rows starting at `start`.
///
/// Odometer strides: the last dimension advances every row (PCAXIS
/// DATA order); dictionary indices are written as Int32 keys.
fn build_chunk(
    t: &PxTable,
    schema: SchemaRef,
    start: usize,
    n_rows_this_chunk: usize,
) -> Result<RecordBatch, String> {
    let dims: Vec<&crate::model::PxVariable> = t.stub.iter().chain(t.headings.iter()).collect();
    let total_dims = dims.len();

    // Strides over the whole table (constant across chunks).
    let mut strides = vec![1usize; total_dims];
    for d in (0..total_dims.saturating_sub(1)).rev() {
        strides[d] = strides[d + 1] * dims[d + 1].len();
    }

    let mut columns: Vec<ArrayRef> = Vec::with_capacity(total_dims + 1);

    for (di, dim) in dims.iter().enumerate() {
        let mut keys = Int32Array::builder(n_rows_this_chunk);
        for row in start..start + n_rows_this_chunk {
            let vi = (row / strides[di]) % dim.len();
            keys.append_value(vi as i32);
        }
        let values = StringArray::from_iter_values(dim.values.iter());
        let dict = DictionaryArray::new(keys.finish(), Arc::new(values));
        columns.push(Arc::new(dict));
    }

    let slice: Float64Array =
        Float64Array::from_iter(t.data[start..start + n_rows_this_chunk].iter().copied());
    columns.push(Arc::new(slice));

    RecordBatch::try_new(schema, columns).map_err(|e| format!("failed to build Arrow batch: {e}"))
}

/// Read a .px file from disk, decode it (BOM / CHARSET / CODEPAGE), and
/// return the raw text for the caller's chosen parse strategy.
fn read_decode(path: &str) -> Result<String, PyErr> {
    let bytes = std::fs::read(path)
        .map_err(|e| PyRuntimeError::new_err(format!("cannot read {path:?}: {e}")))?;
    Ok(decode_px(&bytes))
}

fn parse_err(e: crate::parser::ParseError) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

/// PyO3 entry point: parse everything but DATA.
///
/// Returns (metadata dict, cell count, variable descriptors). The DATA
/// values are parsed by the lexer/parser machinery but discarded, so
/// the cost is O(file) but no per-cell `Option<f64>` is retained.
/// `PxFile` calls this in `__init__`; the data itself is only parsed
/// when the user asks for it via `parse_px_reader`.
#[pyfunction]
pub fn parse_px_metadata<'py>(
    py: Python<'py>,
    path: &str,
    language: Option<String>,
) -> PyResult<(Py<PyDict>, i64, Bound<'py, PyList>)> {
    let text = read_decode(path)?;
    let table = parse_px_head(&text, language.as_deref()).map_err(parse_err)?;

    let meta = PyDict::new(py);
    for (kw, entries) in &table.metadata {
        let entry_list = PyList::new(py, entry_dicts(py, entries)?)?;
        meta.set_item(kw, entry_list)?;
    }
    let vars = variable_dicts(py, &table)?;
    Ok((meta.into(), table.n_cells() as i64, vars))
}

/// PyO3 entry point: full parse returning a lazy RecordBatchReader.
///
/// The reader yields RecordBatches of `CHUNK_ROWS` rows (last chunk may
/// be short). Because the table model is fully materialized on the Rust
/// side before emission, the iterator is cheap; consumers can lazily
/// process/cow batches without holding the whole long frame at once.
/// Batches are built one at a time inside the reader, not eagerly.
#[pyfunction]
pub fn parse_px_reader(
    py: Python<'_>,
    path: &str,
    language: Option<String>,
) -> PyResult<Py<PyAny>> {
    let text = read_decode(path)?;
    let table = parse_px_lang(&text, language.as_deref()).map_err(parse_err)?;
    let schema = long_schema(&table);
    let reader: Box<dyn RecordBatchReader + Send> =
        Box::new(LazyChunkReader::new(Arc::new(table), schema));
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
