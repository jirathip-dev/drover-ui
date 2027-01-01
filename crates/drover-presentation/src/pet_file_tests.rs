use super::*;
use crate::pets;

#[path = "pet_fixtures.rs"]
mod fixtures;
use fixtures::{pet_zip, zip};

fn png(wide: u32, high: u32) -> Vec<u8> {
    [
        &b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..],
        &wide.to_be_bytes(),
        &high.to_be_bytes(),
    ]
    .concat()
}

fn webp(kind: &[u8], data: &[u8]) -> Vec<u8> {
    [&b"RIFF\0\0\0\0WEBP"[..], kind, &[0; 4], data].concat()
}

#[test]
fn a_pet_file_shows_its_name_and_picture_before_anything_is_sent() {
    let horse = pets::built_in("horse");
    let pet = read(&pet_zip("fox", "  Red Fox ", horse)).unwrap();
    assert_eq!((pet.id.as_str(), pet.name.as_str()), ("fox", "Red Fox"));
    assert_eq!(pet.picture, horse);
    let picture = png(1536, 2288);
    let swapped = zip(&[("p.png", &picture), ("pet.json", br#"{"id":"owl","name":"Owl\u0007"}"#)]);
    assert_eq!(read(&swapped).map(|pet| pet.name), Some("Owl".into()));
    let nameless = zip(&[("pet.json", br#"{"id":"owl","displayName":" "}"#), ("p.png", &picture)]);
    assert_eq!(read(&nameless).map(|pet| pet.name), Some("owl".into()));
}

#[test]
fn every_picture_form_that_drover_takes_is_known() {
    let lossless = (0x5ff_u32 | (0x74f << 14)).to_le_bytes();
    for picture in [
        png(1536, 1872),
        webp(b"VP8X", &[0, 0, 0, 0, 0xff, 5, 0, 0x4f, 7, 0]),
        webp(b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2a, 0, 6, 0x50, 7]),
        webp(b"VP8L", &[&[0x2f][..], &lossless].concat()),
    ] {
        assert_eq!(size(&picture), Some((1536, 1872)), "{picture:?}");
    }
    for unsigned in [
        webp(b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2b, 0, 6, 0x50, 7]),
        webp(b"VP8L", &[&[0x2e][..], &lossless].concat()),
        webp(b"VP8Z", &[0; 10]),
    ] {
        assert_eq!(size(&unsigned), None, "{unsigned:?}");
    }
}

#[test]
fn files_that_cannot_be_shown_are_left_to_drover() {
    let good = pet_zip("fox", "Fox", &png(1536, 1872));
    let manifest: (&str, &[u8]) = ("pet.json", br#"{"id":"fox"}"#);
    let picture = png(1536, 1872);
    for (what, file) in [
        ("nothing", Vec::new()),
        ("text", b"hello".to_vec()),
        ("small picture", pet_zip("fox", "Fox", &png(192, 208))),
        ("page as picture", pet_zip("fox", "Fox", b"<script>alert(1)</script>")),
        ("one file", zip(&[manifest])),
        (
            "three files",
            zip(&[manifest, ("a.png", &picture), ("b.png", &picture)]),
        ),
        ("no manifest", zip(&[("a.png", &picture), ("b.png", &picture)])),
        ("no id", zip(&[("pet.json", b"{}"), ("a.png", &picture)])),
        (
            "huge manifest",
            zip(&[("pet.json", " ".repeat(70_000).as_bytes()), ("a.png", &picture)]),
        ),
    ] {
        assert_eq!(read(&file), None, "{what}");
    }
    for end in 0..good.len() {
        assert_eq!(read(good.get(..end).unwrap()), None, "{end}");
    }
    for at in 0..good.len() {
        let mut odd = good.clone();
        *odd.get_mut(at).unwrap() ^= 0xff;
        let _shown = read(&odd);
    }
}
