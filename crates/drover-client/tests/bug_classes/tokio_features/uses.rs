use std::collections::BTreeSet;

const GATED: [(&str, &[&str]); 12] = [
    ("fs", &["fs"]),
    ("io-std", &["stderr", "stdin", "stdout"]),
    ("io-util", &["io"]),
    ("macros", &["join", "main", "pin", "select", "test", "try_join"]),
    ("net", &["enable_io", "net"]),
    ("process", &["process"]),
    ("rt", &["main", "runtime", "spawn", "task", "test"]),
    (
        "rt-multi-thread",
        &["\"multi_thread\"", "block_in_place", "main", "runtime"],
    ),
    ("signal", &["signal"]),
    ("sync", &["sync"]),
    ("test-util", &["advance", "pause", "resume", "start_paused"]),
    ("time", &["enable_time", "time"]),
];
const ANYWHERE: [&str; 4] = ["\"multi_thread\"", "enable_io", "enable_time", "start_paused"];
const STANDARD: [&str; 3] = ["alloc", "core", "std"];
const KEYWORDS: [&str; 5] = ["*", "_", "crate", "self", "super"];

fn string_length(text: &str, hashes: usize) -> usize {
    let close = format!("\"{}", "#".repeat(hashes));
    let mut at = hashes + 1;
    while at < text.len() {
        let rest = &text.as_bytes()[at..];
        if rest.starts_with(close.as_bytes()) {
            return at + close.len();
        }
        at += if hashes == 0 && rest[0] == b'\\' { 2 } else { 1 };
    }
    text.len()
}

fn token_length(text: &str, raw: bool) -> usize {
    let is_word = |c: &char| *c == '_' || c.is_alphanumeric();
    let word: usize = text.chars().take_while(is_word).map(char::len_utf8).sum();
    let hashes = text.bytes().take_while(|byte| *byte == b'#').count();
    if word > 0 {
        word
    } else if text.starts_with("//") {
        text.find('\n').unwrap_or(text.len())
    } else if text.starts_with("'\"'") {
        3
    } else if text.starts_with('"') || (raw && text[hashes..].starts_with('"')) {
        string_length(text, hashes)
    } else if text.starts_with("::") {
        2
    } else {
        text.chars().next().map_or(1, char::len_utf8)
    }
}

fn tokens(source: &str) -> Vec<&str> {
    let (mut tokens, mut rest) = (Vec::new(), source);
    while !rest.is_empty() {
        let raw = matches!(tokens.last(), Some(&"r" | &"br"));
        let (token, after) = rest.split_at(token_length(rest, raw).min(rest.len()));
        if !token.trim().is_empty() && !token.starts_with("//") {
            tokens.push(token);
        }
        rest = after;
    }
    tokens
}

struct Source<'a> {
    tokens: Vec<&'a str>,
    parents: Vec<Option<usize>>,
}

impl<'a> Source<'a> {
    fn read(source: &'a str) -> Self {
        let tokens = tokens(source);
        let mut groups = Vec::new();
        let parents = (0..tokens.len()).map(|at| {
            let before = at.checked_sub(1)?;
            match tokens[before] {
                "{" => groups.push(before.checked_sub(1)),
                "}" => drop(groups.pop()),
                _ => {}
            }
            let end = match tokens[before] {
                "{" | "," => groups.last().copied().flatten(),
                _ => Some(before),
            };
            end.filter(|end| tokens[*end] == "::")?.checked_sub(1)
        });
        let parents = parents.collect();
        Self { tokens, parents }
    }

    fn leads_through(&self, at: usize, names: &BTreeSet<&str>) -> bool {
        let path = std::iter::successors(self.parents[at], |at| self.parents[*at]).map(|at| self.tokens[at]);
        let (mut found, mut root) = (false, "std");
        for segment in path {
            found |= names.contains(segment);
            root = segment;
        }
        found && !STANDARD.contains(&root)
    }

    fn bind(&self, names: &mut BTreeSet<&'a str>) {
        for (at, token) in self.tokens.iter().enumerate() {
            let aliased = self.tokens.get(at + 1) == Some(&"as");
            let inside = self.leads_through(at, names);
            if inside || (aliased && names.contains(token)) {
                let alias = self.tokens.get(at + 2).filter(|_| aliased);
                let bound = [Some(token), alias].into_iter().flatten();
                names.extend(bound.filter(|name| !KEYWORDS.contains(name)));
            }
        }
    }
}

pub(super) fn undeclared(files: &[&str], declared: &[String]) -> Vec<&'static str> {
    let files: Vec<Source> = files.iter().map(|source| Source::read(source)).collect();
    let (mut tokio, mut known) = (BTreeSet::from(["tokio"]), 0);
    while tokio.len() > known {
        known = tokio.len();
        for file in &files {
            file.bind(&mut tokio);
        }
    }
    let mut spelled = BTreeSet::new();
    for file in &files {
        let tokens = file.tokens.iter().enumerate();
        let gated = tokens.filter(|(at, token)| ANYWHERE.contains(token) || file.leads_through(*at, &tokio));
        spelled.extend(gated.map(|(_, token)| *token));
    }
    let missing = GATED
        .iter()
        .filter(|(feature, _)| !declared.iter().any(|name| name == feature));
    missing
        .filter(|(_, names)| spelled.contains("*") || names.iter().any(|name| spelled.contains(name)))
        .map(|(feature, _)| *feature)
        .collect()
}

#[test]
fn a_gated_name_is_found_however_it_is_imported() {
    for (source, feature) in [
        ("fn f() { tokio::io::copy() }", "io-util"),
        ("use tokio::io;", "io-util"),
        ("use ::tokio::io::AsyncReadExt;", "io-util"),
        (
            "use tokio as rt;\nuse rt::{net::TcpListener, io::{self, AsyncReadExt}};",
            "io-util",
        ),
        ("use tokio::{\n    sync::{Mutex, mpsc},\n    io,\n};", "io-util"),
        ("use tokio::*;\nfn f() { io::empty() }", "io-util"),
        (
            "pub use tokio as rt;\nuse std::io;\nfn f(_: crate::rt::io::Empty) {}",
            "io-util",
        ),
        ("use tokio::{self as rt};\nuse rt::io;", "io-util"),
        (
            "use tokio::task as t;\nfn f() { t::block_in_place() }",
            "rt-multi-thread",
        ),
        (
            "use tokio::task::{self};\nfn f() { let c = '\"'; task::block_in_place() }",
            "rt-multi-thread",
        ),
        ("use tokio::task::*;\nfn f() { block_in_place() }", "rt-multi-thread"),
        ("#[tokio::test(flavor = \"multi_thread\")]", "rt-multi-thread"),
        ("fn f() { tokio::runtime::Runtime::new() }", "rt-multi-thread"),
        (
            "use tokio::runtime::Runtime as Pool;\nfn f() { Pool::new() }",
            "rt-multi-thread",
        ),
        (
            "use tokio::runtime::*;\nfn f() { Builder::new_multi_thread() }",
            "rt-multi-thread",
        ),
        ("fn f(b: &mut tokio::runtime::Builder) { b.enable_io() }", "net"),
        ("fn f(b: &mut tokio::runtime::Builder) { b.enable_time() }", "time"),
        ("use tokio::time;\nfn f() { time::pause() }", "test-util"),
        ("#[tokio::test(start_paused = true)]", "test-util"),
        ("fn f() { tokio::fs::read() }", "fs"),
        ("use tokio::{process::Command, signal};", "process"),
        ("fn f() { tokio::io::stdin() }", "io-std"),
    ] {
        assert!(undeclared(&[source], &[]).contains(&feature), "{feature}: {source}");
        let declared = GATED.map(|(feature, _)| feature.to_owned());
        assert_eq!(undeclared(&[source], &declared), Vec::<&str>::new(), "{source}");
    }
}

#[test]
fn a_standard_or_local_name_is_not_a_tokio_feature() {
    for source in [
        "use std::io::{self, Write as _};\nfn f() -> io::Result<()> { io::stdout().flush() }",
        "use std::{\n    fs,\n    sync::{Arc, Mutex},\n    time::Duration,\n};\nfn f() { fs::read(\"tokio::io::x\") }",
        "fn f(io: u8) -> bool { client.pause(io).resume() }",
        "fn spawn() {}\nmod net;\nuse std::process::Command;",
        "// tokio::io\nconst A: &str = r#\"a\" tokio::io\"#;\nconst B: &str = \"\\\" tokio::io\";",
        "use tokio::sync::mpsc;\nfn f() { app::signal::row(std::process::id()) }",
        "use proptest::prelude::*;\nfn f() { [1, 2].iter() }",
    ] {
        let used = undeclared(&[source], &["sync".to_owned()]);
        assert_eq!(used, Vec::<&str>::new(), "{source}");
    }
}

#[test]
fn a_name_given_to_tokio_in_one_file_is_known_in_the_others() {
    let files = ["pub use tokio as rt;", "fn f() { crate::rt::signal::ctrl_c() }"];
    assert_eq!(undeclared(&files, &[]), ["signal"]);
    assert_eq!(undeclared(&files[1..], &[]), Vec::<&str>::new());
}
