pub(super) fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let (ranges, heading) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let counts = range_count(old).zip(range_count(new));
    counts.filter(|_| heading.is_empty() || heading.starts_with(' '))
}

fn range_count(range: &str) -> Option<usize> {
    let (start, count) = range.split_once(',').unwrap_or((range, "1"));
    let number = |digits: &str| digits.parse().ok().filter(|_| !digits.starts_with('+'));
    number(start).and(number(count))
}

fn hunk_size(line: &str) -> Option<(usize, usize)> {
    let uncounted = matches!(line, "@@" | "@@ ... @@" | "@@ … @@");
    hunk_counts(line).or(uncounted.then_some((usize::MAX, usize::MAX)))
}

pub(super) fn is_meta_header(line: &str) -> bool {
    [
        "+++ ",
        "+++\t",
        "--- ",
        "---\t",
        "index ",
        "new file ",
        "deleted file ",
        "old mode ",
        "new mode ",
        "rename ",
        "copy from ",
        "copy to ",
        "similarity ",
        "dissimilarity ",
        "Binary files ",
        "GIT binary patch",
        "literal ",
        "delta ",
        "diff -",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix))
}

const FILE_START: &str = "diff --git ";

pub(super) fn starts_file(line: &str) -> bool {
    line.starts_with(FILE_START)
}

pub(super) fn patch_len(lines: &[&str]) -> usize {
    let mut patch = Patch(lines);
    while let Some(paths) = patch.opening() {
        patch.content(paths);
    }
    lines.len() - patch.0.len()
}

struct Patch<'a>(&'a [&'a str]);

impl<'a> Patch<'a> {
    fn take(&mut self, own: impl Fn(&str) -> bool) -> bool {
        let Some((_, rest)) = self.0.split_first().filter(|(line, _)| own(line)) else {
            return false;
        };
        self.0 = rest;
        true
    }

    fn header(&mut self, own: impl Fn(&str) -> bool) -> bool {
        self.take(|line| is_meta_header(line) && own(line))
    }

    fn pair(&mut self, first: &str, second: &str, own: impl Fn(&str, &str) -> bool) -> bool {
        let [old, new, rest @ ..] = self.0 else {
            return false;
        };
        let paths = old.strip_prefix(first).zip(new.strip_prefix(second));
        let whole = is_meta_header(old) && is_meta_header(new) && paths.is_some_and(|(old, new)| own(old, new));
        if whole {
            self.0 = rest;
        }
        whole
    }

    fn opening(&mut self) -> Option<&'a str> {
        let (line, rest) = self.0.split_first()?;
        let paths = line.strip_prefix(FILE_START)?;
        let mut next = Patch(rest);
        let moved = next.description(paths);
        let described = next.0.len() < rest.len();
        let named = moved || Patch(next.0).names(paths);
        let recorded = are_two(paths) && (Patch(rest).records_mode() || (described && Patch(next.0).records_binary()));
        let opens = named || recorded || is_one_path(paths) || (described && are_prefixed(paths));
        opens.then(|| {
            self.0 = next.0;
            paths
        })
    }

    fn description(&mut self, paths: &str) -> bool {
        if self.header(|line| is_mode(line, "old mode ")) {
            self.header(|line| is_mode(line, "new mode "));
        } else {
            self.header(|line| is_mode(line, "new file mode ") || is_mode(line, "deleted file mode "));
        }
        self.header(is_similarity);
        let own = |from: &str, to: &str| is_move(paths, from, to);
        let moved = self.pair("rename from ", "rename to ", own) || self.pair("copy from ", "copy to ", own);
        self.header(is_index);
        moved
    }

    fn records_mode(&mut self) -> bool {
        if self.header(|line| is_mode(line, "old mode ")) {
            return self.header(|line| is_mode(line, "new mode "));
        }
        self.header(|line| is_mode(line, "new file mode ") || is_mode(line, "deleted file mode "))
            && self.header(is_index)
    }

    fn records_binary(&mut self) -> bool {
        self.header(|line| line == "GIT binary patch") && self.header(is_payload_size)
    }

    fn names(&mut self, paths: &str) -> bool {
        self.header(|line| is_binary_notice(line, paths))
            || self.pair("--- ", "+++ ", |old, new| are_labels(paths, old, new))
    }

    fn content(&mut self, paths: &str) {
        if self.header(|line| line == "GIT binary patch") {
            let _ = self.payload() && self.separator(|mut next| next.header(is_payload_size)) && self.payload();
            self.separator(|mut next| next.opening().is_some());
        } else if !self.header(|line| is_binary_notice(line, paths)) {
            let hunk_follows = self.0.get(2).is_some_and(|line| hunk_size(line).is_some());
            self.pair("--- ", "+++ ", |old, new| hunk_follows || are_labels(paths, old, new));
            while self.hunk() {}
        }
    }

    fn payload(&mut self) -> bool {
        if !self.header(is_payload_size) {
            return false;
        }
        while self.take(|line| payload_bytes(line) == Some(FULL_PAYLOAD_LINE)) {}
        self.take(|line| payload_bytes(line).is_some());
        true
    }

    fn separator(&mut self, before: impl Fn(Patch) -> bool) -> bool {
        self.0.split_first().is_some_and(|(_, next)| before(Patch(next))) && self.take(str::is_empty)
    }

    fn hunk(&mut self) -> bool {
        let Some((header, body)) = self.0.split_first() else {
            return false;
        };
        let Some(counts) = hunk_size(header) else {
            return false;
        };
        let len = hunk_len(body, counts, true)
            .or_else(|| hunk_len(body, counts, false))
            .unwrap_or_default();
        self.0 = body.split_at(len).1;
        true
    }
}

fn hunk_len(body: &[&str], mut left: (usize, usize), bare_blanks: bool) -> Option<usize> {
    let own = body.iter().take_while(|line| {
        let (old, new) = match line.chars().next() {
            Some('-') => (1, 0),
            Some('+') => (0, 1),
            Some(' ') => (1, 1),
            Some('\\') if **line == "\\ No newline at end of file" => (0, 0),
            None if bare_blanks => (1, 1),
            _ => return false,
        };
        let after = left.0.checked_sub(old).zip(left.1.checked_sub(new));
        left = after.unwrap_or(left);
        after.is_some()
    });
    let len = own.count();
    (!bare_blanks || left == (0, 0)).then_some(len)
}

fn is_mode(line: &str, prefix: &str) -> bool {
    line.strip_prefix(prefix).is_some_and(is_octal_mode)
}

fn is_octal_mode(mode: &str) -> bool {
    mode.len() == 6 && mode.bytes().all(|b| matches!(b, b'0'..=b'7'))
}

fn is_similarity(line: &str) -> bool {
    let percent = line
        .strip_prefix("dis")
        .unwrap_or(line)
        .strip_prefix("similarity index ")
        .and_then(|rest| rest.strip_suffix('%'));
    percent.is_some_and(|percent| percent.parse::<u8>().is_ok())
}

fn is_index(line: &str) -> bool {
    let is_hash = |hash: &str| !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit());
    let Some(rest) = line.strip_prefix("index ") else {
        return false;
    };
    let (hashes, mode) = rest
        .split_once(' ')
        .map_or((rest, None), |(hashes, mode)| (hashes, Some(mode)));
    hashes
        .split_once("..")
        .is_some_and(|(old, new)| is_hash(old) && is_hash(new))
        && mode.is_none_or(is_octal_mode)
}

fn is_binary_notice(line: &str, paths: &str) -> bool {
    let labels = line
        .strip_prefix("Binary files ")
        .and_then(|rest| rest.strip_suffix(" differ"));
    labels.is_some_and(|labels| {
        labels.match_indices(' ').any(|(at, _)| {
            let (old, new) = labels.split_at(at);
            new.strip_prefix(" and ").is_some_and(|new| are_labels(paths, old, new))
        })
    })
}

fn are_labels(paths: &str, old: &str, new: &str) -> bool {
    let [old, new] = [old, new].map(|label| label.split_once('\t').map_or(label, |(path, _)| path));
    match (old, new) {
        ("/dev/null", new) => paths.strip_suffix(new).is_some_and(|rest| rest.ends_with(' ')),
        (old, "/dev/null") => paths.strip_prefix(old).is_some_and(|rest| rest.starts_with(' ')),
        _ => paths.strip_prefix(old).and_then(|rest| rest.strip_prefix(' ')) == Some(new),
    }
}

fn unquoted(path: &str) -> &str {
    path.strip_prefix('"').unwrap_or(path)
}

fn is_move(paths: &str, from: &str, to: &str) -> bool {
    let old = paths
        .strip_suffix(unquoted(to))
        .and_then(|rest| rest.rsplit_once(' '))
        .and_then(|(old, _)| old.strip_suffix(unquoted(from)));
    old.is_some_and(|prefix| !prefix.contains(' '))
}

fn are_two(paths: &str) -> bool {
    paths
        .split_once(' ')
        .is_some_and(|(old, new)| !old.is_empty() && !new.is_empty())
}

fn is_one_path(paths: &str) -> bool {
    let halves = paths.split_at_checked(paths.len() / 2);
    if halves.is_some_and(|(old, new)| new.strip_prefix(' ') == Some(old)) {
        return true;
    }
    let Some((_, rest)) = paths.split_once('/').filter(|(prefix, _)| !prefix.contains(' ')) else {
        return false;
    };
    rest.match_indices(' ').any(|(at, _)| {
        let (path, new) = rest.split_at(at);
        let prefix = new.strip_suffix(path).filter(|_| !path.is_empty());
        prefix.is_some_and(|prefix| prefix.ends_with('/') && prefix.rfind(' ') == Some(0))
    })
}

fn are_prefixed(paths: &str) -> bool {
    let prefixed = |path: &str| {
        let path = unquoted(path).as_bytes();
        matches!(path, [side, b'/', _, ..] if side.is_ascii_alphanumeric())
    };
    prefixed(paths)
        && paths
            .match_indices(' ')
            .any(|(at, _)| prefixed(paths.split_at(at + 1).1))
}

fn is_payload_size(line: &str) -> bool {
    let size = line.strip_prefix("literal ").or_else(|| line.strip_prefix("delta "));
    size.is_some_and(|size| size.parse::<usize>().is_ok())
}

const FULL_PAYLOAD_LINE: usize = 52;

fn payload_bytes(line: &str) -> Option<usize> {
    let (&first, data) = line.as_bytes().split_first()?;
    let bytes = match first {
        b'A'..=b'Z' => first - b'A' + 1,
        b'a'..=b'z' => first - b'a' + 27,
        _ => return None,
    };
    let bytes = usize::from(bytes);
    let in_alphabet = |b: &u8| b.is_ascii_alphanumeric() || b"!#$%&()*+-;<=>?@^_`{|}~".contains(b);
    (data.len() == bytes.div_ceil(4) * 5 && data.iter().all(in_alphabet)).then_some(bytes)
}

#[cfg(test)]
#[path = "git_diff_tests.rs"]
mod tests;
