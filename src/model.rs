//! Core data model for a parsed PCAXIS table.

use std::collections::BTreeMap;

/// One metadata entry: `KEYWORD[subkeys]=values;`
#[derive(Debug, Clone, PartialEq)]
pub struct MetaEntry {
    /// Subkeys inside KEYWORD(...) — e.g. variable names.
    /// Empty when the keyword has no argument list.
    pub subkeys: Vec<String>,
    /// The comma-separated values after `=`.
    pub values: Vec<String>,
    /// The language suffix of KEYWORD[xx], if any (lowercase, e.g. "sv").
    pub language: Option<String>,
}

/// A dimension (PCAXIS variable).
#[derive(Debug, Clone, PartialEq)]
pub struct PxVariable {
    pub code: String,
    pub values: Vec<String>,
}

impl PxVariable {
    /// Number of cells this variable contributes to the cartesian product.
    pub fn len(&self) -> usize {
        self.values.len()
    }
}

/// A fully parsed PX file (minimal subset: STUB/HEADING(S)/VALUES/DATA).
#[derive(Debug, Clone)]
pub struct PxTable {
    /// Every keyword=value pair, in file order, keyed by the raw keyword.
    /// Unknown keywords are preserved.
    pub metadata: BTreeMap<String, Vec<MetaEntry>>,
    /// Stub dimensions: define rows, in declaration order (slowest-varying first).
    pub stub: Vec<PxVariable>,
    /// Heading dimensions: define columns (last one varies fastest).
    pub headings: Vec<PxVariable>,
    /// Flat cell values, outermost stub slowest, last heading fastest.
    /// None = nil (`..`). Empty in metadata-only parses, where only
    /// [`Self::n_data_values`] is populated.
    pub data: Vec<Option<f64>>,
    /// Number of values seen in DATA. Equals `data.len()` in full
    /// parses; in metadata-only parses the values are discarded and
    /// only this count survives, so consistency can still be checked.
    pub n_data_values: usize,
}

impl PxTable {
    pub fn n_cells(&self) -> usize {
        Self::dim_product(&self.stub) * Self::dim_product(&self.headings)
    }

    fn dim_product(dims: &[PxVariable]) -> usize {
        dims.iter().map(|d| d.len()).product()
    }

    /// True if the number of DATA values matches the dimension product.
    pub fn is_consistent(&self) -> bool {
        self.n_data_values == self.n_cells()
    }
}
