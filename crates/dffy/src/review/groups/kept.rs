//! What's kept of diffs on disk: what agents made of them, so that opening
//! it again costs no run, and what the user looked at. It's a file of each
//! [`Kept`] kind a repository, in the git directory every worktree shares,
//! with the last result of each diff by its [`super::Subject`]. It isn't in
//! the cache, which may drop what it holds, as an answer is paid for and a
//! look takes time. Each writer changes its own diff's result under the
//! file's lock, and none replaces a file it can't read, which may hold
//! results still.

use std::path::Path;

use super::{Group, Groups, Put, Risk, To};
use crate::listed::{self, VERSION, unusable};
use crate::plugin::json::{self, Value};
use crate::review;

/// How many diffs' results are kept, the last to come.
const MOST: usize = 20;

/// A result that's kept.
pub(super) trait Kept: Sized {
    /// Its file, under the shared git directory.
    const FILE: &str;

    /// Its fields, beside the diff's key.
    fn fields(&self) -> Vec<(&'static str, Value)>;

    /// `None` for what isn't one.
    fn decode(value: &Value) -> Option<Self>;
}

/// What's kept of the diff `key` names, and that as the file has it: nothing
/// without a file. `Err` for a file that isn't one of these, or can't be
/// read.
pub(super) fn read_as<T: Kept>(path: &Path, key: &str) -> Result<Option<(T, String)>, String> {
    find(path, &results(path)?, key)
}

/// The diff `key`'s among the `results` of the file at `path`.
fn find<T: Kept>(path: &Path, results: &[Value], key: &str) -> Result<Option<(T, String)>, String> {
    (results.iter())
        .find(|r| names(r, key))
        .map(|r| {
            let result = T::decode(r).ok_or_else(|| unusable(path, "a result isn't whole"))?;
            Ok((result, text_of(r)))
        })
        .transpose()
}

fn text_of(result: &Value) -> String {
    let mut out = String::new();
    json::write(&mut out, result);
    out
}

/// Keeps `result` as the diff `key`'s, and gives it as the file has it.
/// `Err`, the file as it was, when it's one [`read_as`] can't read.
pub(super) fn put<T: Kept>(path: &Path, key: &str, result: &T) -> Result<String, String> {
    let _lock = review::lock(path)?;
    write(path, results(path)?, key, result)
}

/// Keeps what `change` makes of the diff `key`'s, which another dffy may
/// have changed since it was read, and gives it. What there was and what
/// there is come as the file has them too. `Err` as [`put`] does.
pub(super) fn update<T: Kept>(
    path: &Path,
    key: &str,
    change: impl FnOnce(Option<(T, String)>) -> T,
) -> Result<(T, String), String> {
    let _lock = review::lock(path)?;
    let results = results(path)?;
    let result = change(find(path, &results, key)?);
    let text = write(path, results, key, &result)?;
    Ok((result, text))
}

/// Writes `results` with `result` as the diff `key`'s, the last, and gives
/// that as it's written. The caller holds the file's lock.
fn write<T: Kept>(
    path: &Path,
    mut results: Vec<Value>,
    key: &str,
    result: &T,
) -> Result<String, String> {
    results.retain(|r| !names(r, key));
    let mut fields = vec![("key", string(key))];
    fields.extend(result.fields());
    let result = object(fields);
    let text = text_of(&result);
    results.push(result);
    let readable = |out: &str| json::parse(out.as_bytes()).map(drop);
    let out = document(&results, readable)
        .map_err(|e| format!("they're too many to read back from {}: {e}", path.display()))?;
    review::replace(path, out.as_bytes())?;
    Ok(text)
}

/// The file of the last of `results` that `readable` takes it with, at most
/// [`MOST`]. `Err` when that's none.
pub(super) fn document(
    results: &[Value],
    readable: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    let mut start = results.len().saturating_sub(MOST);
    loop {
        let mut out = format!("{{\"version\":{VERSION},\"results\":[");
        for (i, result) in results[start..].iter().enumerate() {
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            json::write(&mut out, result);
        }
        out.push_str("\n]}\n");
        match readable(&out) {
            Err(_) if start + 1 < results.len() => start += 1,
            read => return read.map(|()| out),
        }
    }
}

/// The results in the file, the oldest first; none without one.
fn results(path: &Path) -> Result<Vec<Value>, String> {
    listed::read_as(path, "results")
}

fn names(result: &Value, key: &str) -> bool {
    result.get("key").and_then(Value::as_str) == Some(key)
}

pub(super) fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

pub(super) fn object(fields: Vec<(&str, Value)>) -> Value {
    let fields = fields.into_iter().map(|(k, v)| (k.to_owned(), v));
    Value::Object(fields.collect())
}

/// `hash` whole, as a JSON number wouldn't hold it.
pub(super) fn hash(hash: u64) -> Value {
    string(&format!("{hash:016x}"))
}

pub(super) fn text(value: &Value, key: &str) -> Option<String> {
    Some(value.get(key)?.as_str()?.to_owned())
}

/// What `read` makes of each of `value`'s list `key`, when that's all of
/// them.
pub(super) fn list<T>(
    value: &Value,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<T>> {
    value.get(key)?.as_array()?.iter().map(read).collect()
}

pub(super) fn read_hash(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.get("hash")?.as_str()?, 16).ok()
}

/// Who answered, when, and what of it wasn't used: what every result has.
pub(super) fn answered(
    agent: &str,
    mark: Option<&str>,
    at: &str,
    dropped: &[String],
) -> Vec<(&'static str, Value)> {
    vec![
        ("agent", string(agent)),
        ("mark", mark.map_or(Value::Null, string)),
        ("at", string(at)),
        (
            "dropped",
            Value::Array(dropped.iter().map(|d| string(d)).collect()),
        ),
    ]
}

pub(super) fn dropped(value: &Value) -> Option<Vec<String>> {
    list(value, "dropped", |d| d.as_str().map(str::to_owned))
}

impl Kept for Groups {
    const FILE: &str = "dffy/groups.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let listed = (self.listed.iter()).map(|group| {
            object(vec![
                ("title", string(&group.title)),
                ("risk", string(group.risk.name())),
                ("reason", string(&group.reason)),
                ("explanation", string(&group.explanation)),
            ])
        });
        let changes = (self.put.iter()).map(|put| {
            let to = match put.to {
                To::Group(at) => review::number(at),
                To::LeftOut => string("left_out"),
                To::NotSent => string("not_sent"),
            };
            object(vec![
                ("path", string(&put.path)),
                ("id", string(&put.id)),
                ("hash", hash(put.hash)),
                ("to", to),
            ])
        });
        let mut fields = answered(&self.agent, self.mark.as_deref(), &self.at, &self.dropped);
        fields.extend([
            ("groups", Value::Array(listed.collect())),
            ("changes", Value::Array(changes.collect())),
        ]);
        fields
    }

    fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            agent: text(value, "agent")?,
            mark: text(value, "mark"),
            at: text(value, "at")?,
            dropped: dropped(value)?,
            listed: list(value, "groups", |group| {
                Some(Group {
                    title: text(group, "title")?,
                    risk: Risk::named(group.get("risk")?.as_str()?)?,
                    reason: text(group, "reason")?,
                    explanation: text(group, "explanation")?,
                })
            })?,
            put: list(value, "changes", |change| {
                let to = change.get("to")?;
                Some(Put {
                    path: text(change, "path")?,
                    id: text(change, "id")?,
                    hash: read_hash(change)?,
                    to: match (to.as_str(), to.as_usize()) {
                        (Some("not_sent"), _) => To::NotSent,
                        (_, Some(at)) => To::Group(at),
                        _ => To::LeftOut,
                    },
                })
            })?,
        })
    }
}
