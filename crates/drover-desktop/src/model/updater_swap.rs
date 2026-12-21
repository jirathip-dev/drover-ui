//! Locked, path-verified, startup-acknowledged app-bundle swap transactions and recovery.
//!
//! Coordinates concurrent updater/startup processes through an OS advisory file lock, enforces
//! strict path, symlink, and ownership checks so recovery can never delete unrelated directories,
//! and retains the backup bundle until the replacement process explicitly acknowledges startup.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use drover_client::sha256_hex;
use serde::{Deserialize, Serialize};

/// Environment variable passing the active update transaction ID to the relaunched app.
pub(crate) const UPDATE_TX_ID_ENV: &str = "DROVER_UPDATE_TX_ID";

/// Environment variable passing the single-use startup acknowledgement token to the relaunched app.
pub(crate) const UPDATE_ACK_TOKEN_ENV: &str = "DROVER_UPDATE_ACK_TOKEN";

/// Default maximum time to wait for a newly launched replacement bundle to acknowledge startup.
pub(crate) const DEFAULT_STARTUP_ACK_TIMEOUT: Duration = Duration::from_secs(15);

/// Default polling interval while waiting for replacement startup acknowledgement.
pub(crate) const DEFAULT_STARTUP_ACK_POLL: Duration = Duration::from_millis(100);

const TX_FILE_PREFIX: &str = ".drover-update-tx-";
const TX_FILE_SUFFIX: &str = ".json";
const ACK_FILE_PREFIX: &str = ".drover-update-ack-";
const ACK_FILE_SUFFIX: &str = ".json";
const LOCK_FILE_PREFIX: &str = ".drover-update-";
const LOCK_FILE_SUFFIX: &str = ".lock";
const FAILED_DIR_PREFIX: &str = ".drover-failed-";
const SHA256_HEX_LEN: usize = 64;

static SWAP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Explicit durable lifecycle state of an app-bundle swap transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SwapState {
    /// Moving `live_app -> backup_app` and `staged_app -> live_app`.
    Swapping,
    /// Replacement bundle is in place; waiting for the relaunched process to acknowledge startup.
    AwaitingStartupAck,
    /// Replacement process confirmed startup; backup and journal may be deleted.
    Committed,
    /// Swap or replacement startup failed; restoring `backup_app -> live_app`.
    RollingBack,
}

/// Durable journal written alongside `Drover.app` to coordinate recovery and startup handoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SwapTransactionRecord {
    pub tx_id: String,
    pub owner_pid: u32,
    pub live_app: PathBuf,
    pub backup_app: PathBuf,
    pub staged_app: PathBuf,
    pub tag: String,
    pub state: SwapState,
    pub ack_token_sha256: String,
}

/// Startup acknowledgement written by the relaunched replacement bundle after initialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SwapAckRecord {
    tx_id: String,
    ack_token: String,
    ack_pid: u32,
}

/// Verified canonical paths anchored to a single `.app` installation directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallPaths {
    pub canonical_parent: PathBuf,
    pub live_name: String,
    pub canonical_live_app: PathBuf,
    pub lock_file: PathBuf,
}

impl InstallPaths {
    /// Validates `live_app` and resolves its canonical parent directory and installation paths.
    pub(crate) fn from_live_app(live_app: &Path) -> Result<Self, String> {
        let live_name = extract_app_bundle_name(live_app)?;
        let parent = live_app
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| format!("cannot determine parent directory of {}", live_app.display()))?;
        let canonical_parent =
            fs::canonicalize(parent).map_err(|e| format!("resolving parent directory {}: {e}", parent.display()))?;
        let parent_meta = fs::symlink_metadata(&canonical_parent)
            .map_err(|e| format!("inspecting parent directory {}: {e}", canonical_parent.display()))?;
        if !parent_meta.file_type().is_dir() {
            return Err(format!("{} is not a directory", canonical_parent.display()));
        }

        reject_if_symlink(live_app, "app bundle")?;
        let canonical_live_app = canonical_parent.join(&live_name);
        reject_if_symlink(&canonical_live_app, "app bundle")?;
        if let Ok(meta) = fs::symlink_metadata(&canonical_live_app)
            && !meta.file_type().is_dir()
        {
            return Err(format!("{} is not a directory", canonical_live_app.display()));
        }

        let lock_file = canonical_parent.join(format!("{LOCK_FILE_PREFIX}{live_name}{LOCK_FILE_SUFFIX}"));
        Ok(Self {
            canonical_parent,
            live_name,
            canonical_live_app,
            lock_file,
        })
    }

    #[must_use]
    pub(crate) fn expected_backup_path(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent
            .join(format!(".{}.backup-{tx_id}", self.live_name))
    }

    #[must_use]
    pub(crate) fn expected_stage_dir(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent.join(format!(".drover-update-{tx_id}"))
    }

    #[must_use]
    pub(crate) fn expected_staged_app(&self, tx_id: &str) -> PathBuf {
        self.expected_stage_dir(tx_id).join(&self.live_name)
    }

    #[must_use]
    pub(crate) fn expected_tx_file(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent
            .join(format!("{TX_FILE_PREFIX}{tx_id}{TX_FILE_SUFFIX}"))
    }

    #[must_use]
    pub(crate) fn expected_ack_file(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent
            .join(format!("{ACK_FILE_PREFIX}{tx_id}{ACK_FILE_SUFFIX}"))
    }

    #[must_use]
    pub(crate) fn expected_failed_dir(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent.join(format!("{FAILED_DIR_PREFIX}{tx_id}"))
    }
}

/// Exclusive cross-process OS advisory lock protecting one `.app` installation's swap state.
pub(crate) struct UpdateLock {
    file: File,
    uid: u32,
}

impl UpdateLock {
    /// Non-blockingly acquires the per-installation update lock.
    ///
    /// Returns `Ok(None)` when another process currently holds the lock.
    pub(crate) fn try_acquire(paths: &InstallPaths) -> Result<Option<Self>, String> {
        let expected_uid = current_effective_uid(&paths.canonical_parent)?;
        if let Ok(meta) = fs::symlink_metadata(&paths.lock_file) {
            validate_regular_file_meta(&paths.lock_file, &meta, expected_uid)?;
        }

        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts
            .open(&paths.lock_file)
            .map_err(|e| format!("opening update lock {}: {e}", paths.lock_file.display()))?;

        let opened_meta = file
            .metadata()
            .map_err(|e| format!("inspecting update lock {}: {e}", paths.lock_file.display()))?;
        let path_meta = fs::symlink_metadata(&paths.lock_file)
            .map_err(|e| format!("verifying update lock {}: {e}", paths.lock_file.display()))?;
        validate_regular_file_meta(&paths.lock_file, &path_meta, expected_uid)?;
        verify_same_file_identity(&paths.lock_file, &opened_meta, &path_meta)?;

        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                file,
                uid: expected_uid,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(format!("acquiring update lock {}: {err}", paths.lock_file.display())),
        }
    }

    #[must_use]
    pub(crate) const fn uid(&self) -> u32 {
        self.uid
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        drop(self.file.unlock());
    }
}

/// Allocates a fresh `<pid>-<seq>` transaction identifier for this process.
#[must_use]
pub(crate) fn next_tx_id() -> String {
    let seq = SWAP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
    format!("{}-{seq}", std::process::id())
}

fn is_canonical_decimal_bytes(bytes: &[u8]) -> bool {
    bytes.first().is_some_and(|&first| bytes.len() == 1 || first != b'0') && bytes.iter().all(u8::is_ascii_digit)
}

/// Parses a strict `<pid>-<seq>` transaction identifier with canonical decimal digits.
#[must_use]
pub(crate) fn parse_tx_id(raw: &str) -> Option<(u32, u64)> {
    let (pid_str, seq_str) = raw.split_once('-')?;
    if !is_canonical_decimal_bytes(pid_str.as_bytes()) || !is_canonical_decimal_bytes(seq_str.as_bytes()) {
        return None;
    }
    let pid = pid_str.parse::<u32>().ok()?;
    let seq = seq_str.parse::<u64>().ok()?;
    Some((pid, seq))
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(8)]
    fn verify_parse_tx_id_strict_canonical_format() {
        let bytes: [u8; 6] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let slice = &bytes[..len];
        if is_canonical_decimal_bytes(slice) {
            assert!(!slice.is_empty());
            for &b in slice {
                assert!(b.is_ascii_digit());
            }
            if slice.len() > 1 {
                assert_ne!(slice[0], b'0');
            }
        } else {
            let canonical =
                !slice.is_empty() && slice.iter().all(u8::is_ascii_digit) && (slice.len() == 1 || slice[0] != b'0');
            assert!(!canonical);
        }
    }
}

/// Generates a 64-char hex single-use token for startup acknowledgement verification.
#[must_use]
pub(crate) fn generate_ack_token(tx_id: &str) -> String {
    let mut seed = Vec::with_capacity(64);
    let mut random_buf = [0u8; 32];
    if let Ok(mut urandom) = File::open("/dev/urandom")
        && urandom.read_exact(&mut random_buf).is_ok()
    {
        seed.extend_from_slice(&random_buf);
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(tx_id.as_bytes());
    seed.extend_from_slice(&SWAP_SEQ.fetch_add(1, AtomicOrdering::Relaxed).to_le_bytes());
    sha256_hex(&seed)
}

/// Active recoverable app-bundle swap transaction.
///
/// Retains `backup_app` and the durable journal until the replacement process acknowledges
/// startup and [`Self::commit`] is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingAppSwap {
    paths: InstallPaths,
    record: SwapTransactionRecord,
    failed_app: PathBuf,
    expected_uid: u32,
    had_live: bool,
}

impl PendingAppSwap {
    /// Moves `live_app` to `backup_app`, installs `staged_app` at `live_app`, and records
    /// [`SwapState::AwaitingStartupAck`] so rollback protection remains active until startup ack.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal transaction constructor with injectable rename hook"
    )]
    pub(crate) fn begin_with<F>(
        paths: &InstallPaths,
        tx_id: &str,
        owner_pid: u32,
        ack_token: &str,
        expected_uid: u32,
        failed_app: &Path,
        tag: &str,
        rename_fn: F,
    ) -> Result<Self, String>
    where
        F: Fn(&Path, &Path) -> io::Result<()>,
    {
        let (parsed_pid, _) = parse_tx_id(tx_id).ok_or_else(|| format!("invalid transaction id: {tx_id}"))?;
        if parsed_pid != owner_pid {
            return Err(format!("transaction id {tx_id} does not match owner pid {owner_pid}"));
        }
        if ack_token.trim().is_empty() {
            return Err("ack token cannot be empty".to_owned());
        }

        let live_app = paths.canonical_live_app.clone();
        let backup_app = paths.expected_backup_path(tx_id);
        let staged_app = paths.expected_staged_app(tx_id);
        let tx_file = paths.expected_tx_file(tx_id);

        if fs::symlink_metadata(&backup_app).is_ok() {
            remove_verified_backup_dir(paths, tx_id, &backup_app, expected_uid)?;
        }

        let mut record = SwapTransactionRecord {
            tx_id: tx_id.to_owned(),
            owner_pid,
            live_app: live_app.clone(),
            backup_app: backup_app.clone(),
            staged_app: staged_app.clone(),
            tag: tag.to_owned(),
            state: SwapState::Swapping,
            ack_token_sha256: sha256_hex(ack_token.as_bytes()),
        };
        write_json_atomic_private(&tx_file, &record, expected_uid)?;

        let had_live = fs::symlink_metadata(&live_app).is_ok();
        if had_live {
            verify_dir_owned(&live_app, expected_uid)?;
            if let Err(err) = rename_fn(&live_app, &backup_app) {
                drop(remove_verified_file(&tx_file, expected_uid));
                return Err(format!("moving current app {} to backup: {err}", live_app.display()));
            }
        }

        if let Err(swap_err) = rename_fn(&staged_app, &live_app) {
            record.state = SwapState::RollingBack;
            drop(write_json_atomic_private(&tx_file, &record, expected_uid));
            return Err(rollback_failed_swap(
                &live_app,
                &backup_app,
                &tx_file,
                had_live,
                expected_uid,
                &swap_err,
                &rename_fn,
            ));
        }

        record.state = SwapState::AwaitingStartupAck;
        write_json_atomic_private(&tx_file, &record, expected_uid)?;

        Ok(Self {
            paths: paths.clone(),
            record,
            failed_app: failed_app.to_path_buf(),
            expected_uid,
            had_live,
        })
    }

    /// Waits for the newly launched replacement process to write a verified startup ack file.
    pub(crate) async fn wait_for_startup_ack(&self, timeout: Duration, poll_interval: Duration) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + timeout;
        let step = poll_interval.max(Duration::from_millis(5));
        loop {
            if has_valid_startup_ack(
                &self.paths,
                &self.record.tx_id,
                &self.record.ack_token_sha256,
                self.expected_uid,
            ) {
                return Ok(());
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(format!(
                    "updated {} did not acknowledge startup within {}ms",
                    self.paths.live_name,
                    timeout.as_millis()
                ));
            }
            tokio::time::sleep(step.min(deadline.saturating_duration_since(now))).await;
        }
    }

    /// Rolls back a swapped bundle by marking [`SwapState::RollingBack`], moving the broken
    /// bundle aside, and restoring `backup_app -> live_app`. Never discards restoration errors.
    #[must_use]
    pub(crate) fn rollback_with<F>(&self, cause: &str, rename_fn: F) -> String
    where
        F: Fn(&Path, &Path) -> io::Result<()>,
    {
        let tx_file = self.paths.expected_tx_file(&self.record.tx_id);
        let ack_file = self.paths.expected_ack_file(&self.record.tx_id);
        let mut rolling = self.record.clone();
        rolling.state = SwapState::RollingBack;
        drop(write_json_atomic_private(&tx_file, &rolling, self.expected_uid));

        if !self.had_live {
            drop(remove_verified_file(&ack_file, self.expected_uid));
            drop(remove_verified_file(&tx_file, self.expected_uid));
            return cause.to_owned();
        }
        if let Err(err) = verify_dir_owned(&self.record.backup_app, self.expected_uid) {
            return format!(
                "{cause}; restoration failed: backup {} is invalid or missing ({err})",
                self.record.backup_app.display()
            );
        }
        if fs::symlink_metadata(&self.failed_app).is_ok()
            && let Err(err) = remove_owned_dir_unchecked_name(&self.failed_app, self.expected_uid)
        {
            return format!(
                "{cause}; restoration failed while clearing {}: {err}; previous app preserved at {}",
                self.failed_app.display(),
                self.record.backup_app.display()
            );
        }
        if fs::symlink_metadata(&self.record.live_app).is_ok()
            && let Err(err) = rename_fn(&self.record.live_app, &self.failed_app)
        {
            return format!(
                "{cause}; restoration failed while moving broken app aside: {err}; previous app preserved at {}",
                self.record.backup_app.display()
            );
        }
        match rename_fn(&self.record.backup_app, &self.record.live_app) {
            Ok(()) => {
                drop(remove_verified_file(&ack_file, self.expected_uid));
                drop(remove_verified_file(&tx_file, self.expected_uid));
                if fs::symlink_metadata(&self.failed_app).is_ok() {
                    drop(remove_owned_dir_unchecked_name(&self.failed_app, self.expected_uid));
                }
                format!("{cause}; restored previous installation")
            }
            Err(rb_err) => format!(
                "{cause}; restoration from {} failed: {rb_err}; previous app preserved at {}",
                self.record.backup_app.display(),
                self.record.backup_app.display()
            ),
        }
    }

    /// Transitions the transaction to [`SwapState::Committed`] and removes verified backup,
    /// acknowledgement, and journal files.
    pub(crate) fn commit(&self) {
        let tx_file = self.paths.expected_tx_file(&self.record.tx_id);
        let ack_file = self.paths.expected_ack_file(&self.record.tx_id);
        let mut committed = self.record.clone();
        committed.state = SwapState::Committed;
        drop(write_json_atomic_private(&tx_file, &committed, self.expected_uid));

        if self.had_live && fs::symlink_metadata(&self.record.backup_app).is_ok() {
            drop(remove_verified_backup_dir(
                &self.paths,
                &self.record.tx_id,
                &self.record.backup_app,
                self.expected_uid,
            ));
        }
        drop(remove_verified_file(&ack_file, self.expected_uid));
        drop(remove_verified_file(&tx_file, self.expected_uid));
    }
}

/// Checks environment variables set by `open -n --env` and writes the verified startup
/// acknowledgement file for `live_app` when launched as a pending update replacement.
pub(crate) fn acknowledge_startup_if_pending(live_app: &Path) -> Result<bool, String> {
    let Ok(tx_id) = std::env::var(UPDATE_TX_ID_ENV) else {
        return Ok(false);
    };
    let Ok(ack_token) = std::env::var(UPDATE_ACK_TOKEN_ENV) else {
        return Ok(false);
    };
    let tx_id = tx_id.trim();
    let ack_token = ack_token.trim();
    if tx_id.is_empty() || ack_token.is_empty() {
        return Ok(false);
    }
    acknowledge_pending_update(live_app, tx_id, ack_token)
}

/// Validates a pending [`SwapState::AwaitingStartupAck`] transaction belonging to `live_app`
/// and writes the single-use startup acknowledgement file so the installer may commit.
pub(crate) fn acknowledge_pending_update(live_app: &Path, tx_id: &str, ack_token: &str) -> Result<bool, String> {
    if parse_tx_id(tx_id).is_none() || ack_token.trim().is_empty() {
        return Ok(false);
    }
    let paths = InstallPaths::from_live_app(live_app)?;
    let expected_uid = current_effective_uid(&paths.canonical_parent)?;
    let tx_file = paths.expected_tx_file(tx_id);
    let Ok(tx_name) = tx_file.file_name().and_then(OsStr::to_str).ok_or(()) else {
        return Ok(false);
    };
    if verify_regular_file_owned(&tx_file, expected_uid).is_err() {
        return Ok(false);
    }
    let bytes = fs::read(&tx_file).map_err(|e| format!("reading {}: {e}", tx_file.display()))?;
    let Ok(record) = serde_json::from_slice::<SwapTransactionRecord>(&bytes) else {
        return Ok(false);
    };
    if validate_tx_record(&paths, tx_name, &record).is_err() {
        return Ok(false);
    }
    if record.state != SwapState::AwaitingStartupAck {
        return Ok(false);
    }
    if sha256_hex(ack_token.as_bytes()) != record.ack_token_sha256 {
        return Ok(false);
    }

    let ack = SwapAckRecord {
        tx_id: tx_id.to_owned(),
        ack_token: ack_token.to_owned(),
        ack_pid: std::process::id(),
    };
    let ack_file = paths.expected_ack_file(tx_id);
    write_json_atomic_private(&ack_file, &ack, expected_uid)?;
    Ok(true)
}

/// Acquires the per-installation cross-process lock and recovers any abandoned swap transactions
/// belonging strictly to `live_app`.
///
/// If another process currently holds the update lock, returns `Ok(0)` immediately without
/// modifying any active installation's backup or transaction state.
pub(crate) fn recover_interrupted_swaps(live_app: &Path) -> Result<usize, String> {
    let paths = InstallPaths::from_live_app(live_app)?;
    let Some(lock) = UpdateLock::try_acquire(&paths)? else {
        return Ok(0);
    };
    recover_interrupted_swaps_locked(&paths, lock.uid())
}

/// Recovers abandoned swap transactions for `paths` while the caller holds [`UpdateLock`].
pub(crate) fn recover_interrupted_swaps_locked(paths: &InstallPaths, expected_uid: u32) -> Result<usize, String> {
    let entries = fs::read_dir(&paths.canonical_parent)
        .map_err(|e| format!("scanning {}: {e}", paths.canonical_parent.display()))?;
    let mut recovered = 0usize;

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(TX_FILE_PREFIX) || !name_str.ends_with(TX_FILE_SUFFIX) {
            continue;
        }
        let tx_path = paths.canonical_parent.join(name_str);
        if verify_regular_file_owned(&tx_path, expected_uid).is_err() {
            continue;
        }
        let Ok(bytes) = fs::read(&tx_path) else {
            continue;
        };
        let Ok(record) = serde_json::from_slice::<SwapTransactionRecord>(&bytes) else {
            continue;
        };
        if validate_tx_record(paths, name_str, &record).is_err() {
            continue;
        }
        if recover_one_verified_tx(paths, &tx_path, &record, expected_uid)? {
            recovered += 1;
        }
    }
    Ok(recovered)
}

struct TxBundleProbe {
    live_exists: bool,
    backup_exists: bool,
}

fn probe_tx_bundle_state(record: &SwapTransactionRecord, expected_uid: u32) -> Option<TxBundleProbe> {
    let live_exists = match fs::symlink_metadata(&record.live_app) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.file_type().is_dir() => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Ok(_) | Err(_) => return None,
    };
    let backup_exists = match fs::symlink_metadata(&record.backup_app) {
        Ok(meta) => {
            validate_dir_meta(&record.backup_app, &meta, expected_uid).ok()?;
            verify_app_bundle_contents(&record.backup_app, expected_uid).ok()?;
            true
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    Some(TxBundleProbe {
        live_exists,
        backup_exists,
    })
}

fn cleanup_tx_markers(tx_path: &Path, ack_path: &Path, expected_uid: u32) {
    drop(remove_verified_file(ack_path, expected_uid));
    drop(remove_verified_file(tx_path, expected_uid));
}

fn finish_committed_tx(
    paths: &InstallPaths,
    tx_path: &Path,
    ack_path: &Path,
    record: &SwapTransactionRecord,
    backup_exists: bool,
    expected_uid: u32,
) -> Result<(), String> {
    if backup_exists {
        remove_verified_backup_dir(paths, &record.tx_id, &record.backup_app, expected_uid)?;
    }
    cleanup_tx_markers(tx_path, ack_path, expected_uid);
    Ok(())
}

fn recover_one_verified_tx(
    paths: &InstallPaths,
    tx_path: &Path,
    record: &SwapTransactionRecord,
    expected_uid: u32,
) -> Result<bool, String> {
    let ack_path = paths.expected_ack_file(&record.tx_id);
    let Some(probe) = probe_tx_bundle_state(record, expected_uid) else {
        return Ok(false);
    };

    match record.state {
        SwapState::Committed if probe.live_exists => {
            finish_committed_tx(paths, tx_path, &ack_path, record, probe.backup_exists, expected_uid)?;
            Ok(false)
        }
        SwapState::AwaitingStartupAck
            if probe.live_exists
                && has_valid_startup_ack(paths, &record.tx_id, &record.ack_token_sha256, expected_uid) =>
        {
            let mut committed = record.clone();
            committed.state = SwapState::Committed;
            drop(write_json_atomic_private(tx_path, &committed, expected_uid));
            finish_committed_tx(paths, tx_path, &ack_path, record, probe.backup_exists, expected_uid)?;
            Ok(false)
        }
        SwapState::AwaitingStartupAck if probe.backup_exists => {
            let mut rolling = record.clone();
            rolling.state = SwapState::RollingBack;
            drop(write_json_atomic_private(tx_path, &rolling, expected_uid));
            restore_backup_bundle(paths, tx_path, &ack_path, record, probe.live_exists, expected_uid)?;
            Ok(true)
        }
        SwapState::Committed | SwapState::Swapping | SwapState::RollingBack if probe.backup_exists => {
            restore_backup_bundle(paths, tx_path, &ack_path, record, probe.live_exists, expected_uid)?;
            Ok(true)
        }
        _ => {
            cleanup_tx_markers(tx_path, &ack_path, expected_uid);
            Ok(false)
        }
    }
}

fn restore_backup_bundle(
    paths: &InstallPaths,
    tx_path: &Path,
    ack_path: &Path,
    record: &SwapTransactionRecord,
    live_exists: bool,
    expected_uid: u32,
) -> Result<(), String> {
    let failed_dir = paths.expected_failed_dir(&record.tx_id);
    if live_exists {
        verify_dir_owned(&record.live_app, expected_uid)?;
        if fs::symlink_metadata(&failed_dir).is_ok() {
            remove_owned_dir_unchecked_name(&failed_dir, expected_uid)?;
        }
        fs::rename(&record.live_app, &failed_dir).map_err(|e| {
            format!(
                "moving unacknowledged {} aside during recovery: {e}",
                record.live_app.display()
            )
        })?;
    }
    if let Err(err) = fs::rename(&record.backup_app, &record.live_app) {
        if live_exists && fs::symlink_metadata(&failed_dir).is_ok() {
            drop(fs::rename(&failed_dir, &record.live_app));
        }
        return Err(format!(
            "recovering {} from {}: {err}",
            record.live_app.display(),
            record.backup_app.display()
        ));
    }
    drop(remove_verified_file(ack_path, expected_uid));
    drop(remove_verified_file(tx_path, expected_uid));
    if fs::symlink_metadata(&failed_dir).is_ok() {
        drop(remove_owned_dir_unchecked_name(&failed_dir, expected_uid));
    }
    Ok(())
}

fn rollback_failed_swap<F>(
    live_app: &Path,
    backup_app: &Path,
    tx_file: &Path,
    had_live: bool,
    expected_uid: u32,
    swap_err: &io::Error,
    rename_fn: &F,
) -> String
where
    F: Fn(&Path, &Path) -> io::Result<()>,
{
    if !had_live {
        drop(remove_verified_file(tx_file, expected_uid));
        return format!("swapping new app into {}: {swap_err}", live_app.display());
    }
    if verify_dir_owned(backup_app, expected_uid).is_err() {
        return format!(
            "swapping new app into {}: {swap_err}; restoration failed: backup {} is missing",
            live_app.display(),
            backup_app.display()
        );
    }
    if fs::symlink_metadata(live_app).is_ok() {
        return format!(
            "swapping new app into {}: {swap_err}; restoration skipped because {} still exists; previous app preserved at {}",
            live_app.display(),
            live_app.display(),
            backup_app.display()
        );
    }
    match rename_fn(backup_app, live_app) {
        Ok(()) => {
            drop(remove_verified_file(tx_file, expected_uid));
            format!(
                "swapping new app into {}: {swap_err}; restored previous installation",
                live_app.display()
            )
        }
        Err(rb_err) => format!(
            "swapping new app into {}: {swap_err}; restoration from {} failed: {rb_err}",
            live_app.display(),
            backup_app.display()
        ),
    }
}

fn has_valid_startup_ack(paths: &InstallPaths, tx_id: &str, expected_token_sha256: &str, expected_uid: u32) -> bool {
    let ack_path = paths.expected_ack_file(tx_id);
    if verify_regular_file_owned(&ack_path, expected_uid).is_err() {
        return false;
    }
    let Ok(bytes) = fs::read(&ack_path) else {
        return false;
    };
    let Ok(ack) = serde_json::from_slice::<SwapAckRecord>(&bytes) else {
        return false;
    };
    ack.tx_id == tx_id && !ack.ack_token.is_empty() && sha256_hex(ack.ack_token.as_bytes()) == expected_token_sha256
}

fn validate_tx_record(paths: &InstallPaths, tx_filename: &str, record: &SwapTransactionRecord) -> Result<(), String> {
    let tx_id = tx_filename
        .strip_prefix(TX_FILE_PREFIX)
        .and_then(|s| s.strip_suffix(TX_FILE_SUFFIX))
        .ok_or_else(|| format!("unexpected transaction filename: {tx_filename}"))?;
    let (pid, _) = parse_tx_id(tx_id).ok_or_else(|| format!("malformed transaction id: {tx_id}"))?;
    if record.tx_id != tx_id || record.owner_pid != pid {
        return Err(format!("transaction record id/pid mismatch in {tx_filename}"));
    }
    if record.live_app != paths.canonical_live_app {
        return Err(format!("transaction {tx_filename} belongs to a different installation"));
    }
    if record.backup_app != paths.expected_backup_path(tx_id) {
        return Err(format!("transaction {tx_filename} has unexpected backup path"));
    }
    if record.staged_app != paths.expected_staged_app(tx_id) {
        return Err(format!("transaction {tx_filename} has unexpected staged path"));
    }
    let valid_hash = record.ack_token_sha256.len() == SHA256_HEX_LEN
        && record.ack_token_sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid_hash {
        return Err(format!("transaction {tx_filename} has invalid ack token digest"));
    }
    Ok(())
}

fn extract_app_bundle_name(live_app: &Path) -> Result<String, String> {
    let mut comps = live_app.components();
    let Some(Component::Normal(name_os)) = comps.next_back() else {
        return Err(format!("invalid app bundle path: {}", live_app.display()));
    };
    let name = name_os
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 app bundle name: {}", live_app.display()))?;
    let is_app = Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    if !is_app || name.contains('/') || name.contains('\\') || name == ".app" {
        return Err(format!("invalid .app bundle name: {name}"));
    }
    Ok(name.to_owned())
}

fn reject_if_symlink(path: &Path, label: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!("refusing symlink {label} at {}", path.display())),
        Ok(_) | Err(_) => Ok(()),
    }
}

fn remove_verified_backup_dir(
    paths: &InstallPaths,
    tx_id: &str,
    backup_app: &Path,
    expected_uid: u32,
) -> Result<(), String> {
    if parse_tx_id(tx_id).is_none() {
        return Err(format!("refusing to remove backup for invalid tx_id: {tx_id}"));
    }
    let expected = paths.expected_backup_path(tx_id);
    if backup_app != expected || backup_app.parent() != Some(paths.canonical_parent.as_path()) {
        return Err(format!(
            "refusing to remove unexpected backup path {}",
            backup_app.display()
        ));
    }
    verify_dir_owned(backup_app, expected_uid)?;
    fs::remove_dir_all(backup_app).map_err(|e| format!("removing backup {}: {e}", backup_app.display()))
}

fn remove_owned_dir_unchecked_name(dir: &Path, expected_uid: u32) -> Result<(), String> {
    verify_dir_owned(dir, expected_uid)?;
    fs::remove_dir_all(dir).map_err(|e| format!("removing {}: {e}", dir.display()))
}

fn remove_verified_file(path: &Path, expected_uid: u32) -> Result<(), String> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    verify_regular_file_owned(path, expected_uid)?;
    fs::remove_file(path).map_err(|e| format!("removing {}: {e}", path.display()))
}

fn verify_regular_file_owned(path: &Path, expected_uid: u32) -> Result<Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("inspecting {}: {e}", path.display()))?;
    validate_regular_file_meta(path, &meta, expected_uid)?;
    Ok(meta)
}

fn validate_regular_file_meta(path: &Path, meta: &Metadata, expected_uid: u32) -> Result<(), String> {
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    verify_owner_uid(path, meta, expected_uid)
}

fn verify_dir_owned(path: &Path, expected_uid: u32) -> Result<Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("inspecting {}: {e}", path.display()))?;
    validate_dir_meta(path, &meta, expected_uid)?;
    Ok(meta)
}

fn validate_dir_meta(path: &Path, meta: &Metadata, expected_uid: u32) -> Result<(), String> {
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_dir() {
        return Err(format!("{} is not a real directory", path.display()));
    }
    verify_owner_uid(path, meta, expected_uid)
}

fn verify_app_bundle_contents(app_dir: &Path, expected_uid: u32) -> Result<(), String> {
    let contents = app_dir.join("Contents");
    verify_dir_owned(&contents, expected_uid)?;
    let plist = contents.join("Info.plist");
    verify_regular_file_owned(&plist, expected_uid)?;
    Ok(())
}

fn write_json_atomic_private(path: &Path, value: &impl Serialize, expected_uid: u32) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        validate_regular_file_meta(path, &meta, expected_uid)?;
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("missing parent directory for {}", path.display()))?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| format!("serializing update metadata: {e}"))?;

    let seq = SWAP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
    let tmp_path = parent.join(format!(".drover-update-tmp-{}-{seq}.json", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp_path)
        .map_err(|e| format!("creating {}: {e}", tmp_path.display()))?;
    if let Err(err) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        drop(fs::remove_file(&tmp_path));
        return Err(format!("writing {}: {err}", tmp_path.display()));
    }
    drop(file);
    fs::rename(&tmp_path, path).map_err(|e| {
        drop(fs::remove_file(&tmp_path));
        format!("committing {}: {e}", path.display())
    })
}

#[cfg(unix)]
fn current_effective_uid(probe_dir: &Path) -> Result<u32, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let seq = SWAP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
    let probe_path = probe_dir.join(format!(".drover-uid-probe-{}-{seq}", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&probe_path)
        .map_err(|e| format!("probing ownership in {}: {e}", probe_dir.display()))?;
    let uid = file
        .metadata()
        .map(|m| m.uid())
        .map_err(|e| format!("reading ownership metadata in {}: {e}", probe_dir.display()));
    drop(file);
    drop(fs::remove_file(&probe_path));
    uid
}

#[cfg(not(unix))]
fn current_effective_uid(_probe_dir: &Path) -> Result<u32, String> {
    Ok(0)
}

#[cfg(unix)]
fn verify_owner_uid(path: &Path, meta: &Metadata, expected_uid: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let actual = meta.uid();
    if actual != expected_uid {
        return Err(format!(
            "{} is owned by uid {actual}, expected {expected_uid}",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_owner_uid(_path: &Path, _meta: &Metadata, _expected_uid: u32) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn verify_same_file_identity(path: &Path, opened: &Metadata, on_disk: &Metadata) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if opened.dev() != on_disk.dev() || opened.ino() != on_disk.ino() {
        return Err(format!("{} changed concurrently while opening", path.display()));
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_same_file_identity(_path: &Path, _opened: &Metadata, _on_disk: &Metadata) -> Result<(), String> {
    Ok(())
}

/// Test-only helper exposing ownership probe for crafting verified recovery fixtures.
#[cfg(test)]
pub(crate) fn probe_effective_uid(dir: &Path) -> Result<u32, String> {
    current_effective_uid(dir)
}
