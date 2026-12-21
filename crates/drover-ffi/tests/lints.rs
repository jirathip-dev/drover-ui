//! Ensures `crates/drover-ffi/Cargo.toml` lints match `[workspace.lints]` except `unsafe_code = "deny"`.
#![allow(clippy::unwrap_used, reason = "test helpers fail loudly on invalid manifests")]

use std::collections::BTreeMap;

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_lint_sections(path: &str, prefix: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let raw = std::fs::read_to_string(path).unwrap();
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in raw.lines() {
        let trimmed = strip_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let header = header.trim();
            current = header.strip_prefix(prefix).map(str::to_owned);
            continue;
        }
        if let Some(section) = &current
            && let Some((k, v)) = trimmed.split_once('=')
        {
            let norm_v: String = v.split_whitespace().collect::<Vec<_>>().join(" ");
            sections
                .entry(section.clone())
                .or_default()
                .insert(k.trim().to_owned(), norm_v);
        }
    }
    sections
}

#[test]
fn ffi_lints_match_workspace_except_unsafe_code() {
    let mut want = parse_lint_sections(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"),
        "workspace.lints.",
    );
    let mut got = parse_lint_sections(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"), "lints.");
    assert!(!want.is_empty() && !got.is_empty());
    let ffi_unsafe = got.get_mut("rust").unwrap().remove("unsafe_code");
    assert_eq!(ffi_unsafe.as_deref(), Some("\"deny\""));
    let ws_unsafe = want.get_mut("rust").unwrap().remove("unsafe_code");
    assert!(ws_unsafe.is_some());
    assert_eq!(got, want);
}
