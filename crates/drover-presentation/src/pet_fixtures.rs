pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut body, mut central) = (Vec::new(), Vec::new());
    let long = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes();
    for (name, data) in files {
        let size = long(data);
        let name_size = u16::try_from(name.len()).unwrap_or(u16::MAX).to_le_bytes();
        let shared = [&[20, 0][..], &[0; 12], &size, &size, &name_size, &[0; 2]].concat();
        let at = long(&body);
        central.extend([b"PK\x01\x02\x14\x03", &shared[..], &[0; 10], &at, name.as_bytes()].concat());
        body.extend([b"PK\x03\x04", &shared[..], name.as_bytes(), data].concat());
    }
    let count = u16::try_from(files.len()).unwrap_or(u16::MAX).to_le_bytes();
    let end = [
        b"PK\x05\x06\0\0\0\0",
        &count[..],
        &count,
        &long(&central),
        &long(&body),
        &[0; 2],
    ]
    .concat();
    [body, central, end].concat()
}

pub fn pet_zip(id: &str, name: &str, picture: &[u8]) -> Vec<u8> {
    let manifest = format!(r#"{{"id":"{id}","displayName":"{name}","spritesheetPath":"sheet.png"}}"#);
    zip(&[("pet.json", manifest.as_bytes()), ("sheet.png", picture)])
}
