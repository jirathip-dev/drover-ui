use std::collections::HashSet;

use super::*;

const ALL: [Icon; 24] = [
    Icon::Pull,
    Icon::Branch,
    Icon::Queue,
    Icon::Events,
    Icon::Lanes,
    Icon::Ops,
    Icon::Alert,
    Icon::Check,
    Icon::Claude,
    Icon::Codex,
    Icon::Gemini,
    Icon::Provider,
    Icon::Refresh,
    Icon::Setup,
    Icon::Settings,
    Icon::Copy,
    Icon::Graph,
    Icon::Repo,
    Icon::Search,
    Icon::Host,
    Icon::Cloud,
    Icon::Anvil,
    Icon::Github,
    Icon::Gitlab,
];

#[test]
fn every_icon_is_a_distinct_well_formed_svg_path() {
    let mut seen = HashSet::new();
    for icon in ALL {
        let path = named(icon);
        assert!(
            path.starts_with(['M', 'm']),
            "{icon:?} path must start with a moveto: {path}"
        );
        assert!(
            path.chars().all(|c| "MmLlHhVvQqTtCcSsAaZz0123456789.,- ".contains(c)),
            "{icon:?} path has non-path characters: {path}"
        );
        assert!(seen.insert(path), "{icon:?} duplicates another icon path");
        let doc = svg(icon);
        assert!(doc.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
        assert!(
            doc.contains(&format!(r#"<path d="{path}""#)),
            "{icon:?} svg must embed its path"
        );
        assert!(doc.ends_with("</svg>"));
    }
}

#[test]
fn provider_maps_every_alias_case_and_model_suffix() {
    let table: [(&[&str], Icon); 3] = [
        (&["claude", "anthropic", "claude-acp"], Icon::Claude),
        (&["openai", "codex", "codex-acp"], Icon::Codex),
        (&["antigravity-acp", "gemini", "google", "gemini-acp"], Icon::Gemini),
    ];
    for (aliases, icon) in table {
        for alias in aliases {
            assert_eq!(provider(alias), icon, "{alias}");
            assert_eq!(provider(&alias.to_uppercase()), icon, "{alias} uppercase");
            assert_eq!(provider(&format!("{alias}/some-model")), icon, "{alias} with model");
        }
    }
    for other in ["", "/claude", "mistral", "claude-code", "x/claude"] {
        assert_eq!(provider(other), Icon::Provider, "{other}");
    }
}
