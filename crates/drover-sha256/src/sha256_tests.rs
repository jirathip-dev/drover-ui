use super::*;

const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

const VECTORS: [(usize, &str); 8] = [
    (1, "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d"),
    (55, "1cadb96c37732ddc4320ad5b2c2ce7925c310b7d76335bb224fb42b98862426b"),
    (56, "e93b94ec58d05e3232893883e137ac304be26c6fc2e54002a824287ce3b082b9"),
    (63, "e69dc58298af2079b9b67c975c50db8ddc3f9b26d2317009159fa1d103550c39"),
    (64, "8677e762c4d8eed12428d2917886348b41d627ab352e8891a56ba7e047c396d1"),
    (65, "255995db4ea50d9c2b4a8c12b2acdc07c0632f09dc66b18a31bd61255eddfdf9"),
    (119, "91eb44de3116cf0891452e12334e4ce1bd025bc08d63b118fc59197d027de46c"),
    (
        1_000,
        "f70acd9d65c9b7399e11b5959df6cf448aeb37b7b15be8471a1acd73a148395a",
    ),
];

#[test]
fn published_vectors_match() {
    assert_eq!(sha256_hex(b""), EMPTY);
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

fn sample(len: usize) -> Vec<u8> {
    (0..=250_u8).step_by(7).chain((0..=250).cycle()).take(len).collect()
}

#[test]
fn every_length_around_a_block_edge_is_padded_right() {
    for (len, want) in VECTORS {
        let data = sample(len);
        assert_eq!(sha256_hex(&data), want, "{len} bytes");
        let mut pieces = Sha256Hasher::default();
        data.chunks(7).for_each(|piece| pieces.update(piece));
        assert_eq!(pieces.finalize_hex(), want, "{len} bytes in pieces");
    }
}

#[test]
fn a_file_has_the_digest_of_its_bytes_and_a_bad_path_is_named() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("drover-sha256-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("pieces.bin");
    let data = sample(40_000);
    std::fs::write(&file, &data)?;
    let digest = sha256_file(&file);
    let folder = sha256_file(&dir);
    let missing = sha256_file(&dir.join("missing.bin"));
    std::fs::remove_dir_all(&dir)?;
    assert_eq!(digest?, sha256_hex(&data));
    assert!(folder.is_err_and(|e| e.contains(&*dir.to_string_lossy())));
    assert!(missing.is_err_and(|e| e.starts_with("opening ") && e.contains("missing.bin")));
    Ok(())
}
