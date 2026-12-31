mod markdown;

use super::board::{DiffLineKind, DiffSummary, classify_diff_lines};
use super::git_diff::patch_len;
use super::highlight::{SyntaxLang, highlight_line};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub ink: &'static str,
    pub link: Option<String>,
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: &'static str,
    pub spans: Vec<Span>,
}
const COMMAND_CHARS: usize = 82;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Block {
    pub kind: &'static str,
    pub label: String,
    pub status: String,
    pub lines: Vec<Line>,
    pub marker: String,
    pub indent: u8,
    pub quoted: u8,
    pub columns: Vec<&'static str>,
}
impl Block {
    fn new(kind: &'static str, lines: Vec<Line>) -> Self {
        Self {
            kind,
            lines,
            ..Self::default()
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
        ..Span::default()
    }
}
fn syntax(text: &str, language: SyntaxLang, kind: &'static str) -> Line {
    let language = if text.len() > 16384 {
        SyntaxLang::Plain
    } else {
        language
    };
    let pieces = highlight_line(language, text).into_iter();
    Line {
        kind,
        spans: pieces.map(|(text, ink)| span(text, ink)).collect(),
    }
}

#[must_use]
pub fn safe_link(raw: &str) -> Option<String> {
    let host = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))?
        .split(['/', '?', '#'])
        .next()?;
    let unsafe_char = |c: char| c == '\\' || c.is_control() || c.is_whitespace();
    (!host.is_empty() && !host.contains('@') && !raw.contains(unsafe_char)).then(|| raw.to_owned())
}

/// A pull request patch: totals for all of it and the lines a client draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch {
    pub summary: DiffSummary,
    pub block: Block,
}

#[must_use]
pub fn patch(raw: &str) -> Patch {
    let rows = classify_diff_lines(raw);
    let summary = DiffSummary::new(&rows);
    Patch {
        summary,
        block: diff(rows.split_at(summary.lines_shown).0),
    }
}

fn diff(rows: &[(DiffLineKind, &str)]) -> Block {
    let mut lang = SyntaxLang::Plain;
    let lines = rows
        .iter()
        .map(|&(kind, text)| {
            if kind == DiffLineKind::File {
                lang = SyntaxLang::Plain;
            }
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
        label: "Diff".to_owned(),
        ..Block::new("diff", lines)
    }
}
fn diff_of(lines: &[&str]) -> Block {
    let text: String = lines.iter().flat_map(|line| [line, "\n"]).collect();
    diff(&classify_diff_lines(&text))
}
fn fence(lines: &[&str], tag: &str) -> Block {
    if matches!(tag, "diff" | "patch") {
        return diff_of(lines);
    }
    let lang = SyntaxLang::from_path_or_tag(tag);
    Block {
        label: tag.into(),
        ..Block::new("code", lines.iter().map(|line| syntax(line, lang, "code")).collect())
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
        let own = lines
            .iter()
            .take(23)
            .take_while(|line| !line.starts_with("[tool] ") && fence_open(line).is_none());
        if let Some(end) = own.map(|line| tool_status(line)).position(|status| status.is_some()) {
            consumed = end + 1;
            text = format!("{title}\n{}", lines.split_at(consumed).0.join("\n"));
        }
    }
    let (command, status) = tool_status(&text).unwrap_or((&text, ""));
    let lines = command
        .split('\n')
        .map(|line| syntax(line, SyntaxLang::Shell, "code"))
        .collect();
    (
        Block {
            label: "Command".into(),
            status: status.replace('_', " "),
            ..Block::new("tool", lines)
        },
        consumed,
    )
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let start = line.trim_start();
    let delimiter = start.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let info = start.trim_start_matches(delimiter);
    let width = start.len() - info.len();
    (width >= 3 && (delimiter == '~' || !info.contains('`'))).then_some((delimiter, width))
}

fn fenced_lines(lines: &[&str]) -> Option<usize> {
    let (delimiter, width) = fence_open(lines.first()?)?;
    let end = lines.iter().skip(1).position(|s| {
        let s = s.trim();
        s.len() >= width && s.chars().all(|c| c == delimiter)
    });
    Some(end.map_or(lines.len(), |n| n + 2))
}

/// Interpret Markdown, optionally recognizing Drover prompt and tool records.
#[must_use]
pub fn parse(raw: &str, lane: bool) -> Vec<Block> {
    let mut blocks = Vec::new();
    if !lane && !raw.contains("diff --git ") {
        markdown::render(raw, false, &mut blocks);
        return blocks;
    }
    let lines: Vec<_> = raw.lines().collect();
    let mut it = lines.as_slice();
    if lane && it.first().is_some_and(|line| line.starts_with('>')) {
        let count = it
            .iter()
            .take_while(|s| s.starts_with('>') || s.trim().is_empty())
            .count();
        let (prompt, rest) = it.split_at(count);
        let prompt = prompt
            .iter()
            .map(|s| s.trim_start_matches('>').trim_start())
            .collect::<Vec<_>>();
        let mut parsed = vec![];
        markdown::render(&prompt.join("\n"), true, &mut parsed);
        blocks.push(Block::new("prompt", parsed.into_iter().flat_map(|b| b.lines).collect()));
        it = rest;
    }
    let mut pending = it;
    while let Some((&line, rest)) = it.split_first() {
        let (own, _) = it.split_at(patch_len(it));
        let (block, skip) = if let Some(title) = line.strip_prefix("[tool] ").filter(|_| lane) {
            tool(title, rest)
        } else if !own.is_empty() {
            (diff_of(own), own.len() - 1)
        } else {
            it = it.split_at(fenced_lines(it).unwrap_or(1)).1;
            continue;
        };
        markdown::render(
            &pending.split_at(pending.len() - it.len()).0.join("\n"),
            lane,
            &mut blocks,
        );
        blocks.push(block);
        it = rest.split_at(skip).1;
        pending = it;
    }
    markdown::render(&pending.join("\n"), lane, &mut blocks);
    blocks
}

#[cfg(test)]
mod tests {
    use super::super::board::DIFF_LINE_LIMIT;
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
    fn inline_triple_backticks_do_not_swallow_later_records() {
        for (opening, kinds) in [
            ("```foo``` is a flag", vec!["text", "tool"]),
            ("  ````a``b```` stays prose", vec!["text", "tool"]),
            ("```foo", vec!["code"]),
            ("~~~foo`bar`", vec!["code"]),
        ] {
            let raw = format!("{opening}\n[tool] cargo test (completed)");
            let blocks = parse(&raw, true);
            assert_eq!(blocks.iter().map(|b| b.kind).collect::<Vec<_>>(), kinds, "{opening}");
        }
        let command = parse("[tool] printf 'a\n```b``` c' (completed)\nnext", true);
        assert_eq!(
            command.iter().map(|b| (b.kind, b.lines.len())).collect::<Vec<_>>(),
            [("tool", 2), ("text", 1)]
        );
    }
    #[test]
    fn a_command_ends_at_its_own_status_or_at_the_next_record() {
        for raw in [
            "[tool] echo it's (completed)\nlater (failed)",
            "[tool] printf 'a\n[tool] ls (failed)",
        ] {
            let blocks = parse(raw, true);
            assert_eq!(
                blocks.iter().map(|b| b.lines.len()).collect::<Vec<_>>(),
                [1, 1],
                "{raw}"
            );
        }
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
        let b = patch("--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-old\n+let x = 2;").block;
        assert!(
            b.lines
                .iter()
                .any(|l| l.kind == "add" && l.spans.iter().any(|s| s.ink == "keyword"))
        );
        assert!(b.lines.iter().any(|l| l.kind == "del" && l.text() == "-old"));
    }
    fn files(count: usize, body: usize) -> String {
        let file = |n| {
            let header =
                format!("diff --git a/{n}.sql b/{n}.sql\n--- a/{n}.sql\n+++ b/{n}.sql\n@@ -1,2 +1,{body} @@\n");
            [&header, "--- drop index\n-old\n", &"+++ add index\n".repeat(body)].concat()
        };
        (0..count).map(file).collect::<Vec<_>>().concat()
    }
    #[test]
    fn a_patch_over_the_limit_keeps_full_totals_and_says_what_is_missing() {
        let shown = patch(&files(80, 94));
        assert_eq!(shown.block.lines.len(), DIFF_LINE_LIMIT);
        assert_eq!(shown.summary.totals(), "80 files · +7520 −160");
        assert_eq!(
            shown.summary.notice().as_deref(),
            Some("Showing 8 of 80 files, 800 of 8000 lines")
        );
        let single = patch(&files(1, DIFF_LINE_LIMIT)).summary;
        assert_eq!(single.totals(), "1 file · +800 −2");
        assert_eq!(single.notice().as_deref(), Some("Showing 800 of 806 lines"));
    }
    #[test]
    fn a_patch_within_the_limit_is_whole() {
        for body in [1, DIFF_LINE_LIMIT - 6] {
            let raw = files(1, body);
            let whole = patch(&raw);
            assert_eq!(whole.summary.notice(), None, "{body}");
            assert_eq!(whole.block.text(), raw.trim_end(), "{body}");
        }
        assert_eq!(
            patch(""),
            Patch {
                block: diff(&[]),
                ..Patch::default()
            }
        );
    }
    #[test]
    fn links_are_data() {
        for s in [
            "javascript:alert(1)",
            "data:text/html,foo",
            "//example.org",
            "https://user@example.org",
            "https:///path",
            "http://a\nx",
        ] {
            assert!(safe_link(s).is_none());
        }
        assert_eq!(
            safe_link("https://example.org/t/7").as_deref(),
            Some("https://example.org/t/7")
        );
    }

    #[test]
    fn repeated_reference_urls_keep_their_labels_with_bounded_destination_bytes() {
        let raw = format!(
            "{}\n\n[docs]: https://example.org/{}",
            "[**text**][docs] ".repeat(256),
            "a".repeat(2048)
        );
        let blocks = parse(&raw, false);
        let spans = blocks.iter().flat_map(|b| &b.lines).flat_map(|l| &l.spans);
        let bytes = spans
            .clone()
            .filter_map(|s| s.link.as_ref())
            .map(String::len)
            .sum::<usize>();
        assert!(bytes > 0 && bytes <= raw.len() * 8);
        assert_eq!(spans.filter(|s| s.text == "text" && s.strong).count(), 256);
    }

    #[test]
    fn nested_prose_does_not_reparse_code_or_autolinks() {
        let raw = "*outer **bold** end* and **use \x60a ** #23\x60 now** <https://example.org/a~~b~~c>";
        let blocks = parse(raw, false);
        let mut spans = blocks.iter().flat_map(|b| &b.lines).flat_map(|l| &l.spans);
        assert!(spans.clone().any(|s| s.text == "bold" && s.strong && s.emphasis));
        assert!(
            spans
                .clone()
                .any(|s| s.text == "a ** #23" && s.ink == "inline" && s.strong)
        );
        assert!(
            spans.any(|s| !s.strike && s.text == "https://example.org/a~~b~~c" && s.link.as_ref() == Some(&s.text))
        );
    }

    #[test]
    fn github_blocks_preserve_nested_styles_tasks_and_tables() {
        let raw = "> 3. **Read [*this*](https://example.org/a)**\n>    - [x] ~~old~~ \x60item\x60\n>    - [ ] next\n> 4. Done\n\n| Name | Count |\n|:---|---:|\n| **ok** | 2 |\n\n---";
        let blocks = parse(raw, false);
        let first = blocks.first().unwrap();
        assert_eq!((first.marker.as_str(), first.quoted), ("3.", 1));
        assert!(first.lines.iter().flat_map(|l| &l.spans).any(|s| {
            s.text == "this" && s.strong && s.emphasis && s.link.as_deref() == Some("https://example.org/a")
        }));
        let task = blocks.iter().find(|b| b.marker == "☑").unwrap();
        assert_eq!((task.indent, task.quoted), (1, 1));
        assert!(
            task.lines
                .iter()
                .flat_map(|l| &l.spans)
                .any(|s| s.strike && s.text == "old")
        );
        assert!(blocks.iter().any(|b| b.marker == "☐"));
        assert!(blocks.iter().any(|b| b.marker == "4."));
        let table = blocks.iter().find(|b| b.kind == "table").unwrap();
        assert_eq!(table.columns, ["left", "right"]);
        assert_eq!(
            table.lines.iter().map(|l| l.kind).collect::<Vec<_>>(),
            ["th", "th", "td", "td"]
        );
        assert_eq!(blocks.last().unwrap().kind, "rule");
    }

    #[test]
    fn linkify_only_web_prose_and_preserve_fenced_records() {
        let raw = "See https://example.org/a. [code](src/lib.rs) [bad](javascript:x) [private](https://a@b/)\n\n<img src=x>\n\n~~~md\n[tool] ignored (failed)\ndiff --git a b\nhttps://example.org/b\n~~~";
        for lane in [false, true] {
            let blocks = parse(raw, lane);
            let links: Vec<_> = blocks
                .iter()
                .flat_map(|b| &b.lines)
                .flat_map(|l| &l.spans)
                .filter_map(|s| s.link.as_deref())
                .collect();
            assert_eq!(links, ["https://example.org/a"]);
            assert_eq!(blocks.last().unwrap().kind, "code");
            assert!(blocks.last().unwrap().text().contains("[tool] ignored"));
            assert!(blocks.iter().any(|b| b.text().contains("<img src=x>")));
        }
    }

    #[test]
    fn bare_links_keep_markdown_punctuation() {
        for (raw, url) in [
            ("https://x.com/~user/page", "https://x.com/~user/page"),
            ("see https://x.com/a*b/c now", "https://x.com/a*b/c"),
            ("https://x.com/a[0]/b?c[]=1&d=2", "https://x.com/a[0]/b?c[]=1&d=2"),
            ("https://x.com/a[0]", "https://x.com/a[0]"),
            ("https://x.com/a_(b)", "https://x.com/a_(b)"),
            ("https://x.com/?a=1&amp;b=2", "https://x.com/?a=1&b=2"),
            ("([https://x.com/a].)", "https://x.com/a"),
            ("**https://x.com/~a**", "https://x.com/~a"),
            ("https://x.com/a&lt;b", "https://x.com/a"),
            (
                "https://github.com/a/b/blob/main/pkg/__init__.py",
                "https://github.com/a/b/blob/main/pkg/__init__.py",
            ),
            ("https://x.com/a*b*c", "https://x.com/a*b*c"),
            ("https://x.com/_foo_/b", "https://x.com/_foo_/b"),
            ("https://x.com/~~a~~/b", "https://x.com/~~a~~/b"),
            ("https://x.com/a[0](b)/c", "https://x.com/a[0](b)/c"),
            ("https://x.com/a\\_b_c_d", "https://x.com/a_b_c_d"),
            ("**see https://x.com/__a__/b.**", "https://x.com/__a__/b"),
            ("- > # https://x.com/_a_/b", "https://x.com/_a_/b"),
            ("https://x.com/_a_/b`code`", "https://x.com/_a_/b"),
            ("https://x.com/_a_/b[^1]\n\n[^1]: note", "https://x.com/_a_/b"),
            ("|a|b|\n|-|-|\n|https://x.com/_a_/b|*c*|", "https://x.com/_a_/b"),
        ] {
            for lane in [false, true] {
                let blocks = parse(raw, lane);
                let links: Vec<_> = blocks
                    .iter()
                    .flat_map(|b| &b.lines)
                    .flat_map(|l| &l.spans)
                    .filter_map(|s| s.link.as_deref().map(|link| (s.text.as_str(), link)))
                    .collect();
                assert_eq!(links, [(url, url)], "{raw}");
            }
        }
    }

    #[test]
    fn protecting_bare_links_leaves_other_markdown_alone() {
        let raw = "*a* https://x.com/_b_/c *d* `https://x.com/_e_` [https://x.com/_f_/g](https://x.com/_h_) http_*i*\n\n|a|b|\n|-|-|\n|https://x.com/_j_/k|*l*|\n\n```\nhttps://x.com/_m_/n\n```";
        let blocks = parse(raw, false);
        let spans: Vec<_> = blocks.iter().flat_map(|b| &b.lines).flat_map(|l| &l.spans).collect();
        let italic: Vec<_> = spans.iter().filter(|s| s.emphasis).map(|s| s.text.as_str()).collect();
        assert_eq!(italic, ["a", "d", "f", "i", "l"]);
        let links: Vec<_> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
        assert_eq!(
            links,
            [
                "https://x.com/_b_/c",
                "https://x.com/_h_",
                "https://x.com/_h_",
                "https://x.com/_h_",
                "https://x.com/_j_/k"
            ]
        );
        assert!(spans.iter().any(|s| s.ink == "inline" && s.text == "https://x.com/_e_"));
        assert_eq!(blocks.last().unwrap().text(), "https://x.com/_m_/n");
        assert!(blocks.iter().all(|b| !b.text().contains('\\')));
    }

    #[test]
    fn blocks_inside_tight_items_stay_separate() {
        let shape = |raw: &str| {
            parse(raw, false)
                .iter()
                .map(|b| (b.kind, b.marker.clone(), b.indent, b.text().trim_end().to_owned()))
                .collect::<Vec<_>>()
        };
        let foo = ("bullet", "•".to_owned(), 0, "foo".to_owned());
        assert_eq!(
            shape("- foo\n  # bar\n- baz"),
            [
                foo.clone(),
                ("heading", String::new(), 1, "bar".to_owned()),
                ("bullet", "•".to_owned(), 0, "baz".to_owned())
            ]
        );
        assert_eq!(
            shape("- foo\n  <div>\n  bar\n  </div>"),
            [foo.clone(), ("text", String::new(), 1, "<div>\nbar\n</div>".to_owned())]
        );
        assert_eq!(shape("#\n\nplain"), [("text", String::new(), 0, "plain".to_owned())]);
    }
}
