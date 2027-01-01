use std::collections::BTreeMap;

pub(crate) fn is_hex(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn fields(line: &str) -> Option<(&str, &str)> {
    let (digest, rest) = line.trim().split_once(char::is_whitespace)?;
    let name = rest.trim_start().trim_start_matches('*');
    Some((digest, name.strip_prefix("./").unwrap_or(name)))
}

fn published_entry(line: &str) -> Option<(&str, &str)> {
    fields(line).map(|(_, name)| (name, line))
}

fn new_entry(line: &str) -> Option<(&str, &str)> {
    let (digest, name) = fields(line)?;
    let plain = !name.is_empty() && !name.contains(char::is_whitespace);
    (plain && digest.len() == 64 && is_hex(digest)).then_some((name, line))
}

pub(crate) fn merge(new: &str, published: Option<&str>) -> Result<String, String> {
    let mut added = BTreeMap::new();
    for line in new.lines().filter(|line| !line.trim().is_empty()) {
        let (name, line) = new_entry(line).ok_or_else(|| format!("malformed checksum line {line:?}"))?;
        if added.insert(name, line).is_some() {
            return Err(format!("two checksums for {name}"));
        }
    }
    if added.is_empty() {
        return Err("no checksums".to_owned());
    }
    let kept = published.unwrap_or_default().lines().filter_map(published_entry);
    let mut merged: Vec<(&str, &str)> = kept.filter(|(name, _)| !added.contains_key(name)).collect();
    merged.extend(added);
    merged.sort_by_key(|(name, _)| *name);
    Ok(merged.into_iter().flat_map(|(_, line)| [line, "\n"]).collect())
}
