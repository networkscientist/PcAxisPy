//! PcaxisPy Rust core.
//!
//! Python-facing surface: `pcaxispy._pcaxis.parse_px_file(path)`
//! -> (pyarrow.RecordBatch, metadata dict).

mod convert;
mod lexer;
mod model;
mod parser;

pub use convert::decode_px;
pub use parser::parse_px;

use pyo3::prelude::*;
use pyo3::wrap_pyfunction;

#[pymodule]
fn _pcaxis(_py: Python<'_>, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(convert::parse_px_file, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_entry_point_exists() {
        let src = r#"STUB="A";VALUES("A")="a1";DATA=42;"#;
        let t = parse_px(src).unwrap();
        assert_eq!(t.data, vec![Some(42.0)]);
        assert_eq!(t.stub[0].values, vec!["a1"]);
    }
}
