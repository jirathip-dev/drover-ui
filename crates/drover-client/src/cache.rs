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

fn normalize_url(url: &str) -> String {
    url.trim_end_matches('/').to_owned()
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

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Pure-Rust FIPS 180-4 SHA-256 returning lowercase hex (avoids adding external crypto crate dependencies).
fn sha256_hex(input: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = u64::try_from(input.len()).unwrap_or(u64::MAX).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len().saturating_add(72));
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (blocks, _) = padded.as_chunks::<64>();
    for block in blocks {
        compress_sha256_block(&mut state, block);
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        for byte in word.to_be_bytes() {
            hex.push(hex_nibble(byte >> 4));
            hex.push(hex_nibble(byte));
        }
    }
    hex
}

fn compress_sha256_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0_u32; 64];
    let (words, _) = block.as_chunks::<4>();
    for (slot, word_bytes) in schedule.iter_mut().take(16).zip(words) {
        *slot = u32::from_be_bytes(*word_bytes);
    }
    for idx in 16..64 {
        let w15 = schedule.get(idx - 15).copied().unwrap_or(0);
        let w2 = schedule.get(idx - 2).copied().unwrap_or(0);
        let w16 = schedule.get(idx - 16).copied().unwrap_or(0);
        let w7 = schedule.get(idx - 7).copied().unwrap_or(0);
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        if let Some(slot) = schedule.get_mut(idx) {
            *slot = w16.wrapping_add(s0).wrapping_add(w7).wrapping_add(s1);
        }
    }

    let [mut h0, mut h1, mut h2, mut h3, mut h4, mut h5, mut h6, mut h7] = *state;
    for (wi, ki) in schedule.into_iter().zip(SHA256_K) {
        let s1 = h4.rotate_right(6) ^ h4.rotate_right(11) ^ h4.rotate_right(25);
        let ch = (h4 & h5) ^ ((!h4) & h6);
        let temp1 = h7.wrapping_add(s1).wrapping_add(ch).wrapping_add(ki).wrapping_add(wi);
        let s0 = h0.rotate_right(2) ^ h0.rotate_right(13) ^ h0.rotate_right(22);
        let maj = (h0 & h1) ^ (h0 & h2) ^ (h1 & h2);
        let temp2 = s0.wrapping_add(maj);

        h7 = h6;
        h6 = h5;
        h5 = h4;
        h4 = h3.wrapping_add(temp1);
        h3 = h2;
        h2 = h1;
        h1 = h0;
        h0 = temp1.wrapping_add(temp2);
    }

    for (slot, delta) in state.iter_mut().zip([h0, h1, h2, h3, h4, h5, h6, h7]) {
        *slot = slot.wrapping_add(delta);
    }
}

const fn hex_nibble(n: u8) -> char {
    match n & 0x0f {
        0 => '0',
        1 => '1',
        2 => '2',
        3 => '3',
        4 => '4',
        5 => '5',
        6 => '6',
        7 => '7',
        8 => '8',
        9 => '9',
        10 => 'a',
        11 => 'b',
        12 => 'c',
        13 => 'd',
        14 => 'e',
        _ => 'f',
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
}
