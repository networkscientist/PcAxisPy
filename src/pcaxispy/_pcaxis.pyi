"""Type stubs for the compiled pcaxispy._pcaxis extension.

Written by hand; the signatures MUST match src/convert.rs `parse_px_file`,
`parse_px_metadata` and `parse_px_reader` (annotated in Rust and enforced
by the pytest suite).
"""

from __future__ import annotations

from typing import Any

__version__: str

def parse_px_file(
    path: str, language: str | None = ...
) -> tuple[dict[str, list[dict[str, Any]]], int, Any, list[dict[str, Any]]]:
    """Parse a .px file (legacy eager path; used by tests / deprecated).

    Returns (metadata, n_rows, RecordBatchReader, variables) where
    metadata maps keyword -> list of {subkeys, values, language}.
    """

def parse_px_metadata(
    path: str, language: str | None = ...
) -> tuple[dict[str, list[dict[str, Any]]], int, list[dict[str, Any]]]:
    """Parse metadata (everything but the DATA payload).

    Returns (metadata, n_cells, variables) where metadata maps
    keyword -> list of {subkeys, values, language}.
    """

def parse_px_reader(path: str, language: str | None = ...) -> Any:
    """Full parse; returns a pyarrow.RecordBatchReader over the DATA.

    Yields long-format RecordBatches: one dictionary-encoded column
    per dimension plus a `value` f64 column.
    """
