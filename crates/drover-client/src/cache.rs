//! Atomic versioned JSON offline snapshot cache for [`BoardSnapshot`].

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::ClientError;
use crate::state::BoardSnapshot;

/// On-disk schema version; incompatible older/newer files are ignored cleanly on load.
const CACHE_VERSION: u32 = 1;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Serialize, Deserialize)]
struct CacheEnvelope {
    version: u32,
    server_url: String,
    saved_at: i64,
    snapshot: BoardSnapshot,
}

/// Persistent offline cache storing the last known [`BoardSnapshot`] for a Drover server.
#[derive(Debug, Clone)]
pub struct SnapshotCache {
    path: PathBuf,
}

impl SnapshotCache {
    /// Creates a cache handle backed by the JSON file at `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Returns the underlying cache file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Atomically persists `snapshot` for `server_url` (writes a sibling temp file, then renames).
    pub fn save(&self, server_url: &str, snapshot: &BoardSnapshot) -> Result<(), ClientError> {
        let parent = self.path.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(dir) = parent {
            fs::create_dir_all(dir).map_err(|err| cache_io(&err))?;
        }
        let envelope = CacheEnvelope {
            version: CACHE_VERSION,
            server_url: normalize_url(server_url),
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

    /// Loads the cached snapshot if it exists, matches `CACHE_VERSION`, and belongs to `expected_server_url`.
    pub fn load(&self, expected_server_url: &str) -> Result<Option<BoardSnapshot>, ClientError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(cache_io(&err)),
        };
        let envelope: CacheEnvelope = serde_json::from_slice(&bytes).map_err(|err| ClientError::Cache {
            message: format!("corrupt snapshot cache: {err}"),
        })?;
        if envelope.version != CACHE_VERSION || envelope.server_url != normalize_url(expected_server_url) {
            return Ok(None);
        }
        Ok(Some(envelope.snapshot))
    }

    /// Removes the cache file if present.
    pub fn clear(&self) -> Result<(), ClientError> {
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
    fn saves_loads_scopes_by_server_and_clears() {
        let path = test_cache_path("board.json");
        let cache = SnapshotCache::new(&path);
        assert_eq!(cache.load("http://127.0.0.1:7780").unwrap(), None);

        let snap = BoardSnapshot {
            fetched_at: 1_700_000_000,
            done_hours: 48,
            ..BoardSnapshot::default()
        };
        cache.save("http://127.0.0.1:7780/", &snap).unwrap();
        assert_eq!(cache.load("http://127.0.0.1:7780").unwrap(), Some(snap));
        assert_eq!(cache.load("http://other-host:7780").unwrap(), None);

        cache.clear().unwrap();
        assert_eq!(cache.load("http://127.0.0.1:7780").unwrap(), None);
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
            cache.load("http://127.0.0.1:7780"),
            Err(ClientError::Cache { .. })
        ));
        if let Some(dir) = path.parent() {
            fs::remove_dir_all(dir).ok();
        }
    }
}
