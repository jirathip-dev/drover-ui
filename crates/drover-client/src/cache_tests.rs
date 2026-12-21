use super::*;

fn test_cache_path(name: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("drover-client-cache-test-{}-{seq}", std::process::id()))
        .join(name)
}

#[test]
fn sha256_matches_nist_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn saves_loads_scopes_by_server_and_credentials_and_clears() {
    let path = test_cache_path("board.json");
    let cache = SnapshotCache::new(&path);
    let scope_a = CacheScope::new("http://127.0.0.1:7780/", Some("secret-token-a"));
    let scope_a_normalized = CacheScope::new("http://127.0.0.1:7780", Some("secret-token-a"));
    let scope_b = CacheScope::new("http://127.0.0.1:7780", Some("secret-token-b"));
    let scope_anon = CacheScope::new("http://127.0.0.1:7780", None);
    let scope_other_host = CacheScope::new("http://other-host:7780", Some("secret-token-a"));

    assert_eq!(cache.load(&scope_a).unwrap(), None);

    let snap = BoardSnapshot {
        fetched_at: 1_700_000_000,
        done_hours: 48,
        ..BoardSnapshot::default()
    };
    cache.save(&scope_a, &snap).unwrap();

    // Plaintext bearer token must never be written to the offline cache file.
    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("secret-token-a"));

    assert_eq!(cache.load(&scope_a_normalized).unwrap(), Some(snap.clone()));
    assert_eq!(cache.load(&scope_b).unwrap(), None);
    assert_eq!(cache.load(&scope_anon).unwrap(), None);
    assert_eq!(cache.load(&scope_other_host).unwrap(), None);

    let gen_before_clear = cache.generation();
    cache.clear().unwrap();
    assert_eq!(cache.load(&scope_a_normalized).unwrap(), None);
    assert!(!cache.save_if_generation(gen_before_clear, &scope_a, &snap).unwrap());
    assert_eq!(cache.load(&scope_a_normalized).unwrap(), None);

    if let Some(dir) = path.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn legacy_v1_cache_without_auth_scope_is_ignored() {
    let path = test_cache_path("legacy-v1.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let legacy = serde_json::json!({
        "version": 1,
        "server_url": "http://127.0.0.1:7780",
        "saved_at": 1_700_000_000,
        "snapshot": BoardSnapshot::default()
    });
    fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();

    let cache = SnapshotCache::new(&path);
    assert_eq!(
        cache.load(&CacheScope::new("http://127.0.0.1:7780", None)).unwrap(),
        None
    );
    assert_eq!(
        cache
            .load(&CacheScope::new("http://127.0.0.1:7780", Some("tok")))
            .unwrap(),
        None
    );

    if let Some(dir) = path.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn corrupt_cache_file_returns_cache_error() {
    let path = test_cache_path("corrupt.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"{not valid json").unwrap();
    let cache = SnapshotCache::new(&path);
    assert!(matches!(
        cache.load(&CacheScope::new("http://127.0.0.1:7780", None)),
        Err(ClientError::Cache { .. })
    ));
    if let Some(dir) = path.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn load_and_clear_distinguish_not_found_from_other_io_errors() {
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    let missing = test_cache_path("missing.json");
    let missing_cache = SnapshotCache::new(&missing);
    assert_eq!(missing_cache.path(), missing.as_path());
    missing_cache
        .clear()
        .expect("clearing a nonexistent cache file must succeed");

    // Pointing SnapshotCache at a directory triggers a non-NotFound I/O error on both read and remove_file.
    let dir = test_cache_path("dir-target");
    let _guard = TempDirGuard(dir.parent().unwrap().to_path_buf());
    fs::create_dir_all(&dir).unwrap();
    let dir_cache = SnapshotCache::new(&dir);
    let scope = CacheScope::new("http://127.0.0.1:7780", None);
    assert!(matches!(dir_cache.load(&scope), Err(ClientError::Cache { .. })));
    assert!(matches!(dir_cache.clear(), Err(ClientError::Cache { .. })));

    // Incompatible schema version is ignored cleanly as None.
    let bad_ver = dir.join("future.json");
    fs::write(
        &bad_ver,
        br#"{"version":999,"server_url":"http://127.0.0.1:7780","saved_at":0,"snapshot":{}}"#,
    )
    .unwrap();
    assert_eq!(SnapshotCache::new(&bad_ver).load(&scope).unwrap(), None);
}
