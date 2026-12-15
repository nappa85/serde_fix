use std::path::PathBuf;

use fix_codegen::{Builder, Standard};

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("fix50sp2.rs");
    Builder::new()
        .transport(Standard::Fixt11)
        .extern_transport("::fixt11::session")
        .standard_application("app", Standard::Fix50Sp2)
        .generate(&out)
        .unwrap_or_else(|e| panic!("fix_codegen: {e}"));
}
