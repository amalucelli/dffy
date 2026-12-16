//! Where an agent reads a change, and which files of it that it opened. One
//! that's being made it reads in the working tree, with the diffs in a
//! directory beside it, and any other in a private copy ([`crate::copy`]).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dffy_core::bstr::ByteSlice as _;
use dffy_core::git::{FileChange, FileDiff, Repo, Snapshot};

use crate::copy::{ChangeCopy, Contents, Dir, Unmade};
use crate::review::groups::request::{STOPPED, code_line, going};

/// The longest a diff is, in bytes: one that's longer isn't there.
const MAX_DIFF_BYTES: usize = 1 << 20;

/// Where an agent reads a change.
#[derive(Debug)]
pub(in crate::review::groups) enum Place {
    /// In a copy, which holds this.
    Copy(Arc<Contents>),
    /// In the working tree, with the diffs here.
    Worktree {
        diffs: Dir,
        /// By the path of each, its file's.
        of: HashMap<String, String>,
        /// It has the files as they were, and not as they are after the
        /// change: the diff is shown in reverse.
        reverse: bool,
    },
}

impl Place {
    /// Readies the change of `repo` between `snapshots`, whose files are
    /// `changes`, the ones to read first first: each with its diff, as
    /// [`Place::says`] numbers them. Gives the copy, if that's where it is.
    pub(super) fn make<'d>(
        repo: &Repo,
        snapshots: Option<[Snapshot; 2]>,
        changes: &[FileChange],
        diffs: impl Iterator<Item = Option<&'d FileDiff>>,
        stop: &AtomicBool,
    ) -> Result<(Self, Option<ChangeCopy>), String> {
        let snapshots = snapshots.ok_or("only a change in a git repository can be read")?;
        if !snapshots.contains(&Snapshot::Worktree) {
            let copy =
                ChangeCopy::make(repo, snapshots, changes, stop).map_err(|why| match why {
                    Unmade::Stopped => STOPPED.to_owned(),
                    Unmade::Failed(why) => format!("there's no copy for the agent to read: {why}"),
                })?;
            return Ok((Self::Copy(copy.contents()), Some(copy)));
        }
        let unwritten = |e: std::io::Error| format!("the diffs can't be written down: {e}");
        let dir = Dir::new().map_err(unwritten)?;
        let mut of = HashMap::new();
        for (number, (change, diff)) in (1..).zip(changes.iter().zip(diffs)) {
            going(stop).ok_or(STOPPED)?;
            let Some(text) = diff.and_then(written) else {
                continue;
            };
            let at = dir.path().join(format!("{number}.diff"));
            fs::write(&at, text).map_err(unwritten)?;
            of.insert(path_of(&at), change.path.to_string());
        }
        let place = Self::Worktree {
            diffs: dir,
            of,
            reverse: snapshots[1] != Snapshot::Worktree,
        };
        Ok((place, None))
    }

    /// Where the diffs are that are beside the working tree.
    pub(super) fn beside(&self) -> Option<PathBuf> {
        match self {
            Self::Copy(_) => None,
            Self::Worktree { diffs, .. } => Some(diffs.path().to_owned()),
        }
    }

    /// What the agent is told of where it is.
    pub(super) fn says(&self) -> String {
        match self {
            Self::Copy(contents) => format!("{}\n\n{IN_COPY}", contents.says().trim_end()),
            Self::Worktree { diffs, reverse, .. } => {
                let dir = diffs.path().display();
                let (when, gone) = if *reverse {
                    ("was before", "adds")
                } else {
                    ("is after", "removes")
                };
                format!(
                    "You run in the working tree, which has every file as it {when} the change. What changes in each is in {dir}, in a file named by the file's number in the list at the end, as {dir}/1.diff. A line there starts with + when it's added, - when it's removed and a space when it's neither, then its number: in the new version, or for a removed line in the old one. What's removed is only there, and so is all of a file that the change {gone}. A file to open counts as read once you opened it, or its diff. If you can't open the diffs, go by the files."
                )
            }
        }
    }

    /// Which of `to_read`, files of the change by path, an agent opened when
    /// the `files` it opened are these.
    pub(in crate::review::groups) fn opened(
        &self,
        files: &[String],
        to_read: &[String],
    ) -> Vec<String> {
        let files = files.iter().map(String::as_str);
        let opened: HashSet<Cow<str>> = match self {
            Self::Worktree { of, .. } => files
                .map(|file| of.get(file).map_or(file, String::as_str))
                .map(Cow::Borrowed)
                .collect(),
            Self::Copy(contents) => (contents.read(files).into_iter())
                .map(|at| contents.changed()[at].path.to_str_lossy())
                .collect(),
        };
        let opened = to_read.iter().filter(|path| opened.contains(path.as_str()));
        opened.cloned().collect()
    }
}

fn path_of(at: &Path) -> String {
    at.to_string_lossy().into_owned()
}

const IN_COPY: &str = "\
A file to open counts as read once you opened it as it is after the change, or all of its diff. In what you say, give its path in the repository. Read nothing outside this directory: any other copy of these files is of another version.";

/// `diff` as the agent reads it; `None` with no lines to read.
pub(super) fn written(diff: &FileDiff) -> Option<String> {
    let width = diff.old.len().max(diff.new.len()).to_string().len();
    let mut out = String::new();
    for (i, hunk) in diff.hunks.iter().enumerate() {
        if i > 0 {
            let _ = writeln!(out, "[…]");
        }
        for line in &hunk.lines {
            code_line(&mut out, diff, line, width);
        }
        if out.len() > MAX_DIFF_BYTES {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}
