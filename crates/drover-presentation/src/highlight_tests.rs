use super::highlight::{SyntaxLang, highlight_line};

fn inked<'a>(tag: &str, line: &'a str) -> Vec<(&'a str, &'static str)> {
    let pieces = highlight_line(SyntaxLang::from_path_or_tag(tag), line);
    assert_eq!(pieces.iter().map(|(text, _)| *text).collect::<String>(), line);
    pieces.into_iter().filter(|(_, ink)| *ink != "plain").collect()
}

#[test]
fn a_path_or_a_tag_picks_the_language() {
    for (names, lang) in [
        ("rs rust src/lib.rs A.RS", SyntaxLang::Rust),
        (
            "js mjs cjs jsx ts tsx javascript typescript a/b.test.ts",
            SyntaxLang::JavaScript,
        ),
        ("swift App.swift", SyntaxLang::Swift),
        ("py pyi python", SyntaxLang::Python),
        ("go golang", SyntaxLang::Go),
        ("c h cc cpp cxx hpp m mm java kt cs", SyntaxLang::CStyle),
        ("sh bash zsh fish shell", SyntaxLang::Shell),
        ("json jsonc webmanifest", SyntaxLang::Json),
        ("toml yml yaml .github/workflows/ci.yml", SyntaxLang::Data),
        ("html htm xml svg", SyntaxLang::Html),
        ("css scss", SyntaxLang::Css),
        ("sql", SyntaxLang::Sql),
        ("text README my.dir/rust", SyntaxLang::Plain),
    ] {
        for name in names.split(' ') {
            assert_eq!(SyntaxLang::from_path_or_tag(name), lang, "{name}");
        }
    }
    assert_eq!(SyntaxLang::from_path_or_tag(" rust "), SyntaxLang::Rust);
}

#[test]
fn every_language_marks_its_own_comments_and_words() {
    for (tag, line, want) in [
        ("rs", "let a // b", &[("let", "keyword"), ("// b", "comment")][..]),
        ("js", "const a // b", &[("const", "keyword"), ("// b", "comment")]),
        ("swift", "guard a // b", &[("guard", "keyword"), ("// b", "comment")]),
        ("go", "chan a // b", &[("chan", "keyword"), ("// b", "comment")]),
        ("c", "typedef a // b", &[("typedef", "keyword"), ("// b", "comment")]),
        ("css", "a // b", &[("// b", "comment")]),
        ("py", "def a # b", &[("def", "keyword"), ("# b", "comment")]),
        ("sh", "elif a # b", &[("elif", "keyword"), ("# b", "comment")]),
        ("yaml", "a: yes # b", &[("yes", "keyword"), ("# b", "comment")]),
        ("json", "null # // b", &[("null", "keyword")]),
        ("sql", "select a -- b", &[("select", "keyword"), ("-- b", "comment")]),
        ("sql", "SELECT Name", &[("SELECT", "keyword")]),
        ("html", "a # // b", &[]),
        ("txt", "let a = \"b\" // c", &[]),
        ("rs", "a /* b */ c", &[("/* b */", "comment")]),
        ("rs", "a /* b", &[("/* b", "comment")]),
        ("rs", "/*/ a */ b", &[("/*/ a */", "comment")]),
        ("rs", "a / b", &[]),
    ] {
        assert_eq!(inked(tag, line), want, "{tag}: {line}");
    }
}

#[test]
fn types_are_known_names_or_capitalized_words() {
    for (tag, line, want) in [
        ("rs", "u8 Vec VEC vec x9", &[("u8", "type"), ("Vec", "type")][..]),
        ("go", "rune Reader READER", &[("rune", "type"), ("Reader", "type")]),
        ("js", "Map MAP map", &[("Map", "type")]),
        ("swift", "View view", &[("View", "type")]),
        ("py", "Path path", &[("Path", "type")]),
        ("java", "List list", &[("List", "type")]),
        ("sh", "Path path", &[]),
        ("json", "Path", &[]),
        ("rs", "Self self_a", &[("Self", "keyword")]),
    ] {
        assert_eq!(inked(tag, line), want, "{tag}: {line}");
    }
}

#[test]
fn quotes_close_at_their_own_unescaped_mark() {
    for (tag, line, want) in [
        ("rs", r#"a "b \" c" d"#, &[(r#""b \" c""#, "string")][..]),
        ("rs", r#"a "b \\" c"#, &[(r#""b \\""#, "string")]),
        ("rs", r#"a "b"#, &[(r#""b"#, "string")]),
        ("js", "a 'b' c", &[("'b'", "string")]),
        ("js", "a `b` c", &[("`b`", "string")]),
        ("rs", "a `b` c", &[]),
        ("rs", "a 'b' c", &[("'b'", "string")]),
        ("rs", r"a '\n' c", &[(r"'\n'", "string")]),
        ("rs", r"a '\u{1f}' c", &[(r"'\u{1f}'", "string")]),
        ("rs", r"a '\n c", &[("'", "type")]),
        ("rs", "a 'life c", &[("'life", "type")]),
        ("js", "a 'life c", &[("'life c", "string")]),
    ] {
        assert_eq!(inked(tag, line), want, "{tag}: {line}");
    }
}

#[test]
fn numbers_macros_and_attributes_have_their_own_ink() {
    for (tag, line, want) in [
        ("rs", "a 0xFf_1 b", &[("0xFf_1", "number")][..]),
        ("rs", "1.5 0o7;", &[("1.5", "number"), ("0o7", "number")]),
        ("rs", "x1 _2", &[]),
        ("rs", "vec![a]", &[("vec!", "macro")]),
        ("rs", "é!", &[]),
        ("js", "a! b", &[]),
        ("rs", "#[test] a", &[("#[test]", "macro")]),
        ("rs", "#![allow] a", &[("#![allow]", "macro")]),
        ("rs", "#a [b]", &[]),
        ("js", "#[a]", &[]),
        ("swift", "@State a", &[("@State", "macro")]),
        ("py", "@cache a", &[("@cache", "macro")]),
        ("ts", "@Input a", &[("@Input", "macro")]),
        ("rs", "@a b", &[]),
    ] {
        assert_eq!(inked(tag, line), want, "{tag}: {line}");
    }
}

#[test]
fn plain_text_between_tokens_stays_in_one_piece() {
    let pieces = highlight_line(SyntaxLang::Rust, "a + é = 1;");
    assert_eq!(pieces, [("a + é = ", "plain"), ("1", "number"), (";", "plain")]);
    assert_eq!(highlight_line(SyntaxLang::Plain, "let a"), [("let a", "plain")]);
    assert_eq!(highlight_line(SyntaxLang::Plain, ""), []);
}
