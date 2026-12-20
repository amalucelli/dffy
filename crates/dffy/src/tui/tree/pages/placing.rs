//! What the pages' rows say that takes going through every change, worked
//! out by the worker that puts the changes on them: a diff may have hundreds
//! of thousands, and neither a frame nor taking the answer goes through them
//! to say it.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use dffy_core::bstr::BStr;
use dffy_core::outline::{Group as Kind, Outline};

use crate::render::escape;
use crate::review::groups::sorted::{Changed, OnPage, Part, Sorted, left_words};
use crate::review::groups::{Entry, What};
use crate::review::model::text::unmarked;

/// The changes on their pages, with what's said of them.
pub(crate) struct Placing {
    pub(super) files: Arc<Vec<Changed>>,
    pub(super) sorted: Sorted,
    /// Of each of the pages.
    pub(super) pages: Vec<Says>,
    /// The kinds of files with changes on none, in their order.
    pub(super) kinds: Vec<OfKind>,
    /// A hash of what each change on none is the same by, ascending.
    rest: Vec<u64>,
    /// The files with those, by path, escaped, each with how many lines.
    pub(super) left: Arc<[(String, usize)]>,
    /// What kinds they are, in words.
    pub(super) left_kinds: String,
    /// What each of `files` is called in a row.
    labels: Vec<String>,
    shared: Shared,
}

/// The ends of some files' paths that several of them have, such as `lib.rs`
/// and `src/lib.rs`, and those that one has beside them: hashes, each with
/// whether it's several.
struct Shared(HashMap<u64, bool>);

impl Shared {
    fn of<'a>(paths: impl Iterator<Item = &'a BStr>) -> Self {
        let mut ends: HashMap<u64, bool> = HashMap::new();
        let (mut left, mut names) = (paths.collect::<Vec<_>>(), 1);
        while !left.is_empty() {
            for path in &left {
                let end = ends.entry(hash_end(end_of(path, names)));
                end.and_modify(|several| *several = true).or_insert(false);
            }
            // Longer ends are for those alone that this one doesn't tell.
            left.retain(|path| {
                let end = end_of(path, names);
                ends[&hash_end(end)] && end.len() < path.len()
            });
            names += 1;
        }
        Self(ends)
    }

    /// The end of `path`, escaped, that no other of the files has, `one` of
    /// them or not.
    fn label(&self, path: &BStr, one: bool) -> String {
        let told = |end: &[u8]| match self.0.get(&hash_end(end)) {
            Some(several) => one && !several,
            None => true,
        };
        let mut names = 1;
        let mut end = end_of(path, names);
        while !told(end) && end.len() < path.len() {
            names += 1;
            end = end_of(path, names);
        }
        escape(end)
    }
}

/// The last `n` names of `path`.
fn end_of(path: &BStr, n: usize) -> &[u8] {
    let slashes = path.iter().enumerate().rev().filter(|(_, b)| **b == b'/');
    let at = slashes.map(|(at, _)| at + 1).nth(n - 1);
    &path[at.unwrap_or(0)..]
}

fn hash_end(end: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    end.hash(&mut hasher);
    hasher.finish()
}

/// What's said of a page.
pub(super) struct Says {
    /// Its title, escaped.
    pub title: String,
    /// Its files, by their place among all, ascending.
    pub files: Vec<usize>,
    /// How many of its changes are other code since it was written.
    pub changed: usize,
    /// Of each of its changes, what the page has like it.
    pub alike: Vec<Alike>,
}

/// What a page has like one of its changes.
#[derive(Clone, Copy)]
pub(super) struct Alike {
    /// Another is of a definition of the same name in the same file.
    pub twin: bool,
    /// How often the same change is above it.
    pub above: usize,
}

/// The changes on no page in the files of a kind.
pub(super) struct OfKind {
    pub kind: Kind,
    /// Their places in [`Sorted::rest`].
    pub parts: Range<usize>,
    pub files: usize,
}

impl Placing {
    /// `sorted` has the changes of `files`.
    pub(in crate::tui) fn new(files: Arc<Vec<Changed>>, sorted: Sorted) -> Self {
        let shared = Shared::of(files.iter().map(Changed::path));
        let left = sorted.left().iter();
        let left = left.map(|left| (escape(files[left.file].path()), left.lines));
        let mut end = 0;
        let rest_files = sorted.rest().chunk_by(|a, b| a.file == b.file);
        let rest_files: Vec<Range<usize>> = rest_files
            .map(|parts| {
                let start = end;
                end += parts.len();
                start..end
            })
            .collect();
        let rest = sorted.rest().iter().map(|part| hash_of(part.change()));
        let mut rest: Vec<u64> = rest.collect();
        rest.sort_unstable();
        Self {
            pages: (sorted.pages().iter())
                .map(|on| Says::new(on, &files))
                .collect(),
            kinds: kinds(&sorted, &rest_files),
            rest,
            left: left.collect(),
            left_kinds: left_words(sorted.left().iter().map(|left| left.kind)),
            labels: (files.iter())
                .map(|file| shared.label(file.path(), true))
                .collect(),
            shared,
            files,
            sorted,
        }
    }

    /// What the file of `part` is called in a row: its name, with as many of
    /// the folders it's in as tell it from another of that name.
    pub(super) fn label(&self, part: &Part) -> &str {
        &self.labels[part.file]
    }

    /// [`Placing::label`] of a file at `path` that may be none of them.
    pub(super) fn label_of(&self, path: &BStr) -> String {
        let one = self.files.iter().any(|file| file.path() == path);
        self.shared.label(path, one)
    }

    /// The kind of the files that the change at `at` of those on no page is
    /// among.
    pub(super) fn kind_at(&self, at: usize) -> Kind {
        let mut kinds = self.kinds.iter();
        let of = kinds.find(|of| of.parts.contains(&at));
        of.map_or(Kind::Code, |of| of.kind)
    }

    /// Whether `change`, of this diff or one before, is on no page, as it is
    /// or as it became.
    pub(super) fn is_rest(&self, change: &Entry) -> bool {
        self.rest.binary_search(&hash_of(change)).is_ok()
    }

    /// The places of the changes on no page that are in files of `kind`.
    pub(super) fn of_kind(&self, kind: Kind) -> Range<usize> {
        let mut kinds = self.kinds.iter();
        let of = kinds.find(|of| of.kind == kind);
        of.map_or(0..0, |of| of.parts.clone())
    }

    pub(super) fn outline(&self, part: &Part) -> Option<&Arc<Outline>> {
        self.files[part.file].outline.as_ref()
    }
}

impl Says {
    fn new(on: &OnPage, files: &[Changed]) -> Self {
        let mut of: Vec<usize> = on.parts.iter().map(|part| part.file).collect();
        of.sort_unstable();
        of.dedup();
        let mut named: HashMap<(usize, &str), usize> = HashMap::new();
        for part in &on.parts {
            if let Some(name) = name(part, files) {
                *named.entry((part.file, name)).or_default() += 1;
            }
        }
        let mut above = HashMap::new();
        let alike = on.parts.iter().map(|part| {
            let many = |name| named.get(&(part.file, name)).is_some_and(|&n| n > 1);
            let before: &mut usize = above.entry(part.change().name()).or_default();
            *before += 1;
            Alike {
                twin: name(part, files).is_some_and(many),
                above: *before - 1,
            }
        });
        Self {
            alike: alike.collect(),
            title: unmarked(&on.page.title),
            files: of,
            changed: on.parts.iter().filter(|part| part.changed).count(),
        }
    }
}

/// What the definition is called that `part` is of, if it's of one.
fn name<'a>(part: &Part, files: &'a [Changed]) -> Option<&'a str> {
    let What::Item(item) = part.change().what else {
        return None;
    };
    let outline = files[part.file].outline.as_ref()?;
    Some(&outline.items.get(item)?.id.name)
}

fn hash_of(change: &Entry) -> u64 {
    let mut hasher = DefaultHasher::new();
    change.name().hash(&mut hasher);
    hasher.finish()
}

/// The kinds of files that `sorted` has changes on no page in, those of each
/// of the `files` one after the other.
fn kinds(sorted: &Sorted, files: &[Range<usize>]) -> Vec<OfKind> {
    let mut out: Vec<OfKind> = Vec::new();
    for (left, parts) in sorted.left().iter().zip(files) {
        match out.last_mut().filter(|of| of.kind == left.kind) {
            Some(of) => {
                of.files += 1;
                of.parts.end = parts.end;
            }
            None => out.push(OfKind {
                kind: left.kind,
                parts: parts.clone(),
                files: 1,
            }),
        }
    }
    out
}
