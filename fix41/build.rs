use std::path::PathBuf;

use fix_codegen::{Builder, Standard};

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("fix41.rs");
    Builder::new().spec(Standard::Fix41).generate(&out).unwrap_or_else(|e| panic!("fix_codegen: {e}"));
}
