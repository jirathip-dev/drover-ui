#[must_use]
pub const fn named(key: Icon) -> &'static str {
    match key {
        Icon::Pull => {
            "M6 8v9m12 0v-6q0-6-6-6m2-3-3 3 3 3M9 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M9 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0"
        }
        Icon::Branch => "M6 3v13m0 0q0-5 6-5t6-4M9 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
        Icon::Queue => "m3 6 2 2 4-5m-6 13 2 2 4-5M13 6h8m-8 10h8",
        Icon::Events => "M3 5h18M3 10h12M3 15h18M3 20h12",
        Icon::Lanes => "M2 12h5l3-8 4 16 3-8h5",
        Icon::Ops => "M3 6h18M3 12h18M3 18h18M8 4v4m8 2v4m-9 2v4",
        Icon::Alert => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v6m0 3v.1",
        Icon::Check => "m4 12 5 5L20 6",
        Icon::Claude => "M12 2v20M2 12h20M5 5l14 14m0-14L5 19M8 3l8 18M3 8l18 8M3 16l18-8M8 21l8-18",
        Icon::Codex => "M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2m3 4 3 3-3 3m6 0h4",
        Icon::Gemini => "M12 2Q13 11 22 12Q13 13 12 22Q11 13 2 12Q11 11 12 2Z",
        Icon::Provider => {
            "M7 5h10a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3Zm5-3v3M9 10v2m6-2v2m-5 4h4M2 12h2m16 0h2"
        }
        Icon::Refresh => "M20 12a8 8 0 1 1-8-8h4m-3-3 3 3-3 3",
        Icon::Setup => "M8 5H5v16h14V5h-3M8 3h8v4H8zM8.5 14l2.5 2.5 5-6",
        Icon::Settings => {
            "M12 2v3m0 14v3M2 12h3m14 0h3M5 5l2 2m10 10 2 2M5 19l2-2M17 7l2-2M19 12a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0"
        }
        Icon::Copy => "M9 9h11v12H9zM4 15V4h11",
        Icon::Graph => "M3 3h6v6H3zM15 15h6v6h-6zM6 9v9h9",
        Icon::Repo => "M5 19q0-3 3-3h11V3H8Q5 3 5 6v13q0 2 3 2h11v-5M9 7h5",
        Icon::Fix => "M14 6l4 4 4-4a6 6 0 0 1-8 8l-7 7a3 3 0 0 1-4-4l7-7a6 6 0 0 1 8-8z",
        Icon::Review => "M2 12Q12-3 22 12Q12 27 2 12ZM15 12a3 3 0 1 0-6 0a3 3 0 1 0 6 0",
        Icon::Merge => {
            "M6 7a2.5 2.5 0 1 0-.01 0M6 7v10M6 17a2.5 2.5 0 1 0 .01 0M6 7c0 4 5 7 10 7M21 14a2.5 2.5 0 1 0-5 0a2.5 2.5 0 1 0 5 0"
        }
        Icon::Inbox => "M2 13l4-9h12l4 9v7H2zM2 13h6l2 3h4l2-3h6",
        Icon::Jobs => "M12 3a9 9 0 1 0 .01 0M12 7v5l4 2",
        Icon::Code => "m7 6-5 6 5 6m10-12 5 6-5 6m-3-15-4 18",
        Icon::Search => "M20 20l-5-5M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0",
        Icon::Host => "M4 4h16v12H4zM12 16v4M8 20h8",
        Icon::Cloud => "M7 19a5 5 0 0 1 0-10 6 6 0 0 1 11 1 4.5 4.5 0 0 1-1 9z",
        Icon::Anvil => "M8 5h13q0 5-6 6v3l3 5H7l3-5v-3Q4 11 2 7h6z",
        Icon::Github => "M5 3l4 2q3-1 6 0l4-2v6q3 8-7 8T5 9zM9 11v1m6-1v1M9 17q-1 2 0 4m6-4q1 2 0 4",
        Icon::Gitlab => "M12 21 2 13 5 3l3 7h8l3-7 3 10zM8 10l4 11 4-11",
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Pull,
    Branch,
    Queue,
    Events,
    Lanes,
    Ops,
    Alert,
    Check,
    Claude,
    Codex,
    Gemini,
    Provider,
    Refresh,
    Setup,
    Settings,
    Copy,
    Graph,
    Repo,
    Search,
    Fix,
    Review,
    Merge,
    Inbox,
    Jobs,
    Code,
    Host,
    Cloud,
    Anvil,
    Github,
    Gitlab,
}

#[must_use]
pub fn provider(name: &str) -> Icon {
    match name.split('/').next().unwrap_or(name).to_lowercase().as_str() {
        "claude" | "anthropic" | "claude-acp" => Icon::Claude,
        "openai" | "codex" | "codex-acp" => Icon::Codex,
        "antigravity-acp" | "gemini" | "google" | "gemini-acp" => Icon::Gemini,
        _ => Icon::Provider,
    }
}

/// Icon for a repository host, or `None` for one this build does not know.
#[must_use]
pub fn repo_host(provider: &str) -> Option<Icon> {
    match provider {
        "anvil" => Some(Icon::Anvil),
        "github" => Some(Icon::Github),
        "gitlab" => Some(Icon::Gitlab),
        _ => None,
    }
}

#[must_use]
pub fn svg(icon: Icon) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{}" stroke="black" fill="none" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
        named(icon)
    )
}

#[cfg(test)]
#[path = "icons_tests.rs"]
mod tests;
