"""Internal helpers. Nothing here is public API."""

from __future__ import annotations

from typing import Any


def _load_native() -> Any:
    try:
        from . import _pcaxis as native
    except ImportError as exc:  # pragma: no cover
        raise ImportError(
            "pcaxispy's native Rust module (_pcaxis) is missing. "
            'If you installed from source, run `maturin develop --release` '
            'or `pip install .` with maturin available.'
        ) from exc
    return native


native = _load_native()
