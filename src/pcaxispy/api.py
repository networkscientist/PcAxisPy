"""High-level PcaxisPy API: the PxFile class."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING, Iterator

if TYPE_CHECKING:
    import pandas as pd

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
    """A PCAXIS (.px) file.

    Construction parses **only the metadata** (keyword/value pairs,
    dimensions, cell count) — never the DATA payload. The DATA values
    are loaded on first access, via :meth:`to_polars`,
    :meth:`to_pandas`, :meth:`to_arrow` or :meth:`iter_batches`, and
    then cached. The file is still fully validated at construction
    (including the DATA/dimension cell-count check), so a corrupt file
    fails at ``PxFile(...)``.

    Usage::

        px = PxFile("table.px")            # metadata only
        px.metadata                          # raw keyword/value dict (lossless)
        px.variables                         # [Variable(...), ...]
        df_long = px.to_polars()             # one row per observation
        wide = px.to_polars(wide_by="Year")  # spread one dimension

        # Saving is delegated to the dataframe libraries:
        df_long.write_parquet("out.parquet")
        df_long.write_csv("out.csv")

    The data crosses the Rust/Python boundary as a chunked
    ``pyarrow.RecordBatchReader``; ``iter_batches`` lets you stream it
    without materializing the full table.
    """

    def __init__(self, path: str | Path, language: str | None = None) -> None:
        self.path = Path(path)
        self.language = language
        # Metadata (keyword/value pairs, variables, cell count) is
        # parsed eagerly; it is small compared to DATA and validates
        # the file (incl. DATA cell-count consistency) up front.
        # The DATA payload is only parsed when first requested.
        metadata, n_cells, variables = _internal.native.parse_px_metadata(
            str(self.path), language
        )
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
        self.variables: list[Variable] = [
            Variable(v['name'], list(v['values']), v['role']) for v in variables
        ]
        self._variable_names: list[str] = [v.name for v in self.variables]
        self._n_rows: int = int(n_cells)
        self._df: pl.DataFrame | None = None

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

    def _ensure_df(self) -> pl.DataFrame:
        """Parse the DATA section (once) as a polars DataFrame.

        The DataFrame is cached so repeated data calls don't re-read
        the file; unlike caching the intermediate Arrow table, this
        adds no second copy of the data on top of what the caller
        already holds.
        """
        if self._df is None:
            reader = _internal.native.parse_px_reader(str(self.path), self.language)
            df = pl.from_arrow(reader.read_all())
            if not isinstance(df, pl.DataFrame):
                raise TypeError('expected a polars DataFrame from from_arrow')
            self._df = df
        return self._df

    def iter_batches(self) -> Iterator[pa.RecordBatch]:
        """Yield RecordBatches (dictionary-encoded dims + f64 value).

        Opens a fresh DATA parse per call, so iteration is repeatable.
        """
        reader = _internal.native.parse_px_reader(str(self.path), self.language)
        yield from reader

    def to_arrow(self) -> pa.Table:
        """Long-format pyarrow Table (one row per observation)."""
        return self._ensure_df().to_arrow()

    def to_polars(self, wide_by: str | None = None) -> pl.DataFrame:
        """Return the data as a polars DataFrame.

        Long (tidy) format by default; pass ``wide_by="<dim>"`` to pivot
        one dimension across the columns. Dimension columns arrive as
        dictionary-encoded Arrow, which polars represents as
        ``Categorical``.
        """
        df = self._ensure_df()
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

    def to_pandas(self, wide_by: str | None = None) -> pd.DataFrame:
        """Return the data as a pandas DataFrame.

        Long (tidy) format by default; pass ``wide_by="<dim>"`` to
        pivot one dimension across the columns (mirrors
        :meth:`to_polars`). Columns are backed by Arrow extension
        dtypes (``pandas.ArrowDtype``), preserving the zero-loss
        dictionary encoding from the parser.

        Requires pandas: ``pip install pcaxispy[pandas]`` (pandas is
        an optional dependency and not installed automatically).
        """
        try:
            import pandas  # noqa: F401 -- presence check only
        except ImportError as exc:
            raise ImportError(
                'to_pandas() requires pandas, which is optional. '
                'Install it with: pip install "pcaxispy[pandas]" '
                '(or pip install pandas)'
            ) from exc
        df = self.to_polars(wide_by=wide_by)
        return df.to_pandas(use_pyarrow_extension_array=True)

    def __repr__(self) -> str:
        n = self._n_rows
        return (
            f'<PxFile {self.path.name!r}: '
            f'{len(self._variable_names)} dimensions, {n} rows>'
        )
