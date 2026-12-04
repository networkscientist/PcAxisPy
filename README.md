# PcaxisPy

Fast extraction of PCAXIS (`.px`) statistical tables into polars
dataframes, CSV, and Parquet. The parser core is written in Rust and
exposed to Python via PyO3/maturin.

Status: early development.

## Install / development

Requires [uv](https://docs.astral.sh/uv/) (or plain pip):

    uv venv --python 3.9 .venv
    uv pip install --python .venv polars pyarrow pytest maturin
    .venv/bin/maturin develop --release

Supported: Python 3.9+. Note: on 3.9 the resolver picks
polars 1.36 / pyarrow 21 (the last releases providing 3.9 wheels);
newer interpreters resolve newer versions from the same specifiers.

## Usage

```python
from pcaxispy import PxFile

px = PxFile("table.px")
px.metadata                       # raw keyword/value dict
px.n_rows                         # observation count
df_long = px.to_polars()          # one row per observation
df_wide = px.to_polars(wide_by="Year")  # spread one dimension
px.to_csv("out.csv")
px.to_parquet("out.parquet")
```

Dimension columns are dictionary-encoded over the FFI boundary and
surface as polars `Categorical` (and pyarrow `dictionary` type).

### Streaming large files

`to_polars()`/`to_arrow()` materialize the full table. For very large
files, stream batch-by-batch instead:

```python
for batch in px.iter_batches():     # pyarrow.RecordBatch, 2^18 rows each
    process(batch)
```

Measured on a 152 MB / 67.1M-cell production file (Python 3.9,
Rust release build): parse 7.3 s, `to_polars` 1.4 s, peak RSS ~5.9 GB.
The corresponding Parquet output is 43 MB thanks to dictionary
encoding.

## Supported PCAXIS features

Parses STUB/HEADING(S)/VALUES/DATA tables (including bare metadata
values, `TLIST(x)` time values, language-suffixed keywords like
`NOTE[sv]`, `..`/`.`/`".."` nils, INE-style line-wise `;` DATA).
Unknown keywords are preserved in `metadata`. Encodings: UTF-8 (BOM or
validated), windows-1252 fallback for `CHARSET="ANSI"`.

Not yet supported: `KEYWORD=CELLS(...)` compressed DATA (rejected
with a clear error), ELIMINATION/HIERARCHY metadata semantics.

## Testing

    cargo test                       # Rust parser core
    .venv/bin/python -m pytest tests/   # end-to-end suite (20 tests)
    .venv/bin/python tests/perf_bigfile.py   # big-file perf (optional)
