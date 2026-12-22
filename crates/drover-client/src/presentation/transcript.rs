use super::board::{DiffLineKind, classify_diff_lines};
use super::highlight::{SyntaxLang, TokenKind, highlight_line};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub ink: &'static str,
    pub link: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: &'static str,
    pub spans: Vec<Span>,
}
/// Longest command title shown before a tool block folds the rest away.
pub const COMMAND_CHARS: usize = 82;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: &'static str,
    pub label: String,
    pub status: String,
    pub lines: Vec<Line>,
}
impl Block {
    fn new(kind: &'static str, lines: Vec<Line>) -> Self {
        Self {
            kind,
            label: String::new(),
            status: String::new(),
            lines,
        }
    }
    #[must_use]
    pub fn text(&self) -> String {
        self.lines.iter().map(Line::text).collect::<Vec<_>>().join("\n")
    }
    /// One-line command title, ending in `…` exactly when more content folds behind it, and whether it folds.
    #[must_use]
    pub fn command(&self) -> (String, bool) {
        let first = self.lines.first().map_or_else(|| self.label.clone(), Line::text);
        let folds = self.lines.len() > 1 || first.chars().count() > COMMAND_CHARS;
        let mut title: String = first.chars().take(COMMAND_CHARS).collect();
        if folds {
            title.push('…');
        }
        (title, folds)
    }
}
impl Line {
    #[must_use]
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}
fn span(text: &str, ink: &'static str) -> Span {
    Span {
        text: text.to_owned(),
        ink,
        link: None,
    }
}
fn syntax(text: &str, language: SyntaxLang, kind: &'static str) -> Line {
    let mut spans = Vec::new();
    let mut cursor = 0;
    if text.len() <= 16384 {
        for t in highlight_line(language, text) {
            if let Some(plain) = text.get(cursor..t.start).filter(|s| !s.is_empty()) {
                spans.push(span(plain, "plain"));
            }
            let ink = match t.kind {
                TokenKind::Keyword => "keyword",
                TokenKind::Type => "type",
                TokenKind::Comment => "comment",
                TokenKind::String => "string",
                TokenKind::Number => "number",
                TokenKind::Macro => "macro",
                TokenKind::Plain => "plain",
            };
            if let Some(value) = text.get(t.start..t.end) {
                spans.push(span(value, ink));
                cursor = t.end;
            }
        }
    }
    if let Some(plain) = text.get(cursor..).filter(|s| !s.is_empty()) {
        spans.push(span(plain, "plain"));
    }
    Line { kind, spans }
}

fn link_target(text: &str) -> Option<(Span, &str)> {
    let (label, suffix) = text.strip_prefix('[')?.split_once("](")?;
    let (url, rest) = suffix.split_once(')')?;
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some((
        Span {
            text: label.into(),
            ink: "link",
            link: Some(url.into()),
        },
        rest,
    ))
}

fn inline(mut text: &str) -> Line {
    let mut spans = vec![];
    while !text.is_empty() && spans.len() < 256 {
        let Some(start) = text.find(['`', '*', '[']) else { break };
        let (first, rest) = text.split_at(start);
        if !first.is_empty() {
            spans.push(span(first, "plain"));
        }
        if let Some((link, after)) = link_target(rest) {
            spans.push(link);
            text = after;
        } else if let Some((code, after)) = rest.strip_prefix('`').and_then(|s| s.split_once('`')) {
            spans.push(span(code, "inline"));
            text = after;
        } else if let Some((bold, after)) = rest.strip_prefix("**").and_then(|s| s.split_once("**")) {
            spans.push(span(bold, "bold"));
            text = after;
        } else {
            let (symbol, after) = rest.split_at(1);
            spans.push(span(symbol, "plain"));
            text = after;
        }
    }
    if !text.is_empty() {
        spans.push(span(text, "plain"));
    }
    Line { kind: "text", spans }
}

#[must_use]
pub fn diff(raw: &str) -> Block {
    let mut lang = SyntaxLang::Plain;
    let lines = classify_diff_lines(raw)
        .into_iter()
        .map(|(kind, text)| {
            if let Some(path) = text.strip_prefix("+++ ").or_else(|| text.strip_prefix("--- "))
                && path != "/dev/null"
                && matches!(kind, DiffLineKind::File | DiffLineKind::Meta)
            {
                lang = SyntaxLang::from_path_or_tag(path);
            }
            match kind {
                DiffLineKind::Del => syntax(text, lang, "del"),
                DiffLineKind::Add => syntax(text, lang, "add"),
                DiffLineKind::Context => syntax(text, lang, "context"),
                DiffLineKind::File | DiffLineKind::Meta | DiffLineKind::Hunk => syntax(text, SyntaxLang::Plain, "meta"),
            }
        })
        .collect();
    Block {
        kind: "diff",
        label: "Diff".to_owned(),
        status: String::new(),
        lines,
    }
}
fn fence(lines: &[&str], tag: &str) -> Block {
    if matches!(tag, "diff" | "patch") {
        return diff(&lines.join("\n"));
    }
    let lang = SyntaxLang::from_path_or_tag(tag);
    Block {
        kind: "code",
        label: tag.into(),
        status: String::new(),
        lines: lines.iter().map(|line| syntax(line, lang, "code")).collect(),
    }
}
fn tool_status(s: &str) -> Option<(&str, &'static str)> {
    ["failed", "completed", "pending", "in_progress"]
        .into_iter()
        .find_map(|status| {
            let title = s.trim_end().strip_suffix(&format!("({status})"))?;
            Some((title.trim_end(), status))
        })
}
fn continues(text: &str) -> bool {
    let count = |c: char| text.matches(c).count();
    text.contains("<<")
        || text.ends_with('\\')
        || count('"') % 2 == 1
        || count('\'') % 2 == 1
        || [('(', ')'), ('[', ']'), ('{', '}')]
            .iter()
            .any(|(a, b)| count(*a) > count(*b))
}
fn tool(title: &str, lines: &[&str]) -> (Block, usize) {
    let mut text = title.to_owned();
    let mut consumed = 0;
    if tool_status(title).is_none() && continues(title) {
        for (n, line) in lines.iter().take(23).enumerate() {
            if line.starts_with("[tool] ") || line.trim_start().starts_with("```") {
                break;
            }
            if tool_status(line).is_some() {
                let suffix = lines.get(..=n).unwrap_or_default().join("\n");
                text = format!("{title}\n{suffix}");
                consumed = n + 1;
                break;
            }
        }
    }
    let (command, status) = tool_status(&text).unwrap_or((&text, ""));
    let lines = command
        .split('\n')
        .map(|line| syntax(line, SyntaxLang::Shell, "code"))
        .collect();
    (
        Block {
            kind: "tool",
            label: "Command".into(),
            status: status.replace('_', " "),
            lines,
        },
        consumed,
    )
}
fn prose(line: &str) -> Block {
    let trimmed = line.trim_start();
    let heading = trimmed.trim_start_matches('#');
    let (kind, content) = if heading.len() != trimmed.len() && heading.starts_with(' ') {
        ("heading", heading.trim_start())
    } else if let Some(quote) = trimmed.strip_prefix("> ") {
        ("quote", quote)
    } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        ("bullet", trimmed.get(2..).unwrap_or_default())
    } else if trimmed.starts_with("FAIL") || trimmed.starts_with("error:") || trimmed.starts_with("Error:") {
        ("error", line)
    } else if trimmed.starts_with("PASS") {
        ("success", line)
    } else {
        ("text", line)
    };
    Block::new(kind, vec![inline(content)])
}

/// Interpret Markdown, optionally recognizing Drover prompt and tool records.
#[must_use]
pub fn parse(raw: &str, lane: bool) -> Vec<Block> {
    let lines: Vec<_> = raw.lines().collect();
    let mut blocks = Vec::new();
    let mut it = lines.as_slice();
    if lane && it.first().is_some_and(|line| line.starts_with('>')) {
        let count = it
            .iter()
            .take_while(|s| s.starts_with('>') || s.trim().is_empty())
            .count();
        let (prompt, rest) = it.split_at(count);
        blocks.push(Block::new(
            "prompt",
            prompt
                .iter()
                .map(|s| inline(s.trim_start_matches('>').trim_start()))
                .collect(),
        ));
        it = rest;
    }
    while let Some((&line, rest)) = it.split_first() {
        it = rest;
        if let Some(tag) = line.trim_start().strip_prefix("```") {
            let count = it.iter().take_while(|s| !s.trim_start().starts_with("```")).count();
            let (code, after) = it.split_at(count);
            blocks.push(fence(code, tag.split_whitespace().next().unwrap_or("")));
            it = after.get(1..).unwrap_or_default();
        } else if let Some(title) = line.strip_prefix("[tool] ").filter(|_| lane) {
            let (block, skip) = tool(title, it);
            blocks.push(block);
            it = it.get(skip..).unwrap_or_default();
        } else if line.starts_with("diff --git ") {
            let count = it
                .iter()
                .take_while(|s| {
                    s.starts_with([' ', '-', '+', '@', '\\']) || s.starts_with("index ") || s.starts_with("diff --git ")
                })
                .count();
            let (patch, after) = it.split_at(count);
            blocks.push(diff(&format!("{line}\n{}", patch.join("\n"))));
            it = after;
        } else if !line.trim().is_empty() {
            blocks.push(prose(line));
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_titles_fold_at_one_threshold() {
        let tool = |cmd: &str| parse(&format!("[tool] {cmd} (completed)"), true).remove(0);
        for len in [COMMAND_CHARS - 1, COMMAND_CHARS] {
            let cmd = "x".repeat(len);
            assert_eq!(tool(&cmd).command(), (cmd, false), "{len}");
        }
        for len in [COMMAND_CHARS + 1, COMMAND_CHARS + 4, 86, 87] {
            let (title, folds) = tool(&"y".repeat(len)).command();
            assert!(folds, "{len}");
            assert_eq!(title, format!("{}…", "y".repeat(COMMAND_CHARS)), "{len}");
        }
        let multi = parse("[tool] ls (completed)\n  a\n  b", true).remove(0);
        assert_eq!(multi.command().1, multi.lines.len() > 1);
        assert_eq!(multi.command().0.ends_with('…'), multi.command().1);
    }
    #[test]
    fn activity_preserves_unfinished_code_and_unicode() {
        let blocks = parse(
            "> hello\n> world\n# Verify\n[tool] cargo test (failed)\n```rust\nlet value = \"ไทย\";\n[tool] fake (failed)",
            true,
        );
        assert_eq!(
            blocks.iter().map(|b| b.kind).collect::<Vec<_>>(),
            ["prompt", "heading", "tool", "code"]
        );
        assert_eq!(blocks.get(2).map(|b| b.status.as_str()), Some("failed"));
        let last = blocks.last().unwrap();
        assert_eq!(last.text(), "let value = \"ไทย\";\n[tool] fake (failed)");
        assert!(last.lines.iter().flat_map(|l| &l.spans).any(|s| s.ink == "string"));
    }
    #[test]
    fn command_continuation_and_safe_links() {
        let blocks = parse(
            "[tool] printf 'a\nb' (completed)\n[tool] status unknown\ntext\n[a](https://example.com) [b](javascript:unsafe)",
            true,
        );
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks.first().unwrap().lines.len(), 2);
        assert_eq!(
            blocks
                .iter()
                .flat_map(|b| &b.lines)
                .flat_map(|l| &l.spans)
                .filter(|s| s.link.is_some())
                .count(),
            1
        );
    }
    #[test]
    fn respects_real_diff_hunks() {
        let b = diff("--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-old\n+let x = 2;");
        assert!(
            b.lines
                .iter()
                .any(|l| l.kind == "add" && l.spans.iter().any(|s| s.ink == "keyword"))
        );
        assert!(b.lines.iter().any(|l| l.kind == "del" && l.text() == "-old"));
    }
}
