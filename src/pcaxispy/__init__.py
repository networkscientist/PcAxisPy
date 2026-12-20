"""PcaxisPy: fast PCAXIS (.px) file access with a Rust core.

from pcaxispy import PxFile

px = PxFile("table.px")            # metadata only
df_long = px.to_polars()            # loads DATA, long format
df_wide = px.to_polars(wide_by="TIME")
df_long.write_csv("out.csv")
df_long.write_parquet("out.parquet")
"""

from __future__ import annotations

from . import _internal
from .api import PxFile

__version__ = _internal.native.__version__
__all__ = ['PxFile', '__version__']
