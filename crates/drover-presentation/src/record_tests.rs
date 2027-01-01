use super::transcript::{Block, parse, patch, safe_link};

fn shapes(raw: &str, lane: bool) -> Vec<(&'static str, String)> {
    parse(raw, lane).iter().map(|b| (b.kind, b.text())).collect()
}

fn keywords(block: &Block) -> usize {
    let spans = block.lines.iter().flat_map(|line| &line.spans);
    spans.filter(|span| span.ink == "keyword").count()
}

#[test]
fn a_very_long_line_is_not_highlighted() {
    let line = |len: usize| format!("```rust\nlet {}\n```", "a".repeat(len - 4));
    for (len, marked) in [(20, 1), (16_384, 1), (16_385, 0)] {
        assert_eq!(keywords(&parse(&line(len), false).remove(0)), marked, "{len}");
    }
}

#[test]
fn only_a_plain_web_address_is_a_link() {
    for bad in [
        "https://example.org/a\\b",
        "https://example.org/a\u{7}b",
        "https://example.org/a b",
        "https://a@example.org/",
        "https://?q",
        "ftp://example.org",
    ] {
        assert_eq!(safe_link(bad), None, "{bad}");
    }
    for good in [
        "http://example.org",
        "https://example.org?mail=a@b",
        "https://example.org/a@b#c",
    ] {
        assert_eq!(safe_link(good).as_deref(), Some(good));
    }
}

#[test]
fn a_diff_is_highlighted_in_the_language_of_its_own_file() {
    for (raw, marked) in [
        ("--- a/x.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-let a", 1),
        ("--- /dev/null\n+++ b/x.rs\n@@ -0,0 +1 @@\n+let a", 1),
        ("--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,0 @@\n--- a.txt\n-let a", 1),
        ("--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n let a", 1),
        ("--- a/x.txt\n+++ b/x.txt\n@@ -1 +1 @@\n-let a\n+let b", 0),
        (
            "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-let a\n+let b\ndiff --git a/y b/y\n@@ -1 +1 @@\n-let a\n+let b",
            2,
        ),
        ("--- a/let.rs\n+++ b/let.rs\n@@ -1 +1 @@ let a\n-a\n+b", 0),
    ] {
        let block = patch(raw).block;
        assert_eq!((keywords(&block), block.label.as_str()), (marked, "Diff"), "{raw}");
    }
}

#[test]
fn a_fence_keeps_its_tag_and_closes_at_its_own_width() {
    let code = parse("```rust\nlet a\n```", true).remove(0);
    assert_eq!((code.kind, code.label.as_str()), ("code", "rust"));
    for tag in ["diff", "patch"] {
        let block = parse(&format!("```{tag}\n+a\n```"), false).remove(0);
        assert_eq!((block.kind, block.label.as_str()), ("diff", "Diff"), "{tag}");
    }
    let tool = ("tool", "ls".to_owned());
    for (raw, code) in [
        ("```\na\n```", "a"),
        ("```\na\nb\n```", "a\nb"),
        ("```\na\nb\nc\n`````", "a\nb\nc"),
        ("````\n```\n[tool] x (failed)\n````", "```\n[tool] x (failed)"),
        ("~~~\n```\n[tool] x (failed)\n~~~", "```\n[tool] x (failed)"),
        ("```\nabc\n[tool] x (failed)\n```", "abc\n[tool] x (failed)"),
    ] {
        let raw = format!("{raw}\n[tool] ls (completed)");
        assert_eq!(shapes(&raw, true), [("code", code.to_owned()), tool.clone()], "{raw}");
    }
    let prose = shapes("``foo\n[tool] ls (completed)", true);
    assert_eq!(prose, [("text", "``foo".to_owned()), tool]);
}

#[test]
fn a_command_goes_on_only_while_something_is_open() {
    for open in ["cat <<EOF", "ls \\", "echo \"a", "echo 'a", "(ls", "a[1", "f() {"] {
        let raw = format!("[tool] {open}\nrest (in_progress)\nafter");
        let tool = parse(&raw, true).remove(0);
        assert_eq!(tool.text(), format!("{open}\nrest"), "{open}");
        assert_eq!((tool.label.as_str(), tool.status.as_str()), ("Command", "in progress"));
    }
    for whole in ["ls", "echo \"a\"", "echo 'a'", "(ls)", "a[1]", "f() { }", "a)"] {
        let raw = format!("[tool] {whole}\nrest (failed)");
        let tool = parse(&raw, true).remove(0);
        assert_eq!((tool.text().as_str(), tool.status.as_str()), (whole, ""), "{whole}");
    }
    let many = |lines: usize| format!("[tool] echo 'a\n{}end' (failed)", "x\n".repeat(lines));
    assert_eq!(parse(&many(22), true).remove(0).lines.len(), 24);
    assert_eq!(parse(&many(23), true).remove(0).lines.len(), 1);
}

#[test]
fn a_prompt_takes_its_quoted_lines_and_the_gaps_between_them() {
    assert_eq!(
        shapes("> one\n\n> two\nthree", true),
        [("prompt", "one\ntwo".to_owned()), ("text", "three".to_owned())]
    );
    let quoted = "> one\n\ndiff --git a/x b/x\n@@ -1 +1 @@\n-a\n+b";
    let kinds = |lane| parse(quoted, lane).iter().map(|b| b.kind).collect::<Vec<_>>();
    assert_eq!(kinds(false), ["quote", "diff"]);
    assert_eq!(kinds(true), ["prompt", "diff"]);
    assert_eq!(
        shapes("[tool] ls (failed)", false),
        [("text", "[tool] ls (failed)".to_owned())]
    );
}

#[test]
fn a_command_title_says_when_more_lines_follow() {
    let several = parse("[tool] echo 'a\nb' (completed)", true).remove(0);
    assert_eq!(several.command(), ("echo 'a…".to_owned(), true));
    let named = Block {
        label: "Command".into(),
        ..Block::default()
    };
    assert_eq!(named.command(), ("Command".to_owned(), false));
}
