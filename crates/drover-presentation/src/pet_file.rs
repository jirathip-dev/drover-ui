use std::ops::Range;

use serde_json::Value;

use super::inflate::inflate;
use super::pets::sheet_rows;

/// The largest file Drover takes.
pub const MAX_BYTES: usize = 16 << 20;

const MANIFEST: &str = "pet.json";
const MAX_MANIFEST: usize = 64 << 10;
const MAX_NAME: usize = 80;
const MAX_COMMENT: usize = 65_535;
const END: &[u8] = b"PK\x05\x06";
const END_BYTES: usize = 22;
const CENTRAL: &[u8] = b"PK\x01\x02";
const CENTRAL_BYTES: usize = 46;
const LOCAL: &[u8] = b"PK\x03\x04";
const LOCAL_BYTES: usize = 30;

/// A pet read from a zip file on this device, before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PetFile {
    pub id: String,
    pub name: String,
    pub picture: Vec<u8>,
}

struct Entry<'a> {
    name: &'a str,
    size: usize,
    packed: usize,
    local: usize,
}

fn le16(bytes: &[u8], at: usize) -> Option<usize> {
    let raw = bytes.get(at..)?.first_chunk::<2>()?;
    Some(usize::from(u16::from_le_bytes(*raw)))
}

fn le32(bytes: &[u8], at: usize) -> Option<usize> {
    let raw = bytes.get(at..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_le_bytes(*raw)).ok()
}

fn directory(zip: &[u8]) -> Option<usize> {
    let last = zip.len().checked_sub(END_BYTES)?;
    let end = (last.saturating_sub(MAX_COMMENT)..=last).rev().find(|&at| {
        let ends = le16(zip, at + 20).is_some_and(|comment| at + END_BYTES + comment == zip.len());
        ends && zip.get(at..).is_some_and(|rest| rest.starts_with(END))
    })?;
    le32(zip, end + 16).filter(|_| le16(zip, end + 10) == Some(2))
}

fn entry(zip: &[u8], at: usize) -> Option<(Entry<'_>, usize)> {
    let head = zip.get(at..)?.strip_prefix(CENTRAL)?;
    let name_at = at.checked_add(CENTRAL_BYTES)?;
    let name_end = name_at + le16(head, 24)?;
    let entry = Entry {
        name: std::str::from_utf8(zip.get(name_at..name_end)?).ok()?,
        size: le32(head, 20)?,
        packed: le32(head, 16)?,
        local: le32(head, 38)?,
    };
    Some((entry, name_end + le16(head, 26)? + le16(head, 28)?))
}

fn unpack(zip: &[u8], entry: &Entry<'_>, max: usize) -> Option<Vec<u8>> {
    let head = zip.get(entry.local..)?;
    let data = LOCAL_BYTES + le16(head, 26)? + le16(head, 28)?;
    let packed = head.get(data..data.checked_add(entry.packed)?)?;
    let bytes = match le16(head, 8)? {
        _ if entry.size > max || !head.starts_with(LOCAL) => None,
        0 => Some(packed.to_vec()),
        8 => inflate(packed, entry.size),
        _ => None,
    };
    bytes.filter(|bytes| bytes.len() == entry.size)
}

fn number<'a>(bytes: impl Iterator<Item = &'a u8>) -> u32 {
    bytes.fold(0, |sum, byte| (sum << 8) | u32::from(*byte))
}

fn size(picture: &[u8]) -> Option<(u32, u32)> {
    if let Some(png) = picture.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") {
        return Some((number(png.get(..4)?.iter()), number(png.get(4..8)?.iter())));
    }
    let webp = picture.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WEBP")?;
    let data = webp.get(8..)?;
    let little = |at: Range<usize>| Some(number(data.get(at)?.iter().rev()));
    match webp.first_chunk::<4>()? {
        b"VP8X" => Some((little(4..7)? + 1, little(7..10)? + 1)),
        b"VP8 " if data.get(3..6)? == b"\x9d\x01\x2a" => Some((little(6..8)? & 0x3fff, little(8..10)? & 0x3fff)),
        b"VP8L" if data.first()? == &0x2f => {
            let packed = little(1..5)?;
            Some(((packed & 0x3fff) + 1, ((packed >> 14) & 0x3fff) + 1))
        }
        _ => None,
    }
}

/// Reads a pet to show it. `None` means that Drover must judge the file and give its own reason.
#[must_use]
pub fn read(zip: &[u8]) -> Option<PetFile> {
    let (first, next) = entry(zip, directory(zip)?)?;
    let (second, _) = entry(zip, next)?;
    let (manifest, picture) = match (first.name, second.name) {
        (MANIFEST, _) => (first, second),
        (_, MANIFEST) => (second, first),
        _ => return None,
    };
    let about: Value = serde_json::from_slice(&unpack(zip, &manifest, MAX_MANIFEST)?).ok()?;
    let id = about.get("id")?.as_str()?.to_owned();
    let titles = ["displayName", "name"]
        .into_iter()
        .filter_map(|key| about.get(key)?.as_str());
    let name = titles
        .map(|title| title.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|title| title.trim().chars().take(MAX_NAME).collect::<String>())
        .find(|title| !title.is_empty())
        .unwrap_or_else(|| id.clone());
    let picture = unpack(zip, &picture, MAX_BYTES)?;
    let (wide, high) = size(&picture)?;
    sheet_rows(wide, high)?;
    Some(PetFile { id, name, picture })
}

#[cfg(test)]
#[path = "pet_file_tests.rs"]
mod tests;
