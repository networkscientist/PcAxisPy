# Changelog

All notable changes to PcaxisPy are documented here. The format
follows [Keep a Changelog](https://keepachangelog.com/); versions
follow CalVer (`YYYY.MM.PATCH`).

## [2026.12.3] - 2026-12-07

### Removed (breaking)

- `PxFile.to_csv()` and `PxFile.to_parquet()` (issue #2). File saving
  is delegated to the dataframe libraries: convert with
  `to_polars()` / `to_arrow()` / `iter_batches()` and use the
  dataframe library's own writers, e.g.
  `px.to_polars().write_parquet("out.parquet")`. PcaxisPy no longer
  maintains export features itself.
