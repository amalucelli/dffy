//! What a change is as a whole, before any of its code: how large it is,
//! the parts it touches and which import which, what could break, and
//! where to start reading.
//!
//! [`Overview`] knows the size and the parts from the list of files alone.
//! The rest is joined from what each file's own step gives, run on the
//! host's threads: its [`Reading`], from its outline, and its
//! [`Imports`]. They come in any order, a file read again takes the place
//! of what it was, and every answer is of the files in so far.
//!
//! It gives names, numbers and reasons. How they read and look is the
//! host's.

use std::cmp::Reverse;
use std::sync::OnceLock;

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::FxHashMap;

use crate::git::{FileChange, Repo, Stat, Status};
use crate::highlight::Registry;
use crate::navigate::{Navigator, kept_out};
use crate::outline::{Declaration, Group, Id, Uses};

mod arrows;
mod breaks;
mod edited;
mod means;
mod parts;
mod places;
mod suggest;
mod sure;
mod touches;
mod weigh;

pub use arrows::{Arrow, Imports, Link};
use arrows::{Arrows, Map};
pub use breaks::{Also, Break, Breaks, Broken, Caught, Reading, Why};
pub use edited::Edited;
pub use means::Means;
pub use parts::Part;
use parts::Parts;
pub use places::{At, Because, Checked, Spot};
pub use suggest::{Cause, Check, suggest};
pub use sure::{Evidence, Fact, Kind, Seen, Sure};
pub use touches::{Touch, Touched, is_lock, keeps_secrets};

/// What a change does to a file, or to all of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// Adds it.
    New,
    /// Changes it.
    Changed,
    /// Removes it.
    Removed,
}

/// A file of a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path, where it was for one removed.
    pub path: BString,
    /// Its path before, when the change renames it.
    pub from: Option<BString>,
    /// What it's for; [`Group::Other`] for code that's generated.
    pub group: Group,
    /// A program wrote it, or it's a copy of another project's.
    pub generated: bool,
    /// It's code, and only it says that itself, as anyone may have it say:
    /// it's still to be looked at.
    pub marked: bool,
    /// What the change does to it.
    pub state: State,
    /// Lines added.
    pub added: usize,
    /// Lines removed.
    pub removed: usize,
}

impl File {
    /// The file `change` changes, by the lines `stat` counts. Whether it's
    /// generated is told by its name alone.
    #[must_use]
    pub fn new(change: &FileChange, stat: &Stat, registry: &Registry) -> Self {
        let generated = kept_out(change.path.as_ref());
        Self {
            path: change.path.clone(),
            from: match &change.status {
                Status::Renamed { from, .. } => Some(from.clone()),
                _ => None,
            },
            group: apart(Group::of(change.path.as_ref(), registry), generated),
            generated,
            marked: false,
            state: match change.status {
                Status::Added | Status::Untracked => State::New,
                Status::Deleted => State::Removed,
                _ => State::Changed,
            },
            added: stat.added,
            removed: stat.removed,
        }
    }
}

/// The group of a file that's `generated` or not, its name saying `group`.
fn apart(group: Group, generated: bool) -> Group {
    match group {
        Group::Code if generated => Group::Other,
        group => group,
    }
}

/// How many files and lines a change has of something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lines {
    /// Files.
    pub files: usize,
    /// Lines added.
    pub added: usize,
    /// Lines removed.
    pub removed: usize,
}

impl Lines {
    fn add(&mut self, file: &File) {
        self.files += 1;
        self.added += file.added;
        self.removed += file.removed;
    }
}

/// How large a change is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    /// Code, tests left out.
    pub code: Lines,
    /// Those of the code's files that the change adds.
    pub new: Lines,
    /// Tests.
    pub tests: Lines,
    /// Text for people to read.
    pub docs: Lines,
    /// Everything else.
    pub other: Lines,
}

impl Size {
    fn of<'a>(files: impl IntoIterator<Item = &'a File>) -> Self {
        let mut out = Self::default();
        for file in files {
            let lines = match file.group {
                Group::Code => &mut out.code,
                Group::Tests => &mut out.tests,
                Group::Docs => &mut out.docs,
                Group::Other => &mut out.other,
            };
            lines.add(file);
            if file.group == Group::Code && file.state == State::New {
                out.new.add(file);
            }
        }
        out
    }
}

/// A part under one in this many of the code's lines is little.
const LITTLE: usize = 20;

/// How many places there are to start reading at, when there are as many.
const FEWEST_FIRST: usize = 3;

/// How many there are at most.
const MOST_FIRST: usize = 5;

/// Somewhere to start reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct First {
    /// Where.
    pub place: Where,
    /// Why there.
    pub reason: Reason,
}

/// A place to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    /// A part, by its index in [`Overview::parts`].
    Part(usize),
    /// A file, by its index in [`Overview::files`].
    File(usize),
}

/// Why a place is one to start reading at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// It's new, and this many other parts import it.
    ImportedBy(usize),
    /// It's the existing code that changes most.
    Edited,
    /// It's most of the new code.
    New,
}

/// A change as a whole.
#[derive(Debug, Default)]
pub struct Overview {
    files: Vec<File>,
    by_path: FxHashMap<BString, usize>,
    /// The renamed files, by the path they had.
    by_old: FxHashMap<BString, usize>,
    size: Size,
    /// Told once they're asked for, of the files as they are then.
    parts: OnceLock<Parts>,
    read: FxHashMap<BString, Reading>,
    evidence: FxHashMap<BString, Evidence>,
    arrows: Arrows,
}

impl Overview {
    /// The overview of the change of `files`, of which none is read yet.
    #[must_use]
    pub fn new(files: Vec<File>) -> Self {
        let mut out = Self::default();
        out.list(files);
        out
    }

    /// Takes `files` as the change's, listed or counted again. What was read
    /// of those still there stays.
    pub fn list(&mut self, files: Vec<File>) {
        self.by_path = (files.iter().enumerate())
            .map(|(i, file)| (file.path.clone(), i))
            .collect();
        self.by_old = (files.iter().enumerate())
            .filter_map(|(i, file)| Some((file.from.clone()?, i)))
            .collect();
        let listed = |path: &BString| self.by_path.contains_key(path);
        self.read.retain(|path, _| listed(path));
        self.evidence.retain(|path, _| listed(path));
        self.arrows.retain(listed);
        self.files = files;
        for (path, reading) in &self.read {
            reading.tell(&mut self.files[self.by_path[path]]);
        }
        self.count();
    }

    /// Counts the files, whose groups changed, anew.
    fn count(&mut self) {
        self.parts = OnceLock::new();
        self.size = Size::of(&self.files);
    }

    fn parted(&self) -> &Parts {
        self.parts.get_or_init(|| Parts::of(&self.files))
    }

    /// The change's files.
    #[must_use]
    pub fn files(&self) -> &[File] {
        &self.files
    }

    /// How large it is.
    #[must_use]
    pub fn size(&self) -> &Size {
        &self.size
    }

    /// How large the files whose paths `keep` takes are.
    #[must_use]
    pub fn size_of(&self, keep: impl Fn(&BStr) -> bool) -> Size {
        Size::of(self.files.iter().filter(|file| keep(file.path.as_ref())))
    }

    /// How many of [`Size::other`]'s files and lines are generated: lock
    /// files, snapshots, and code that a program wrote.
    #[must_use]
    pub fn generated(&self) -> Lines {
        let mut out = Lines::default();
        let files = self.files.iter().filter(|file| file.generated);
        for file in files.filter(|file| file.group == Group::Other) {
            out.add(file);
        }
        out
    }

    /// The extensions of the change's files that are in no language dffy
    /// knows, each once with its `.`, those of the most files first: what
    /// may be code that isn't read. Docs and generated files aren't, nor is
    /// one with no line changed, as a binary file, nor one whose name has no
    /// extension, as `.gitignore`.
    #[must_use]
    pub fn unknown(&self, registry: &Registry) -> Vec<String> {
        let mut counts: FxHashMap<&[u8], usize> = FxHashMap::default();
        for file in &self.files {
            let path: &BStr = file.path.as_ref();
            let name = path.rsplit(|&b| b == b'/').next().unwrap_or(path);
            let extension = name.rsplit_once_str(".");
            let extension = extension.filter(|(stem, of)| !stem.is_empty() && !of.is_empty());
            let unknown = !file.generated
                && file.group != Group::Docs
                && file.added + file.removed > 0
                && registry.detect(path, b"").is_none();
            if let Some((_, extension)) = extension.filter(|_| unknown) {
                *counts.entry(extension).or_default() += 1;
            }
        }
        let mut out: Vec<(&[u8], usize)> = counts.into_iter().collect();
        out.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        (out.into_iter())
            .map(|(extension, _)| format!(".{}", extension.as_bstr()))
            .collect()
    }

    /// Whether the file at `path`, one of those listed, is code to read.
    fn is_code(&self, path: &BStr) -> bool {
        let file = self.by_path.get(path).map(|&file| &self.files[file]);
        file.is_some_and(|file| file.group == Group::Code)
    }

    /// The parts its code is in, at most 10, the one with the most changed
    /// lines first. Every file of [`Group::Code`] is in one.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parted().list
    }

    /// The part the file at `path` is in, by its index in
    /// [`Overview::parts`]. One the change doesn't list has the part of the
    /// folder or module it's in.
    #[must_use]
    pub fn part_of(&self, path: &BStr) -> Option<usize> {
        self.map().after(path)
    }

    fn map(&self) -> Map<'_> {
        Map {
            files: &self.files,
            by_path: &self.by_path,
            by_old: &self.by_old,
            parts: self.parted(),
        }
    }

    /// Takes in what the outline of the file at `path`, one of those listed,
    /// says.
    pub fn read(&mut self, path: BString, reading: Reading) {
        let Some(&file) = self.by_path.get(&path) else {
            return;
        };
        if reading.tell(&mut self.files[file]) {
            self.count();
            self.arrows.regroup();
        }
        self.read.insert(path, reading);
    }

    /// Takes in what the file at `path`, one of those listed, imports.
    pub fn import(&mut self, path: BString, imports: Imports) {
        if self.by_path.contains_key(&path) {
            self.arrows.put(path, imports);
        }
    }

    /// Reads what tells whether the arrows so far are new or were there
    /// before: files that the change leaves alone, up to a few hundred of a
    /// part's, at the side of `navigator`, the old one. Work for a worker
    /// thread, once the changed files are in. Until then, arrows it would
    /// tell of are [`Link::Kept`].
    pub fn settle(&mut self, repo: &Repo, navigator: &Navigator, registry: &Registry) {
        let mut arrows = std::mem::take(&mut self.arrows);
        arrows.settle(&self.map(), repo, navigator, registry);
        self.arrows = arrows;
        self.fold();
    }

    /// Puts the little parts that nothing joins to another with the others:
    /// on a map of which imports which they say nothing.
    fn fold(&mut self) {
        let arrows = self.arrows.all(&self.map());
        if arrows.is_empty() {
            return;
        }
        let lines = |part: &Part| part.added + part.removed;
        let all: usize = self.parts().iter().map(lines).sum();
        let little: Vec<usize> = (self.parts().iter().enumerate())
            .filter(|(i, part)| {
                let joined = arrows
                    .iter()
                    .any(|arrow| [arrow.from, arrow.to].contains(i));
                !joined && !part.place.is_empty() && lines(part) * LITTLE < all
            })
            .map(|(i, _)| i)
            .collect();
        if let Some(parts) = self.parts.get_mut().filter(|_| !little.is_empty()) {
            let now = parts.fold(&little, &self.files);
            self.arrows.fold(&now);
        }
    }

    /// Which parts import which, as far as a map shows readably: every
    /// import the change adds or removes between parts that were there,
    /// then those of new parts, then those it keeps that most files have.
    /// One that others lead to is left out.
    #[must_use]
    pub fn arrows(&self) -> Vec<Arrow> {
        self.arrows.shown(&self.map())
    }

    /// How many changes it makes to the existing code of part `part`: the
    /// definitions it changes and removes, in the files it doesn't add.
    #[must_use]
    pub fn edits(&self, part: usize) -> usize {
        let files = self.parts()[part].files.iter().map(|&f| &self.files[f]);
        (files.filter(|file| file.state != State::New))
            .filter_map(|file| self.read.get(&file.path))
            .map(|reading| reading.edits)
            .sum()
    }

    /// What could break, by what `uses`, of the same files, says uses it.
    #[must_use]
    pub fn breaks(&self, uses: &Uses) -> Breaks<'_> {
        Breaks::of(&self.read, uses)
    }

    /// The declarations that the change changes or removes in the file at
    /// `path`, as far as it's read: what breaks nothing too.
    pub fn declarations(&self, path: &BStr) -> impl Iterator<Item = &Declaration> {
        self.read
            .get(path)
            .into_iter()
            .flat_map(Reading::declarations)
    }

    /// What the change of `id`, a definition of the file at `path`, means
    /// for the code that uses it, as far as its declaration plainly says:
    /// nothing where it doesn't, as for a change to its body, for a
    /// definition that's new or gone, or in a file that isn't read.
    #[must_use]
    pub fn means(&self, path: &BStr, id: &Id) -> &[Means] {
        let reading = self.read.get(path);
        reading
            .and_then(|reading| reading.means.get(id))
            .map_or(&[], |means| means)
    }

    /// Where to start reading, 3 to 5 places in a change that has them: the
    /// new part that most others import, then the existing files with the
    /// most changed lines, then the largest new ones. The likes of tables
    /// aren't, which change many lines of few definitions.
    #[must_use]
    pub fn read_first(&self) -> Vec<First> {
        let parts = self.parts();
        // How many parts import each, and how many files of them.
        let mut imported = vec![(0, 0); parts.len()];
        for arrow in self.arrows.all(&self.map()) {
            if arrow.link != Link::Removed {
                imported[arrow.to].0 += 1;
                imported[arrow.to].1 += arrow.files;
            }
        }
        let new = (0..parts.len()).filter(|&p| parts[p].state == State::New && imported[p].0 > 0);
        let mut out: Vec<First> = (new.max_by_key(|&p| (imported[p], Reverse(p))).into_iter())
            .map(|p| First {
                place: Where::Part(p),
                reason: Reason::ImportedBy(imported[p].0),
            })
            .collect();
        // Lines removed take less reading, and a table's the least: they're
        // few definitions'.
        let lines = |f: usize| {
            let file = &self.files[f];
            let most = self.read.get(&file.path).and_then(Reading::worth);
            (file.added + file.removed / 4).min(most.unwrap_or(usize::MAX))
        };
        let largest = |state: State| {
            let mut files: Vec<usize> = (0..self.files.len())
                .filter(|&f| {
                    let file = &self.files[f];
                    (file.group, file.state) == (Group::Code, state)
                        && file.added + file.removed > 0
                        && !matches!(out[..], [First { place: Where::Part(p), .. }]
                            if self.parted().file(f) == Some(p))
                })
                .collect();
            files.sort_by_key(|&f| (Reverse(lines(f)), f));
            files
        };
        let (edited, added) = (largest(State::Changed), largest(State::New));
        for (files, reason) in [(edited, Reason::Edited), (added, Reason::New)] {
            let most = files.first().map_or(0, |&f| lines(f));
            for f in files {
                // One that changes little beside the first is no place to
                // start.
                let much = 4 * lines(f) >= most && reason == Reason::Edited;
                let room = if much { MOST_FIRST } else { FEWEST_FIRST };
                if out.len() < room {
                    out.push(First {
                        place: Where::File(f),
                        reason,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
