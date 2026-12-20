//! Where a diff's changes are in a walkthrough. [`Sorted`] is the one way to
//! read one, and it leaves no change out: those on no page are its rest.

use std::collections::HashSet;
use std::sync::Arc;

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::document::Lines;
use dffy_core::outline::{Group as Kind, Outline};

use super::Entry;
use super::read::Cover;
use super::request::rank;
use super::walkthrough::{Found, Name, Page, Walkthrough, Which};
use crate::review::session::plural;

/// A file whose changes to find.
#[derive(Debug, Clone)]
pub(crate) struct Changed {
    /// Where the list had it.
    pub file: usize,
    pub entries: Arc<[Entry]>,
    /// What they're of, unless it couldn't be read.
    pub outline: Option<Arc<Outline>>,
}

impl Changed {
    pub(crate) fn path(&self) -> &BStr {
        (self.entries.first()).map_or_else(|| BStr::new(""), |entry| entry.path.as_bstr())
    }

    /// What the file is for.
    fn kind(&self) -> Kind {
        (self.outline.as_ref()).map_or_else(
            || Kind::of(self.path(), crate::grammars()),
            |outline| outline.group,
        )
    }
}

/// A change, or some of its lines, as a page or the rest holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    /// Its file, among those given.
    pub file: usize,
    /// All of the file's changes, or the file as the one change, and which
    /// of these it is.
    pub entries: Arc<[Entry]>,
    pub at: usize,
    /// `None` for all of its lines.
    pub lines: Option<Arc<Lines>>,
    /// Which of a page's names it's of.
    pub name: usize,
    /// It's other code than its page was written on.
    pub changed: bool,
    /// What it is of the changes that its [`Changed`] has.
    pub covers: Arc<[Cover]>,
}

impl Part {
    pub(crate) fn change(&self) -> &Entry {
        &self.entries[self.at]
    }
}

/// How much of a file no page names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Left {
    /// The file, among those given.
    pub file: usize,
    pub kind: Kind,
    /// Changed lines, on both sides.
    pub lines: usize,
}

/// What's on no page with nothing in it to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quiet {
    /// Blank lines alone.
    Blank,
    /// Lines that only import, blank ones among them.
    Imports,
}

/// All that's on no page with nothing in it to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unsaid {
    /// `imports`, or `imports and blank lines`.
    pub what: &'static str,
    /// How many files have some.
    files: usize,
    /// Nothing else is on none, so that it's what [`Sorted::rest`] has.
    pub alone: bool,
}

impl Unsaid {
    /// `imports in 3 files`.
    pub(crate) fn words(self) -> String {
        format!("{} in {}", self.what, plural(self.files, "file"))
    }
}

/// What the files that no page names all of are, by kind: `1 code file · 24
/// of tests · 12 others`, or `only tests and other files` where none is
/// code.
pub(crate) fn left_words(kinds: impl Iterator<Item = Kind>) -> String {
    let mut counts = [0; 4];
    for kind in kinds {
        counts[rank(kind)] += 1;
    }
    let [code, tests, docs, other] = counts;
    if code == 0 {
        let kinds = [(tests, "tests"), (docs, "docs"), (other, "other files")];
        let kinds: Vec<&str> = kinds
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|of| of.1)
            .collect();
        return match kinds[..] {
            [] => String::new(),
            [only] => format!("only {only}"),
            [ref some @ .., last] => format!("only {} and {last}", some.join(", ")),
        };
    }
    let mut out = vec![plural(code, "code file")];
    out.extend((tests > 0).then(|| format!("{tests} of tests")));
    out.extend((docs > 0).then(|| format!("{docs} of docs")));
    out.extend((other > 0).then(|| {
        let s = if other == 1 { "" } else { "s" };
        format!("{other} other{s}")
    }));
    out.join(" · ")
}

/// A page with what a diff has of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OnPage {
    pub page: Arc<Page>,
    /// In the page's own order.
    pub parts: Vec<Part>,
    /// The code it names that doesn't change.
    pub beside: Vec<Beside>,
    /// How many of its names of something that changes are in the diff.
    pub names: usize,
}

/// Code that a page names to read beside the change, which leaves it alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Beside {
    /// Which of the page's names it's of.
    pub name: usize,
    pub path: BString,
    /// Its first line as the new side has it now, as far as that's known.
    pub line: usize,
    /// How many lines it has.
    pub lines: usize,
}

/// Where a file's changes are.
#[derive(Default)]
pub(super) struct Put {
    /// Each with the page it's on.
    pub held: Vec<(usize, Part)>,
    pub rest: Vec<Part>,
    /// How many lines the rest is, where that's known.
    pub left: Option<usize>,
    /// What else is on none.
    pub quiet: Vec<(Part, Quiet)>,
}

/// A diff's changes on the pages of a walkthrough, and the rest. Pages may
/// share one, or hold some of its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sorted {
    pages: Vec<OnPage>,
    rest: Vec<Part>,
    left: Vec<Left>,
    unsaid: Option<Unsaid>,
}

impl Sorted {
    /// The changes of `files`, all that's read of the diff, as `by` has
    /// them. `found` says what its pages name in the file at an index, of
    /// one that they name anything in.
    ///
    /// A page with nothing in the diff isn't there. A page's parts are in its
    /// own order, and what no page names is code first, then tests, docs and
    /// other files, the file with the most of it first.
    pub(crate) fn new(
        by: &Walkthrough,
        files: &[Changed],
        found: impl Fn(usize) -> Option<Arc<Found>>,
    ) -> Self {
        let mut pages: Vec<OnPage> = (by.pages.iter())
            .map(|page| OnPage {
                page: Arc::clone(page),
                parts: Vec::new(),
                beside: beside(page),
                names: 0,
            })
            .collect();
        let mut names = vec![HashSet::new(); pages.len()];
        let mut rest: Vec<(Left, Vec<Part>)> = Vec::new();
        let (mut quiet, mut kinds) = (Vec::new(), Vec::new());
        for (k, file) in files.iter().enumerate() {
            let found = found(k);
            for &(at, name) in found.iter().flat_map(|found| &found.names) {
                names[at].insert(name);
            }
            for &(at, name, line) in found.iter().flat_map(|found| &found.unchanged) {
                let mut beside = pages[at].beside.iter_mut();
                if let Some(beside) = beside.find(|of| of.name == name) {
                    beside.line = line;
                }
            }
            let put = Found::put(found.as_deref(), k, file);
            for (at, part) in put.held {
                pages[at].parts.push(part);
            }
            let left = |lines| Left {
                file: k,
                kind: file.kind(),
                lines,
            };
            if !put.rest.is_empty() {
                rest.push((left(put.left.unwrap_or(0)), put.rest));
            }
            if !put.quiet.is_empty() {
                kinds.extend(put.quiet.iter().map(|(_, is)| *is));
                let parts: Vec<Part> = put.quiet.into_iter().map(|(part, _)| part).collect();
                quiet.push((left(0), parts));
            }
        }
        let has = |kind| kinds.contains(&kind);
        let unsaid = (!quiet.is_empty()).then(|| Unsaid {
            what: match (has(Quiet::Imports), has(Quiet::Blank)) {
                (true, false) => "imports",
                (true, true) => "imports and blank lines",
                (false, _) => "blank lines",
            },
            files: quiet.len(),
            alone: rest.is_empty(),
        });
        if rest.is_empty() {
            rest = quiet;
        }
        for (page, names) in pages.iter_mut().zip(names) {
            page.names = names.len();
            page.parts.sort_by_key(|part| part.name);
        }
        pages.retain(|page| !page.parts.is_empty());
        rest.sort_by_key(|(of, _)| (rank(of.kind), std::cmp::Reverse(of.lines)));
        Self {
            pages,
            left: rest.iter().map(|(left, _)| *left).collect(),
            rest: rest.into_iter().flat_map(|(_, parts)| parts).collect(),
            unsaid,
        }
    }

    /// The pages in their order, each with what it holds.
    pub(crate) fn pages(&self) -> &[OnPage] {
        &self.pages
    }

    /// Has the code beside the change that's in none of `files` be where
    /// `line` says that it starts now.
    pub(crate) fn find_beside(&mut self, files: &[Changed], line: impl Fn(&Name) -> Option<usize>) {
        for on in &mut self.pages {
            for beside in &mut on.beside {
                if files.iter().all(|file| file.path() != beside.path) {
                    beside.line = line(&on.page.changes[beside.name]).unwrap_or(beside.line);
                }
            }
        }
    }

    /// What's on none that there's something to read in, or where that's
    /// nothing, what [`Sorted::unsaid`] is of.
    pub(crate) fn rest(&self) -> &[Part] {
        &self.rest
    }

    /// What's on none with nothing in it to read.
    pub(crate) fn unsaid(&self) -> Option<Unsaid> {
        self.unsaid
    }

    /// The files of what no page names, in the order of [`Sorted::rest`].
    pub(crate) fn left(&self) -> &[Left] {
        &self.left
    }
}

/// What `page` names that doesn't change, where it was as that was written.
fn beside(page: &Page) -> Vec<Beside> {
    let names = page.changes.iter().enumerate();
    names
        .filter_map(|(at, name)| match &name.which {
            Which::Unchanged { lines, .. } => Some(Beside {
                name: at,
                path: BString::from(name.path.as_str()),
                line: lines.start,
                lines: lines.len(),
            }),
            _ => None,
        })
        .collect()
}
