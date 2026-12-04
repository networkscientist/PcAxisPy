"""High-level PcaxisPy API: the PxFile class."""

from __future__ import annotations

from pathlib import Path
from typing import Iterator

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

    The data crosses the Rust/Python boundary as a chunked
    ``pyarrow.RecordBatchReader``; ``iter_batches`` lets you stream it
    without materializing the full table.
    """

    def __init__(self, path: str | Path) -> None:
        self.path = Path(path)
        metadata, n_rows, reader = _internal.native.parse_px_file(str(self.path))
        self._reader: pa.RecordBatchReader = reader
        # metadata maps keyword -> list of structured entries, where each
        # entry is {"subkeys": [...], "values": [...]} — lossless w.r.t.
        # the original KEYWORD(subkeys)=values; pairs.
        self.metadata: dict[str, list[dict[str, list[str]]]] = {
            kw: [
                {
                    "subkeys": list(entry["subkeys"]),
                    "values": list(entry["values"]),
                }
                for entry in entries
            ]
            for kw, entries in metadata.items()
        }
        self._schema: pa.Schema = self._reader.schema
        self._variable_names: list[str] = [
            c for c in self._schema.names if c != VALUE_COLUMN
        ]
        self._n_rows: int = int(n_rows)

    # ---- dimensions -------------------------------------------------

    @property
    def variable_names(self) -> list[str]:
        """Dimension column names, in declaration order (stubs first)."""
        return self._variable_names

    @property
    def n_rows(self) -> int:
        """Total observation count (exact, from the parsed dimensions)."""
        return self._n_rows

    # ---- streaming --------------------------------------------------

    def iter_batches(self) -> Iterator[pa.RecordBatch]:
        """Yield RecordBatches (dictionary-encoded dims + f64 value)."""
        yield from self._reader

    def to_arrow(self) -> pa.Table:
        """Long-format pyarrow Table (one row per observation)."""
        return self._reader.read_all()

    def to_polars(self, wide_by: str | None = None) -> pl.DataFrame:
        """Return the data as a polars DataFrame.

        Long (tidy) format by default; pass ``wide_by="<dim>"`` to pivot
        one dimension across the columns. Dimension columns arrive as
        dictionary-encoded Arrow, which polars represents as
        ``Categorical``.
        """
        df = pl.from_arrow(self.to_arrow())
        if wide_by is None:
            return df
        if wide_by not in self._variable_names:
            raise ValueError(
                f"wide_by={wide_by!r} is not a dimension of this table "
                f"(available: {self.variable_names})"
            )
        index = [c for c in self._variable_names if c != wide_by]
        return df.pivot(on=wide_by, index=index, values=VALUE_COLUMN)

    def to_csv(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_csv(str(path))

    def to_parquet(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_parquet(str(path))

    def __repr__(self) -> str:
        n = self._n_rows
        return (
            f"<PxFile {self.path.name!r}: "
            f"{len(self._variable_names)} dimensions, {n} rows>"
        )
