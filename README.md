# PcaxisPy

Fast extraction of PCAXIS (`.px`) statistical tables into polars
dataframes. The parser core is written in Rust and exposed to Python
via PyO3/maturin; saving to CSV, Parquet, etc. is delegated to the
dataframe libraries.

Status: early development.

## Install / development

Requires [uv](https://docs.astral.sh/uv/) (or plain pip):

    uv venv --python 3.9 .venv
    uv pip install --python .venv polars pyarrow pytest maturin nox twine
    .venv/bin/maturin develop --release

Supported: Python 3.9+. Note: on 3.9 the resolver picks
polars 1.36 / pyarrow 21 (the last releases providing 3.9 wheels);
newer interpreters resolve newer versions from the same specifiers.

## Usage

```python
from pcaxispy import PxFile

px = PxFile('table.px')  # metadata only — DATA not loaded yet
px.metadata  # raw keyword/value dict (lossless)
px.variable_names  # dimension names in file order
px.variables  # name, values, role (stub/heading)
px.n_rows  # observation count
df_long = px.to_polars()  # loads DATA, one row per observation
df_wide = px.to_polars(wide_by='Year')  # spread one dimension
df_long.write_csv('out.csv')      # saving is delegated to the
df_long.write_parquet('out.parquet')  # dataframe library
```

Construction is cheap: `PxFile()` parses only the metadata (keyword/value
pairs, dimensions, cell count). The DATA payload is read from disk on
first access — via `to_polars()`, `to_arrow()`, or `iter_batches()` —
and then kept on the object. A file is still validated
at construction time (including the DATA/dimension cell-count check),
so a corrupt file fails at `PxFile(...)`, not later.

Dimension columns are dictionary-encoded over the FFI boundary and
surface as polars `Categorical` (and pyarrow `dictionary` type).

### pandas

`to_pandas()` converts through the same Arrow path — the resulting
DataFrame is backed by `pandas.ArrowDtype` columns, so the dictionary
encoding and exact values survive with no loss. It accepts the same
`wide_by` parameter as `to_polars()`. pandas is not installed by
default; use the `pandas` extra: `pip install "pcaxispy[pandas]"`.

### Language selection

Multilingual PX files carry language variants of metadata: Swedish
statistical offices ship Finnish/Swedish/English, Swiss ones
German/French/Italian/English. `PxFile` selects one via `language=`:

```python
px_sv = PxFile('statfin.px', language='sv')
px_sv.variable_names  # ["Uppgifter", "År"] — translated
df = px_sv.to_polars()  # column names and value labels
# follow the selected language
```

Behavior:

- Variable names, column names, and value labels are translated
  together, consistently — selection happens in the Rust parser, not
  as a Python-side patch-up.
- Missing variants fall back silently, per keyword: if a language
  provides translated variable names but no translated notes, the
  default-language notes are used.
- An unknown language falls back entirely to the file's declared
  default.
- `px.metadata` always retains **every** language variant, losslessly.
  Each entry is `{"subkeys": [...], "values": [...], "language": str}`
  (empty string = unsuffixed form); entries are grouped under the base
  keyword, e.g. both `NOTE` and `NOTE[sv]` land under `"NOTE"`.

### Streaming large files

`to_polars()`/`to_arrow()` materialize the full table. For very large
files, stream batch-by-batch instead:

```python
for batch in px.iter_batches():  # pyarrow.RecordBatch, 2^18 rows each
    process(batch)
```

Batches are built lazily inside the Rust reader — one chunk at a time,
never all buffered up front.

Measured on a 152 MB / 67.1M-cell production file (Python 3.9,
Rust release build): parse 7.3 s, `to_polars` 1.4 s, peak RSS ~5.9 GB.
The corresponding Parquet output is 43 MB thanks to dictionary
encoding.

## Supported PCAXIS features

Parses STUB/HEADING(S)/VALUES/DATA tables (including bare metadata
values, `TLIST(x)` time values, language-suffixed keywords like
`NOTE[sv]` — selectable via `language=`, `..`/`.`/`".."` nils,
INE-style line-wise `;` DATA).
Unknown keywords are preserved in `metadata`. Encodings: UTF-8 (BOM or
validated), windows-1252 fallback for `CHARSET="ANSI"`.

Not yet supported: `KEYWORD=CELLS(...)` compressed DATA (rejected
with a clear error), ELIMINATION/HIERARCHY metadata semantics.

## Testing

    cargo test                            # Rust parser core
    .venv/bin/python -m pytest tests/     # end-to-end suite (41 tests)
    .venv/bin/nox -s tests                # full matrix 3.9-3.14
    .venv/bin/nox -s gates                 # fmt, clippy, cargo test
    .venv/bin/python tests/perf_bigfile.py # big-file perf (optional)

## Building distributions

    make gates        # fmt --check, clippy -D warnings, cargo test, pytest
    make wheels       # local manylinux_2_34 x86_64 wheels, Python 3.9-3.14
                      # (CI additionally builds macOS arm64 / Windows x64)
    make sdist        # source distribution (uv build --sdist)
    make dist-check   # twine metadata validation

See RELEASE.md for the release checklist.
