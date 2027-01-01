use crate::checksums::is_hex;

#[derive(Debug)]
pub(crate) struct Candidate<'a> {
    tag: &'a str,
    sha: String,
    dmg_sha: String,
}

impl<'a> Candidate<'a> {
    pub(crate) fn new(tag: &'a str, sha: &str, dmg_sha: &str) -> Result<Self, String> {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        if matches!(tag, "" | "v") || tag.contains("..") || !tag.bytes().all(plain) {
            return Err(format!("invalid tag: {tag:?}"));
        }
        let digest = |what: &str, text: &str, digits: usize| {
            let valid = text.len() == digits && is_hex(text);
            let refused = || format!("the {what} must have {digits} hex digits, got {text:?}");
            valid.then(|| text.to_ascii_lowercase()).ok_or_else(refused)
        };
        Ok(Self {
            tag,
            sha: digest("commit", sha, 40)?,
            dmg_sha: digest("DMG checksum", dmg_sha, 64)?,
        })
    }
}

/// The commits of the source repository, as far as the order of two releases needs them.
pub trait History {
    fn commit(&self, rev: &str) -> Option<String>;
    fn is_ancestor(&self, older: &str, newer: &str) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bump {
    Write { cask: String, why: String },
    Keep { why: String },
}

struct Published<'a> {
    version: &'a str,
    url: &'a str,
    commit: Option<String>,
}

fn quoted<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let value = line.trim_start().strip_prefix(key)?.strip_prefix(" \"")?;
    value.split_once('"').map(|(value, _)| value)
}

fn recorded_commit(line: &str) -> Option<String> {
    let sha = line.trim().strip_prefix("# commit: ")?;
    (sha.len() == 40 && is_hex(sha)).then(|| sha.to_ascii_lowercase())
}

impl<'a> Published<'a> {
    fn read(cask: &'a str) -> Option<Self> {
        let first = |key| {
            let mut values = cask.lines().filter_map(|line| quoted(line, key));
            values.find(|value| !value.is_empty())
        };
        Some(Self {
            version: first("version")?,
            url: first("url").unwrap_or_default(),
            commit: cask.lines().find_map(recorded_commit),
        })
    }

    fn tag(&self) -> String {
        let prefix = if self.url.contains("/v#{version}/") { "v" } else { "" };
        format!("{prefix}{}", self.version)
    }

    fn sha(&self, history: &impl History) -> Option<String> {
        let known = |sha: &str| {
            let found = history.commit(&format!("{sha}^{{commit}}"));
            found.filter(|found| found.starts_with(sha))
        };
        let recorded = self.commit.as_deref().and_then(known);
        recorded.or_else(|| known(&build_sha(&self.tag())?))
    }
}

fn build_sha(tag: &str) -> Option<String> {
    let sha = tag.strip_prefix("build-")?;
    ((7..=40).contains(&sha.len()) && is_hex(sha)).then(|| sha.to_ascii_lowercase())
}

fn stable_version(tag: &str) -> Option<[(usize, &str); 3]> {
    let mut parts = tag.strip_prefix('v')?.split('.').map(|part| {
        let digits = part.trim_start_matches('0');
        let number = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        number.then_some((digits.len(), digits))
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

fn same_release(published: &Published, new: &Candidate, history: &impl History) -> Result<String, String> {
    let (tag, sha) = (new.tag, &new.sha);
    match published.commit.clone().or_else(|| published.sha(history)) {
        Some(old) if old == *sha => Ok(format!("Cask already tracks {tag}; allowing idempotent update")),
        Some(old) => Err(format!("published {tag} is commit {old}, not {sha}")),
        None => Err(format!("cannot prove that published {tag} is commit {sha}")),
    }
}

fn order(published: &Published, new: &Candidate, history: &impl History) -> Result<String, String> {
    let (tag, sha, current) = (new.tag, new.sha.as_str(), published.tag());
    if current == tag {
        return same_release(published, new, history);
    }
    let versions = (stable_version(&current), stable_version(tag));
    if let (Some(old), Some(new)) = versions {
        return if new > old {
            Ok(format!("Allowing forward semver bump: {current} -> {tag}"))
        } else {
            Err(format!("candidate {tag} is not newer than published {current}"))
        };
    }
    let Some(published) = published.sha(history) else {
        return Err(format!("cannot prove {tag} ({sha}) is newer than existing {current}"));
    };
    if published == sha {
        return if versions.1.is_some() {
            Ok(format!("Allowing promotion on same commit {sha}: {current} -> {tag}"))
        } else {
            Err(format!("published {current} already targets commit {sha}"))
        };
    }
    if history.is_ancestor(&published, sha) {
        return Ok(format!(
            "Allowing forward commit bump: {current} ({published}) -> {tag} ({sha})"
        ));
    }
    Err(format!(
        "candidate {tag} ({sha}) is not a descendant of published {current} ({published})"
    ))
}

fn render(new: &Candidate) -> String {
    let (version, tag) = match new.tag.strip_prefix('v') {
        Some(version) => (version, "v#{version}"),
        None => (new.tag, "#{version}"),
    };
    format!(
        r#"cask "drover" do
  arch arm: "aarch64"

  # commit: {sha}
  version "{version}"
  sha256 "{dmg_sha}"

  url "https://github.com/jirathip-dev/drover-ui/releases/download/{tag}/Drover-{tag}-#{{arch}}.dmg"
  name "Drover"
  desc "Native macOS GPUI desktop client for the Drover autonomous dev harness"
  homepage "https://github.com/jirathip-dev/drover-ui"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Drover.app"

  zap trash: [
    "~/.config/drover-desktop",
  ]
end
"#,
        sha = new.sha,
        dmg_sha = new.dmg_sha,
    )
}

pub(crate) fn bump(published: Option<&str>, new: &Candidate, history: &impl History) -> Bump {
    let cask = render(new);
    let Some(text) = published else {
        let why = format!("Publishing the first cask: {}", new.tag);
        return Bump::Write { cask, why };
    };
    let skip = |why: &str| Bump::Keep {
        why: format!("Skipping Homebrew Cask bump: {why}"),
    };
    let Some(current) = Published::read(text) else {
        return skip("the existing cask has no readable version, refusing a blind overwrite");
    };
    match order(&current, new, history) {
        Err(why) => skip(&why),
        Ok(_) if text.trim_end_matches('\n') == cask.trim_end_matches('\n') => Bump::Keep {
            why: format!("Casks/drover.rb already up to date for {}", new.tag),
        },
        Ok(why) => Bump::Write { cask, why },
    }
}
