//! What this user's dffy kept in a repository, told from what came with it:
//! a git directory may be someone else's, as one in an archive is, and what
//! it keeps may say that its code passes every check. dffy's own is known by
//! a digest of it in the state directory, under the repository's path.

use std::path::{Path, PathBuf};

use dffy_core::cache::digest;
use dffy_core::git::Repo;

use crate::listed;
use crate::plugin::json::Value;

/// How many digests are kept of a repository, the last to come: of as many
/// results as are kept there, and some more.
const MOST: usize = 200;

/// What dffy kept in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ours {
    /// The file of the digests; `None` where there's no state directory, and
    /// nothing is known to be dffy's.
    file: Option<PathBuf>,
    /// The git directory every worktree shares.
    repository: String,
}

impl Ours {
    /// In `repo`, told by what's in the state directory `state`.
    pub(crate) fn of(repo: &Repo, state: Option<&Path>) -> Self {
        let dir = repo.common_dir().map(Path::to_owned).unwrap_or_default();
        let dir = dir.canonicalize().unwrap_or(dir);
        Self {
            file: state.map(|state| state.join("made.json")),
            repository: dir.to_string_lossy().into_owned(),
        }
    }

    /// Takes `text` as dffy's from now on.
    pub(crate) fn keep(&self, text: &str) -> Result<(), String> {
        self.replace(None, text)
    }

    /// [`Ours::keep`] of `text` in place of what `was` there, so that what's
    /// written often leaves the digests of the rest.
    pub(crate) fn replace(&self, was: Option<&str>, text: &str) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let (was, new) = (was.map(of), of(text));
        listed::update(file, |list| {
            let at = list.iter().position(|entry| self.is(entry));
            let mut made = at.map_or_else(Vec::new, |at| digests(&list.remove(at)));
            made.retain(|digest| *digest != new && Some(digest) != was.as_ref());
            made.push(new);
            let made = made[made.len().saturating_sub(MOST)..].iter();
            let made = made.map(|digest| Value::String(digest.clone())).collect();
            let repository = Value::String(self.repository.clone());
            list.push(Value::Object(vec![
                ("repository".to_owned(), repository),
                ("made".to_owned(), Value::Array(made)),
            ]));
        })
    }

    /// What's dffy's there now; none when that can't be read.
    pub(crate) fn read(&self) -> Known {
        let list = self.file.as_deref().map(listed::read);
        let list = list.and_then(Result::ok).unwrap_or_default();
        let entry = list.iter().find(|entry| self.is(entry));
        Known(entry.map_or_else(Vec::new, digests))
    }

    fn is(&self, entry: &Value) -> bool {
        entry.get("repository").and_then(Value::as_str) == Some(&self.repository)
    }
}

/// [`Ours::read`]'s.
pub(crate) struct Known(Vec<String>);

impl Known {
    /// Whether `text` is dffy's.
    pub(crate) fn has(&self, text: &str) -> bool {
        self.0.contains(&of(text))
    }
}

fn of(text: &str) -> String {
    digest(text.as_bytes()).to_string()
}

fn digests(entry: &Value) -> Vec<String> {
    let made = entry.get("made").and_then(Value::as_array);
    let made = made.into_iter().flatten().filter_map(Value::as_str);
    made.map(str::to_owned).collect()
}
