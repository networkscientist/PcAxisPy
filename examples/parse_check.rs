//! Standalone parse checker used for batch-testing real .px files.
//!
//! Usage: cargo run --release --example parse_check <file.px> [...]
//! Prints one summary line per file; nonzero exit on parse failure.

use pcaxispy_core::{decode_px, parse_px};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: parse_check <file.px> [...]");
        std::process::exit(2);
    }
    let mut failures = 0;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => {
                let text = decode_px(&bytes);
                match parse_px(&text) {
                    Ok(t) => {
                        let stubs: Vec<&str> =
                            t.stub.iter().map(|d| d.code.as_str()).collect();
                        let heads: Vec<&str> =
                            t.headings.iter().map(|d| d.code.as_str()).collect();
                        println!(
                            "OK  {path}: {} stubs {:?}, {} headings {:?}, {} cells, {} values, {} meta keys",
                            t.stub.len(),
                            stubs,
                            t.headings.len(),
                            heads,
                            t.n_cells(),
                            t.data.len(),
                            t.metadata.len()
                        );
                    }
                    Err(e) => {
                        failures += 1;
                        println!("FAIL {path}: {e}");
                    }
                }
            }
            Err(e) => {
                failures += 1;
                println!("FAIL {path}: cannot read: {e}");
            }
        }
    }
    if failures > 0 {
        std::process::exit(1);
    }
}
