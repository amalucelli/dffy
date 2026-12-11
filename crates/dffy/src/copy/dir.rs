//! The private temporary directories that agents run in. Each is removed
//! once nothing needs it, with whatever is in it by then. Its owner holds a
//! lock on it meanwhile, so that one whose dffy was killed is told from one
//! in use, and removed by a later dffy.

use std::fs::{self, DirBuilder, File, TryLockError};
use std::hash::{BuildHasher as _, RandomState};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

/// How their names start.
const PREFIX: &str = "dffy-ask-";

/// How often one that can't be removed yet, as something is still written
/// there, is tried again, and after how long.
const TRIES: usize = 100;
const PAUSE: Duration = Duration::from_millis(10);

/// Those of this dffy that are still there.
static KEPT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// dffy is quitting.
static LEAVING: AtomicBool = AtomicBool::new(false);

fn kept() -> MutexGuard<'static, Vec<PathBuf>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether dffy is quitting: nothing more is to be written in one.
pub(super) fn leaving() -> bool {
    LEAVING.load(Ordering::Relaxed)
}

/// Removes every one of this dffy's, as it quits.
pub(crate) fn remove_all() {
    LEAVING.store(true, Ordering::Relaxed);
    let left = kept().clone();
    for path in left {
        remove(&path);
    }
}

/// An empty directory for the user alone, removed when it's dropped.
#[derive(Debug)]
pub(crate) struct Dir {
    path: PathBuf,
    held: Option<File>,
}

impl Dir {
    /// The first one of a process also removes those a killed dffy left.
    pub(crate) fn new() -> io::Result<Self> {
        static SWEPT: Once = Once::new();
        // As a program run in it sees it.
        let parent = std::env::temp_dir().canonicalize()?;
        SWEPT.call_once(|| {
            let parent = parent.clone();
            std::thread::Builder::new()
                .name("dffy-sweep".into())
                .spawn(move || sweep(&parent))
                .ok();
        });
        Self::new_in(&parent)
    }

    pub(super) fn new_in(parent: &Path) -> io::Result<Self> {
        loop {
            let name = format!("{PREFIX}{:016x}", RandomState::new().hash_one(()));
            let path = parent.join(name);
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            kept().push(path.clone());
            match hold(&path) {
                Ok(Some(held)) => {
                    return Ok(Self {
                        path,
                        held: Some(held),
                    });
                }
                // Another dffy took it for one left.
                Ok(None) => forget(&path),
                Err(e) => {
                    remove(&path);
                    forget(&path);
                    return Err(e);
                }
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.path);
        let held = self.held.take();
        let gone = path.clone();
        // Of a copy that takes a moment, and whoever drops it may hold a
        // lock that the viewer waits for.
        let thread = std::thread::Builder::new()
            .name("dffy-remove".into())
            .spawn(move || {
                remove(&gone);
                forget(&gone);
                drop(held);
            });
        if thread.is_err() {
            remove(&path);
            forget(&path);
        }
    }
}

/// Opens the directory just made at `path` and locks it; `None` when a
/// [`sweep`] got to it first.
fn hold(path: &Path) -> io::Result<Option<File>> {
    let gone = |e: io::Error| match e.kind() {
        io::ErrorKind::NotFound => Ok(None),
        _ => Err(e),
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) => return gone(e),
    };
    // Where nothing can be locked, no sweep can lock it either.
    if let Err(TryLockError::WouldBlock) = file.try_lock() {
        return Ok(None);
    }
    let there = match fs::symlink_metadata(path) {
        Ok(there) => there,
        Err(e) => return gone(e),
    };
    let opened = file.metadata()?;
    let same = (opened.dev(), opened.ino()) == (there.dev(), there.ino());
    Ok(same.then_some(file))
}

/// Removes the directories in `parent` whose dffy is gone.
pub(super) fn sweep(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let user = rustix::process::geteuid().as_raw();
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        let path = entry.path();
        // Not followed: another user may have put a link there.
        let ours = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && m.uid() == user);
        if ours
            && let Ok(dir) = File::open(&path)
            && dir.try_lock().is_ok()
        {
            remove(&path);
        }
    }
}

fn remove(path: &Path) {
    for _ in 0..TRIES {
        match fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(PAUSE),
        }
    }
}

fn forget(path: &Path) {
    kept().retain(|kept| kept != path);
}
