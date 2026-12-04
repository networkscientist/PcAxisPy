"""High-level PcaxisPy API: the PxFile class."""

from __future__ import annotations

from pathlib import Path

import polars as pl
import pyarrow as pa

from . import _internal

VALUE_COLUMN = "value"


class PxFile:
    """A parsed PCAXIS (.px) file.

    Usage::

        px = PxFile("table.px")
        px.metadata                      # raw keyword/value dict
        df = px.to_polars()              # tidy: one row per observation
        wide = px.to_polars(wide_by="Year")  # spread one dimension
        px.to_csv("out.csv")
        px.to_parquet("out.parquet")
    """

    def __init__(self, path: str | Path) -> None:
        self.path = Path(path)
        batch, metadata = _internal.native.parse_px_file(str(self.path))
        self._batch: pa.RecordBatch = batch
        # metadata maps keyword -> list of entries -> list of values
        self.metadata: dict[str, list[list[str]]] = {
            kw: [list(entry) for entry in entries] for kw, entries in metadata.items()
        }

    # ---- dimensions -------------------------------------------------

    @property
    def variable_names(self) -> list[str]:
        """Dimension column names, in declaration order (stubs first)."""
        return [c for c in self._batch.schema.names if c != VALUE_COLUMN]

    # ---- exports ----------------------------------------------------

    def to_arrow(self) -> pa.Table:
        """Long-format pyarrow Table (one row per observation)."""
        return pa.Table.from_batches([self._batch])

    def to_polars(self, wide_by: str | None = None) -> pl.DataFrame:
        """Return the data as a polars DataFrame.

        Long (tidy) format by default; pass ``wide_by="<dim>"`` to pivot
        one dimension across the columns.
        """
        df = pl.from_arrow(self.to_arrow())
        if wide_by is None:
            return df
        if wide_by not in self.variable_names:
            raise ValueError(
                f"wide_by={wide_by!r} is not a dimension of this table "
                f"(available: {self.variable_names})"
            )
        index = [c for c in self.variable_names if c != wide_by]
        return df.pivot(on=wide_by, index=index, values=VALUE_COLUMN)

    def to_csv(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_csv(str(path))

    def to_parquet(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_parquet(str(path))

    def __repr__(self) -> str:
        return (
            f"<PxFile {self.path.name!r}: "
            f"{len(self.variable_names)} dimensions, {self._batch.num_rows} rows>"
        )
