//! Files that more than one dffy writes. A writer changes one under its lock
//! and replaces it whole, so a reader sees one version or the next.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

/// Takes the lock of the file at `path`, waiting while another writer holds
/// it, and creates its directory on first use.
pub(crate) fn lock(path: &Path) -> Result<File, String> {
    let path = sibling(path, ".lock");
    let lock = open(&path)?;
    lock.lock().map_err(|e| failed("lock", &path, &e))?;
    Ok(lock)
}

/// Takes the lock that the file at `lock_path` is; `None` while another
/// process holds it.
pub(crate) fn try_lock(lock_path: &Path) -> Result<Option<File>, String> {
    let lock = open(lock_path)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(failed("lock", lock_path, &e)),
    }
}

/// A lock's file, which is never removed: a waiting writer would lock the old
/// one while another locks a new one.
fn open(lock_path: &Path) -> Result<File, String> {
    if let Some(dir) = lock_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| failed("create", dir, &e))?;
    }
    (File::options().create(true).truncate(false).write(true))
        .open(lock_path)
        .map_err(|e| failed("open", lock_path, &e))
}

/// Writes `bytes` over `path` by a rename, for the user alone to read; the
/// caller holds `path`'s lock.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write(path, bytes, File::sync_all)
}

/// [`replace`] for who can't wait for the disk: a power cut may lose it.
pub(crate) fn replace_unsynced(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write(path, bytes, |_| Ok(()))
}

fn write(path: &Path, bytes: &[u8], sync: fn(&File) -> io::Result<()>) -> Result<(), String> {
    // One fixed name is enough: only the lock's holder writes it. One left
    // by a crash is removed, and `create_new` won't follow a link put in
    // its place.
    let tmp = sibling(path, ".tmp");
    fs::remove_file(&tmp).ok();
    let mut file = (File::options().write(true).create_new(true).mode(0o600))
        .open(&tmp)
        .map_err(|e| failed("create", &tmp, &e))?;
    file.write_all(bytes)
        .and_then(|()| sync(&file))
        .map_err(|e| failed("write", &tmp, &e))?;
    fs::rename(&tmp, path).map_err(|e| failed("replace", path, &e))
}

/// `path` with `suffix` after it.
pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

pub(crate) fn failed(what: &str, at: &Path, e: &io::Error) -> String {
    format!("can't {what} {}: {e}", at.display())
}
