use std::cmp::Ordering;

use crate::updater::SemVer;

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        let core = |v: &Self| (v.major, v.minor, v.patch, v.pre.is_none());
        core(self)
            .cmp(&core(other))
            .then_with(|| match (&self.pre, &other.pre) {
                (Some(a), Some(b)) => compare_prerelease(a.as_bytes(), b.as_bytes()),
                _ => Ordering::Equal,
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &[u8], b: &[u8]) -> Ordering {
    let shared = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let start = a
        .iter()
        .take(shared)
        .rposition(|byte| *byte == b'.')
        .map_or(0, |dot| dot + 1);
    identifier(a.get(start..).unwrap_or_default())
        .cmp(&identifier(b.get(start..).unwrap_or_default()))
        .then(a.len().cmp(&b.len()))
}

fn identifier(rest: &[u8]) -> (bool, usize, &[u8]) {
    let end = rest.iter().position(|byte| *byte == b'.').unwrap_or(rest.len());
    let id = rest.get(..end).unwrap_or_default();
    let numeric = id.iter().all(u8::is_ascii_digit);
    (!numeric, if numeric { end } else { 0 }, id)
}
