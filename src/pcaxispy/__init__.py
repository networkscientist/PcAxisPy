"""PcaxisPy: fast PCAXIS (.px) file access with a Rust core.

    from pcaxispy import PxFile

    px = PxFile("table.px")
    df_long = px.to_polars()
    df_wide = px.to_polars(wide_by="TIME")
    px.to_csv("out.csv")
    px.to_parquet("out.parquet")
"""

from __future__ import annotations

from . import _internal
from .api import PxFile

__version__ = _internal.native.__version__
__all__ = ["PxFile", "__version__"]
