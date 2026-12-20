# Changelog

All notable changes to PcaxisPy are documented here. The format
follows [Keep a Changelog](https://keepachangelog.com/); versions
follow CalVer (`YYYY.MM.PATCH`).

## [Unreleased]

## [2026.12.5] - 2026-12-20

### Added

- Python 3.14 support (issue #4): wheels and the nox test matrix now
  cover 3.9-3.14. Python 3.15 is not supported yet — the build works,
  but the mandatory pyarrow dependency currently segfaults on import
  under 3.15.0b1 (no 3.15-compatible pyarrow wheel exists).

## [2026.12.4] - 2026-12-07

### Added

- `PxFile.to_pandas()` (issue #3): converts the table to a pandas
  DataFrame through the Arrow backend (`pandas.ArrowDtype` columns,
  zero conversion loss), accepting the same `wide_by` pivot
  parameter as `to_polars()`. pandas is an optional dependency:
  install via the new `pandas` extra (`pip install "pcaxispy[pandas]"`).

## [2026.12.3] - 2026-12-07

### Removed (breaking)

- `PxFile.to_csv()` and `PxFile.to_parquet()` (issue #2). File saving
  is delegated to the dataframe libraries: convert with
  `to_polars()` / `to_arrow()` / `iter_batches()` and use the
  dataframe library's own writers, e.g.
  `px.to_polars().write_parquet("out.parquet")`. PcaxisPy no longer
  maintains export features itself.
