use super::transcript::{Block, Span, parse};

fn styled(span: &Span) -> String {
    let marks = [
        (span.strong, "b"),
        (span.emphasis, "i"),
        (span.strike, "s"),
        (span.ink == "inline", "c"),
    ];
    let marks: String = marks.iter().filter(|(on, _)| *on).map(|(_, mark)| *mark).collect();
    let link = span.link.as_ref().map_or_default(|link| format!("<{link}>"));
    format!("{marks}[{}]{link}", span.text)
}

fn spans(raw: &str) -> Vec<String> {
    let blocks = parse(raw, false);
    let lines = blocks.iter().flat_map(|block| &block.lines);
    lines.flat_map(|line| &line.spans).map(styled).collect()
}

fn shape(block: &Block) -> (&'static str, &str, u8, u8, String) {
    (
        block.kind,
        &block.marker,
        block.indent,
        block.quoted,
        block.text().trim_end().to_owned(),
    )
}

fn check(raw: &str, lane: bool, want: &[(&'static str, &str, u8, u8, &str)]) {
    let blocks = parse(raw, lane);
    let want: Vec<_> = want
        .iter()
        .map(|(kind, marker, indent, quoted, text)| (*kind, *marker, *indent, *quoted, (*text).to_owned()))
        .collect();
    assert_eq!(blocks.iter().map(shape).collect::<Vec<_>>(), want, "{raw}");
}

#[test]
fn each_style_ends_where_its_text_ends() {
    assert_eq!(
        spans("a **b** c *d* e ~~f~~ g `h` i"),
        [
            "[a ]", "b[b]", "[ c ]", "i[d]", "[ e ]", "s[f]", "[ g ]", "c[h]", "[ i]"
        ]
    );
    assert_eq!(spans("**a *b ~~c~~***"), ["b[a ]", "bi[b ]", "bis[c]"]);
    assert_eq!(spans("**a** b\n**c** d"), ["b[a]", "[ b]", "[\n]", "b[c]", "[ d]"]);
}

#[test]
fn links_images_and_notes_keep_their_text() {
    assert_eq!(
        spans("[a](https://example.com/a) b ![c](https://example.com/c.png) d[^1]\n\n[^1]: note"),
        [
            "[a]<https://example.com/a>",
            "[ b ]",
            "[c]<https://example.com/c.png>",
            "[ d]",
            "c[[1]]",
            "[note]"
        ]
    );
    assert_eq!(spans("[a](ftp://example.com) b"), ["[a]", "[ b]"]);
    assert_eq!(spans("a <b>c</b>"), ["[a ]", "[<b>]", "[c]", "[</b>]"]);
}

#[test]
fn a_bare_address_ends_before_the_marks_around_it() {
    let link = |text: &str| format!("[{text}]<{text}>");
    for (raw, want) in [
        (
            "https://x.com/a_(b)) c",
            vec![link("https://x.com/a_(b)"), "[)]".into(), "[ c]".into()],
        ),
        (
            "https://x.com/a[0]] c",
            vec![link("https://x.com/a[0]"), "[]]".into(), "[ c]".into()],
        ),
        (
            "https://x.com/a))]] c",
            vec![link("https://x.com/a"), "[))]]]".into(), "[ c]".into()],
        ),
        (
            "http and https://x.com/_a_/b, http://x.com/_c_/d!",
            vec![
                "[http]".into(),
                "[ and ]".into(),
                link("https://x.com/_a_/b"),
                "[,]".into(),
                "[ ]".into(),
                link("http://x.com/_c_/d"),
                "[!]".into(),
            ],
        ),
    ] {
        let joined = |spans: Vec<String>| spans.concat().replace("][", "");
        assert_eq!(joined(spans(raw)), joined(want), "{raw}");
    }
    let table = "|a|\n|-|\n|https://x.com/_a_/b|\n\nhttps://x.com/_c_/d";
    assert_eq!(
        spans(table),
        [
            "[a]".to_owned(),
            link("https://x.com/_a_/b"),
            link("https://x.com/_c_/d")
        ]
    );
    let after = "`https://x.com/_a_` [b](https://x.com/b) ![c](https://x.com/c)\n\n```\nd\n```\n\nhttps://x.com/_e_/f";
    assert_eq!(spans(after).last(), Some(&link("https://x.com/_e_/f")));
    assert_eq!(
        spans("[https://x.com/_a_/b *c*](https://x.com/d)"),
        [
            "[https://x.com/]<https://x.com/d>",
            "i[a]<https://x.com/d>",
            "[/b ]<https://x.com/d>",
            "i[c]<https://x.com/d>"
        ]
    );
}

#[test]
fn lists_count_nest_and_end() {
    check(
        "3. a\n4. b\n   - c\n     - d\n\nafter",
        false,
        &[
            ("bullet", "3.", 0, 0, "a"),
            ("bullet", "4.", 0, 0, "b"),
            ("bullet", "•", 1, 0, "c"),
            ("bullet", "•", 2, 0, "d"),
            ("text", "", 0, 0, "after"),
        ],
    );
    check(
        "- a\n\n  b\n- [x] c\n- [ ] d",
        false,
        &[
            ("bullet", "•", 0, 0, "a"),
            ("text", "", 1, 0, "b"),
            ("bullet", "☑", 0, 0, "c"),
            ("bullet", "☐", 0, 0, "d"),
        ],
    );
    check("-\n\nafter", false, &[("text", "", 0, 0, "after")]);
    check(
        "a[^n]\n\n[^n]: note\n\nafter",
        false,
        &[
            ("text", "", 0, 0, "a[n]"),
            ("bullet", "[n]", 0, 0, "note"),
            ("text", "", 0, 0, "after"),
        ],
    );
    check(
        "- ```\n  code\n  ```\n- ***",
        false,
        &[("code", "•", 0, 0, "code"), ("rule", "•", 0, 0, "")],
    );
}

#[test]
fn quotes_and_alerts_end_with_their_lines() {
    check(
        "> a\n>> b\n\nc",
        false,
        &[
            ("quote", "", 0, 1, "a"),
            ("quote", "", 0, 2, "b"),
            ("text", "", 0, 0, "c"),
        ],
    );
    check(
        "> [!NOTE]\n> a\n\nb",
        false,
        &[
            ("quote", "", 0, 1, "Note"),
            ("quote", "", 0, 1, "a"),
            ("text", "", 0, 0, "b"),
        ],
    );
    check(">>>>>> a", false, &[("quote", "", 0, 4, "a")]);
}

#[test]
fn results_and_errors_stand_out_from_text() {
    for (text, kind) in [
        ("FAIL a", "error"),
        ("error: a", "error"),
        ("Error: a", "error"),
        ("PASS a", "success"),
        ("an error: a", "text"),
        ("passed", "text"),
    ] {
        check(text, false, &[(kind, "", 0, 0, text)]);
    }
    check(
        "one\ntwo",
        true,
        &[("text", "", 0, 0, "one"), ("text", "", 0, 0, "two")],
    );
    check("one\ntwo", false, &[("text", "", 0, 0, "one\ntwo")]);
}

#[test]
fn headings_and_tables_keep_their_level_and_columns() {
    let blocks = parse("## a\n\nb\n\n|c|d|e|\n|:-:|-:|-|\n|f|g|h|\n\ni", false);
    let kinds: Vec<_> = blocks.iter().map(|b| (b.kind, b.label.as_str())).collect();
    assert_eq!(kinds, [("heading", "h2"), ("text", ""), ("table", ""), ("text", "")]);
    let table = blocks.iter().find(|b| b.kind == "table").unwrap();
    assert_eq!(table.columns, ["center", "right", "left"]);
    let cells: Vec<_> = table.lines.iter().map(|l| (l.kind, l.text())).collect();
    let cell = |kind, text: &str| (kind, text.to_owned());
    assert_eq!(
        cells,
        [
            cell("th", "c"),
            cell("th", "d"),
            cell("th", "e"),
            cell("td", "f"),
            cell("td", "g"),
            cell("td", "h")
        ]
    );
    let code = parse("    let a", false).remove(0);
    assert_eq!(
        (code.kind, code.label.as_str(), code.text().as_str()),
        ("code", "", "let a")
    );
}
