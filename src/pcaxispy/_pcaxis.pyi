"""Type stubs for the compiled pcaxispy._pcaxis extension.

Written by hand; the signatures MUST match src/convert.rs `parse_px_file`
(which is annotated in Rust and enforced by the pytest suite).
"""

from __future__ import annotations

from typing import Any

__version__: str

def parse_px_file(
    path: str, language: str | None = ...
) -> tuple[dict[str, list[dict[str, Any]]], int, Any, list[dict[str, Any]]]:
    """Parse a .px file.

    Returns (metadata, n_rows, RecordBatchReader, variables) where
    metadata maps keyword -> list of {subkeys, values, language}.
    """
