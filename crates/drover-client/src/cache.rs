//! Atomic versioned JSON offline snapshot cache for [`BoardSnapshot`].

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::error::ClientError;
use crate::state::BoardSnapshot;

/// On-disk schema version; incompatible older/newer files (including v1 unscoped caches) are ignored cleanly on load.
const CACHE_VERSION: u32 = 2;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Identity scope for offline snapshots: normalized server URL plus a non-reversible credential digest.
///
/// The plaintext bearer token is never retained here or written to disk; changing either the server URL
/// or the bearer token (including authenticated <-> unauthenticated transitions) produces a distinct scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheScope {
    server_url: String,
    auth_digest: String,
}

impl CacheScope {
    /// Builds a cache scope for `server_url` and optional `bearer_token`.
    #[must_use]
    pub fn new(server_url: &str, bearer_token: Option<&str>) -> Self {
        let normalized = normalize_url(server_url);
        let mut material = Vec::new();
        if let Some(token) = bearer_token {
            material.extend_from_slice(b"drover-cache-scope:v2:bearer\0");
            material.extend_from_slice(normalized.as_bytes());
            material.push(0);
            material.extend_from_slice(token.as_bytes());
        } else {
            material.extend_from_slice(b"drover-cache-scope:v2:none\0");
            material.extend_from_slice(normalized.as_bytes());
        }
        let digest = sha256_hex(&material);
        Self {
            server_url: normalized,
            auth_digest: digest,
        }
    }

    /// Returns the normalized server URL for this scope.
    #[must_use]
    pub fn server_url(&self) -> &str {
        &self.server_url
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheEnvelope {
    version: u32,
    server_url: String,
    #[serde(default)]
    auth_digest: String,
    saved_at: i64,
    snapshot: BoardSnapshot,
}

/// Persistent offline cache storing the last known [`BoardSnapshot`] for one authenticated Drover session.
#[derive(Debug, Clone)]
pub struct SnapshotCache {
    path: PathBuf,
    generation: Arc<AtomicU64>,
    write_lock: Arc<Mutex<()>>,
}

impl SnapshotCache {
    /// Creates a cache handle backed by the JSON file at `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            generation: Arc::new(AtomicU64::new(0)),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Returns the underlying cache file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the current clear generation for coordinating in-flight writes with [`Self::clear`].
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Atomically persists `snapshot` for `scope` (writes a sibling temp file, then renames).
    pub fn save(&self, scope: &CacheScope, snapshot: &BoardSnapshot) -> Result<(), ClientError> {
        let _guard = self.write_lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_snapshot_locked(scope, snapshot)
    }

    /// Saves `snapshot` only if [`Self::clear`] has not advanced the generation past `expected_generation`.
    pub fn save_if_generation(
        &self,
        expected_generation: u64,
        scope: &CacheScope,
        snapshot: &BoardSnapshot,
    ) -> Result<bool, ClientError> {
        self.save_if_current(expected_generation, scope, snapshot, || true)
    }

    /// Saves `snapshot` under the cache's write lock only if [`Self::clear`] has not advanced the generation
    /// past `expected_generation` and `is_current()` still returns `true`.
    pub fn save_if_current(
        &self,
        expected_generation: u64,
        scope: &CacheScope,
        snapshot: &BoardSnapshot,
        is_current: impl FnOnce() -> bool,
    ) -> Result<bool, ClientError> {
        let _guard = self.write_lock.lock().unwrap_or_else(PoisonError::into_inner);
        if self.generation.load(Ordering::SeqCst) != expected_generation || !is_current() {
            return Ok(false);
        }
        self.write_snapshot_locked(scope, snapshot)?;
        Ok(true)
    }

    fn write_snapshot_locked(&self, scope: &CacheScope, snapshot: &BoardSnapshot) -> Result<(), ClientError> {
        let parent = self.path.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(dir) = parent {
            fs::create_dir_all(dir).map_err(|err| cache_io(&err))?;
        }
        let envelope = CacheEnvelope {
            version: CACHE_VERSION,
            server_url: scope.server_url.clone(),
            auth_digest: scope.auth_digest.clone(),
            saved_at: snapshot.fetched_at,
            snapshot: snapshot.clone(),
        };
        let bytes = serde_json::to_vec(&envelope).map_err(|err| ClientError::Cache {
            message: format!("serialize snapshot cache: {err}"),
        })?;
        let tmp_path = temp_sibling(&self.path);
        let mut file = fs::File::create(&tmp_path).map_err(|err| cache_io(&err))?;
        file.write_all(&bytes).map_err(|err| cache_io(&err))?;
        file.sync_all().map_err(|err| cache_io(&err))?;
        drop(file);
        fs::rename(&tmp_path, &self.path).map_err(|err| {
            fs::remove_file(&tmp_path).ok();
            cache_io(&err)
        })
    }

    /// Loads the cached snapshot if it exists, matches `CACHE_VERSION`, and belongs to `expected_scope`.
    pub fn load(&self, expected_scope: &CacheScope) -> Result<Option<BoardSnapshot>, ClientError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(cache_io(&err)),
        };
        let envelope: CacheEnvelope = serde_json::from_slice(&bytes).map_err(|err| ClientError::Cache {
            message: format!("corrupt snapshot cache: {err}"),
        })?;
        if envelope.version != CACHE_VERSION
            || envelope.server_url != expected_scope.server_url
            || !constant_time_eq(envelope.auth_digest.as_bytes(), expected_scope.auth_digest.as_bytes())
        {
            return Ok(None);
        }
        Ok(Some(envelope.snapshot))
    }

    /// Invalidates in-flight saves for this cache handle and removes the cache file if present.
    pub fn clear(&self) -> Result<(), ClientError> {
        let _guard = self.write_lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.generation.fetch_add(1, Ordering::SeqCst);
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(cache_io(&err)),
        }
    }
}

fn trim_trailing_slashes(mut bytes: &[u8]) -> &[u8] {
    while let Some((&b'/', rest)) = bytes.split_last() {
        bytes = rest;
    }
    bytes
}

fn normalize_url(url: &str) -> String {
    let end = trim_trailing_slashes(url.as_bytes()).len();
    url.get(..end).unwrap_or_default().to_owned()
}

fn temp_sibling(path: &Path) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("snapshot.json");
    path.with_file_name(format!(".{name}.{pid}.{seq}.tmp"))
}

fn cache_io(err: &std::io::Error) -> ClientError {
    ClientError::Cache {
        message: err.to_string(),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

use crate::sha256::sha256_hex;

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_constant_time_eq_matches_slice_eq() {
        let a: [u8; 8] = kani::any();
        let b: [u8; 8] = kani::any();
        let len_a: usize = kani::any();
        let len_b: usize = kani::any();
        kani::assume(len_a <= a.len() && len_b <= b.len());

        let sa = &a[..len_a];
        let sb = &b[..len_b];
        assert_eq!(constant_time_eq(sa, sb), sa == sb);
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_normalize_url_idempotent_and_no_trailing_slash() {
        let bytes: [u8; 8] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let raw = &bytes[..len];

        let once = trim_trailing_slashes(raw);
        let twice = trim_trailing_slashes(once);
        assert_eq!(once, twice);
        assert!(once.last() != Some(&b'/'));
        assert!(once.len() <= raw.len());
        assert_eq!(&raw[..once.len()], once);
        for &b in &raw[once.len()..] {
            assert_eq!(b, b'/');
        }
    }
}

#[cfg(test)]
mod tests {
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
}
