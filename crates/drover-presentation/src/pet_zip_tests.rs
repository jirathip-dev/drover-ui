use super::pet_file::{PetFile, read};

struct Member<'a> {
    name: &'a str,
    method: u8,
    packed: &'a [u8],
    size: usize,
}

struct Extras<'a> {
    local: &'a [u8],
    central: &'a [u8],
    note: &'a [u8],
    comment: &'a [u8],
}

const NONE: Extras<'_> = Extras {
    local: b"",
    central: b"",
    note: b"",
    comment: b"",
};
const MANIFEST: &[u8] = br#"{"id":"fox","name":"Fox"}"#;

fn picture() -> Vec<u8> {
    [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &[0, 0, 6, 0, 0, 0, 7, 80]].concat()
}

fn plain<'a>(name: &'a str, data: &'a [u8]) -> Member<'a> {
    Member {
        name,
        method: 0,
        packed: data,
        size: data.len(),
    }
}

fn long(size: usize) -> [u8; 4] {
    u32::try_from(size).unwrap().to_le_bytes()
}

fn short(size: usize) -> [u8; 2] {
    u16::try_from(size).unwrap().to_le_bytes()
}

fn zip(members: &[Member<'_>], extras: &Extras<'_>) -> Vec<u8> {
    let (mut body, mut central) = (Vec::new(), Vec::new());
    for member in members {
        let name = member.name.as_bytes();
        let sizes = [
            &[20, 0, 0, 0, member.method, 0, 0, 0, 0, 0, 0, 0, 0, 0][..],
            &long(member.packed.len()),
            &long(member.size),
            &short(name.len()),
        ]
        .concat();
        let lengths = [short(extras.central.len()), short(extras.note.len())].concat();
        central.extend([b"PK\x01\x02\x14\x03", &sizes[..], &lengths, &[0; 8], &long(body.len())].concat());
        central.extend([name, extras.central, extras.note].concat());
        body.extend([b"PK\x03\x04", &sizes[..], &short(extras.local.len()), name].concat());
        body.extend([extras.local, member.packed].concat());
    }
    let count = short(members.len());
    let end = [
        b"PK\x05\x06\0\0\0\0",
        &count[..],
        &count,
        &long(central.len()),
        &long(body.len()),
        &short(extras.comment.len()),
        extras.comment,
    ];
    [&body[..], &central, &end.concat()].concat()
}

fn fox() -> PetFile {
    PetFile {
        id: "fox".into(),
        name: "Fox".into(),
        picture: picture(),
    }
}

#[test]
fn the_optional_parts_of_a_zip_file_are_skipped() {
    let sheet = picture();
    let members = [plain("pet.json", MANIFEST), plain("sheet.png", &sheet)];
    let false_end = [b"PK\x05\x06", &[1; 24][..]].concat();
    for extras in [
        NONE,
        Extras {
            local: b"local",
            ..NONE
        },
        Extras {
            central: b"central extra",
            ..NONE
        },
        Extras { note: b"note", ..NONE },
        Extras {
            comment: b"made by others",
            ..NONE
        },
        Extras {
            comment: b"twenty two bytes or so more\0\0",
            ..NONE
        },
        Extras {
            comment: &false_end,
            ..NONE
        },
        Extras {
            local: b"one",
            central: b"seven77",
            note: b"four",
            comment: b"all",
        },
    ] {
        assert_eq!(read(&zip(&members, &extras)), Some(fox()), "{:?}", extras.comment);
    }
}

#[test]
fn packed_files_are_unpacked_to_the_size_they_name() {
    let sheet = picture();
    let size = short(sheet.len());
    let stored = [&[1][..], &size, &size.map(|byte| !byte), &sheet].concat();
    let packed = |method, size| Member {
        name: "sheet.png",
        method,
        packed: &stored,
        size,
    };
    let with = |member| read(&zip(&[plain("pet.json", MANIFEST), member], &NONE));
    assert_eq!(with(packed(8, sheet.len())), Some(fox()));
    assert_eq!(with(packed(8, sheet.len() + 1)), None);
    assert_eq!(with(packed(8, sheet.len() - 1)), None);
    assert_eq!(with(packed(12, sheet.len())), None);
    let short_of_it = Member {
        size: sheet.len() + 1,
        ..plain("sheet.png", &sheet)
    };
    assert_eq!(with(short_of_it), None);
}

#[test]
fn a_manifest_may_fill_its_limit_but_not_pass_it() {
    let sheet = picture();
    let padded = |size: usize| {
        let mut text = MANIFEST.to_vec();
        text.resize(size, b' ');
        read(&zip(&[plain("pet.json", &text), plain("sheet.png", &sheet)], &NONE))
    };
    assert_eq!(padded(64 * 1024), Some(fox()));
    assert_eq!(padded(64 * 1024 + 1), None);
}

#[test]
fn a_member_must_start_where_the_directory_says() {
    let sheet = picture();
    let whole = zip(&[plain("pet.json", MANIFEST), plain("sheet.png", &sheet)], &NONE);
    assert_eq!(read(&whole), Some(fox()));
    let mut moved = whole;
    moved[3] = 5;
    assert_eq!(read(&moved), None);
}

#[test]
fn a_long_name_is_cut_and_control_letters_are_dropped() {
    let sheet = picture();
    for (name, want) in [
        ("n".repeat(100), "n".repeat(80)),
        ("a\\u0007b".to_owned(), "ab".to_owned()),
        ("\\u0007".to_owned(), "fox".to_owned()),
    ] {
        let manifest = format!(r#"{{"id":"fox","displayName":"{name}"}}"#);
        let file = zip(
            &[plain("sheet.png", &sheet), plain("pet.json", manifest.as_bytes())],
            &NONE,
        );
        assert_eq!(read(&file).map(|pet| pet.name), Some(want));
    }
}
