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
#[path = "cache_tests.rs"]
mod tests;
