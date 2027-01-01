use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use drover_sha256::sha256_hex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub(crate) const UPDATE_TX_ID_ENV: &str = "DROVER_UPDATE_TX_ID";

pub(crate) const UPDATE_ACK_TOKEN_ENV: &str = "DROVER_UPDATE_ACK_TOKEN";

const TX_FILE_PREFIX: &str = ".drover-update-tx-";
const TX_FILE_SUFFIX: &str = ".json";
const SHA256_HEX_LEN: usize = 64;

static SWAP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SwapState {
    Swapping,
    AwaitingStartupAck,
    Committed,
    RollingBack,
}

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Serialize, Deserialize)]
struct SwapAckRecord {
    tx_id: String,
    ack_token: String,
    ack_pid: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct InstallPaths {
    pub canonical_parent: PathBuf,
    pub live_name: String,
    pub canonical_live_app: PathBuf,
}

impl InstallPaths {
    pub(crate) fn from_live_app(live_app: &Path) -> Result<Self, String> {
        let shown = live_app.display();
        let live_name = live_app
            .file_name()
            .ok_or_else(|| format!("invalid app bundle path: {shown}"))?
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 app bundle name: {shown}"))?
            .to_owned();
        let is_app = Path::new(&live_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
        if !is_app || live_name.contains(['/', '\\']) {
            return Err(format!("invalid .app bundle name: {live_name}"));
        }
        let parent = live_app
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| format!("cannot determine parent directory of {shown}"))?;
        let canonical_parent =
            fs::canonicalize(parent).map_err(|e| format!("resolving parent directory {}: {e}", parent.display()))?;
        let parent_meta = fs::symlink_metadata(&canonical_parent)
            .map_err(|e| format!("inspecting parent directory {}: {e}", canonical_parent.display()))?;
        if !parent_meta.is_dir() {
            return Err(format!("{} is not a directory", canonical_parent.display()));
        }

        let canonical_live_app = canonical_parent.join(&live_name);
        for path in [live_app, &canonical_live_app] {
            if path.is_symlink() {
                return Err(format!("refusing symlink app bundle at {}", path.display()));
            }
        }
        if fs::symlink_metadata(&canonical_live_app).is_ok_and(|meta| !meta.is_dir()) {
            return Err(format!("{} is not a directory", canonical_live_app.display()));
        }
        Ok(Self {
            canonical_parent,
            live_name,
            canonical_live_app,
        })
    }

    pub(crate) fn expected_backup_path(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent
            .join(format!(".{}.backup-{tx_id}", self.live_name))
    }

    pub(crate) fn expected_stage_dir(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent.join(format!(".drover-update-{tx_id}"))
    }

    pub(crate) fn expected_staged_app(&self, tx_id: &str) -> PathBuf {
        self.expected_stage_dir(tx_id).join(&self.live_name)
    }

    pub(crate) fn expected_tx_file(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent
            .join(format!("{TX_FILE_PREFIX}{tx_id}{TX_FILE_SUFFIX}"))
    }

    fn expected_ack_file(&self, tx_id: &str) -> PathBuf {
        self.canonical_parent.join(format!(".drover-update-ack-{tx_id}.json"))
    }
}

pub(crate) struct UpdateLock {
    file: File,
    pub uid: u32,
}

impl UpdateLock {
    pub(crate) fn try_acquire(paths: &InstallPaths) -> Result<Option<Self>, String> {
        let uid = probe_effective_uid(&paths.canonical_parent)?;
        let lock_file = paths
            .canonical_parent
            .join(format!(".drover-update-{}.lock", paths.live_name));
        let shown = lock_file.display();
        if exists(&lock_file) {
            verify_file(&lock_file, uid)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_file)
            .map_err(|e| format!("opening update lock {shown}: {e}"))?;
        let opened = file
            .metadata()
            .map_err(|e| format!("inspecting update lock {shown}: {e}"))?;
        let on_disk = verify_file(&lock_file, uid)?;
        if !is_same_file(&opened, &on_disk) {
            return Err(format!("{shown} changed concurrently while opening"));
        }
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file, uid })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(format!("acquiring update lock {shown}: {err}")),
        }
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        drop(self.file.unlock());
    }
}

pub(crate) fn next_tx_id() -> String {
    let seq = SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{seq}", std::process::id())
}

fn is_canonical_decimal_bytes(bytes: &[u8]) -> bool {
    bytes.first().is_some_and(|&first| bytes.len() == 1 || first != b'0') && bytes.iter().all(u8::is_ascii_digit)
}

fn parse_tx_id(tx_id: &str) -> Option<(u32, u64)> {
    let (pid, seq) = tx_id.split_once('-')?;
    if !is_canonical_decimal_bytes(pid.as_bytes()) || !is_canonical_decimal_bytes(seq.as_bytes()) {
        return None;
    }
    pid.parse().ok().zip(seq.parse().ok())
}

pub(crate) fn generate_ack_token(tx_id: &str) -> String {
    let mut random = [0u8; 32];
    drop(File::open("/dev/urandom").and_then(|mut urandom| urandom.read_exact(&mut random)));
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let salt = next_tx_id();
    sha256_hex(
        &[
            &random,
            nanos.to_le_bytes().as_slice(),
            tx_id.as_bytes(),
            salt.as_bytes(),
        ]
        .concat(),
    )
}

#[derive(Clone, Copy)]
pub(crate) struct AckWait {
    pub timeout: Duration,
    pub poll: Duration,
}

#[derive(Debug)]
pub(crate) struct PendingAppSwap {
    paths: InstallPaths,
    record: SwapTransactionRecord,
    uid: u32,
    had_live: bool,
}

impl PendingAppSwap {
    pub(crate) fn begin(
        paths: &InstallPaths,
        uid: u32,
        tx_id: &str,
        ack_token: &str,
        tag: &str,
        rename_fn: Rename<'_>,
    ) -> Result<Self, String> {
        let (owner_pid, _) = parse_tx_id(tx_id).ok_or_else(|| format!("invalid transaction id: {tx_id}"))?;
        if ack_token.trim().is_empty() {
            return Err("ack token cannot be empty".to_owned());
        }
        let mut swap = Self {
            paths: paths.clone(),
            record: SwapTransactionRecord {
                tx_id: tx_id.to_owned(),
                owner_pid,
                live_app: paths.canonical_live_app.clone(),
                backup_app: paths.expected_backup_path(tx_id),
                staged_app: paths.expected_staged_app(tx_id),
                tag: tag.to_owned(),
                state: SwapState::Swapping,
                ack_token_sha256: sha256_hex(ack_token.as_bytes()),
            },
            uid,
            had_live: false,
        };
        if exists(&swap.record.backup_app) {
            swap.remove_backup()?;
        }
        swap.persist(SwapState::Swapping)?;

        let live_app = &paths.canonical_live_app;
        swap.had_live = exists(live_app);
        if swap.had_live {
            verify_dir(live_app, uid)?;
            if let Err(err) = rename_fn(live_app, &swap.record.backup_app) {
                swap.clear_markers();
                return Err(format!("moving current app {} to backup: {err}", live_app.display()));
            }
        }
        if let Err(err) = rename_fn(&swap.record.staged_app, live_app) {
            let cause = format!("swapping new app into {}: {err}", live_app.display());
            return Err(swap.rollback(&cause, None, rename_fn));
        }
        swap.persist(SwapState::AwaitingStartupAck)?;
        Ok(swap)
    }

    pub(crate) async fn wait_for_startup_ack(&self, wait: AckWait) -> Result<(), String> {
        let step = wait.poll.max(Duration::from_millis(1));
        let acknowledged = async {
            while !self.is_acknowledged() {
                tokio::time::sleep(step).await;
            }
        };
        if tokio::time::timeout(wait.timeout, acknowledged).await.is_err() && !self.is_acknowledged() {
            return Err(format!(
                "updated {} did not acknowledge startup within {}ms",
                self.paths.live_name,
                wait.timeout.as_millis()
            ));
        }
        Ok(())
    }

    pub(crate) fn rollback(mut self, cause: &str, aside: Option<&Path>, rename_fn: Rename<'_>) -> String {
        drop(self.persist(SwapState::RollingBack));
        if !self.had_live {
            self.clear_markers();
            return cause.to_owned();
        }
        match self.restore_backup(aside, rename_fn) {
            Ok(()) => format!("{cause}; restored previous installation"),
            Err(err) => format!("{cause}; {err}"),
        }
    }

    pub(crate) fn commit(mut self) {
        drop(self.persist(SwapState::Committed));
        if self.had_live {
            drop(self.remove_backup());
        }
        self.clear_markers();
    }

    fn recover(mut self, rename_fn: Rename<'_>) -> Result<bool, String> {
        let Some((live_exists, backup_exists)) = self.probe_bundles() else {
            return Ok(false);
        };
        let awaiting = self.record.state == SwapState::AwaitingStartupAck;
        let committed = self.record.state == SwapState::Committed || (awaiting && self.is_acknowledged());
        if live_exists && committed {
            if awaiting {
                drop(self.persist(SwapState::Committed));
            }
            if backup_exists {
                self.remove_backup()?;
            }
        }
        if !backup_exists || (live_exists && committed) {
            self.clear_markers();
            return Ok(false);
        }

        if awaiting {
            drop(self.persist(SwapState::RollingBack));
        }
        let live_app = &self.record.live_app;
        if live_exists {
            verify_dir(live_app, self.uid)?;
        }
        let failed_app = self
            .paths
            .canonical_parent
            .join(format!(".drover-failed-{}", self.record.tx_id));
        let restored = self.restore_backup(Some(&failed_app), rename_fn);
        if restored.is_err() && live_exists && !exists(live_app) {
            drop(rename_fn(&failed_app, live_app));
        }
        restored.map(|()| true)
    }

    fn restore_backup(&self, aside: Option<&Path>, rename_fn: Rename<'_>) -> Result<(), String> {
        let (live_app, backup_app) = (&self.record.live_app, &self.record.backup_app);
        let backup = backup_app.display();
        let preserved = format!("previous app preserved at {backup}");
        verify_dir(backup_app, self.uid).map_err(|err| match aside {
            Some(_) => format!("restoration failed: backup {backup} is invalid or missing ({err})"),
            None => format!("restoration failed: backup {backup} is missing"),
        })?;
        if exists(live_app) {
            let live = live_app.display();
            let aside = aside.ok_or_else(|| format!("restoration skipped because {live} still exists; {preserved}"))?;
            if exists(aside) {
                remove_dir(aside, self.uid).map_err(|err| {
                    let failed = aside.display();
                    format!("restoration failed while clearing {failed}: {err}; {preserved}")
                })?;
            }
            rename_fn(live_app, aside)
                .map_err(|err| format!("restoration failed while moving broken app aside: {err}; {preserved}"))?;
        }
        rename_fn(backup_app, live_app).map_err(|err| match aside {
            Some(_) => format!("restoration from {backup} failed: {err}; {preserved}"),
            None => format!("restoration from {backup} failed: {err}"),
        })?;
        self.clear_markers();
        if let Some(aside) = aside {
            drop(remove_dir(aside, self.uid));
        }
        Ok(())
    }

    fn persist(&mut self, state: SwapState) -> Result<(), String> {
        self.record.state = state;
        let tx_file = self.paths.expected_tx_file(&self.record.tx_id);
        write_json_atomic_private(&tx_file, &self.record, self.uid)
    }

    fn clear_markers(&self) {
        let tx_id = &self.record.tx_id;
        for marker in [self.paths.expected_ack_file(tx_id), self.paths.expected_tx_file(tx_id)] {
            if verify_file(&marker, self.uid).is_ok() {
                drop(fs::remove_file(&marker));
            }
        }
    }

    fn remove_backup(&self) -> Result<(), String> {
        let (tx_id, backup_app) = (&self.record.tx_id, &self.record.backup_app);
        if parse_tx_id(tx_id).is_none() {
            return Err(format!("refusing to remove backup for invalid tx_id: {tx_id}"));
        }
        let shown = backup_app.display();
        let contained = backup_app.parent() == Some(self.paths.canonical_parent.as_path());
        if !contained || *backup_app != self.paths.expected_backup_path(tx_id) {
            return Err(format!("refusing to remove unexpected backup path {shown}"));
        }
        verify_dir(backup_app, self.uid)?;
        fs::remove_dir_all(backup_app).map_err(|e| format!("removing backup {shown}: {e}"))
    }

    fn probe_bundles(&self) -> Option<(bool, bool)> {
        let missing = |err: io::Error| (err.kind() == io::ErrorKind::NotFound).then_some(false);
        let live_exists =
            fs::symlink_metadata(&self.record.live_app).map_or_else(missing, |meta| meta.is_dir().then_some(true))?;
        let backup_app = &self.record.backup_app;
        let backup_exists = fs::symlink_metadata(backup_app)
            .map_or_else(missing, |_| is_owned_bundle(backup_app, self.uid).then_some(true))?;
        Some((live_exists, backup_exists))
    }

    fn is_acknowledged(&self) -> bool {
        let tx_id = &self.record.tx_id;
        read_verified_json::<SwapAckRecord>(&self.paths.expected_ack_file(tx_id), self.uid).is_some_and(|ack| {
            ack.tx_id == *tx_id
                && !ack.ack_token.is_empty()
                && sha256_hex(ack.ack_token.as_bytes()) == self.record.ack_token_sha256
        })
    }
}

/// Checks environment variables set by `open -n --env` and writes the verified startup acknowledgement file for `live_app` when launched as a pending update replacement.
pub fn acknowledge_startup_if_pending(live_app: &Path) -> Result<bool, String> {
    let (Ok(tx_id), Ok(ack_token)) = (std::env::var(UPDATE_TX_ID_ENV), std::env::var(UPDATE_ACK_TOKEN_ENV)) else {
        return Ok(false);
    };
    acknowledge_pending_update(live_app, tx_id.trim(), ack_token.trim())
}

pub(crate) fn acknowledge_pending_update(live_app: &Path, tx_id: &str, ack_token: &str) -> Result<bool, String> {
    if parse_tx_id(tx_id).is_none() || ack_token.trim().is_empty() {
        return Ok(false);
    }
    let paths = InstallPaths::from_live_app(live_app)?;
    let uid = probe_effective_uid(&paths.canonical_parent)?;
    let pending = read_tx_record(&paths, tx_id, uid).is_some_and(|record| {
        record.state == SwapState::AwaitingStartupAck && sha256_hex(ack_token.as_bytes()) == record.ack_token_sha256
    });
    if pending {
        let ack = SwapAckRecord {
            tx_id: tx_id.to_owned(),
            ack_token: ack_token.to_owned(),
            ack_pid: std::process::id(),
        };
        write_json_atomic_private(&paths.expected_ack_file(tx_id), &ack, uid)?;
    }
    Ok(pending)
}

/// Acquires the per-installation cross-process lock and recovers any abandoned swap transactions belonging strictly to `live_app`.
pub fn recover_interrupted_swaps(live_app: &Path) -> Result<usize, String> {
    let paths = InstallPaths::from_live_app(live_app)?;
    match UpdateLock::try_acquire(&paths)? {
        Some(lock) => recover_interrupted_swaps_locked(&paths, &lock),
        None => Ok(0),
    }
}

pub(crate) fn recover_interrupted_swaps_locked(paths: &InstallPaths, lock: &UpdateLock) -> Result<usize, String> {
    let entries = fs::read_dir(&paths.canonical_parent)
        .map_err(|e| format!("scanning {}: {e}", paths.canonical_parent.display()))?;
    let mut recovered = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let record = name
            .to_str()
            .and_then(|name| name.strip_prefix(TX_FILE_PREFIX)?.strip_suffix(TX_FILE_SUFFIX))
            .and_then(|tx_id| read_tx_record(paths, tx_id, lock.uid));
        if let Some(record) = record {
            let swap = PendingAppSwap {
                paths: paths.clone(),
                record,
                uid: lock.uid,
                had_live: true,
            };
            recovered += usize::from(swap.recover(&|from, to| fs::rename(from, to))?);
        }
    }
    Ok(recovered)
}

fn read_tx_record(paths: &InstallPaths, tx_id: &str, uid: u32) -> Option<SwapTransactionRecord> {
    let (pid, _) = parse_tx_id(tx_id)?;
    read_verified_json::<SwapTransactionRecord>(&paths.expected_tx_file(tx_id), uid).filter(|record| {
        record.tx_id == tx_id
            && record.owner_pid == pid
            && record.live_app == paths.canonical_live_app
            && record.backup_app == paths.expected_backup_path(tx_id)
            && record.staged_app == paths.expected_staged_app(tx_id)
            && record.ack_token_sha256.len() == SHA256_HEX_LEN
            && record.ack_token_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn is_same_file(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn verify_owned(path: &Path, uid: u32, is_kind: fn(&Metadata) -> bool, kind: &str) -> Result<Metadata, String> {
    let shown = path.display();
    let meta = fs::symlink_metadata(path).map_err(|e| format!("inspecting {shown}: {e}"))?;
    if meta.is_symlink() || !is_kind(&meta) {
        return Err(format!("{shown} is not a {kind}"));
    }
    let actual = meta.uid();
    if actual != uid {
        return Err(format!("{shown} is owned by uid {actual}, expected {uid}"));
    }
    Ok(meta)
}

fn verify_file(path: &Path, uid: u32) -> Result<Metadata, String> {
    verify_owned(path, uid, Metadata::is_file, "regular file")
}

fn verify_dir(path: &Path, uid: u32) -> Result<Metadata, String> {
    verify_owned(path, uid, Metadata::is_dir, "real directory")
}

fn is_owned_bundle(app: &Path, uid: u32) -> bool {
    let contents = app.join("Contents");
    verify_dir(app, uid).is_ok()
        && verify_dir(&contents, uid).is_ok()
        && verify_file(&contents.join("Info.plist"), uid).is_ok()
}

fn remove_dir(dir: &Path, uid: u32) -> Result<(), String> {
    verify_dir(dir, uid)?;
    fs::remove_dir_all(dir).map_err(|e| format!("removing {}: {e}", dir.display()))
}

fn read_verified_json<T: DeserializeOwned>(path: &Path, uid: u32) -> Option<T> {
    verify_file(path, uid).ok()?;
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn create_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

fn write_json_atomic_private(path: &Path, value: &impl Serialize, uid: u32) -> Result<(), String> {
    write_json_atomic_private_with(path, value, uid, File::sync_all)
}

fn write_json_atomic_private_with(
    path: &Path,
    value: &impl Serialize,
    uid: u32,
    flush: impl FnOnce(&File) -> io::Result<()>,
) -> Result<(), String> {
    if exists(path) {
        verify_file(path, uid)?;
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| format!("serializing update metadata: {e}"))?;
    let tmp_path = path.with_file_name(format!(".drover-update-tmp-{}.json", next_tx_id()));
    let tmp = tmp_path.display();
    let mut file = create_private(&tmp_path).map_err(|e| format!("creating {tmp}: {e}"))?;
    file.write_all(&bytes)
        .and_then(|()| flush(&file))
        .map_err(|e| format!("writing {tmp}: {e}"))
        .and_then(|()| fs::rename(&tmp_path, path).map_err(|e| format!("committing {}: {e}", path.display())))
        .inspect_err(|_| drop(fs::remove_file(&tmp_path)))
}

pub(crate) fn probe_effective_uid(dir: &Path) -> Result<u32, String> {
    let probe_path = dir.join(format!(".drover-uid-probe-{}", next_tx_id()));
    let file = create_private(&probe_path).map_err(|e| format!("probing ownership in {}: {e}", dir.display()))?;
    let uid = file
        .metadata()
        .map(|meta| meta.uid())
        .map_err(|e| format!("reading ownership metadata in {}: {e}", dir.display()));
    drop(fs::remove_file(&probe_path));
    uid
}

#[cfg(kani)]
#[path = "updater_swap_kani.rs"]
mod kani_proofs;

#[cfg(test)]
#[path = "updater_swap_tests.rs"]
mod tests;
