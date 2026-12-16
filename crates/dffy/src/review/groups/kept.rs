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
#[cfg(test)]
pub(super) fn put<T: Kept>(path: &Path, key: &str, result: &T) -> Result<String, String> {
    put_in(path, (key, None), result)
}

/// [`put`] of a diff that's a piece of `change`, with which it's kept and
/// let go.
pub(super) fn put_in<T: Kept>(
    path: &Path,
    of: (&str, Option<&str>),
    result: &T,
) -> Result<String, String> {
    let _lock = review::lock(path)?;
    write(path, results(path)?, of, result)
}

/// Keeps what `change` makes of the diff `key`'s, a piece of the change
/// `whole` if it's one, which another dffy may have changed since it was
/// read, and gives it. What there was and what there is come as the file
/// has them too. `Err` as [`put`] does.
pub(super) fn update<T: Kept>(
    path: &Path,
    (key, whole): (&str, Option<&str>),
    change: impl FnOnce(Option<(T, String)>) -> T,
) -> Result<(T, String), String> {
    let _lock = review::lock(path)?;
    let results = results(path)?;
    let result = change(find(path, &results, key)?);
    let text = write(path, results, (key, whole), &result)?;
    Ok((result, text))
}

/// Writes `results` with `result` as the diff `key`'s, the last, and gives
/// that as it's written, a piece being kept with its `change`. The caller
/// holds the file's lock.
fn write<T: Kept>(
    path: &Path,
    mut results: Vec<Value>,
    (key, change): (&str, Option<&str>),
    result: &T,
) -> Result<String, String> {
    results.retain(|r| !names(r, key));
    let mut fields = vec![("key", string(key))];
    fields.extend(change.map(|change| ("change", string(change))));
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

/// The file of the results of the last changes that `readable` takes it
/// with, at most [`MOST`], all of a change's pieces counting as one. `Err`
/// when that's none.
pub(super) fn document(
    results: &[Value],
    readable: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    let changes = changes(results);
    let mut gone = changes.len().saturating_sub(MOST);
    loop {
        let dropped = &changes[..gone];
        let kept = results.iter().filter(|r| !dropped.contains(&change_of(r)));
        let mut out = format!("{{\"version\":{VERSION},\"results\":[");
        for (i, result) in kept.enumerate() {
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            json::write(&mut out, result);
        }
        out.push_str("\n]}\n");
        match readable(&out) {
            Err(_) if gone + 1 < changes.len() => gone += 1,
            read => return read.map(|()| out),
        }
    }
}

/// The change that `result` is of: its own key's, or the one a piece is
/// kept with.
fn change_of(result: &Value) -> &str {
    let of = |key| result.get(key).and_then(Value::as_str);
    of("change").or_else(|| of("key")).unwrap_or_default()
}

/// The changes that `results` are of, each once, the one whose last result
/// is oldest first.
fn changes(results: &[Value]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for result in results {
        let change = change_of(result);
        out.retain(|of| *of != change);
        out.push(change);
    }
    out
}

/// The results of the file at `path` that keeping one more of the change
/// `change` would let go, as more changes than [`MOST`] would be kept: none
/// of a change kept already.
pub(super) fn dropping(path: &Path, change: &str) -> Result<Vec<Value>, String> {
    let results = results(path)?;
    let changes = changes(&results);
    if changes.contains(&change) {
        return Ok(Vec::new());
    }
    let dropped = &changes[..(changes.len() + 1).saturating_sub(MOST)];
    let of = results.iter().filter(|r| dropped.contains(&change_of(r)));
    Ok(of.cloned().collect())
}

/// Of each result of the file at `path` that's a piece of `change`'s, the
/// oldest first, its key and the paths of the files it's of: those of the
/// piece it was moved to ([`move_to`]), or else those it lists.
pub(super) fn pieces_of(path: &Path, change: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let results = results(path)?;
    let pieces =
        (results.iter()).filter(|r| r.get("change").and_then(Value::as_str) == Some(change));
    let piece = |r: &Value| {
        let moved = list(r, "piece", |path| path.as_str().map(str::to_owned));
        Some((
            text(r, "key")?,
            moved.or_else(|| list(r, "files", |file| text(file, "path")))?,
        ))
    };
    Ok(pieces.filter_map(piece).collect())
}

/// Has the result of the diff `from` be the diff `to`'s, a piece whose
/// files are `piece` when it's one, and gives it as the file had it and as
/// it has it now. `None` when there's no result of `from`, or there's one
/// of `to` already.
pub(super) fn move_to(
    path: &Path,
    (from, to): (&str, &str),
    piece: Option<&[String]>,
) -> Result<Option<[String; 2]>, String> {
    let _lock = review::lock(path)?;
    let mut results = results(path)?;
    let at = results.iter().position(|r| names(r, from));
    let Some(at) = at.filter(|_| !results.iter().any(|r| names(r, to))) else {
        return Ok(None);
    };
    let was = text_of(&results[at]);
    if let Value::Object(fields) = &mut results[at] {
        fields.retain(|(key, _)| key != "key" && key != "piece");
        fields.insert(0, ("key".to_owned(), string(to)));
        if let Some(piece) = piece {
            let paths = piece.iter().map(|path| string(path)).collect();
            fields.push(("piece".to_owned(), Value::Array(paths)));
        }
    }
    let now = text_of(&results[at]);
    let readable = |out: &str| json::parse(out.as_bytes()).map(drop);
    let out = document(&results, readable)
        .map_err(|e| format!("they're too many to read back from {}: {e}", path.display()))?;
    review::replace(path, out.as_bytes())?;
    Ok(Some([was, now]))
}

/// The results in the file, the oldest first; none without one.
pub(super) fn results(path: &Path) -> Result<Vec<Value>, String> {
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
            let mut fields = vec![
                ("path", string(&put.path)),
                ("id", string(&put.id)),
                ("hash", hash(put.hash)),
            ];
            fields.extend(put.file.map(|file| ("file", hash(file))));
            fields.push(("to", to));
            object(fields)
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
                    file: (change.get("file").and_then(Value::as_str))
                        .and_then(|file| u64::from_str_radix(file, 16).ok()),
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
