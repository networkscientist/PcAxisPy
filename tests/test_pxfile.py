"""End-to-end tests for the PcaxisPy Python API.

Runs the full chain: .px file -> Rust parser -> Arrow over FFI ->
polars/pyarrow -> CSV/Parquet.
"""

from __future__ import annotations

from pathlib import Path

import polars as pl
import pytest

from pcaxispy import PxFile

DATA_DIR = Path(__file__).parent / "data"
FIXTURES = Path(__file__).parent / "fixtures"

# (filename, expected cell count) — counts verified by parse_check and
# cross-checked against each file's dimension product.
REAL_FILES = [
    ("1001.px", 504),
    ("117s_20261204-195249.px", 1),
    ("129g_20261204-195317.px", 1),
    ("14001.px", 8064),
    ("27067.px", 812),
    ("px-x-0602000000_107.px", 60800),
]


@pytest.fixture
def sample() -> PxFile:
    return PxFile(FIXTURES / "sample.px")


class TestSyntheticFixture:
    """Hand-written fixture with known values in every position."""

    def test_long_shape_and_order(self, sample: PxFile) -> None:
        df = sample.to_polars()
        assert df.columns == ["Region", "Year", "value"]
        assert df.height == 12
        # PCAXIS DATA order: last heading varies fastest.
        assert df.row(0, named=True) == {"Region": "North", "Year": "2020", "value": 1.0}
        assert df.row(2, named=True) == {"Region": "North", "Year": "2022", "value": 3.0}
        assert df.row(3, named=True) == {"Region": "South", "Year": "2020", "value": 4.0}
        # the `..` nil is None, not 0
        assert df.row(4, named=True)["value"] is None

    def test_nils_preserved(self, sample: PxFile) -> None:
        assert sample.to_polars()["value"].null_count() == 1

    def test_wide_pivot(self, sample: PxFile) -> None:
        wide = sample.to_polars(wide_by="Year")
        assert wide.height == 4  # 4 regions
        assert "2020" in wide.columns and "2022" in wide.columns
        row = wide.filter(pl.col("Region") == "South")
        assert row["2021"][0] is None

    def test_wide_column_order_is_file_order(self, sample: PxFile) -> None:
        # Heading values must keep their file order after the pivot,
        # not polars' internal (lexical) spread order.
        wide = sample.to_polars(wide_by="Year")
        assert wide.columns == ["Region", "2020", "2021", "2022"]

    def test_variables_exposure(self, sample: PxFile) -> None:
        assert len(sample.variables) == 2
        region = sample.variables[0]
        assert region.name == "Region"
        assert region.role == "stub"
        assert region.values == ["North", "South", "East", "West"]
        year = sample.variables[1]
        assert year.role == "heading"

    def test_metadata(self, sample: PxFile) -> None:
        assert sample.metadata["TITLE"][0]["values"][0] == 'Sample table "demo";'
        assert sample.variable_names == ["Region", "Year"]

    def test_metadata_subkeys_preserved(self, sample: PxFile) -> None:
        # VALUES("Region") must keep its subkey binding.
        vals = sample.metadata["VALUES"]
        assert vals[0]["subkeys"] == ["Region"]
        assert vals[0]["values"] == ["North", "South", "East", "West"]

    def test_no_stray_carriage_returns(self, sample: PxFile) -> None:
        # CRLF fixtures must not leak \r into any metadata value or
        # dimension name.
        for kw, entries in sample.metadata.items():
            for e in entries:
                for v in e["values"]:
                    assert "\r" not in v, (kw, v)
        for name in sample.variable_names:
            assert "\r" not in name, name

    def test_repr(self, sample: PxFile) -> None:
        assert "sample.px" in repr(sample)
        assert "2 dimensions" in repr(sample)


class TestRealFiles:
    """The six tracked production fixtures."""

    @pytest.mark.parametrize(("name", "cells"), REAL_FILES, ids=[n for n, _ in REAL_FILES])
    def test_row_counts(self, name: str, cells: int) -> None:
        px = PxFile(DATA_DIR / name)
        assert px.to_polars().height == cells

    def test_encoding_cp1252_accents(self) -> None:
        px = PxFile(DATA_DIR / "14001.px")
        assert any(
            c.startswith("Comunidad Autónoma") for c in px.variable_names
        ), px.variable_names

    def test_data_order_spot_check(self) -> None:
        # First DATA value of 1001.px is 0.86 (Total / Ambos sexos / 2013T4).
        df = PxFile(DATA_DIR / "1001.px").to_polars()
        assert df.row(0, named=True)["value"] == pytest.approx(0.86)

    def test_wide_on_real_file(self) -> None:
        px = PxFile(DATA_DIR / "1001.px")
        wide = px.to_polars(wide_by="Periodo")
        # 21 sectors x sexos combos, one column per quarter.
        assert wide.height * len([c for c in wide.columns if c not in ("Sector econ\uFFFdmico", "Sexo")]) > 0


class TestRoundTrips:
    def test_csv_round_trip(self, sample: PxFile, tmp_path: Path) -> None:
        out = tmp_path / "out.csv"
        sample.to_csv(out)
        back = pl.read_csv(out)
        assert back.height == 12
        assert set(back.columns) == {"Region", "Year", "value"}

    def test_parquet_round_trip(self, sample: PxFile, tmp_path: Path) -> None:
        out = tmp_path / "out.parquet"
        sample.to_parquet(out)
        back = pl.read_parquet(out)
        assert back.height == 12
        assert back.row(0, named=True)["value"] == 1.0


class TestLanguageSelection:
    """Multilingual fixtures: StatFin 117s (fi/sv/en)."""

    STATFIN = "117s_20261204-195249.px"

    def test_swedish_variables_and_labels(self) -> None:
        px = PxFile(DATA_DIR / self.STATFIN, language="sv")
        assert px.variable_names == ["Uppgifter", "År"]
        df = px.to_polars()
        assert df.columns == ["Uppgifter", "År", "value"]
        # Translated value labels, resolved via the translated names.
        assert "Inkvarteringsanläggningar, antal" in df["Uppgifter"][0]
        assert df["År"][0] == "2026*"

    def test_english_variables(self) -> None:
        px = PxFile(DATA_DIR / self.STATFIN, language="en")
        assert px.variable_names == ["Information", "Year"]

    def test_unknown_language_falls_back(self) -> None:
        # Silent full fallback to the file's declared language (fi).
        px = PxFile(DATA_DIR / self.STATFIN, language="xyz")
        assert px.variable_names == ["Tiedot", "Vuosi"]

    def test_default_is_declared_language(self) -> None:
        px = PxFile(DATA_DIR / self.STATFIN)
        assert px.variable_names == ["Tiedot", "Vuosi"]

    def test_metadata_keeps_all_languages(self) -> None:
        # The raw record retains every language variant.
        px = PxFile(DATA_DIR / self.STATFIN, language="sv")
        values = px.metadata["VALUES"]
        langs = {e["language"] for e in values}
        assert {"", "sv", "en"} <= langs, langs


class TestErrorPaths:
    def test_bad_wide_by(self, sample: PxFile) -> None:
        with pytest.raises(ValueError, match="not a dimension"):
            sample.to_polars(wide_by="NoSuchDim")

    def test_size_mismatch_raises_runtime_error(self) -> None:
        with pytest.raises(RuntimeError, match="values"):
            PxFile(FIXTURES / "mismatch.px")

    def test_cells_compression_rejected(self) -> None:
        with pytest.raises(RuntimeError, match="CELLS"):
            PxFile(FIXTURES / "cells.px")

    def test_missing_file(self) -> None:
        with pytest.raises(RuntimeError, match="cannot read"):
            PxFile("/nonexistent/file.px")
