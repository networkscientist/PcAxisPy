# PcaxisPy

Fast extraction of PCAXIS (`.px`) statistical tables into polars
dataframes, CSV, and Parquet. The parser core is written in Rust and
exposed to Python via PyO3/maturin.

Status: early development.

## Install / development

    pip install maturin polars pyarrow
    maturin develop --release

## Usage

```python
from pcaxispy import PxFile

px = PxFile("table.px")
px.metadata                       # raw keyword/value dict
df_long = px.to_polars()          # one row per observation
df_wide = px.to_polars(wide_by="Year")
px.to_csv("out.csv")
px.to_parquet("out.parquet")
```

## Testing

    cargo test        # Rust parser core
