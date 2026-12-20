//! Ensures `crates/drover-ffi/Cargo.toml` lints match `[workspace.lints]` except `unsafe_code = "deny"`.
#![allow(clippy::unwrap_used, reason = "test helpers fail loudly on invalid manifests")]

use toml::Table;

fn parse_manifest(path: &str) -> Table {
    std::fs::read_to_string(path).unwrap().parse().unwrap()
}

fn subtable<'a>(table: &'a Table, key: &str) -> &'a Table {
    table.get(key).and_then(toml::Value::as_table).unwrap()
}

#[test]
fn ffi_lints_match_workspace_except_unsafe_code() {
    let root = parse_manifest(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"));
    let ffi = parse_manifest(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    let mut want = subtable(subtable(&root, "workspace"), "lints").clone();
    let mut got = subtable(&ffi, "lints").clone();
    for lints in [&mut want, &mut got] {
        let rust = lints.get_mut("rust").and_then(toml::Value::as_table_mut).unwrap();
        assert!(rust.remove("unsafe_code").is_some());
    }
    assert_eq!(got, want);
    let rust = subtable(subtable(&ffi, "lints"), "rust");
    assert_eq!(rust["unsafe_code"].as_str(), Some("deny"));
}
