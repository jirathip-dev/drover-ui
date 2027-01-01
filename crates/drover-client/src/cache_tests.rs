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

    let dir = test_cache_path("dir-target");
    let _guard = TempDirGuard(dir.parent().unwrap().to_path_buf());
    fs::create_dir_all(&dir).unwrap();
    let dir_cache = SnapshotCache::new(&dir);
    let scope = CacheScope::new("http://127.0.0.1:7780", None);
    assert!(matches!(dir_cache.load(&scope), Err(ClientError::Cache { .. })));
    assert!(matches!(dir_cache.clear(), Err(ClientError::Cache { .. })));

    let bad_ver = dir.join("future.json");
    fs::write(
        &bad_ver,
        r#"{"version":999,"server_url":"http://127.0.0.1:7780","saved_at":0,"snapshot":{}}"#,
    )
    .unwrap();
    assert_eq!(SnapshotCache::new(&bad_ver).load(&scope).unwrap(), None);
}

#[test]
fn generation_counts_clears_and_gates_only_stale_saves() {
    let path = test_cache_path("generation.json");
    let cache = SnapshotCache::new(&path);
    let scope = CacheScope::new("http://127.0.0.1:7780///", Some("tok"));
    assert_eq!(scope.server_url(), "http://127.0.0.1:7780");
    let snap = BoardSnapshot {
        fetched_at: 42,
        ..BoardSnapshot::default()
    };

    for expected in 0..4_u64 {
        assert_eq!(cache.generation(), expected);
        assert!(cache.save_if_generation(expected, &scope, &snap).unwrap());
        assert_eq!(cache.load(&scope).unwrap(), Some(snap.clone()));
        assert!(!cache.save_if_generation(expected + 1, &scope, &snap).unwrap());
        cache.clear().unwrap();
        assert_eq!(cache.load(&scope).unwrap(), None);
    }
    assert_eq!(cache.clone().generation(), 4);

    if let Some(dir) = path.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn load_rejects_each_mismatched_envelope_field_independently() {
    let path = test_cache_path("envelope.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let scope = CacheScope::new("http://127.0.0.1:7780", Some("tok"));
    let cache = SnapshotCache::new(&path);
    let write = |version: u32, server_url: &str, auth_digest: &str| {
        let envelope = serde_json::json!({
            "version": version,
            "server_url": server_url,
            "auth_digest": auth_digest,
            "saved_at": 0,
            "snapshot": BoardSnapshot::default(),
        });
        fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
    };

    write(CACHE_VERSION, &scope.server_url, &scope.auth_digest);
    assert_eq!(cache.load(&scope).unwrap(), Some(BoardSnapshot::default()));
    write(CACHE_VERSION + 1, &scope.server_url, &scope.auth_digest);
    assert_eq!(cache.load(&scope).unwrap(), None);
    write(CACHE_VERSION, "http://other:7780", &scope.auth_digest);
    assert_eq!(cache.load(&scope).unwrap(), None);
    write(CACHE_VERSION, &scope.server_url, "00");
    assert_eq!(cache.load(&scope).unwrap(), None);
    let mut flipped = scope.auth_digest.clone().into_bytes();
    if let Some(last) = flipped.last_mut() {
        *last = if *last == b'0' { b'1' } else { b'0' };
    }
    write(CACHE_VERSION, &scope.server_url, &String::from_utf8(flipped).unwrap());
    assert_eq!(cache.load(&scope).unwrap(), None);

    if let Some(dir) = path.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_file_that_cannot_be_flushed_never_replaces_the_saved_one() {
    let path = test_cache_path("flush.json");
    replace_file(&path, b"saved").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"saved");

    let next = TEMP_SEQ.load(Ordering::Relaxed);
    for seq in next..next + 256 {
        let temp = path.with_file_name(format!(".flush.json.{}.{seq}.tmp", std::process::id()));
        std::os::unix::fs::symlink("/dev/null", temp).unwrap();
    }
    let unflushable = fs::File::create("/dev/null").unwrap().sync_all().unwrap_err();
    let refused = replace_file(&path, b"lost").unwrap_err();
    assert_eq!(refused.raw_os_error(), unflushable.raw_os_error());
    assert!(fs::symlink_metadata(&path).unwrap().is_file());
    assert_eq!(fs::read(&path).unwrap(), b"saved");
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn digests_differ_even_when_their_differences_cancel_out() {
    for (a, b, same) in [
        ("ab", "ab", true),
        ("ab", "ba", false),
        ("ab", "abc", false),
        ("", "", true),
    ] {
        assert_eq!(constant_time_eq(a.as_bytes(), b.as_bytes()), same, "{a} {b}");
    }
}
