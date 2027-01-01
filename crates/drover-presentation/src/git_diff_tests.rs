use super::{is_meta_header, patch_len};
use crate::transcript::{Block, parse};

const COPY_AND_BINARY: &str = "diff --git a/src/lib.rs b/src/copy.rs
similarity index 80%
copy from src/lib.rs
copy to src/copy.rs
index 8d04599..1567c34 100644
--- a/src/lib.rs
+++ b/src/copy.rs
@@ -3,3 +3,4 @@ two
\x20
 three
 four
+five
diff --git a/d.bin b/d.bin
deleted file mode 100644
index 2c8eac44e7b1d5e7195f112c6f34c1f7bf039a24..0000000000000000000000000000000000000000
GIT binary patch
literal 0
HcmV?d00001

literal 5
McmZQb&(BK*00b`qssI20

diff --git a/m.sh b/m.sh
old mode 100644
new mode 100755
diff --git a/p.png b/p.png
new file mode 100644
index 0000000000000000000000000000000000000000..23488503fc2c252406218a301a20343e13b098a6
GIT binary patch
literal 71
zcmV-N0J#4EMSOOjIoM=DnZV_}y!*&oH_nmE-XFoR>T5*tFhgzEDgJ4_o{a0JpnV<e
dC9$xF@8WC+{|zD6+Y2*ycQ~cSbkl$F!9R#GCsqIe

literal 0
HcmV?d00001
";

fn shapes(raw: &str, lane: bool) -> Vec<(&'static str, String)> {
    parse(raw, lane).iter().map(|b| (b.kind, b.text())).collect()
}

#[test]
fn bug_199_git_copy_and_binary_output_is_one_block() {
    for lane in [true, false] {
        let raw = format!("before\n{COPY_AND_BINARY}\n- Verify the result");
        assert_eq!(
            shapes(&raw, lane),
            [
                ("text", "before".to_owned()),
                ("diff", COPY_AND_BINARY.trim_end().to_owned()),
                ("bullet", "Verify the result".to_owned())
            ],
            "lane {lane}"
        );
        let blocks = parse(COPY_AND_BINARY, lane);
        let lines = || blocks.iter().flat_map(|block| &block.lines);
        let changed: Vec<_> = lines()
            .filter(|line| matches!(line.kind, "add" | "del"))
            .map(crate::transcript::Line::text)
            .collect();
        assert_eq!(changed, ["+five"], "lane {lane}");
        for header in [
            "copy from src/lib.rs",
            "copy to src/copy.rs",
            "GIT binary patch",
            "literal 71",
        ] {
            assert!(
                lines().any(|line| line.kind == "meta" && line.text() == header),
                "{header}"
            );
        }
        let payload = lines().find(|line| line.text().starts_with("zcmV")).unwrap();
        assert_eq!(payload.spans.len(), 1, "the payload is not highlighted as Rust");
    }
}

#[test]
fn only_git_header_lines_are_headers() {
    for (line, header) in [
        ("copy from a.rs", true),
        ("dissimilarity index 95%", true),
        ("GIT binary patch", true),
        ("copy that", false),
        ("fn main() {", false),
        ("", false),
    ] {
        assert_eq!(is_meta_header(line), header, "{line}");
    }
}

#[test]
fn bug_199_prose_like_a_header_stays_out_of_a_header_only_change() {
    let diff = "diff --git a/x b/x\nold mode 100644\nnew mode 100755";
    for lane in [true, false] {
        assert_eq!(
            shapes(&format!("{diff}\nrename it later\n- Verify the result"), lane),
            [
                ("diff", diff.to_owned()),
                ("text", "rename it later".to_owned()),
                ("bullet", "Verify the result".to_owned())
            ],
            "lane {lane}"
        );
    }
}

#[test]
fn bug_199_prose_about_hunk_markers_stays_out_of_a_header_only_change() {
    let diff = "diff --git a/x b/x\nold mode 100644\nnew mode 100755";
    let prose = "@@ marks the start and @@ the end of a hunk.";
    for lane in [true, false] {
        assert_eq!(
            shapes(&format!("{diff}\n{prose}\n- Verify the result"), lane),
            [
                ("diff", diff.to_owned()),
                ("text", prose.to_owned()),
                ("bullet", "Verify the result".to_owned())
            ],
            "lane {lane}"
        );
    }
}

#[test]
fn bug_199_prose_about_binary_files_or_git_diffs_stays_out_of_the_diff() {
    for diff in [
        "diff --git a/x b/x\nold mode 100644\nnew mode 100755",
        "diff --git a/x b/x\nnew file mode 100644\nindex 0000000..e69de29",
        "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b",
        "diff --git a/x b/x\nindex 1..2\nBinary files a/x and b/x differ",
        "diff --git a/x b/x\nindex 1..2\nGIT binary patch\nliteral 0\nHcmV?d00001\n\nliteral 0\nHcmV?d00001",
    ] {
        for prose in [
            "Binary files can look identical and still differ",
            "Binary files a/y and b/y differ",
            "diff --git explained",
            "diff --git explained in two lines",
            "diff --git a/x b/x explained",
            "diff --git a/ b/",
        ] {
            for (lane, gap) in [(true, ""), (false, ""), (true, "\n"), (false, "\n")] {
                assert_eq!(
                    shapes(&format!("{diff}\n{gap}{prose}\n- Verify the result"), lane),
                    [
                        ("diff", diff.to_owned()),
                        ("text", prose.to_owned()),
                        ("bullet", "Verify the result".to_owned())
                    ],
                    "lane {lane}"
                );
            }
        }
    }
}

#[test]
fn bug_199_every_file_header_git_writes_opens_a_file() {
    for file in [
        "diff --git a/my file.bin b/my file.bin\nindex 1..2 100644\nBinary files a/my file.bin and b/my file.bin differ",
        "diff --git a/tom and jerry b/tom and jerry\ndeleted file mode 100644\nindex 1..0\nBinary files a/tom and jerry and /dev/null differ",
        "diff --git a/s p b/s p\nnew file mode 100644\nindex 0..1\nBinary files /dev/null and b/s p differ",
        "diff --git a/s p b/s p\nindex 1..2 100644\n--- a/s p\t\n+++ b/s p\t\n@@ -1 +1 @@\n-a\n+b",
        "diff --git a/s p.sh b/s p.sh\nold mode 100644\nnew mode 100755",
        "diff --git \"a/q\\\"x y\" \"b/q\\\"x y\"\nold mode 100644\nnew mode 100755",
        "diff --git \"a/q\\\"x y\" \"b/r\\\"x y\"\nsimilarity index 100%\nrename from \"q\\\"x y\"\nrename to \"r\\\"x y\"",
        "diff --git \"a/\\303\\251\" b/plain b/new\nsimilarity index 100%\nrename from \"\\303\\251\"\nrename to plain b/new",
        "diff --git x.sh x.sh\nold mode 100644\nnew mode 100755",
        "diff --git s p.sh s p.sh\nold mode 100644\nnew mode 100755",
        "diff --git before/s p.sh after/s p.sh\nold mode 100644\nnew mode 100755",
        "diff --git old s.rs new s.rs\nsimilarity index 100%\ncopy from old s.rs\ncopy to new s.rs",
        "diff --git o ne two\nindex 1..2 100644\n--- o ne\t\n+++ two\n@@ -1 +1 @@\n-1\n+2",
        "diff --git o ne two\nindex 1..2 100644\nBinary files o ne and two differ",
        "diff --git a/o ne b/two\nindex 1..2 100644\nGIT binary patch\nliteral 0\nHcmV?d00001\n\nliteral 0\nHcmV?d00001",
        "diff --git a/two \"b/\\303\\251\"\nold mode 100644\nnew mode 100755",
        "diff --git a/two \"b/\\303\\251\"\nindex 1..2 100644",
    ] {
        for lane in [true, false] {
            for before in ["", COPY_AND_BINARY] {
                let diff = format!("{before}{file}");
                assert_eq!(
                    shapes(&format!("{diff}\n\n- Verify the result"), lane),
                    [("diff", diff), ("bullet", "Verify the result".to_owned())],
                    "lane {lane}"
                );
            }
        }
    }
}

#[test]
fn bug_199_mode_and_binary_records_open_a_file_whatever_its_prefixes() {
    for diff in [
        "diff --git old:foo new:foo\nold mode 100644\nnew mode 100755",
        "diff --git old:e new:e\nnew file mode 100644\nindex 0000000..e69de29",
        "diff --git old:e new:e\ndeleted file mode 100644\nindex e69de29..0000000",
        "diff --git one.bin same.bin\nold mode 100644\nnew mode 100755",
        "diff --git one.bin two x.bin\nindex 20b5be91886d0b6f26dc98a225c0dac05fe2c86e..88f37001cec36655decf891d4244853aaa51a00a 100644\nGIT binary patch\nliteral 3\nKcmYdfNCp4_i2%g_\n\nliteral 3\nKcmYdfNCE%>hycU@",
        "diff --git one.bin my new/two.bin\nold mode 100644\nnew mode 100755\nindex 20b5be91886d0b6f26dc98a225c0dac05fe2c86e..88f37001cec36655decf891d4244853aaa51a00a\nGIT binary patch\nliteral 3\nKcmYdfNCp4_i2%g_\n\nliteral 3\nKcmYdfNCE%>hycU@",
    ] {
        assert_one_diff_before_prose(diff, "Binary files can differ");
    }
}

#[test]
fn bug_199_a_binary_notice_is_split_at_every_and() {
    for diff in [
        "diff --git a/rock and b/rock and\ndeleted file mode 100644\nindex 20b5be9..0000000\nBinary files a/rock and and /dev/null differ",
        "diff --git rock and and roll\nindex 20b5be9..88f3700 100644\nBinary files rock and and and roll differ",
    ] {
        assert_one_diff_before_prose(diff, "Binary files a/rock and and more differ");
    }
}

#[test]
fn bug_199_prose_about_a_missing_newline_stays_out_of_the_hunk() {
    for hunk in [
        "@@ -1 +1 @@\n-a\n+b",
        "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file",
        "@@ ... @@\n-a\n+b",
    ] {
        for prose in [
            "\\ No newline means the file ends at the last character.",
            "\\ No newline at end of file is what git prints.",
        ] {
            assert_one_diff_before_prose(&format!("diff --git a/x b/x\n{hunk}"), prose);
        }
    }
}

fn assert_one_diff_before_prose(diff: &str, prose: &str) {
    for lane in [true, false] {
        assert_eq!(
            shapes(&format!("{diff}\n{prose}\n- Verify the result"), lane),
            [
                ("diff", diff.to_owned()),
                ("text", prose.to_owned()),
                ("bullet", "Verify the result".to_owned())
            ],
            "lane {lane}"
        );
    }
}

#[test]
fn two_different_paths_need_the_header_lines_git_writes_below_them() {
    for raw in [
        "diff --git a/x b/y",
        "diff --git a/x explained-x",
        "diff --git a/x b/c is b/x",
        "diff --git a/x b/y\n@@ -1 +1 @@\n-a\n+b",
        "diff --git x y\nindex 1..2 100644",
        "diff --git a/x y\nindex 1..2 100644",
        "diff --git x y\nold mode 100644\nold mode 100644",
        "diff --git x y\nnew mode 100755",
        "diff --git x y\nnew file mode 100644\nnew file mode 100644",
        "diff --git x y\nindex 1..2\nGIT binary patch\nliteral text",
        "diff --git x y\nGIT binary patch\nliteral 0\nHcmV?d00001",
        "diff --git x y\nindex 1..2\nliteral 0\nHcmV?d00001",
        "diff --git explained\nold mode 100644\nnew mode 100755",
        "diff --git explained \nold mode 100644\nnew mode 100755",
        "diff --git  explained\nold mode 100644\nnew mode 100755",
        "diff --git in short:\nsimilarity index 90%\nrename from x\nrename to y",
        "diff --git moves a/x b/y\nsimilarity index 90%\nrename from x\nrename to y",
        "diff --git in short:\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b",
        "diff --git and a/x b/x\nindex 1..2 100644",
        "",
    ] {
        let lines: Vec<_> = raw.lines().collect();
        assert_eq!(patch_len(&lines), 0, "{raw}");
    }
}

#[test]
fn bug_199_a_blank_last_context_line_is_drawn() {
    let diff =
        "diff --git a/x b/x\nold mode 100644\nnew mode 100755\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n-a\n+b\n";
    for lane in [true, false] {
        for raw in [
            format!("{diff}\n"),
            format!("{diff}\n- Verify the result"),
            format!("```diff\n{diff}\n```"),
        ] {
            let first = parse(&raw, lane).remove(0);
            assert_eq!((first.kind, first.lines.len()), ("diff", 10), "lane {lane}: {raw}");
            assert_eq!(first.text(), diff, "lane {lane}: {raw}");
        }
    }
}

fn assert_patch_end(own: &str, after: &str) {
    let own = if own.is_empty() {
        String::new()
    } else {
        format!("\n{own}")
    };
    let own = format!("diff --git a/x b/x{own}");
    let raw = format!("{own}\n{after}");
    let lines: Vec<_> = raw.split('\n').collect();
    assert_eq!(patch_len(&lines), own.split('\n').count(), "{raw}");
    assert_eq!(parse(&raw, true).first().map(Block::text), Some(own));
}

#[test]
fn header_lines_belong_to_the_patch_when_they_name_its_file() {
    for (own, after) in [
        ("similarity index 100%", "rename from the start\nrename to the end"),
        ("similarity index 100%", "copy from x\ncopy to the end"),
        ("--- x (old)\n+++ x (new)\n@@ -1 +1 @@\n-a\n+b", "- bullet"),
        ("--- a/x\t2026-12-23\n+++ b/x\t2026-12-23", "- bullet"),
        ("", "--- the old way\n+++ the new way\n- bullet"),
        ("", "--- a/x\n+++ the new way"),
        ("", "Binary files a/x and b/x still differ"),
        ("", "Binary files /dev/null and x differ"),
        ("", "Binary files a and /dev/null differ"),
    ] {
        assert_patch_end(own, after);
    }
}

#[test]
fn a_patch_ends_where_its_format_ends() {
    for (own, after) in [
        ("@@ -1 +1 @@\n-a\n+b", "- bullet\n+ bullet\n indented"),
        (
            "@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file",
            "\\ note",
        ),
        ("@@ -1,2 +1,2 @@\n-a\n+b\n", "- bullet"),
        ("@@ -1,9 +1,9 @@\n-a\n+b", "\n- bullet"),
        ("@@ -0,0 +1 @@\n+a\n@@ -5 +6,0 @@\n-b", "- bullet"),
        ("@@ -1 +1 @@ fn main() {\n-a\n+b", "- bullet"),
        ("@@ ... @@\n-a\n+b\n c", "prose"),
        ("@@ … @@\n-a\n+b", "\n- bullet"),
        ("@@\n-a\n+b", "\n- bullet"),
        ("--- a/x\n+++ b/x", "- bullet"),
        ("similarity index 100%\nrename from x\nrename to x", "rename to z"),
        ("similarity index 100%", "rename from x\nand on"),
        ("dissimilarity index 95%\nindex 1..2 100644", "index 3..4"),
        ("new file mode 100644\nindex 0000000..e69de29", "- bullet"),
        ("Binary files a/x and b/x differ", "@@ -1 +1 @@"),
        (
            "GIT binary patch\nliteral 0\nHcmV?d00001\n\ndelta 5\nHcmV?d00001",
            "\nliteral 5\nHcmV?d00001",
        ),
        ("GIT binary patch\nliteral 0\nHcmV?d00001", "\n- bullet"),
        ("GIT binary patch\nliteral 0\nHcmV?d00001", "HcmV?d00001"),
        ("GIT binary patch", "literal text"),
        ("GIT binary patch\nliteral 9", "Hidden files"),
        ("GIT binary patch\nliteral 9", "Hidden"),
        ("GIT binary patch\nliteral 9", "Hcm.?d00001"),
        ("", "similarity index high%\nindex 1..2 later"),
        ("", "index 1..2 later"),
        ("", "index ..2"),
        ("", "index 1..g"),
        ("", "old mode 10064"),
        ("", "new mode 100755"),
        ("", "new file mode 100648"),
        ("", "Binary files differ"),
        ("", "--- a/x\nprose"),
        ("", "@@ -a +b"),
        ("", "@@ -1 +1\n- bullet"),
        ("", "@@ -1 +1 opens a hunk @@\n- bullet"),
        ("", "@@ -1 +1 @@, then the lines\n- bullet"),
        ("", "@@ -x,1 +y,1 @@\n- bullet"),
        ("", "@@ -+1 +1 @@\n- bullet"),
        ("", "@@ -1,+1 +1 @@\n- bullet"),
        ("", "@@ ... @@ opens a hunk\n- bullet"),
    ] {
        assert_patch_end(own, after);
    }
}

#[test]
fn a_path_without_prefixes_is_one_path_when_both_halves_match() {
    for (paths, lines) in [("x x", 2), ("s p.sh s p.sh", 2), ("x.sh y.sh", 0), ("x.sh x.shy", 0)] {
        let header = format!("diff --git {paths}");
        assert_eq!(patch_len(&[&header, "index 1..2 100644"]), lines, "{paths}");
    }
}
