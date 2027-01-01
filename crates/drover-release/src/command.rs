use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use crate::cask::{Bump, Candidate, History, bump};
use crate::catalog::check_catalog;
use crate::checksums::merge;

const USAGE: &str = "usage: drover-release icon-catalog INFO_JSON
       drover-release merge-checksums OUT NEW [PUBLISHED]
       drover-release cask CASK_FILE SOURCE_REPO TAG SHA DMG_SHA";
const DONE: u8 = 0;
const KEPT: u8 = 3;

fn read(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))
}

fn create_beside(path: &str) -> io::Result<(String, File)> {
    for attempt in 0..=u8::MAX {
        let partial = format!("{path}.{}.{attempt}.partial", std::process::id());
        match File::create_new(&partial) {
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            made => return made.map(|file| (partial, file)),
        }
    }
    Err(io::Error::other("every temporary name beside it is taken"))
}

fn write(path: &str, text: &str) -> Result<(), String> {
    let folder = Path::new(path).parent().map_or(Ok(()), fs::create_dir_all);
    let replaced = folder
        .and_then(|()| create_beside(path))
        .and_then(|(partial, mut file)| {
            let written = file.write_all(text.as_bytes());
            written.and_then(|()| fs::rename(&partial, path)).inspect_err(|_| {
                fs::remove_file(&partial).ok();
            })
        });
    replaced.map_err(|err| format!("{path}: {err}"))
}

fn cask(file: &str, source: &impl History, new: &Candidate, log: &mut impl Write) -> Result<u8, String> {
    let published = match fs::read_to_string(file) {
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        read => Some(read.map_err(|err| format!("{file}: {err}"))?),
    };
    let (why, code) = match bump(published.as_deref(), new, source) {
        Bump::Keep { why } => (why, KEPT),
        Bump::Write { cask, why } => {
            write(file, &cask)?;
            (why, DONE)
        }
    };
    writeln!(log, "{why}").map_err(|err| err.to_string())?;
    Ok(code)
}

/// Runs one `drover-release` command and returns its exit code: 0 when done, 3 when the published cask stays.
pub fn run<H: History>(args: &[&str], open: impl FnOnce(&str) -> H, log: &mut impl Write) -> Result<u8, String> {
    match *args {
        ["icon-catalog", info] => check_catalog(&read(info)?)?,
        ["merge-checksums", out, new, ref published @ ..] if published.len() < 2 => {
            let published = published.first().map(|path| read(path)).transpose()?;
            let merged = merge(&read(new)?, published.as_deref()).map_err(|err| format!("{new}: {err}"))?;
            write(out, &merged)?;
        }
        ["cask", file, source, tag, sha, dmg_sha] => {
            let new = Candidate::new(tag, sha, dmg_sha)?;
            return cask(file, &open(source), &new, log);
        }
        _ => return Err(USAGE.to_owned()),
    }
    Ok(DONE)
}
