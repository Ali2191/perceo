//! Generates the V8 bindings from the vendored WebIDL and this crate's manifest.

use std::path::PathBuf;

fn main() {
    let crate_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let idl_dir = crate_dir.join("../webidl-codegen/idl");
    let manifest = crate_dir.join("src/bindings/manifest.txt");
    println!("cargo:rerun-if-changed={}", idl_dir.display());
    println!("cargo:rerun-if-changed={}", manifest.display());

    let generated = match perceo_webidl_codegen::generate(&idl_dir, &manifest) {
        Ok(generated) => generated,
        Err(err) => panic!("generating the bindings failed: {err}"),
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("bindings.rs");
    if let Err(err) = std::fs::write(&out, generated.source) {
        panic!("cannot write {}: {err}", out.display());
    }
}
