//! Which code a check ran on, and whether that's the code a diff shows.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::PathBuf;

use dffy_core::bstr::{BString, ByteSlice as _};
use dffy_core::cache::digest;
use dffy_core::git::{self, DiffSpec, Mode, ObjectId, Repo, Side, Snapshot};

/// The files of one side of a diff, every one's path, mode and content: the
/// same whether they're committed, staged or neither, and so from one run of
/// dffy to the next. What's inside a submodule isn't seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Code(String);

impl Code {
    /// The code at `at`. For the working tree that's the index, read whole,
    /// and the status scan, with the files it finds changed read and hashed.
    pub(super) fn of(repo: &Repo, at: Snapshot) -> git::Result<Self> {
        let worktree = at == Snapshot::Worktree;
        let mut files: Vec<(BString, u8, ObjectId)> = Vec::new();
        let listed = if worktree { Snapshot::Index } else { at };
        repo.list_sides(listed, &[], |path, side| {
            if let (Some(mode), Some(id)) = (letter(side.mode()), side.id()) {
                files.push((path.to_owned(), mode, id));
            }
            ControlFlow::Continue(())
        })?;
        if worktree {
            let mut changed: HashMap<BString, Option<Side>> = HashMap::new();
            let spec = DiffSpec::IndexToWorktree { untracked: true };
            repo.for_each_change(&spec, &[], |change| {
                changed.insert(change.path, change.new);
                ControlFlow::Continue(())
            })?;
            files.retain(|(path, ..)| !changed.contains_key(path));
            for (path, side) in changed {
                if let Some(side) = side
                    && let Some(mode) = letter(side.mode())
                    && let Some(id) = repo.content_id(path.as_bstr(), &side)?
                {
                    files.push((path, mode, id));
                }
            }
        }
        files.sort_unstable();
        let mut text = Vec::with_capacity(files.len() * 64);
        for (path, mode, id) in &files {
            text.push(*mode);
            text.extend_from_slice(id.as_bytes());
            text.extend_from_slice(path);
            text.push(0);
        }
        Ok(Self(digest(&text).to_string()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn kept(text: &str) -> Self {
        Self(text.to_owned())
    }
}

/// `None` for a submodule or a nested repository, which hold no file.
fn letter(mode: Mode) -> Option<u8> {
    match mode {
        Mode::File => Some(b'f'),
        Mode::Executable => Some(b'x'),
        Mode::Symlink => Some(b'l'),
        Mode::Gitlink => None,
    }
}

/// How many files are named of those that differ.
const NAMED: usize = 3;

/// The working tree's root, to run checks in, when its code is the new one
/// of the diff's `sides`; otherwise why running them there would say
/// nothing of the diff.
pub(super) fn root(repo: &Repo, sides: Option<[Snapshot; 2]>) -> Result<PathBuf, String> {
    let Some([_, new]) = sides else {
        return Err(
            "two paths compared outside git have no working tree to run them in".to_owned(),
        );
    };
    let root = repo
        .workdir()
        .ok_or("a bare repository has no working tree to run them in")?;
    let spec = match new {
        Snapshot::Worktree => None,
        Snapshot::Index => Some(DiffSpec::IndexToWorktree { untracked: true }),
        Snapshot::Tree(head) => Some(DiffSpec::Uncommitted { head }),
    };
    let mut differ: Vec<String> = Vec::new();
    if let Some(spec) = spec {
        repo.for_each_change(&spec, &[], |change| {
            let nested = (change.new).is_some_and(|side| side.mode() == Mode::Gitlink);
            if !(nested && change.status == git::Status::Untracked) {
                differ.push(change.path.to_str_lossy().into_owned());
            }
            if differ.len() > NAMED {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .map_err(|e| e.to_string())?;
    }
    if differ.is_empty() {
        return Ok(std::path::absolute(root).unwrap_or_else(|_| root.to_owned()));
    }
    let more = if differ.len() > NAMED {
        " and more"
    } else {
        ""
    };
    differ.truncate(NAMED);
    let files = differ.join(", ");
    Err(match new {
        Snapshot::Tree(tree) if repo.head_tree().ok() != Some(tree) => {
            "the code this diff shows isn't checked out".to_owned()
        }
        Snapshot::Index => {
            format!("the working tree has changes that aren't staged: {files}{more}")
        }
        _ => format!("the working tree has changes this diff doesn't show: {files}{more}"),
    })
}
