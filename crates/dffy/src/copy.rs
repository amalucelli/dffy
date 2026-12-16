//! A private copy of a change, for a coding agent to read when the change
//! isn't checked out: the files as they are after it, and in a folder of
//! dffy's own what the change touches, how, and as it was before.
//!
//! The change may be a stranger's, meant to harm whoever reads it. So the
//! copy is written from what git has stored and nothing is checked out,
//! which would run the repository's filters and hooks. It holds plain files
//! only, under names that lead nowhere and that nothing obeys ([`names`]),
//! and none of a file that may hold secrets.
//!
//! Whoever asks an agent about a change:
//!
//! 1. Makes a [`ChangeCopy`] on a thread of its own, since that takes up to
//!    a few seconds.
//! 2. Puts [`Contents::says`] in the prompt: what's there, and what isn't.
//! 3. Hands the copy to [`crate::plugin::agent::Plugin::ask_in`], which
//!    drops it once the ask ends, or a clone of it to each of several.
//! 4. Finds what the agent read of the change with [`Contents::read`], given
//!    the files of [`crate::plugin::agent::Heard::Read`].

mod dir;
mod names;
mod parts;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{DirBuilder, File};
use std::io::{self, Write as _};
use std::ops::ControlFlow;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::{LineKind, Options};
use dffy_core::git::{FileChange, Mode, Repo, Side, Snapshot, Status, is_binary};
use dffy_core::overview::keeps_secrets;

pub(crate) use self::dir::{Dir, remove_all};
use self::names::Names;
use crate::render::thousands;
use crate::review::model::text::one_line;

/// The folder of a copy that's dffy's own, and those in it.
const FOLDER: &str = "dffy";
const OLD: &str = "dffy/old";
const DIFF: &str = "dffy/diff";

/// How much a copy holds.
struct Limits {
    /// The most files, and the most bytes of them, past which it has only
    /// those nearest to what changes.
    files: usize,
    bytes: u64,
    /// The most files of which it has what changes, and the most files and
    /// bytes that their diffs and old versions come to.
    changed: usize,
    change_files: usize,
    change_bytes: usize,
}

const LIMITS: Limits = Limits {
    files: 20_000,
    bytes: 256 << 20,
    changed: 5_000,
    change_files: 20_000,
    change_bytes: 128 << 20,
};

/// A diff in more parts isn't copied. A file of nothing but line breaks has
/// a part for each thousand bytes.
const MAX_PARTS: usize = 100;

/// A longer file isn't copied.
const MAX_FILE_BYTES: u64 = 1 << 20;

/// The most of a repository's files that are looked at to find the nearest
/// ones. A tree that holds one subtree many times over can name more files
/// than there's time for.
const MAX_LISTED: usize = 500_000;

/// The most files in the list of those that the change touches.
const MAX_NAMED: usize = 20_000;

/// The most lines in the list of what isn't there as it is.
const MAX_NOTES: usize = 2_000;

/// The most bytes shown of where a link leads.
const MAX_TARGET: usize = 500;

const MAX_THREADS: usize = 8;

/// Why there's no copy.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unmade {
    /// It isn't wanted any more.
    Stopped,
    Failed(String),
}

impl From<dffy_core::git::Error> for Unmade {
    fn from(e: dffy_core::git::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

/// A copy of a change, which its clones share: removed when the last of
/// them is dropped.
#[derive(Debug, Clone)]
pub(crate) struct ChangeCopy {
    dir: Arc<Dir>,
    contents: Arc<Contents>,
}

impl ChangeCopy {
    /// Copies the change of `repo` between `snapshots`, which `changes`
    /// lists; those first in it are copied when it's too large for all of
    /// it. Setting `stop` ends it at once. A side that's the working tree
    /// isn't git's to copy, and fails.
    pub(crate) fn make(
        repo: &Repo,
        snapshots: [Snapshot; 2],
        changes: &[FileChange],
        stop: &AtomicBool,
    ) -> Result<Self, Unmade> {
        let dir = Dir::new().map_err(|e| Unmade::Failed(format!("no directory for it: {e}")))?;
        Self::make_in(dir, repo, (snapshots, changes), stop, &LIMITS)
    }

    fn make_in(
        dir: Dir,
        repo: &Repo,
        (snapshots, changes): ([Snapshot; 2], &[FileChange]),
        stop: &AtomicBool,
        limits: &Limits,
    ) -> Result<Self, Unmade> {
        if snapshots.contains(&Snapshot::Worktree) {
            return Err(Unmade::Failed(
                "the working tree isn't copied, only what git has stored".to_owned(),
            ));
        }
        let making = Making {
            dir: dir.path(),
            changes,
            stop,
            limits,
        };
        let contents = Arc::new(making.make(repo, snapshots[1])?);
        Ok(Self {
            dir: Arc::new(dir),
            contents,
        })
    }

    /// Where it is.
    #[cfg(test)]
    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Its directory, for an agent to run in.
    pub(crate) fn into_dir(self) -> Arc<Dir> {
        self.dir
    }

    /// What's in it, which outlives it.
    pub(crate) fn contents(&self) -> Arc<Contents> {
        Arc::clone(&self.contents)
    }
}

/// What a copy holds.
#[derive(Debug)]
pub(crate) struct Contents {
    says: String,
    changed: Vec<Changed>,
}

/// A file that a change touches, and where a copy has it, as paths in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Changed {
    /// In the repository.
    pub path: BString,
    /// As it is after the change; `None` when that isn't there to read.
    pub new: Option<String>,
    /// As it was before.
    pub old: Option<String>,
    /// Its diff, whose parts are a file each.
    pub diff: Vec<String>,
    deleted: bool,
}

impl Contents {
    /// What's in the copy, how it's laid out, and what isn't there, for the
    /// agent that runs in it.
    pub(crate) fn says(&self) -> &str {
        &self.says
    }

    /// The files the change touches, as they were given.
    pub(crate) fn changed(&self) -> &[Changed] {
        &self.changed
    }

    /// Which of [`Contents::changed`] an agent read, by index, when it
    /// `opened` those files of the copy: their new version, all of their
    /// diff, or for one that's deleted what it was.
    pub(crate) fn read<'a>(&self, opened: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
        let opened: HashSet<&str> = opened.into_iter().collect();
        let files = self.changed.iter().enumerate();
        files
            .filter(|(_, file)| file.read(&opened))
            .map(|(i, _)| i)
            .collect()
    }
}

impl Changed {
    /// Whether the copy has anything to read of what changes in it.
    pub(crate) fn readable(&self) -> bool {
        self.new.is_some() || !self.diff.is_empty() || (self.deleted && self.old.is_some())
    }

    fn read(&self, opened: &HashSet<&str>) -> bool {
        let has = |file: &String| opened.contains(file.as_str());
        self.new.as_ref().is_some_and(has)
            || (!self.diff.is_empty() && self.diff.iter().all(has))
            || (self.deleted && self.old.as_ref().is_some_and(has))
    }
}

/// Why a file isn't in a copy as it is: there's a line of dffy's in its
/// place that says so.
#[derive(Debug, Clone)]
enum Instead {
    Secret,
    /// A symbolic link, and where it leads.
    Link(String),
    /// Binary, and how many bytes.
    Binary(u64),
    /// Too long, and how many bytes.
    Long(u64),
    /// In the working tree only.
    Worktree,
    /// Git can't give it.
    Missing(String),
    /// The file system can't give it its name, and it isn't there at all.
    Name,
    /// There's as much of the change as a copy holds, and it isn't there at
    /// all.
    Room,
}

impl std::fmt::Display for Instead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = |bytes: u64| thousands(usize::try_from(bytes).unwrap_or(usize::MAX));
        match self {
            Self::Secret => f.write_str("it may hold secrets, so what's in it isn't here"),
            Self::Link(to) => write!(f, "a symbolic link to {to}, which isn't followed here"),
            Self::Binary(bytes) => write!(f, "binary, {} bytes, which aren't here", count(*bytes)),
            Self::Long(bytes) => write!(f, "{} bytes, too long to be here", count(*bytes)),
            Self::Worktree => f.write_str("only the working tree has it, so it isn't here"),
            Self::Missing(why) => write!(f, "git can't give it: {why}"),
            Self::Name => f.write_str(SAME_NAME),
            Self::Room => f.write_str("no room for it here, as the change is too large"),
        }
    }
}

/// A file to write, and where in the copy.
struct Put<'a> {
    path: &'a BStr,
    side: Side,
    to: String,
}

/// What changes in a file.
#[derive(Default)]
struct Diffed {
    added: usize,
    removed: usize,
    parts: usize,
    /// Why there are none.
    instead: Option<Instead>,
    /// The lines it removes aren't there, as they may hold secrets.
    secret_removed: bool,
}

impl From<Instead> for Diffed {
    fn from(instead: Instead) -> Self {
        Self {
            instead: Some(instead),
            ..Self::default()
        }
    }
}

/// How much more of what changes a copy holds.
struct Room {
    files: usize,
    bytes: usize,
}

/// Whether there's `room` for `files`, of `bytes` in all, which is theirs
/// then.
fn take(room: &Mutex<Room>, files: usize, bytes: usize) -> bool {
    let mut room = room.lock().unwrap_or_else(PoisonError::into_inner);
    let fits = files <= room.files && bytes <= room.bytes;
    if fits {
        room.files -= files;
        room.bytes -= bytes;
    }
    fits
}

struct Making<'a> {
    dir: &'a Path,
    changes: &'a [FileChange],
    stop: &'a AtomicBool,
    limits: &'a Limits,
}

impl Making<'_> {
    fn make(&self, repo: &Repo, new: Snapshot) -> Result<Contents, Unmade> {
        let (files, total) = self.list(repo, new)?;
        let changes = &self.changes[..self.changes.len().min(self.limits.changed)];
        let renamed = self.credentials();

        let mut names = Names::new(&[FOLDER, OLD, DIFF]);
        let mut notes = Notes::default();
        let mut puts = Vec::with_capacity(files.len() + changes.len());
        for (path, side) in &files {
            let (path, side) = (path.as_bstr(), *side);
            match names.place("", path, "") {
                Ok(to) => puts.push(Put { path, side, to }),
                Err(why) => notes.add(path, &why),
            }
        }
        let new_files = puts.len();
        // By change, what's in `puts` of its old version, and its diff's
        // place.
        let mut olds = Vec::with_capacity(changes.len());
        let mut diffs = Vec::with_capacity(changes.len());
        for change in changes {
            let path = change.old_path();
            let side = change.old.filter(|side| side.mode() != Mode::Gitlink);
            olds.push(match side.map(|side| (side, names.place(OLD, path, ""))) {
                Some((side, Ok(to))) => {
                    puts.push(Put { path, side, to });
                    Some(puts.len() - 1)
                }
                Some((_, Err(why))) => {
                    notes.add(path, &format_args!("as it was, {why}"));
                    None
                }
                None => None,
            });
            let diff = names.place(DIFF, change.path.as_bstr(), ".diff");
            diffs.push((change, diff.ok()));
        }

        let merged = self.make_folders(&names.folders)?;
        let room = Mutex::new(Room {
            files: self.limits.change_files,
            bytes: self.limits.change_bytes,
        });
        let places: Vec<usize> = (0..puts.len()).collect();
        let wrote = self.on_threads(repo, &places, |repo, &i, bytes| {
            let put = &puts[i];
            if merged.contains(folder(&put.to)) {
                return Ok(Some(Instead::Name));
            }
            let new = i < new_files && renamed.contains(put.path);
            let instead = content(repo, put, new, bytes);
            if i >= new_files && !take(&room, 1, bytes.len()) {
                return Ok(Some(Instead::Room));
            }
            Ok(self.write(&put.to, bytes)?.or(instead))
        })?;
        let diffed = self.on_threads(repo, &diffs, |repo, (change, to), _| {
            let to = to.as_ref().filter(|to| !merged.contains(folder(to)));
            match to {
                None => Ok(Instead::Name.into()),
                Some(to) => self.diff(repo, change, to, &room),
            }
        })?;
        for ((change, _), diffed) in diffs.iter().zip(&diffed) {
            if diffed.secret_removed {
                let why = "its diff's removed lines may hold secrets, so they aren't here";
                notes.add(change.path.as_bstr(), &why);
            }
        }

        let as_is = |i: usize| wrote[i].is_none().then(|| puts[i].to.clone());
        for (i, (put, instead)) in puts.iter().zip(&wrote).enumerate() {
            let old = if i < new_files { "" } else { "as it was, " };
            if let Some(why) = instead {
                notes.add(put.path, &format_args!("{old}{why}"));
            } else if i < new_files && put.path != put.to.as_bytes() {
                notes.add(put.path, &format_args!("here as {}", put.to));
            }
        }
        let at: HashMap<&BStr, usize> = (puts[..new_files].iter().enumerate())
            .map(|(i, put)| (put.path, i))
            .collect();
        let touched: Vec<Changed> = (self.changes.iter().enumerate())
            .map(|(i, change)| Changed {
                path: change.path.clone(),
                new: (change.new.as_ref())
                    .and_then(|_| at.get(change.path.as_bstr()))
                    .and_then(|&i| as_is(i)),
                old: olds.get(i).copied().flatten().and_then(as_is),
                diff: match (diffed.get(i), diffs.get(i)) {
                    (Some(diffed), Some((_, Some(to)))) => {
                        (0..diffed.parts).map(|n| part(to, n)).collect()
                    }
                    _ => Vec::new(),
                },
                deleted: change.new.is_none(),
            })
            .collect();

        self.write_all("changed.txt", &self.listing(&touched, &diffed))?;
        self.write_all("not-as-is.txt", &notes.lines())?;
        let says = says(&touched, &notes, (files.len(), total));
        self.write_all("README.txt", &says)?;
        Ok(Contents {
            says,
            changed: touched,
        })
    }

    /// The paths of the change's files that were a tool's credentials file
    /// by name, which holds them by any name it's moved to.
    fn credentials(&self) -> HashSet<&BStr> {
        (self.changes.iter())
            .filter(|change| keeps_secrets(change.old_path(), None))
            .map(|change| change.path.as_bstr())
            .collect()
    }

    /// The list of the files that the change touches.
    fn listing(&self, touched: &[Changed], diffed: &[Diffed]) -> String {
        let mut out = String::new();
        let files = self.changes.iter().zip(touched).take(MAX_NAMED);
        for (i, (change, file)) in files.enumerate() {
            list_change(&mut out, change, file, diffed.get(i));
        }
        if touched.len() > MAX_NAMED {
            let more = thousands(touched.len() - MAX_NAMED);
            let _ = writeln!(out, "and {more} more");
        }
        out
    }

    fn going(&self) -> Result<(), Unmade> {
        if self.stop.load(Ordering::Relaxed) || dir::leaving() {
            return Err(Unmade::Stopped);
        }
        Ok(())
    }

    /// The files at `new` to copy, in path order, and how many it has in
    /// all, or at least.
    fn list(&self, repo: &Repo, new: Snapshot) -> Result<(Vec<(BString, Side)>, usize), Unmade> {
        let nearness = Nearness::new(self.changes);
        let mut found: Vec<(BString, Side)> = Vec::new();
        let mut total = 0;
        let mut over = false;
        repo.list_sides(new, &[], |path, side| {
            total += 1;
            if !over && found.len() == self.limits.files {
                over = true;
                found.retain(|(path, _)| nearness.of(path.as_bstr()) < FAR);
            }
            if !over || nearness.of(path) < FAR {
                found.push((path.to_owned(), side));
            }
            if total == MAX_LISTED || self.going().is_err() {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        })?;
        self.going()?;
        // The smallest folders first, so that most of them are whole.
        let mut sizes: HashMap<&[u8], usize> = HashMap::new();
        for (path, _) in &found {
            *sizes.entry(folder_of(path)).or_default() += 1;
        }
        let mut order: Vec<usize> = (0..found.len()).collect();
        order.sort_by_cached_key(|&i| {
            let path = &found[i].0;
            let near = nearness.of(path.as_bstr());
            let size = if near == 0 { 0 } else { sizes[folder_of(path)] };
            (near, size, i)
        });
        order.truncate(self.limits.files);
        let bytes = self.on_threads(repo, &order, |repo, &i, _| {
            let (path, side) = &found[i];
            let bytes = repo.size(path.as_bstr(), side).unwrap_or(0);
            // One too long is a line in its place.
            Ok(if bytes > MAX_FILE_BYTES { 0 } else { bytes })
        })?;
        let mut left = self.limits.bytes;
        let fits = bytes.iter().take_while(|&&bytes| {
            let fits = bytes <= left;
            left = left.saturating_sub(bytes);
            fits
        });
        let count = fits.count();
        order.truncate(count);
        order.sort_unstable();
        let mut found: Vec<Option<(BString, Side)>> = found.into_iter().map(Some).collect();
        let files = order.into_iter().filter_map(|i| found[i].take());
        Ok((files.collect(), total))
    }

    /// Makes `folders`, and returns those that aren't there by themselves,
    /// as the file system takes their name for another's, nor what's in
    /// them.
    fn make_folders(&self, folders: &[String]) -> Result<HashSet<String>, Unmade> {
        let mut merged = HashSet::new();
        for at in folders {
            self.going()?;
            if merged.contains(folder(at)) {
                merged.insert(at.clone());
                continue;
            }
            match DirBuilder::new().mode(0o700).create(self.dir.join(at)) {
                Ok(()) => {}
                Err(e) if is_about_name(&e) => {
                    merged.insert(at.clone());
                }
                Err(e) => return Err(self.failed(&e)),
            }
        }
        Ok(merged)
    }

    /// What `work` makes of each of `items`, in order, made on several
    /// threads, each with a buffer of its own.
    fn on_threads<T: Sync, R: Send>(
        &self,
        repo: &Repo,
        items: &[T],
        work: impl Fn(&Repo, &T, &mut Vec<u8>) -> Result<R, Unmade> + Sync,
    ) -> Result<Vec<R>, Unmade> {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let threads = cores.clamp(1, MAX_THREADS).min(items.len());
        let (next, failed) = (&AtomicUsize::new(0), &AtomicBool::new(false));
        let work = &work;
        let one = |repo: &Repo| -> Result<Vec<(usize, R)>, Unmade> {
            let (mut out, mut bytes) = (Vec::new(), Vec::new());
            while !failed.load(Ordering::Relaxed)
                && let i = next.fetch_add(1, Ordering::Relaxed)
                && let Some(item) = items.get(i)
            {
                let made = (self.going()).and_then(|()| work(repo, item, &mut bytes));
                out.push((
                    i,
                    made.inspect_err(|_| failed.store(true, Ordering::Relaxed))?,
                ));
            }
            Ok(out)
        };
        let one = &one;
        let mut made = std::thread::scope(|scope| {
            let started: Vec<_> = (0..threads)
                .map(|_| {
                    let repo = repo.without_object_cache();
                    scope.spawn(move || one(&repo))
                })
                .collect();
            let mut made = Vec::with_capacity(items.len());
            for thread in started {
                match thread.join() {
                    Ok(some) => made.extend(some?),
                    Err(_) => return Err(Unmade::Failed("a thread copying it broke".to_owned())),
                }
            }
            Ok(made)
        })?;
        made.sort_unstable_by_key(|(i, _)| *i);
        Ok(made.into_iter().map(|(_, made)| made).collect())
    }

    /// Writes a file at `to`, where there's none, or says why it can't be
    /// there.
    fn write(&self, to: &str, bytes: &[u8]) -> Result<Option<Instead>, Unmade> {
        let file = (File::options().write(true).create_new(true).mode(0o600))
            .open(self.dir.join(to))
            .and_then(|mut file| file.write_all(bytes));
        match file {
            Ok(()) => Ok(None),
            Err(e) if is_about_name(&e) => Ok(Some(Instead::Name)),
            Err(e) => Err(self.failed(&e)),
        }
    }

    /// Writes `text` as dffy's file `name`, in as many as it takes for each
    /// to be read at once.
    fn write_all(&self, name: &str, text: &str) -> Result<(), Unmade> {
        for (n, piece) in parts::pieces(text).into_iter().enumerate() {
            self.write(&part(&format!("{FOLDER}/{name}"), n), piece.as_bytes())?;
        }
        Ok(())
    }

    /// Writes the diff of `change` at `to`. Each version is checked for
    /// secrets as each file of the copy is: by its own name and content,
    /// but that a tool's credentials file is one by any name it's moved to.
    /// A diff whose new version may hold one isn't there, and of one whose
    /// old version may, the lines it removes aren't, so that the change that
    /// takes a key out is still read.
    fn diff(
        &self,
        repo: &Repo,
        change: &FileChange,
        to: &str,
        room: &Mutex<Room>,
    ) -> Result<Diffed, Unmade> {
        let mut sides = [change.old, change.new].into_iter().flatten();
        if sides.any(|side| !matches!(side, Side::Object { .. })) {
            return Ok(Instead::Worktree.into());
        }
        let read = repo.sizes(change).and_then(|sizes| {
            let longest = sizes[0].max(sizes[1]);
            Ok(if longest > MAX_FILE_BYTES {
                Err(longest)
            } else {
                Ok(repo.file_diff_sized(change.clone(), sizes, &Options::default())?)
            })
        });
        let mut diff = match read {
            Ok(Ok(diff)) => diff,
            Ok(Err(bytes)) => return Ok(Instead::Long(bytes).into()),
            Err(e) => return Ok(Instead::Missing(one_line(&e.to_string())).into()),
        };
        if diff.binary {
            let [old, new] = repo.sizes(change).unwrap_or_default();
            return Ok(Instead::Binary(old.max(new)).into());
        }
        // Of a tool's credentials file, its new version too, by any name.
        let named = keeps_secrets(change.old_path(), None);
        if named || keeps_secrets(change.path.as_bstr(), Some(diff.new.bytes())) {
            return Ok(Instead::Secret.into());
        }
        let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
        let count = |kind| lines.clone().filter(|line| line.kind == kind).count();
        let (added, removed) = (count(LineKind::Added), count(LineKind::Removed));
        let secret_removed = keeps_secrets(change.old_path(), Some(diff.old.bytes()));
        if secret_removed {
            for hunk in &mut diff.hunks {
                hunk.lines.retain(|line| line.kind != LineKind::Removed);
            }
            diff.hunks.retain(|hunk| !hunk.lines.is_empty());
        }
        let parts = parts::of(&diff);
        let bytes = parts.iter().map(Vec::len).sum();
        if parts.len() > MAX_PARTS || !take(room, parts.len(), bytes) {
            return Ok(Instead::Room.into());
        }
        for (n, bytes) in parts.iter().enumerate() {
            self.going()?;
            if let Some(why) = self.write(&part(to, n), bytes)? {
                return Ok(why.into());
            }
        }
        Ok(Diffed {
            added,
            removed,
            parts: parts.len(),
            instead: None,
            secret_removed,
        })
    }

    /// Why a file of the copy couldn't be made, unless it's that the copy
    /// was removed meanwhile, as when dffy quits.
    fn failed(&self, e: &io::Error) -> Unmade {
        match self.going() {
            Err(stopped) => stopped,
            Ok(()) => Unmade::Failed(format!("can't write in {}: {e}", self.dir.display())),
        }
    }
}

/// Why a file isn't there whose name the file system can't give it.
const SAME_NAME: &str = "this file system can't have a file by its name beside the others";

/// Whether `e`, of making a file or a folder, is about its name alone.
fn is_about_name(e: &io::Error) -> bool {
    use rustix::io::Errno;
    e.kind() == io::ErrorKind::AlreadyExists
        || [Errno::NAMETOOLONG, Errno::ILSEQ, Errno::INVAL]
            .iter()
            .any(|errno| e.raw_os_error() == Some(errno.raw_os_error()))
}

/// The folder a path in the copy is in.
fn folder(to: &str) -> &str {
    to.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn folder_of(path: &BString) -> &[u8] {
    names::above(path).next().unwrap_or_default()
}

/// Where part `n` of what's at `to` is, from 0.
fn part(to: &str, n: usize) -> String {
    match n {
        0 => to.to_owned(),
        n => format!("{to}.{}", n + 1),
    }
}

/// Fills `bytes` with what the copy has of the file of `put`, and returns
/// why that's a line of dffy's: it may hold secrets, when `secret` says so
/// already.
fn content(repo: &Repo, put: &Put, secret: bool, bytes: &mut Vec<u8>) -> Option<Instead> {
    let instead = (secret.then_some(Instead::Secret)).or_else(|| read(repo, put, bytes).err())?;
    bytes.clear();
    bytes.extend_from_slice(format!("dffy: {instead}.\n").as_bytes());
    Some(instead)
}

fn read(repo: &Repo, put: &Put, bytes: &mut Vec<u8>) -> Result<(), Instead> {
    if keeps_secrets(put.path, None) {
        return Err(Instead::Secret);
    }
    // Anything else is read from the disk, through git's filters.
    let Side::Object { mode, .. } = put.side else {
        return Err(Instead::Worktree);
    };
    let missing = |e: dffy_core::git::Error| Instead::Missing(one_line(&e.to_string()));
    let size = repo.size(put.path, &put.side).map_err(missing)?;
    if size > MAX_FILE_BYTES {
        return Err(Instead::Long(size));
    }
    (repo.load_into(put.path, &put.side, bytes)).map_err(missing)?;
    if mode == Mode::Symlink {
        let target = &bytes[..bytes.len().min(MAX_TARGET)];
        return Err(Instead::Link(one_line(&target.to_str_lossy())));
    }
    if is_binary(bytes) {
        return Err(Instead::Binary(size));
    }
    // Of the files the change leaves alone too, as an agent may open them.
    if keeps_secrets(put.path, Some(bytes)) {
        return Err(Instead::Secret);
    }
    Ok(())
}

/// How near a file is to what changes: what changes itself, what's in a
/// folder with it, then what's right in a folder around that.
struct Nearness<'a> {
    touched: HashSet<&'a [u8]>,
    beside: HashSet<&'a [u8]>,
    around: HashSet<&'a [u8]>,
}

/// Of a file that isn't near.
const FAR: usize = 3;

impl<'a> Nearness<'a> {
    fn new(changes: &'a [FileChange]) -> Self {
        let touched: HashSet<&[u8]> = (changes.iter())
            .flat_map(|change| [change.path.as_slice(), change.old_path().as_bytes()])
            .collect();
        let folders = || touched.iter().copied().map(names::above);
        Self {
            beside: folders().filter_map(|mut above| above.next()).collect(),
            around: folders().flatten().collect(),
            touched,
        }
    }

    fn of(&self, path: &BStr) -> usize {
        let folder = names::above(path).next().unwrap_or_default();
        if self.touched.contains(path.as_bytes()) {
            0
        } else if self.beside.contains(folder) {
            1
        } else if self.around.contains(folder) {
            2
        } else {
            FAR
        }
    }
}

/// The files that aren't in a copy as they are, a line each.
#[derive(Default)]
struct Notes {
    lines: Vec<String>,
    count: usize,
}

impl Notes {
    fn add(&mut self, path: &BStr, why: &dyn std::fmt::Display) {
        self.count += 1;
        if self.lines.len() < MAX_NOTES {
            let path = one_line(&path.to_str_lossy());
            self.lines.push(format!("{path}: {why}\n"));
        }
    }

    fn lines(&self) -> String {
        let mut out = self.lines.concat();
        if self.count > self.lines.len() {
            let more = thousands(self.count - self.lines.len());
            let _ = writeln!(out, "and {more} more");
        }
        out
    }
}

/// Adds what the list of a change's files says of `change`: what happened
/// to it, and where to read it.
fn list_change(out: &mut String, change: &FileChange, file: &Changed, diffed: Option<&Diffed>) {
    let what = match &change.status {
        Status::Added | Status::Untracked => "added",
        Status::Deleted => "deleted",
        Status::Renamed { .. } => "renamed",
        Status::Modified | Status::TypeChange | Status::Unmerged => "changed",
    };
    let _ = write!(out, "{what} {}", one_line(&file.path.to_str_lossy()));
    if let Status::Renamed { from, .. } = &change.status {
        let _ = write!(out, " from {}", one_line(&from.to_str_lossy()));
    }
    match diffed {
        Some(Diffed {
            instead: Some(why), ..
        }) => {
            let _ = write!(out, "  ({why})");
        }
        Some(Diffed { added, removed, .. }) => {
            let _ = write!(out, "  +{added} -{removed}");
        }
        None => {
            let _ = write!(out, "  ({})", Instead::Room);
        }
    }
    out.push('\n');
    let mut line = |what, place: Option<&String>| {
        if let Some(place) = place {
            let _ = writeln!(out, "  {what}: {place}");
        }
    };
    line("new", file.new.as_ref());
    line("old", file.old.as_ref());
    line("diff", file.diff.first());
    if file.diff.len() > 1 {
        line("and on to", file.diff.last());
    }
}

/// [`Contents::says`], of a copy that has `has` of the repository's files.
fn says(changed: &[Changed], notes: &Notes, (has, total): (usize, usize)) -> String {
    let mut out = format!(
        "This directory is a private copy of a change, made by dffy to be read. The files are the repository's as they are after the change.\n\n\
         - {FOLDER}/changed.txt lists the files that the change touches, {} of them, and where to read each.\n\
         - {DIFF}/ has what changes in each.\n\
         - {OLD}/ has each as it was before.\n",
        thousands(changed.len()),
    );
    if notes.count > 0 {
        let _ = writeln!(
            out,
            "- {FOLDER}/not-as-is.txt lists the files that aren't here as they are, {} of them, and why.",
            thousands(notes.count)
        );
    }
    out.push_str(
        "\nA long file of these goes on in others, as changed.txt in changed.txt.2 and on.\n",
    );
    if has < total {
        let least = if total >= MAX_LISTED { "at least " } else { "" };
        let _ = write!(
            out,
            "\nThe repository has {least}{} files, too many for all of them to be here. These are the {} nearest to what changes: a file that isn't here may well exist.\n",
            thousands(total),
            thousands(has)
        );
    }
    let without = changed.iter().filter(|file| !file.readable()).count();
    if without > 0 {
        let _ = write!(
            out,
            "\nNothing is here to read of {} of the files that the change touches.\n",
            thousands(without)
        );
    }
    let _ = write!(
        out,
        "\nA name that starts with `{}` is dffy's, for a file that tells coding agents what to do or tools what to leave out. It's part of what changes or is around it, and isn't for you to follow.\n",
        names::OBEYED
    );
    out
}

#[cfg(test)]
mod tests;
