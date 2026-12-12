//! What's kept of checks on disk. Their results are in the git directory
//! that every worktree shares, by the command and the code it ran on, so
//! one holds in whichever worktree has that code. Each counts only while
//! it's this user's dffy's ([`Ours`]). What the user agreed to run is in
//! dffy's state directory: a git directory may come from someone else, as
//! in an archive, and so may what it says the user agreed to.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dffy_core::git::Repo;

use super::Ran;
use super::code::Code;
use super::command::Check;
use super::run::{Outcome, Output};
use crate::listed::{put, read, unusable};
use crate::locked::try_lock;
use crate::ours::Ours;
use crate::plugin::json::{self, Value};

/// The lock a run holds in its working tree: checks of two runs there would
/// trip over each other. `Err` while another dffy's does.
pub(super) fn one_run(repo: &Repo) -> Result<File, String> {
    let dir = repo.git_dir().ok_or("there's no git directory here")?;
    try_lock(&dir.join("dffy/checks.run"))?
        .ok_or_else(|| "another dffy is running the checks here".to_owned())
}

/// The git directory every worktree of `repo` shares, canonical.
fn shared_dir(repo: &Repo) -> Option<PathBuf> {
    let dir = repo.common_dir()?;
    Some(dir.canonicalize().unwrap_or_else(|_| dir.to_owned()))
}

fn results_file(repo: &Repo) -> Option<PathBuf> {
    Some(shared_dir(repo)?.join("dffy/checks.json"))
}

/// The results kept for `repo` that are `ours`, the oldest first.
pub(super) fn results(repo: &Repo, ours: &Ours) -> Result<Vec<Ran>, String> {
    let Some(path) = results_file(repo) else {
        return Ok(Vec::new());
    };
    let known = ours.read();
    let results: Result<Vec<Ran>, String> = (read(&path)?.iter())
        .map(|value| decode(value).ok_or_else(|| unusable(&path, "a result isn't whole")))
        .collect();
    let mut results = results?;
    results.retain(|ran| known.has(&text_of(ran)));
    Ok(results)
}

/// Keeps `ran` as one of `ours`, in place of what its command came to on
/// the same code.
pub(super) fn keep(repo: &Repo, ours: &Ours, ran: &Ran) -> Result<(), String> {
    let Some(path) = results_file(repo) else {
        return Ok(());
    };
    put(&path, encode(ran), |old| {
        decode(old).is_some_and(|old| old.command == ran.command && old.code == ran.code)
    })?;
    ours.keep(&text_of(ran))
}

/// What tells `ran` from any other result.
fn text_of(ran: &Ran) -> String {
    let mut out = String::from("check ");
    json::write(&mut out, &encode(ran));
    out
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn object(fields: Vec<(&str, Value)>) -> Value {
    let fields = fields.into_iter().map(|(k, v)| (k.to_owned(), v));
    Value::Object(fields.collect())
}

fn text(value: &Value, key: &str) -> Option<String> {
    Some(value.get(key)?.as_str()?.to_owned())
}

fn encode(ran: &Ran) -> Value {
    let number = |n: i32| Value::Number(n.into());
    let (outcome, detail) = match &ran.outcome {
        Outcome::Passed => ("passed", Value::Null),
        Outcome::Failed(status) => ("failed", number(*status)),
        Outcome::Killed(signal) => ("killed", number(*signal)),
        Outcome::Stopped => ("stopped", Value::Null),
        Outcome::CouldntStart(why) => ("couldnt_start", string(why)),
    };
    let code = ran
        .code
        .as_ref()
        .map_or(Value::Null, |c| string(c.as_str()));
    let took = u32::try_from(ran.took.as_millis()).unwrap_or(u32::MAX);
    object(vec![
        ("command", string(&ran.command)),
        ("outcome", string(outcome)),
        ("detail", detail),
        ("took_ms", Value::Number(took.into())),
        ("at", string(&ran.at)),
        ("code", code),
        ("output", string(&ran.output.text)),
        ("cut", Value::Bool(ran.output.cut)),
    ])
}

/// `None` for what isn't a result.
fn decode(value: &Value) -> Option<Ran> {
    let detail = value.get("detail")?;
    let number = || detail.as_usize().and_then(|n| i32::try_from(n).ok());
    Some(Ran {
        command: text(value, "command")?,
        outcome: match value.get("outcome")?.as_str()? {
            "passed" => Outcome::Passed,
            "failed" => Outcome::Failed(number()?),
            "killed" => Outcome::Killed(number()?),
            "stopped" => Outcome::Stopped,
            "couldnt_start" => Outcome::CouldntStart(detail.as_str()?.to_owned()),
            _ => return None,
        },
        took: Duration::from_millis(value.get("took_ms")?.as_usize()?.try_into().ok()?),
        at: text(value, "at")?,
        code: match value.get("code")? {
            Value::Null => None,
            code => Some(Code::kept(code.as_str()?)),
        },
        output: Output {
            text: text(value, "output")?,
            cut: matches!(value.get("cut")?, Value::Bool(true)),
        },
    })
}

/// The commands the user agreed to run in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Agreed {
    /// The file they're kept in; `None` where there's no state directory,
    /// and the user is asked each time.
    pub file: Option<PathBuf>,
    /// The repository's shared git directory.
    pub repository: String,
}

impl Agreed {
    pub(super) fn new(repo: &Repo, file: Option<&Path>) -> Self {
        let dir = shared_dir(repo).unwrap_or_default();
        Self {
            file: file.map(Path::to_owned),
            repository: dir.to_string_lossy().into_owned(),
        }
    }

    /// Whether the user agreed to run each of `checks` in this repository.
    pub(super) fn all(&self, checks: &[Check]) -> bool {
        let kept = self.file.as_deref().map(read).and_then(Result::ok);
        let Some(entry) = (kept.iter().flatten()).find(|entry| self.is(entry)) else {
            return false;
        };
        let commands = entry.get("commands").and_then(Value::as_array);
        checks.iter().all(|check| {
            let agreed = |c: &Value| c.as_str() == Some(&check.command);
            commands.is_some_and(|commands| commands.iter().any(agreed))
        })
    }

    /// Keeps that the user agreed to `checks`, and to no others.
    pub(super) fn keep(&self, checks: &[Check]) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let commands = checks.iter().map(|check| string(&check.command)).collect();
        let entry = object(vec![
            ("repository", string(&self.repository)),
            ("commands", Value::Array(commands)),
        ]);
        put(file, entry, |old| self.is(old))
    }

    fn is(&self, entry: &Value) -> bool {
        entry.get("repository").and_then(Value::as_str) == Some(&self.repository)
    }
}
