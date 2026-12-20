//! Staging, unstaging and discarding a hunk or picked lines of an
//! uncommitted diff, as `git add -p`, `git reset -p` and `git checkout -p`
//! do. All of what the side that changes is to be is worked out first
//! ([`EditPlan`]), and written only while what it was worked out on is still
//! there. `git apply` writes the index, as it keeps its extensions (the cached
//! trees above all) right, which writing through gix wouldn't.
//!
//! The lines come from the diff a frontend shows, which may compare other
//! sides: plain `dffy` shows `HEAD` against the working tree whatever is
//! staged. Which of its lines the index has is for [`script`] to tell.

mod script;

use std::fmt::Write as _;
use std::io::{ErrorKind, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::FxHashMap;

use self::script::{Cant, Made, Script, window};
use super::worktree::{self, Access};
use super::{Error, FileDiff, Mode, Repo, Result, Side, Snapshot, Status};
use crate::cache::digest;
use crate::diff::{self, Hunk, LineKind, Options, Text, Whitespace};
use crate::view::Staging;

/// What [`Repo::apply_lines`] does with the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// Puts their working-tree version in the index (`git add -p`).
    Stage,
    /// Puts their `HEAD` version back in the index (`git reset -p`).
    Unstage,
    /// Puts their index version back in the working tree (`git checkout
    /// -p`). An untracked file is deleted instead.
    Discard,
}

impl Edit {
    /// The past tense, for saying what was done: `staged`.
    #[must_use]
    pub fn done(self) -> &'static str {
        match self {
            Self::Stage => "staged",
            Self::Unstage => "unstaged",
            Self::Discard => "discarded",
        }
    }

    /// The verb, for saying what can't be done: `stage`.
    #[must_use]
    pub fn verb(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Unstage => "unstage",
            Self::Discard => "discard",
        }
    }
}

/// Lines of a shown [`FileDiff`], by 0-based index into its old and new
/// texts. Only the changed ones count; unchanged lines and repeats may be
/// in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picked {
    /// Lines of the old side.
    pub old: Vec<usize>,
    /// Lines of the new side.
    pub new: Vec<usize>,
}

impl Picked {
    /// Every line of `hunk`.
    #[must_use]
    pub fn hunk(hunk: &Hunk) -> Self {
        let mut picked = Self::default();
        for line in &hunk.lines {
            if line.kind != LineKind::Added {
                picked.old.push(line.old);
            }
            if line.kind != LineKind::Removed {
                picked.new.push(line.new);
            }
        }
        picked
    }

    /// How many of them `diff` shows as changed.
    #[must_use]
    pub fn changed(&self, diff: &FileDiff) -> usize {
        let [removed, added] = self.flags(diff);
        removed.iter().chain(&added).filter(|&&f| f).count()
    }

    /// Per line of each side of `diff`: changed there and picked.
    fn flags(&self, diff: &FileDiff) -> [Vec<bool>; 2] {
        let mut flags = [vec![false; diff.old.len()], vec![false; diff.new.len()]];
        for line in diff.hunks.iter().flat_map(|h| &h.lines) {
            match line.kind {
                LineKind::Removed => flags[0][line.old] = true,
                LineKind::Added => flags[1][line.new] = true,
                LineKind::Context => {}
            }
        }
        let mut picked = [vec![false; diff.old.len()], vec![false; diff.new.len()]];
        for (side, lines) in [&self.old, &self.new].into_iter().enumerate() {
            for &i in lines {
                if let Some(p) = picked[side].get_mut(i) {
                    *p = flags[side][i];
                }
            }
        }
        picked
    }
}

/// What [`Repo::write_plan`] did, or would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    /// How many lines it put in or took out, which may be fewer than the
    /// shown diff has picked, as when some are staged already.
    pub lines: usize,
    /// It discarded an untracked file by deleting it.
    pub deleted: bool,
    /// The first and last line (1-based) they're on in what it changes, or
    /// where a line goes in there: the working tree for a discard, else the
    /// index.
    pub at: Option<(usize, usize)>,
    /// Others that say the same may be the lines meant, of those staged or
    /// unstaged: [`Repo::take_back`] has the index as it was. A discard is
    /// never only likely.
    pub likely: bool,
}

/// What staging, unstaging or discarding lines does, worked out but not done:
/// all of what's written, and what that's for, so that nothing else is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditPlan {
    /// What it does, to say before it's done.
    pub applied: Applied,
    path: BString,
    edit: Edit,
    /// What the index has of the file, if anything.
    index: Option<ObjectId>,
    writes: Writes,
    had: Option<Had>,
    /// What the index had, where what it gets is only likely.
    back: Option<Version>,
}

impl EditPlan {
    /// The file that it's of.
    #[must_use]
    pub fn path(&self) -> &BStr {
        self.path.as_bstr()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Writes {
    /// A patch of all of the index's content, and what that leaves.
    Index { patch: Vec<u8>, now: Option<Text> },
    /// The bytes of the file on disk, which had those before, if any.
    File {
        was: Option<Vec<u8>>,
        bytes: Vec<u8>,
        executable: bool,
    },
    /// It goes, with the bytes it had.
    Nothing { was: Vec<u8> },
}

/// The changes of a diff that the index had as dffy wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Had {
    /// The diff's old side, by its hash, and its new one.
    old: ObjectId,
    new: Text,
    made: Made,
}

/// What dffy last wrote of a file.
struct Last {
    /// What the index has since.
    index: Option<ObjectId>,
    had: Option<Had>,
    /// [`EditPlan::back`].
    back: Option<Version>,
}

/// What was staged by line, by path: what's known of it for as long as the
/// index has that content.
#[derive(Clone, Default)]
pub(super) struct Staged(Arc<Mutex<FxHashMap<BString, Last>>>);

impl Staged {
    fn lock(&self) -> MutexGuard<'_, FxHashMap<BString, Last>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The changes of `shown` that `index`, what the index has at its path,
    /// is known to have. The file may have been edited since, elsewhere than
    /// where those are.
    fn of(&self, shown: &FileDiff, index: Option<ObjectId>) -> Option<Made> {
        let staged = self.lock();
        let last = (staged.get(&shown.change.path)).filter(|last| last.index == index)?;
        let had = last.had.as_ref()?;
        if had.old != digest(shown.old.bytes()) {
            return None;
        }
        if had.new == shown.new {
            return Some(had.made.clone());
        }
        let (edited, by) = window(&had.new, &shown.new);
        let new = had.made.lines.new.iter().map(|&line| {
            if line < edited.start {
                Some(line)
            } else {
                (line >= edited.end).then(|| line.saturating_add_signed(by))
            }
        });
        Some(Made {
            lines: Picked {
                old: had.made.lines.old.clone(),
                new: new.collect::<Option<_>>()?,
            },
            sure: had.made.sure,
        })
    }
}

/// One side of the operation's diff: its content and mode, `None` where the
/// file isn't.
type Version = Option<(Text, Mode)>;

impl Edit {
    /// Why `self` can't apply to `diff`'s file at all, whatever lines are
    /// picked, from what the diff already says: no I/O, for a frontend to
    /// ask before it confirms anything.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for renamed, conflicted and binary files, files
    /// whose mode or type changed, symbolic links and submodules, files too
    /// large to diff and files shown as read from disk because their filter
    /// failed; and for a discard of a file shown staged, or in a diff whose
    /// new side isn't the working tree.
    pub fn check(self, diff: &FileDiff) -> Result<()> {
        let refuse = |why: &str| Err(Error::Refused(format!("can't {} {why}", self.verb())));
        let change = &diff.change;
        match change.status {
            Status::Renamed { .. } => return refuse("lines of a renamed file; git add -p can"),
            Status::Unmerged => return refuse("a file with a conflict; resolve it first"),
            Status::TypeChange => return refuse("a file whose type changed"),
            _ => {}
        }
        let modes = [change.old, change.new].map(|s| s.map(|s| s.mode()));
        if modes
            .iter()
            .flatten()
            .any(|m| !matches!(m, Mode::File | Mode::Executable))
        {
            return refuse("a symbolic link or a submodule by line");
        }
        if let [Some(old), Some(new)] = modes
            && old != new
        {
            return refuse("lines of a file whose mode changed; git add -p can");
        }
        if diff.binary {
            return refuse("a binary file by line");
        }
        if diff.too_large {
            return refuse("a file too large to diff");
        }
        if diff.note.is_some() {
            return refuse("a file whose filter failed: it's shown as on disk");
        }
        // Discarding puts the index's lines back in the working tree, so
        // only a diff of the working tree shows what it takes.
        let staged = change.staging == Some(Staging::Staged)
            || change
                .new
                .is_some_and(|s| !matches!(s, Side::Worktree { .. }));
        if self == Self::Discard && staged {
            return refuse("staged changes; unstage them first");
        }
        Ok(())
    }
}

impl Repo {
    /// Stages, unstages or discards the `picked` lines of `shown`, a diff of
    /// uncommitted changes as listed by [`super::DiffSpec::Uncommitted`],
    /// [`super::DiffSpec::IndexToWorktree`] or `HEAD` against the index.
    ///
    /// The index, `HEAD` and the working tree are read now. Only the picked
    /// lines change: staging, a removal left out stays and an addition left
    /// out isn't made; unstaging and discarding, an addition left out stays
    /// and a removal left out isn't undone. A line staged and then edited
    /// goes with all of the lines in its place, or not at all.
    ///
    /// Which lines the index has already is known of what this handle and its
    /// clones staged, for as long as the index has that. Of anything else it's
    /// read from the index, where lines may say the same as others do. Where
    /// that makes a difference nothing is discarded, and what's likeliest is
    /// staged or unstaged ([`Applied::likely`]).
    ///
    /// Discarding an untracked file deletes it, whatever lines are picked.
    ///
    /// # Errors
    ///
    /// As [`Self::plan_lines`] and [`Self::write_plan`].
    pub fn apply_lines(&self, shown: &FileDiff, picked: &Picked, edit: Edit) -> Result<Applied> {
        self.write_plan(&self.plan_lines(shown, picked, edit)?)
    }

    /// What [`Self::apply_lines`] would do, for [`Self::write_plan`] to do: a
    /// frontend says what goes before it discards that.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] as [`Edit::check`] says, when none of the lines
    /// has anything to do, when others that say the same can't be told from
    /// them, when a line and its missing newline at the end of the file
    /// would be split, when the lines changed since they were shown, and for
    /// a discard when the file on disk has what git doesn't store; read
    /// failures.
    pub fn plan_lines(&self, shown: &FileDiff, picked: &Picked, edit: Edit) -> Result<EditPlan> {
        edit.check(shown)?;
        let path = shown.change.path.as_bstr();
        let entry = self.index_entry(path)?;
        if edit == Edit::Discard && shown.change.status == Status::Untracked {
            return self.plan_delete(shown, picked, entry.is_some());
        }
        let index = entry.map(|(id, mode)| self.blob(Side::Object { id, mode }));
        let index = index.transpose()?;
        let worktree_mode = match shown.change.new {
            Some(Side::Worktree { mode, .. }) => mode,
            _ => index.as_ref().map_or(Mode::File, |(_, mode)| *mode),
        };
        let mut was_on_disk = None;
        let (old, new) = match edit {
            Edit::Stage => (index, self.worktree_version(path, worktree_mode)?),
            Edit::Discard => {
                was_on_disk = self.on_disk_bytes(path)?;
                let stored = was_on_disk.as_ref().map(|raw| self.all_stored(path, raw));
                let stored = stored.transpose()?;
                (index, stored.map(|text| (text, worktree_mode)))
            }
            Edit::Unstage => {
                let head = self.side_at(Snapshot::Tree(self.head_tree()?), path)?;
                (head.map(|side| self.blob(side)).transpose()?, index)
            }
        };
        if let (Some((_, a)), Some((_, b))) = (&old, &new)
            && a != b
        {
            return Err(Error::Refused(format!(
                "can't {} lines of a file whose mode changed; git add -p can",
                edit.verb()
            )));
        }
        if edit == Edit::Discard && old.is_none() {
            return Err(Error::Refused(
                "can't discard: the file isn't in the index to restore it from".to_owned(),
            ));
        }
        // What was committed since is nobody's to unstage.
        if edit == Edit::Unstage && text(&old).bytes() != shown.old.bytes() {
            return Err(Error::Refused(Cant::Since.says(edit)));
        }
        let script = Script::new(shown, picked);
        let (index, file) = match edit {
            Edit::Stage | Edit::Discard => (&old, &new),
            Edit::Unstage => (&new, &new),
        };
        let known = self.staged.of(shown, entry.map(|(id, _)| id));
        let taken = script.take([text(index), text(file)], edit, known.as_ref());
        let taken = taken.map_err(|why| Error::Refused(why.says(edit)))?;
        // What changes, and the side that its lines are put to.
        let (was, like) = match edit {
            Edit::Stage => (old, new),
            Edit::Unstage | Edit::Discard => (new, old),
        };
        let mode = was.as_ref().or(like.as_ref()).map(|(_, mode)| *mode);
        let gone = taken.now.is_empty() && like.is_none();
        let now = mode.filter(|_| !gone).map(|mode| (taken.now, mode));
        let hunks = whole(text(&was), text(&now));
        let applied = Applied {
            likely: taken.likely,
            ..applied(text(&was), &hunks)
        };
        let writes = if edit == Edit::Discard {
            let raw = was_on_disk.as_deref();
            let bytes = self.discarded(path, text(&now), raw.map(|raw| (raw, text(&was))))?;
            let executable = mode == Some(Mode::Executable);
            Writes::File {
                was: was_on_disk,
                bytes,
                executable,
            }
        } else {
            Writes::Index {
                patch: build(path, &was, &now, &hunks),
                now: now.map(|(text, _)| text),
            }
        };
        Ok(EditPlan {
            applied,
            path: path.to_owned(),
            edit,
            index: entry.map(|(id, _)| id),
            writes,
            had: taken.made.map(|made| Had {
                old: digest(shown.old.bytes()),
                new: taken.file,
                made,
            }),
            back: taken.likely.then_some(was),
        })
    }

    /// Has the index as it was before lines of the file at `path` were staged
    /// or unstaged that only likely were those meant, with nothing done to it
    /// since.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] when that isn't so; as [`Self::write_plan`].
    pub fn take_back(&self, path: &BStr) -> Result<Applied> {
        let refused = || Error::Refused("what's staged of it changed since; look again".to_owned());
        // Kept until it's written: a write that fails can be tried again.
        let last =
            (self.staged.lock().get(path)).and_then(|last| Some((last.index, last.back.clone()?)));
        let (index, back) = last.ok_or_else(refused)?;
        let entry = self.index_entry(path)?;
        if entry.map(|(id, _)| id) != index {
            return Err(refused());
        }
        let was = entry.map(|(id, mode)| self.blob(Side::Object { id, mode }));
        let was = was.transpose()?;
        let hunks = whole(text(&was), text(&back));
        self.write_plan(&EditPlan {
            applied: applied(text(&was), &hunks),
            path: path.to_owned(),
            edit: Edit::Unstage,
            index,
            writes: Writes::Index {
                patch: build(path, &was, &back, &hunks),
                now: back.map(|(text, _)| text),
            },
            had: None,
            back: None,
        })
    }

    /// Does what `plan` says, or nothing where the index or the file isn't
    /// what it was made from any more.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] when either changed since; [`Error::Apply`] when
    /// `git apply` fails, as when the index changed right then; failures to
    /// read and write.
    pub fn write_plan(&self, plan: &EditPlan) -> Result<Applied> {
        let path = plan.path.as_bstr();
        let index = self.index_entry(path)?.map(|(id, _)| id);
        if index != plan.index {
            return Err(Error::Refused(format!(
                "can't {}: what's staged of it changed since; look again",
                plan.edit.verb()
            )));
        }
        let since = || Error::Refused(Cant::Since.says(plan.edit));
        let same = |was: Option<&Vec<u8>>| {
            let now = self.on_disk_bytes(path);
            now.is_ok_and(|now| now.as_ref() == was)
        };
        // What it has after, if that's what was meant.
        let index = match &plan.writes {
            Writes::Index { patch, now } => {
                git_apply(self.workdir().ok_or(Error::NoWorktree)?, patch)?;
                let entry = self.index_entry(path)?;
                let after = entry.map(|(id, mode)| self.blob(Side::Object { id, mode }));
                let after = after.transpose()?.map(|(text, _)| text);
                (after == *now).then(|| entry.map(|(id, _)| id))
            }
            Writes::File {
                was,
                bytes,
                executable,
            } => {
                let full = self.worktree_folder(path)?;
                let access = match std::fs::symlink_metadata(&full) {
                    Ok(meta) => Access::As(meta.permissions()),
                    Err(_) => Access::New {
                        executable: *executable,
                    },
                };
                let written = worktree::replace_if(&full, bytes, access, || same(was.as_ref()));
                if !written.map_err(|source| Error::Io { path: full, source })? {
                    return Err(since());
                }
                Some(plan.index)
            }
            Writes::Nothing { was } => {
                if !same(Some(was)) {
                    return Err(since());
                }
                let full = self.worktree_path(path)?;
                std::fs::remove_file(&full).map_err(|source| Error::Io { path: full, source })?;
                None
            }
        };
        let mut staged = self.staged.lock();
        staged.remove(&plan.path);
        if let Some(index) = index {
            let last = Last {
                index,
                had: plan.had.clone(),
                back: plan.back.clone(),
            };
            staged.insert(plan.path.clone(), last);
        }
        Ok(plan.applied)
    }

    /// The deletion of the untracked file of `shown`, unless it's `staged` by
    /// now: the index then has its only other copy.
    fn plan_delete(&self, shown: &FileDiff, picked: &Picked, staged: bool) -> Result<EditPlan> {
        if staged {
            return Err(Error::Refused(
                "can't discard: the file was staged since it was shown; look again".to_owned(),
            ));
        }
        let path = shown.change.path.as_bstr();
        let was = self.on_disk_bytes(path)?;
        let was = was.ok_or_else(|| Error::Refused(Cant::Since.says(Edit::Discard)))?;
        // Shown as it is, it needn't be what git would write.
        if was != shown.new.bytes() && self.all_stored(path, &was)? != shown.new {
            return Err(Error::Refused(Cant::Since.says(Edit::Discard)));
        }
        Ok(EditPlan {
            applied: Applied {
                lines: picked.changed(shown),
                deleted: true,
                at: (!shown.new.is_empty()).then(|| (1, shown.new.len())),
                likely: false,
            },
            path: path.to_owned(),
            edit: Edit::Discard,
            index: None,
            writes: Writes::Nothing { was },
            had: None,
            back: None,
        })
    }

    /// The bytes of the working-tree file at `path`, `None` when it isn't
    /// there.
    fn on_disk_bytes(&self, path: &BStr) -> Result<Option<Vec<u8>>> {
        let read = self.worktree_path(path).and_then(|full| {
            let io = |source| Error::Io {
                path: full.clone(),
                source,
            };
            // Renaming over a link would replace it with a file of its
            // target's text.
            if !std::fs::symlink_metadata(&full).map_err(io)?.is_file() {
                return Err(Error::Refused(
                    "can't discard: it isn't a regular file any more".to_owned(),
                ));
            }
            std::fs::read(&full).map_err(io)
        });
        match read {
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
            read => read.map(Some),
        }
    }

    /// What git stores for `raw`, the bytes on disk of the file at `path`,
    /// where nothing of them is lost: what a filter drops, or the line endings
    /// of a file that has both, are nowhere else.
    fn all_stored(&self, path: &BStr, raw: &[u8]) -> Result<Text> {
        let mut stored = raw.to_vec();
        if let Some(why) = self.to_git(path, &mut stored) {
            return Err(Error::Refused(format!("can't discard: {why}")));
        }
        if stored != raw && self.as_on_disk(path, &stored)? != raw {
            return Err(Error::Refused(
                "can't discard: git wouldn't write this file as it is on disk, with a filter or \
                 its line endings; edit it directly"
                    .to_owned(),
            ));
        }
        Ok(Text::new(stored))
    }

    /// The bytes to write for `now`, what's left of the file at `path` as git
    /// stores it: as git would write them, or as they are where the file, `was`
    /// on disk, is as git stores it and not as git would write it.
    fn discarded(&self, path: &BStr, now: &Text, was: Option<(&[u8], &Text)>) -> Result<Vec<u8>> {
        let as_stored = match was {
            Some((raw, stored)) if raw == stored.bytes() => self.as_on_disk(path, raw)? != raw,
            _ => false,
        };
        let bytes = if as_stored {
            now.bytes().to_vec()
        } else {
            self.as_on_disk(path, now.bytes())?
        };
        let mut stored = bytes.clone();
        if self.to_git(path, &mut stored).is_some() || stored != now.bytes() {
            return Err(Error::Refused(
                "can't discard: git's filter doesn't give back what it stored; edit it directly"
                    .to_owned(),
            ));
        }
        Ok(bytes)
    }

    /// What git writes on disk for `stored` of the file at `path`.
    fn as_on_disk(&self, path: &BStr, stored: &[u8]) -> Result<Vec<u8>> {
        let back = self.converting(|to_git| to_git.back(path, stored));
        let back = back.unwrap_or_else(|| Err("git's conversion couldn't be set up".to_owned()));
        back.map_err(|why| Error::Refused(format!("can't discard: {why}")))
    }

    /// [`Self::worktree_path`] of a file to write, the folders to it made
    /// where they're gone.
    fn worktree_folder(&self, path: &BStr) -> Result<PathBuf> {
        let mut full = self.workdir().ok_or(Error::NoWorktree)?.to_owned();
        let folders = path.rfind_byte(b'/').map_or(&b""[..], |at| &path[..at]);
        for folder in folders.split(|&b| b == b'/').filter(|of| !of.is_empty()) {
            full.push(std::ffi::OsStr::from_bytes(folder));
            // Not through a link, which may lead out of the working tree.
            if std::fs::symlink_metadata(&full).is_ok_and(|meta| !meta.is_dir()) {
                break;
            }
            match std::fs::create_dir(&full) {
                Err(source) if source.kind() != ErrorKind::AlreadyExists => {
                    return Err(Error::Io { path: full, source });
                }
                _ => {}
            }
        }
        self.worktree_path(path)
    }

    /// The stage-0 index entry's blob and mode at `path`, `None` without one.
    fn index_entry(&self, path: &BStr) -> Result<Option<(ObjectId, Mode)>> {
        let index = self.load_index()?;
        let entries = index.entries();
        let first = entries.partition_point(|e| e.path(&index) < path);
        let mut found = None;
        for e in entries[first..]
            .iter()
            .take_while(|e| e.path(&index) == path)
        {
            if e.stage_raw() != 0 {
                return Err(Error::Refused(
                    "this file has a conflict in the index; resolve it first".to_owned(),
                ));
            }
            found = Some((e.id, Mode::from_index(e.mode).unwrap_or(Mode::File)));
        }
        Ok(found)
    }

    /// The working-tree file at `path` as git would store it, `None` when
    /// it isn't there.
    fn worktree_version(&self, path: &BStr, mode: Mode) -> Result<Version> {
        match self.load(path, &Side::Worktree { mode, id: None }) {
            Ok(bytes) => Ok(Some((Text::new(bytes), mode))),
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn blob(&self, side: Side) -> Result<(Text, Mode)> {
        let bytes = self.load(BStr::new(""), &side)?;
        Ok((Text::new(bytes), side.mode()))
    }
}

/// The content of `version`; empty where the file isn't.
fn text(version: &Version) -> &Text {
    static EMPTY: std::sync::LazyLock<Text> = std::sync::LazyLock::new(Text::default);
    version.as_ref().map_or(&EMPTY, |(t, _)| t)
}

/// What changes from `was` to `now`, with every line that doesn't around it.
fn whole(was: &Text, now: &Text) -> Vec<Hunk> {
    let options = Options {
        context: usize::MAX / 4,
        whitespace: Whitespace::Exact,
    };
    diff::hunks_without_emphasis(was, now, &options)
}

/// What `hunks`, which change `was`, do.
fn applied(was: &Text, hunks: &[Hunk]) -> Applied {
    let mut on = Vec::new();
    let mut gone = None;
    for line in hunks.iter().flat_map(|hunk| &hunk.lines) {
        let here = (line.old + 1).min(was.len().max(1));
        match line.kind {
            LineKind::Context => gone = None,
            LineKind::Removed => {
                gone = Some(here);
                on.push(here);
            }
            // In place of those that go, or before the line there.
            LineKind::Added => on.push(gone.unwrap_or(here)),
        }
    }
    Applied {
        lines: on.len(),
        deleted: false,
        at: on.first().copied().zip(on.last().copied()),
        likely: false,
    }
}

/// The patch that takes the file at `path` from `old` to `new`, `hunks` of
/// the whole of it: git puts one with less around it where that fits, which
/// is another place once the file is another.
fn build(path: &BStr, old: &Version, new: &Version, hunks: &[Hunk]) -> Vec<u8> {
    let (a, b) = (text(old), text(new));
    let mut out = file_header(path, old, new);
    for hunk in hunks {
        let header = |start: usize, len: usize| if len == 0 { start } else { start + 1 };
        out.extend_from_slice(
            format!(
                "@@ -{},{} +{},{} @@\n",
                header(hunk.old_start, hunk.old_len),
                hunk.old_len,
                header(hunk.new_start, hunk.new_len),
                hunk.new_len
            )
            .as_bytes(),
        );
        for line in &hunk.lines {
            let (sign, text) = match line.kind {
                LineKind::Context => (b' ', a.line(line.old)),
                LineKind::Removed => (b'-', a.line(line.old)),
                LineKind::Added => (b'+', b.line(line.new)),
            };
            out.push(sign);
            out.extend_from_slice(text);
            if !text.ends_with(b"\n") {
                out.extend_from_slice(b"\n\\ No newline at end of file\n");
            }
        }
    }
    out
}

/// The patch's file header for `path`, from `old` to `new`.
fn file_header(path: &BStr, old: &Version, new: &Version) -> Vec<u8> {
    let (created, deleted) = (old.is_none(), new.is_none());
    let name = |prefix: &str, absent: bool| {
        if absent {
            return "/dev/null".to_owned();
        }
        let mut full = prefix.as_bytes().to_vec();
        full.extend_from_slice(path);
        quote(full.as_bstr())
    };
    let octal = |v: &Version| match v {
        Some((_, Mode::Executable)) => "100755",
        _ => "100644",
    };
    let mut out = format!("diff --git {} {}\n", name("a/", false), name("b/", false));
    if created {
        let _ = writeln!(out, "new file mode {}", octal(new));
    } else if deleted {
        let _ = writeln!(out, "deleted file mode {}", octal(old));
    }
    let _ = writeln!(
        out,
        "--- {}\n+++ {}",
        name("a/", created),
        name("b/", deleted)
    );
    out.into_bytes()
}

/// A name as git writes it in a patch: in double quotes with C escapes
/// when it has a byte git would quote, or a space, which `git apply`
/// otherwise reads as the end of a name.
fn quote(path: &BStr) -> String {
    let plain = path
        .iter()
        .all(|&b| b.is_ascii_graphic() && b != b'"' && b != b'\\');
    if plain {
        return path.to_str_lossy().into_owned();
    }
    let mut out = String::from("\"");
    for &b in path.iter() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b' '..=b'~' => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out.push('"');
    out
}

/// Runs `git apply` on `patch` on the index of the working tree at `root`.
fn git_apply(root: &std::path::Path, patch: &[u8]) -> Result<()> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .args(["-c", "apply.ignoreWhitespace=no"])
        .args(["apply", "--whitespace=nowarn", "--cached"]);
    let failed = |e: std::io::Error| Error::Apply(format!("couldn't run git: {e}"));
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(patch).map_err(failed)?;
    }
    let out = child.wait_with_output().map_err(failed)?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let first = said
        .lines()
        .find(|l| l.starts_with("error:"))
        .or_else(|| said.lines().next())
        .unwrap_or("it failed");
    Err(Error::Apply(first.trim_start_matches("error: ").to_owned()))
}

#[cfg(test)]
mod tests;
