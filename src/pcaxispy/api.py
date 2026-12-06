"""High-level PcaxisPy API: the PxFile class."""

from __future__ import annotations

from pathlib import Path
from typing import Iterator

import polars as pl
import pyarrow as pa

from . import _internal

VALUE_COLUMN = 'value'


class Variable:
    """One PCAXIS dimension.

    Attributes:
        name: Dimension name as declared in STUB/HEADING(S).
        values: The dimension's value labels, in file order.
        role: "stub" (defines rows) or "heading" (defines columns).
    """

    def __init__(self, name: str, values: list[str], role: str) -> None:
        self.name = name
        self.values = values
        self.role = role

    def __repr__(self) -> str:
        return f'<Variable {self.name!r} ({self.role}, {len(self.values)} values)>'


class PxFile:
    """A parsed PCAXIS (.px) file.

    Usage::

        px = PxFile("table.px")
        px.metadata                      # raw keyword/value dict (lossless)
        px.variables                    # [Variable(...), ...]
        df_long = px.to_polars()         # one row per observation
        wide = px.to_polars(wide_by="Year")  # spread one dimension
        px.to_csv("out.csv")
        px.to_parquet("out.parquet")

    The data crosses the Rust/Python boundary as a chunked
    ``pyarrow.RecordBatchReader``; ``iter_batches`` lets you stream it
    without materializing the full table.
    """

    def __init__(self, path: str | Path, language: str | None = None) -> None:
        self.path = Path(path)
        self.language = language
        metadata, n_rows, reader, variables = _internal.native.parse_px_file(
            str(self.path), language
        )
        self._reader: pa.RecordBatchReader = reader
        # metadata maps keyword -> list of structured entries, where each
        # entry is {"subkeys": [...], "values": [...], "language": str} —
        # lossless w.r.t. the original KEYWORD(subkeys)=values; pairs.
        self.metadata: dict[str, list[dict[str, list[str] | str]]] = {
            kw: [
                {
                    'subkeys': list(entry['subkeys']),
                    'values': list(entry['values']),
                    'language': entry['language'],
                }
                for entry in entries
            ]
            for kw, entries in metadata.items()
        }
        self._schema: pa.Schema = self._reader.schema
        self.variables: list[Variable] = [
            Variable(v['name'], list(v['values']), v['role']) for v in variables
        ]
        self._variable_names: list[str] = [v.name for v in self.variables]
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

    def _values_of(self, dim: str) -> list[str]:
        for v in self.variables:
            if v.name == dim:
                return v.values
        raise KeyError(dim)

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
        if not isinstance(df, pl.DataFrame):
            raise TypeError('expected a polars DataFrame from from_arrow')
        if wide_by is None:
            return df
        if wide_by not in self._variable_names:
            raise ValueError(
                f'wide_by={wide_by!r} is not a dimension of this table '
                f'(available: {self.variable_names})'
            )
        index = [c for c in self._variable_names if c != wide_by]
        wide = df.pivot(on=wide_by, index=index, values=VALUE_COLUMN)
        if not isinstance(wide, pl.DataFrame):
            raise TypeError('expected a polars DataFrame from pivot')
        # Pivot spreads columns in its own (lexical) order; restore the
        # heading's file order, which matters for statistical tables.
        wanted = self._values_of(wide_by)
        return wide.select(
            index + [c for c in map(str, wanted) if c in set(wide.columns) - set(index)]
        )

    def to_csv(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_csv(str(path))

    def to_parquet(self, path: str | Path, wide_by: str | None = None) -> None:
        self.to_polars(wide_by=wide_by).write_parquet(str(path))

    def __repr__(self) -> str:
        n = self._n_rows
        return (
            f'<PxFile {self.path.name!r}: '
            f'{len(self._variable_names)} dimensions, {n} rows>'
        )
