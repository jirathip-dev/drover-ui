use std::fmt::Write as _;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

use super::board::{DIFF_LINE_LIMIT, DiffLineKind, classify_diff_lines};
use super::transcript::{Block, parse, patch, safe_link};

fn word() -> impl Strategy<Value = String> {
    "[a-z]{1,6}"
}

fn noise() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        word(),
        select(vec![
            "\n",
            "\n\n",
            "> ",
            "# ",
            "- ",
            "1. ",
            "**",
            "*",
            "_",
            "~~",
            "`",
            "```",
            "~~~\n",
            "|",
            "|-|-|\n",
            "[",
            "](",
            ")",
            "![",
            "<b>",
            "https://x.example/",
            "http://u@h/",
            "javascript:x",
            "[^1]",
            "[^1]: ",
            "\\",
            "- [x] ",
            "[tool] ",
            " (completed)",
            "(failed)",
            "diff --git a/x b/x\n",
            "@@ -1 +1 @@\n",
            "--- a/x\n",
            "+++ b/x\n",
            "    ",
            "\t",
            "&amp;",
            "\u{e44}\u{e17}\u{e22}",
            "\u{1f680}",
            "'",
            "<<",
        ])
        .prop_map(str::to_owned),
    ];
    vec(piece, 0..40).prop_map(|pieces| pieces.concat())
}

fn links(blocks: &[Block]) -> Vec<String> {
    let spans = blocks
        .iter()
        .flat_map(|block| &block.lines)
        .flat_map(|line| &line.spans);
    spans.filter_map(|span| span.link.clone()).collect()
}

#[derive(Debug, Clone)]
struct File {
    path: String,
    hunks: Vec<Vec<(char, String)>>,
}

fn file() -> impl Strategy<Value = File> {
    let text = prop_oneof![
        3 => "[a-z ]{0,8}",
        1 => select(vec!["-- old", "++ new", "@@ -1 +1 @@", "diff --git a/x b/x", "index 1..2"]).prop_map(str::to_owned),
    ];
    let hunk = vec((select(vec![' ', '-', '+']), text), 1..8);
    ("[a-z]{1,4}\\.(rs|md|sql)", vec(hunk, 1..4)).prop_map(|(path, hunks)| File { path, hunks })
}

fn raw(files: &[File]) -> String {
    let mut out = String::new();
    for File { path, hunks } in files {
        writeln!(
            out,
            "diff --git a/{path} b/{path}\nindex 1..2 100644\n--- a/{path}\n+++ b/{path}"
        )
        .unwrap();
        for hunk in hunks {
            let size = |mark: char| hunk.iter().filter(|(own, _)| *own == ' ' || *own == mark).count();
            writeln!(out, "@@ -1,{} +1,{} @@", size('-'), size('+')).unwrap();
            for (mark, text) in hunk {
                writeln!(out, "{mark}{text}").unwrap();
            }
        }
    }
    out
}

fn count(files: &[File], mark: char) -> usize {
    let lines = files.iter().flat_map(|file| &file.hunks).flatten();
    lines.filter(|(own, _)| *own == mark).count()
}

proptest! {
    #[test]
    fn prop_any_text_gives_bounded_blocks_with_safe_links(raw in noise(), lane in any::<bool>()) {
        let blocks = parse(&raw, lane);
        for block in &blocks {
            prop_assert!(block.indent <= 6 && block.quoted <= 4);
            prop_assert!(block.kind != "table" || !block.columns.is_empty());
            let (title, folds) = block.command();
            prop_assert!(title.chars().count() <= 83);
            prop_assert_eq!(folds, title.ends_with('\u{2026}'));
        }
        let links = links(&blocks);
        for link in &links {
            prop_assert_eq!(safe_link(link), Some(link.clone()));
            let host = link.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next());
            prop_assert!(host.is_some_and(|host| !host.is_empty() && !host.contains('@')));
        }
        prop_assert!(links.iter().map(String::len).sum::<usize>() <= (raw.len() * 8).max(8192) + raw.len());
    }

    #[test]
    fn prop_markdown_keeps_every_word_in_order(
        parts in vec((select(vec!["", "# ", "> ", "- ", "1. ", "- [x] "]), select(vec!["", "**", "*", "~~", "`"]), vec(word(), 1..5)), 1..8),
        lane in any::<bool>(),
    ) {
        let mut wanted = Vec::new();
        let mut raw = String::from("start\n\n");
        for (block, style, words) in parts {
            writeln!(raw, "{block}{style}{}{style}\n", words.join(" ")).unwrap();
            wanted.extend(words);
        }
        let blocks = parse(&raw, lane);
        let text = blocks.iter().map(Block::text).collect::<Vec<_>>().join("\n");
        prop_assert_eq!(text.split_whitespace().skip(1).collect::<Vec<_>>(), wanted);
    }

    #[test]
    fn prop_a_code_block_keeps_its_text_exactly(
        lines in vec("[a-zA-Z0-9 \"'(){}<>#/*_-]{0,20}", 1..8),
        tag in select(vec!["", "rust", "sh", "py", "swift", "made-up"]),
        lane in any::<bool>(),
    ) {
        let blocks = parse(&format!("before\n~~~~{tag}\n{}\n~~~~\nafter", lines.join("\n")), lane);
        prop_assert_eq!(blocks.iter().map(|block| block.kind).collect::<Vec<_>>(), ["text", "code", "text"]);
        prop_assert_eq!(blocks[1].text(), lines.join("\n"));
        prop_assert_eq!(&blocks[1].label, tag);
    }

    #[test]
    fn prop_every_tool_record_keeps_its_own_status(
        records in vec((vec(word(), 1..4), select(vec!["failed", "completed", "pending", "in_progress"])), 1..6),
    ) {
        let line = |(words, status): &(Vec<String>, &str)| format!("[tool] {} ({status})", words.join(" "));
        let raw = records.iter().map(line).collect::<Vec<_>>().join("\nnote\n\n");
        let blocks = parse(&raw, true);
        let tools: Vec<_> = blocks.iter().filter(|block| block.kind == "tool").collect();
        let shown: Vec<_> = tools.iter().map(|block| (block.text(), block.status.clone())).collect();
        let wanted: Vec<_> = records.iter().map(|(words, status)| (words.join(" "), status.replace('_', " "))).collect();
        prop_assert_eq!(shown, wanted);
    }

    #[test]
    fn prop_a_patch_counts_what_its_hunks_say(files in vec(file(), 1..5)) {
        let raw = raw(&files);
        let shown = patch(&raw);
        let total = shown.summary.total;
        prop_assert_eq!((total.files, total.additions, total.deletions), (files.len(), count(&files, '+'), count(&files, '-')));
        prop_assert_eq!(shown.block.text(), raw.trim_end_matches('\n'));
        prop_assert_eq!(shown.summary.notice(), None);
        let context = classify_diff_lines(&raw).iter().filter(|(kind, _)| *kind == DiffLineKind::Context).count();
        prop_assert_eq!(context, count(&files, ' '));
    }

    #[test]
    fn prop_a_long_patch_says_what_it_leaves_out(file in file(), times in 1..80_usize) {
        let raw = raw(&vec![file.clone(); times]);
        let shown = patch(&raw);
        let lines = raw.lines().count();
        prop_assert_eq!(shown.summary.lines, lines);
        prop_assert_eq!(shown.block.lines.len(), lines.min(DIFF_LINE_LIMIT));
        prop_assert_eq!(shown.summary.notice().is_some(), lines > DIFF_LINE_LIMIT);
        prop_assert_eq!(shown.summary.total.files, times);
        prop_assert!(shown.summary.files_shown <= times);
    }

    #[test]
    fn prop_a_patch_between_prose_is_one_diff_and_takes_no_prose(files in vec(file(), 1..4), lane in any::<bool>()) {
        let raw = raw(&files);
        let blocks = parse(&format!("before\n\n{raw}after"), lane);
        prop_assert_eq!(blocks.iter().map(|block| block.kind).collect::<Vec<_>>(), ["text", "diff", "text"]);
        prop_assert_eq!(blocks[1].text(), raw.trim_end_matches('\n'));
        prop_assert_eq!(blocks[2].text(), "after");
    }
}
