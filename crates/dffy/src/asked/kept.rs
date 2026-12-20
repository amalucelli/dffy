//! The file that what was asked for is kept in: a list under a version, the
//! oldest first, in the working tree's own git directory, so it goes with
//! the worktree and no other sees it. A writer changes it under its lock and
//! replaces it whole, and doesn't replace one it can't read.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dffy_core::git::Repo;

use super::{By, Request};
use crate::locked::{failed, lock, replace_unsynced, sibling};
use crate::plugin::json::{self, Value};
use crate::review;

const VERSION: usize = 1;

/// How many requests are kept, and for how long.
pub(super) const MOST: usize = 200;
const LONGEST: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// A request, and what was checked out when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub request: Request,
    pub place: Place,
}

/// What a working tree has checked out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Place {
    /// `None` on a detached HEAD.
    pub branch: Option<String>,
    /// HEAD's commit; `None` before the first.
    pub head: Option<String>,
}

impl Place {
    pub(super) fn of(repo: &Repo) -> Self {
        Self {
            branch: review::current_branch(repo),
            head: review::head_commit(repo),
        }
    }
}

/// Where `repo`'s is. `None` outside git, and in a git directory of another
/// user's, who could read and replace what's kept there.
pub(super) fn path(repo: &Repo) -> Option<PathBuf> {
    let dir = repo.git_dir()?;
    let owner = fs::metadata(dir).ok()?.uid();
    (owner == rustix::process::geteuid().as_raw()).then(|| dir.join("dffy/asked.json"))
}

/// What's kept in the file at `path`. What's too old by `now` is deleted.
pub(super) fn read(path: &Path, now: SystemTime) -> Result<Vec<Entry>, String> {
    let mut list = load(path)?;
    let before = list.len();
    drop_old(&mut list, now);
    if list.len() < before {
        update(path, now, |_| true)?;
    }
    Ok(list)
}

/// Writes what `change` makes of the list in the file at `path`, unless it
/// says that's nothing new.
pub(super) fn update(
    path: &Path,
    now: SystemTime,
    change: impl FnOnce(&mut Vec<Entry>) -> bool,
) -> Result<(), String> {
    let _lock = lock(path)?;
    let mut list = load(path)?;
    drop_old(&mut list, now);
    if !change(&mut list) {
        return Ok(());
    }
    while list.len() > MOST {
        let prompt = |e: &Entry| matches!(e.request.by, By::Prompt(_));
        let at = (list.iter().position(|e| e.request.is_small()))
            .or_else(|| list.iter().position(prompt));
        list.remove(at.unwrap_or(0));
    }
    let mut out = format!("{{\"version\":{VERSION},\"kept\":[");
    for (i, entry) in list.iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        json::write(&mut out, &encode(entry));
    }
    out.push_str("\n]}\n");
    // Syncing could take longer than a hook may.
    replace_unsynced(path, out.as_bytes())
}

/// Deletes the file at `path`, whether or not it can be read, and one that
/// a crash left half replaced.
pub(super) fn delete(path: &Path) -> Result<(), String> {
    let files = [path.to_owned(), sibling(path, ".tmp")];
    if !files.iter().any(|file| file.exists()) {
        return Ok(());
    }
    let _lock = lock(path)?;
    for file in files {
        match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(failed("delete", &file, &e));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The times compare as text: all are UTC, to the second.
fn drop_old(list: &mut Vec<Entry>, now: SystemTime) {
    let oldest = review::timestamp(now.checked_sub(LONGEST).unwrap_or(SystemTime::UNIX_EPOCH));
    list.retain(|entry| entry.request.at >= oldest);
}

/// The whole list in the file at `path`, empty without one.
fn load(path: &Path) -> Result<Vec<Entry>, String> {
    let unusable = |why: &str| {
        let path = path.display();
        format!(
            "asked.json can't be read ({why}): delete it with dffy asked rm --all, or fix {path}"
        )
    };
    let Some(bytes) = review::read_bytes(path)? else {
        return Ok(Vec::new());
    };
    // Cut short by a crash, as it isn't synced.
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let value = json::parse(&bytes).map_err(|e| unusable(&e))?;
    match value.get("version").and_then(Value::as_usize) {
        Some(VERSION) => {}
        Some(other) => {
            let why = format!("version {other}; this dffy reads version {VERSION}");
            return Err(unusable(&why));
        }
        None => return Err(unusable("no version")),
    }
    let list = value.get("kept").and_then(Value::as_array);
    (list.ok_or_else(|| unusable("no list"))?.iter())
        .map(|entry| decode(entry).ok_or_else(|| unusable("a request isn't whole")))
        .collect()
}

fn encode(entry: &Entry) -> Value {
    let string = |text: &str| Value::String(text.to_owned());
    let some = |text: &Option<String>| text.as_deref().map_or(Value::Null, string);
    let by = match &entry.request.by {
        By::Prompt(agent) => ("agent", string(agent)),
        By::Hand(diff) => ("diff", string(diff)),
    };
    let fields = [
        ("at", string(&entry.request.at)),
        by,
        ("branch", some(&entry.place.branch)),
        ("head", some(&entry.place.head)),
        ("text", string(&entry.request.text)),
    ];
    Value::Object(fields.map(|(key, value)| (key.to_owned(), value)).into())
}

/// `None` for what isn't a request.
fn decode(value: &Value) -> Option<Entry> {
    let text = |key| Some(value.get(key)?.as_str()?.to_owned());
    let by = match (text("agent"), text("diff")) {
        (Some(agent), None) => By::Prompt(agent),
        (None, Some(diff)) => By::Hand(diff),
        _ => return None,
    };
    Some(Entry {
        request: Request {
            text: text("text")?,
            at: text("at")?,
            by,
        },
        place: Place {
            branch: text("branch"),
            head: text("head"),
        },
    })
}
