//! Files that hold a list under a version. A writer changes one under its
//! lock and replaces it whole, and doesn't replace one it can't read.

use std::path::Path;

use crate::locked::{lock, replace};
use crate::plugin::json::{self, Value};
use crate::review;

pub(crate) const VERSION: usize = 1;

/// How many entries are kept, the last to come.
const MOST: usize = 40;

/// The list in the file at `path`, the oldest first; empty without a file.
pub(crate) fn read(path: &Path) -> Result<Vec<Value>, String> {
    read_as(path, "kept")
}

/// [`read`], of a file that calls its list `name`.
pub(crate) fn read_as(path: &Path, name: &str) -> Result<Vec<Value>, String> {
    let Some(bytes) = review::read_bytes(path)? else {
        return Ok(Vec::new());
    };
    let value = json::parse(&bytes).map_err(|e| unusable(path, &e))?;
    match value.get("version").and_then(Value::as_usize) {
        Some(VERSION) => {}
        Some(other) => {
            let why = format!("version {other}; this dffy reads version {VERSION}");
            return Err(unusable(path, &why));
        }
        None => return Err(unusable(path, "no version")),
    }
    let list = match value {
        Value::Object(fields) => fields.into_iter().find(|(key, _)| key == name),
        _ => None,
    };
    match list {
        Some((_, Value::Array(list))) => Ok(list),
        _ => Err(unusable(path, "no list")),
    }
}

/// Writes what `change` makes of the list at `path`.
pub(crate) fn update(path: &Path, change: impl FnOnce(&mut Vec<Value>)) -> Result<(), String> {
    let _lock = lock(path)?;
    let mut list = read(path)?;
    change(&mut list);
    let mut out = format!("{{\"version\":{VERSION},\"kept\":[");
    for (i, entry) in list[list.len().saturating_sub(MOST)..].iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        json::write(&mut out, entry);
    }
    out.push_str("\n]}\n");
    replace(path, out.as_bytes())
}

/// Puts `entry` last in the list at `path`, in place of those `replaces`.
pub(crate) fn put(
    path: &Path,
    entry: Value,
    replaces: impl Fn(&Value) -> bool,
) -> Result<(), String> {
    update(path, |list| {
        list.retain(|old| !replaces(old));
        list.push(entry);
    })
}

/// Why the file at `path` isn't used, and what to do about it.
pub(crate) fn unusable(path: &Path, why: &str) -> String {
    // The words first: the status bar may have no room for the path.
    let name = path.file_name().unwrap_or_default().display();
    let path = path.display();
    format!("{name} can't be read ({why}): fix or move {path}")
}
