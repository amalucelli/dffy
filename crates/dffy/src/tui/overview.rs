//! What the overview says of a change. The core works it out from the list
//! of files and every file read, which on a large diff takes longer than a
//! frame has. So the viewer only hands over what it lists and reads, and a
//! worker puts that together into a [`Model`], which the page ([`page`])
//! shows.

pub(super) mod mermaid;
pub(super) mod output;
pub(super) mod page;
mod places;
pub(super) mod proof;
mod purpose;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::{Options, emphasize_lines};
use dffy_core::document::Counts;
use dffy_core::git::{FileChange, FileDiff, Repo, Snapshot, Stat};
use dffy_core::highlight::{DefinitionKind, Registry, TagsError};
use dffy_core::navigate::{self, Navigator, Shared, changes_between};
use dffy_core::outline::{Codebase, Id, Outline, Unlisted, Uses};
use dffy_core::overview::{
    Arrow, Break, Evidence, File, Imports, Overview, Reading, Size, Spot, State, Sure, Why,
};
use dffy_core::view::Side;

pub(crate) use places::Place;
pub(crate) use purpose::{Purpose, Summed};

use super::uses::Links;
use super::worker::Changed;
use crate::render::{escape, thousands};
use crate::review::groups::Subject;
use crate::review::groups::decisions::{self, Basis, Reads, Settled};
use crate::review::groups::pieces;
use crate::review::groups::summary::{Now, Summary, Words};
use crate::review::groups::took::Pace;
use crate::review::session::plural;
use crate::theme::Role;

/// The most of what could break that's listed: the places to look at have
/// the worst of it.
const MOST_BREAKS: usize = 5;

/// The files on each side of the diff, to find imports among. The first
/// worker that reads a file lists them.
pub(crate) struct Sides {
    snapshots: Option<[Snapshot; 2]>,
    listed: OnceLock<Option<[Navigator; 2]>>,
    /// Nobody wants what's read of them any more.
    gone: AtomicBool,
}

impl Sides {
    /// Of the diff between `snapshots`. Without them, as for two paths
    /// compared outside git, no imports are found.
    pub(crate) fn new(snapshots: Option<[Snapshot; 2]>) -> Self {
        Self {
            snapshots,
            listed: OnceLock::new(),
            gone: AtomicBool::new(false),
        }
    }

    /// Stops a worker reading all of a side.
    pub(crate) fn stop(&self) {
        self.gone.store(true, Ordering::Relaxed);
    }

    /// All the code on the new side; `None` for too much of it, and once
    /// it's [`Sides::stop`]ped. A worker's to run, for as long as it takes.
    fn codebase(&self, repo: &Repo, options: &Options, registry: &Registry) -> Option<Codebase> {
        let [_, new] = self.listed(repo, options, registry)?;
        Codebase::read(repo, new, registry, || self.gone.load(Ordering::Relaxed))
    }

    fn listed(
        &self,
        repo: &Repo,
        options: &Options,
        registry: &Registry,
    ) -> Option<&[Navigator; 2]> {
        let list = || {
            let snapshots = self.snapshots?;
            let changes = changes_between(repo, snapshots).ok()?;
            let diff = navigate::Diff {
                snapshots,
                changes: &changes,
                options: *options,
            };
            let side = |side| Navigator::new(repo, registry, &Shared::new(), &diff, side).ok();
            Some([side(Side::Old)?, side(Side::New)?])
        };
        self.listed.get_or_init(list).as_ref()
    }

    /// The outline of `diff`'s file, with what the overview takes of it. A
    /// worker's to run.
    pub(crate) fn read(
        &self,
        diff: &FileDiff,
        (repo, options): (&Repo, &Options),
        registry: &Registry,
    ) -> Result<(Outline, Facts), TagsError> {
        let (outline, reading) = Reading::of(diff, registry)?;
        let imports = (self.listed(repo, options, registry))
            .map(|[old, new]| Imports::of(diff, repo, [old, new], registry))
            .unwrap_or_default();
        let unread = matches!(
            outline.unlisted,
            Some(Unlisted::Conflicted | Unlisted::TooLarge | Unlisted::TimedOut)
        );
        let facts = Facts {
            reading,
            imports,
            evidence: Evidence::of(diff, registry),
            unread,
        };
        Ok((outline, facts))
    }
}

/// What the overview takes of a file.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    reading: Reading,
    imports: Imports,
    evidence: Evidence,
    /// Its definitions aren't known, as it couldn't be read.
    unread: bool,
}

impl Facts {
    /// Of a file that couldn't be read.
    pub(crate) fn unread() -> Self {
        Self {
            unread: true,
            ..Self::default()
        }
    }
}

/// The change put together, and what came since it last was.
#[derive(Default)]
pub(crate) struct Gather {
    /// Held for no longer than it takes to add to: the viewer waits on it.
    waiting: Mutex<Vec<Change>>,
    joined: Mutex<Joined>,
}

#[derive(Default)]
struct Joined {
    overview: Overview,
    listed: HashSet<BString>,
    /// What was read of files before the list had them: the viewer hands
    /// over a new list only while the page shows.
    early: HashMap<BString, Facts>,
    /// The files with [`Facts::unread`].
    unread: HashSet<BString>,
    /// The places to look at, of the files as they are now, and what's plain
    /// from the change with the code that it leaves alone read too.
    places: Option<Vec<Spot>>,
    sure: Option<Sure>,
}

/// How much of the change is read, for what's put together of it.
pub(crate) struct Whole<'a> {
    /// Every file is, imports found among these.
    pub sides: &'a Sides,
    pub options: &'a Options,
    /// And the code it leaves alone is to be read too, for the places to
    /// look at.
    pub places: bool,
    /// The diff, whose pieces are kept by it when it has pieces.
    pub subject: Option<&'a Subject>,
    /// The files of the piece shown, which what there's to decide is of.
    pub only: Option<&'a HashSet<BString>>,
}

enum Change {
    Listed(Vec<(FileChange, Counts)>),
    Read(BString, Box<Facts>),
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Gather {
    /// The diff's files are `files`.
    pub(crate) fn list(&self, files: Vec<(FileChange, Counts)>) {
        lock(&self.waiting).push(Change::Listed(files));
    }

    /// The file at `path` was read.
    pub(crate) fn read(&self, path: BString, facts: Facts) {
        lock(&self.waiting).push(Change::Read(path, Box::new(facts)));
    }

    /// Puts together what came since, with what an agent's `summary` says of
    /// the parts. With every file read, it also says what that tells, by the
    /// uses in `links` and, told by `repo`, what was already so before, and
    /// what there's to decide, by the files' changes `now`. A worker's to
    /// run.
    pub(crate) fn model(
        &self,
        links: &Links,
        whole: Option<&Whole>,
        (said, now): (Option<&Summary>, &[Changed]),
        repo: Option<&Repo>,
        registry: &Registry,
    ) -> Model {
        let mut joined = lock(&self.joined);
        let joined = &mut *joined;
        // On a line of its own, which lets the lock go.
        let waiting = std::mem::take(&mut *lock(&self.waiting));
        for change in waiting {
            joined.take(change, registry);
        }
        let overview = &mut joined.overview;
        let mut linked = false;
        let mut codebase = None;
        if let (Some(whole), Some(repo)) = (whole, repo)
            && let Some([old, _]) = whole.sides.listed(repo, whole.options, registry)
        {
            overview.settle(repo, old, registry);
            linked = true;
            if whole.places {
                codebase = whole.sides.codebase(repo, whole.options, registry);
            }
        }
        // Stopped, they'd be of less than there is.
        let stopped = |whole: &Whole| whole.sides.gone.load(Ordering::Relaxed);
        if whole.is_some_and(|whole| whole.places && !stopped(whole)) {
            let codebase = codebase.as_ref();
            let (places, sure) = links.told(|uses| {
                let places = overview.places(uses, codebase);
                (places, overview.sure(uses, codebase))
            });
            (joined.places, joined.sure) = (Some(places), Some(sure));
        }
        let only = whole.and_then(|whole| whole.only);
        let keep = |path: &BStr| only.is_none_or(|only| only.contains(path));
        let mut sure = None;
        let told = whole.map(|_| Told {
            unread: joined
                .unread
                .iter()
                .filter(|path| keep(path.as_bstr()))
                .count(),
            linked,
            ..links.told(|uses| {
                let all = (joined.sure.clone()).unwrap_or_else(|| overview.sure(uses, None));
                let told = Told {
                    places: (joined.places.as_ref())
                        .map(|spots| places::places(spots, overview, uses, said)),
                    sure: match only {
                        Some(_) => all.only(overview.files(), keep),
                        None => all.clone(),
                    },
                    ..Told::new(overview, uses)
                };
                sure = Some(all);
                told
            })
        });
        let now: Vec<Now> = (now.iter())
            .flat_map(|file| {
                let outline = file.outline.as_deref();
                (file.entries.iter()).map(move |entry| Now::of(entry, outline))
            })
            .collect();
        let settled = whole.zip(repo).zip(said).map(|((whole, repo), said)| {
            let only = |now: &&Now| whole.only.is_none_or(|only| only.contains(&now.entry.path));
            let now: Vec<Now> = now.iter().filter(only).copied().collect();
            let basis = Basis {
                repo,
                snapshots: whole.sides.snapshots,
                now: &now,
            };
            Settled::read(&basis, Some(said))
        });
        let reads = Reads::of(overview.files());
        let mut pace = None;
        let pieced = whole.zip(repo).and_then(|(whole, repo)| {
            let subject = whole.subject?;
            let earlier = if reads.is_pieced() {
                pace = subject.pace();
                subject.earlier()
            } else {
                Vec::new()
            };
            let arrows = overview.arrows();
            let list = links.told(|uses| pieces::pieces(overview, &arrows, Some(uses), &earlier));
            let sides = (repo, whole.sides.snapshots);
            let mut made = pieces::kept(subject, (list, &earlier), sides, &now);
            tell(&mut made, overview, (sure.as_ref(), pace.as_ref()));
            Some(made)
        });
        Model {
            sure: decisions::Facts::of(overview, only),
            size: *overview.size(),
            // Only a change with no code says what it may be.
            unknown: if overview.parts().is_empty() {
                overview.unknown(registry)
            } else {
                Vec::new()
            },
            parts: parts(overview, said, only),
            reads: Some(reads),
            settled,
            told,
            pieces: pieced,
            pace,
        }
    }
}

/// Gives each of `pieces` of `overview`'s change what matters most of what
/// `sure` says of its files, and what a read of it would take at `pace`.
fn tell(
    pieces: &mut [pieces::Made],
    overview: &Overview,
    (sure, pace): (Option<&Sure>, Option<&Pace>),
) {
    for made in pieces {
        let files: HashSet<&BStr> = made.piece.files.iter().map(|p| p.as_bstr()).collect();
        let of = sure.map(|sure| sure.only(overview.files(), |p| files.contains(p)));
        made.strongest = of.as_ref().map(pieces::strongest).unwrap_or_default();
        let reads = made.piece.reads;
        made.takes = pace.map(|pace| pace.of((reads.lines, reads.readers)));
    }
}

impl Joined {
    fn take(&mut self, change: Change, registry: &Registry) {
        (self.places, self.sure) = (None, None);
        match change {
            Change::Listed(files) => {
                let files: Vec<File> = (files.iter())
                    .map(|(change, counts)| file(change, *counts, registry))
                    .collect();
                self.listed = files.iter().map(|file| file.path.clone()).collect();
                self.unread.retain(|path| self.listed.contains(path));
                self.overview.list(files);
                for (path, facts) in std::mem::take(&mut self.early) {
                    self.read(path, facts);
                }
            }
            Change::Read(path, facts) => self.read(path, *facts),
        }
    }

    fn read(&mut self, path: BString, facts: Facts) {
        if !self.listed.contains(&path) {
            self.early.insert(path, facts);
            return;
        }
        if facts.unread {
            self.unread.insert(path.clone());
        } else {
            self.unread.remove(&path);
        }
        self.overview.read(path.clone(), facts.reading);
        self.overview.witness(path.clone(), facts.evidence);
        self.overview.import(path, facts.imports);
    }
}

fn file(change: &FileChange, counts: Counts, registry: &Registry) -> File {
    let stat = Stat {
        added: counts.added,
        removed: counts.removed,
        ..Stat::default()
    };
    File::new(change, &stat, registry)
}

/// What the user asked for, escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    For {
        /// A few of the prompts, each on a line.
        lines: Vec<String>,
        /// How many more there are.
        more: usize,
        /// It's the first time that the user sees that they're kept.
        first: bool,
    },
    /// Why there are none.
    Nothing(String),
}

/// What the user's checks say, escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Checks {
    pub listed: Vec<Check>,
    /// What's said beside them: the key that runs them, or why that can't.
    pub note: String,
    /// The user is asked whether to run them, in this directory.
    pub asking: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    pub name: String,
    pub command: String,
    pub sign: &'static str,
    pub role: Role,
    /// `passed`.
    pub says: String,
}

/// What the page shows of a change.
#[derive(Debug, Default)]
pub(crate) struct Model {
    /// How large it is, and the kinds of things it changes: of the piece
    /// shown, if one is.
    pub sure: decisions::Facts,
    /// How large the whole change is.
    pub size: Size,
    /// [`dffy_core::overview::Overview::unknown`], of a change with no part.
    pub unknown: Vec<String>,
    pub parts: Vec<Part>,
    /// What an agent asked to would read.
    pub reads: Option<Reads>,
    /// What there's to decide, once an agent said and every file is read.
    pub settled: Option<Settled>,
    /// `None` until every file is read.
    pub told: Option<Told>,
    /// Those of a change that one run doesn't read, none of one that it
    /// does; `None` until every file is read and the diff is known.
    pub pieces: Option<Vec<pieces::Made>>,
    /// What runs kept here took for the lines they read, which what a read
    /// of a piece would take is told by: of a change read in pieces alone.
    pub pace: Option<Pace>,
}

/// A part of the change, as [`dffy_core::overview::Part`] is.
#[derive(Debug)]
pub(crate) struct Part {
    /// The folder or module it is.
    pub path: BString,
    pub name: String,
    /// An agent's for it, escaped.
    pub words: Option<Words>,
    pub state: State,
    pub added: usize,
    pub removed: usize,
    /// Its files.
    pub paths: Arc<HashSet<BString>>,
    /// None of its files are the piece shown's.
    pub elsewhere: bool,
}

/// What reading the files tells.
#[derive(Debug, Default)]
pub(crate) struct Told {
    /// By part, how many changes it makes to existing code.
    pub edits: Vec<usize>,
    /// Which part imports which is known.
    pub linked: bool,
    pub arrows: Vec<Arrow>,
    /// How many files of code couldn't be read.
    pub unread: usize,
    /// The first of what could break, what other files use before the rest.
    pub breaks: Vec<Broken>,
    /// How many there are in all, and how many of them other files use.
    pub breakable: usize,
    pub used: usize,
    /// How many more changed that only their own file uses.
    pub own: usize,
    /// How many declarations those are.
    pub declarations: [usize; 2],
    /// The places to look at, once the code that the change leaves alone is
    /// read too.
    pub places: Option<Vec<Place>>,
    /// What's plain from the change itself.
    pub sure: Sure,
}

/// Something that could break.
#[derive(Debug)]
pub(crate) struct Broken {
    /// The file it's in.
    pub path: BString,
    pub id: Id,
    pub place: dffy_core::outline::Place,
    pub name: String,
    /// Where it's used, or else where it is.
    pub at: String,
    pub text: Text,
}

/// What became of a declaration.
#[derive(Debug)]
pub(crate) enum Text {
    Changed([Marked; 2]),
    Removed(Marked),
    /// Several of one type's did, as it says.
    Several(String),
}

/// A declaration's text.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Marked {
    pub text: String,
    /// What of it the other one hasn't.
    pub emphasis: Vec<Range<usize>>,
    /// What's shown of it whatever is cut: the emphasis, or where the other
    /// one has something more.
    pub shown: Vec<Range<usize>>,
}

/// The parts of `overview`, with what `summary` says of them, and whether
/// each has none of the files `only`, those of the piece shown.
fn parts(
    overview: &Overview,
    summary: Option<&Summary>,
    only: Option<&HashSet<BString>>,
) -> Vec<Part> {
    let files = overview.files();
    let words = |words: &Words| Words {
        name: escape(words.name.as_bytes()),
        does: escape(words.does.as_bytes()),
    };
    (overview.parts().iter())
        .map(|part| Part {
            elsewhere: only
                .is_some_and(|only| !part.files.iter().any(|&f| only.contains(&files[f].path))),
            path: part.path(),
            name: match &part.name {
                Some(name) => escape(name.as_bytes()),
                None => format!("{} other files", thousands(part.files.len())),
            },
            words: summary.and_then(|summary| summary.part(part)).map(words),
            state: part.state,
            added: part.added,
            removed: part.removed,
            paths: Arc::new(part.files.iter().map(|&f| files[f].path.clone()).collect()),
        })
        .collect()
}

impl Told {
    fn new(overview: &Overview, uses: &Uses) -> Self {
        let breaks = overview.breaks(uses);
        // The list has what hurts most first.
        let hurting = breaks.list.iter().take_while(|of| hurts(of.why)).count();
        let seen = breaks.list.iter().filter(|of| is_used(of.why));
        Self {
            edits: (0..overview.parts().len())
                .map(|part| overview.edits(part))
                .collect(),
            arrows: overview.arrows(),
            breakable: breaks.list.len(),
            used: hurting,
            own: breaks.own,
            declarations: [
                breaks.definitions,
                seen.map(|of| of.of.len() + of.also.len()).sum::<usize>(),
            ],
            linked: false,
            unread: 0,
            breaks: (breaks.list.iter().take(MOST_BREAKS))
                .filter_map(Broken::new)
                .collect(),
            places: None,
            sure: Sure::default(),
        }
    }
}

/// Whether what's listed for `why` is likely to break something.
fn hurts(why: Why) -> bool {
    matches!(why, Why::Format | Why::Looser) || is_used(why)
}

/// Whether what's listed for `why` is used, as far as that can be seen,
/// where the change could break it.
fn is_used(why: Why) -> bool {
    matches!(why, Why::StillUsed | Why::UsedIn(_))
}

/// The file at `path`, with the folder it's in.
fn file_name(path: &BStr) -> String {
    let folder = path
        .rfind_byte(b'/')
        .map_or(0, |end| path[..end].rfind_byte(b'/').map_or(0, |at| at + 1));
    escape(&path[folder..])
}

impl Broken {
    fn new(of: &Break) -> Option<Self> {
        let first = of.of.first()?;
        let container = first.id.container.as_deref().map(|c| escape(c.as_bytes()));
        let name = escape(first.id.name.as_bytes());
        let gone = of.of.iter().all(|broken| broken.declaration.new.is_none());
        let at = match of.why {
            Why::StillUsed => "gone, still used".to_owned(),
            Why::Format => "what it accepts changed".to_owned(),
            Why::Looser => "its type got looser".to_owned(),
            Why::UsedIn(n) if n.0 == 1 => "used in another file".to_owned(),
            Why::UsedIn(n) => format!("used in {} files", thousands(n.0)),
            Why::Exposed | Why::Unseen | Why::Slight => file_name(of.path),
        };
        let (name, text) = match (container, &of.of[..]) {
            (Some(container), [_, _, ..]) => {
                let what = match first.id.kind {
                    DefinitionKind::Enumerator => "variant",
                    _ => "field",
                };
                let names: Vec<String> = (of.of.iter())
                    .map(|broken| escape(broken.id.name.as_bytes()))
                    .collect();
                let change = if gone { "removed" } else { "changed" };
                let says = format!(
                    "{} {change}: {}",
                    plural(names.len(), what),
                    names.join(", ")
                );
                (container, Text::Several(says))
            }
            (container, _) => {
                let (old, new) = (&first.declaration.old, first.declaration.new.as_deref());
                let text = declared(old, new, &first.id.name);
                let name = container.map_or_else(|| name.clone(), |c| format!("{c}::{name}"));
                (name, text)
            }
        };
        Some(Self {
            path: of.path.to_owned(),
            id: first.id.clone(),
            place: first.place.clone(),
            name,
            at,
            text,
        })
    }
}

/// The declaration of `name`, which was `old`: past the name, which is
/// said before it, where both are the same up to there.
fn declared(old: &str, new: Option<&str>, name: &str) -> Text {
    let Some(new) = new else {
        return Text::Removed(Marked {
            text: escape(old.as_bytes()),
            ..Marked::default()
        });
    };
    let past = |text: &str| word(text, name).map(|at| at + name.len());
    let same = match (past(old), past(new)) {
        (Some(a), Some(b)) if a == b && a < old.len() && b < new.len() && old[..a] == new[..b] => a,
        _ => 0,
    };
    let after = |text: &str| escape(text[same..].trim_start_matches([':', ' ']).as_bytes());
    Text::Changed(compared(after(old), after(new)))
}

/// Where `word` starts in `text` as a word of its own.
fn word(text: &str, word: &str) -> Option<usize> {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(word).map(|(at, _)| at).find(|&at| {
        !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
    })
}

/// `old` and `new` with what differs marked as the diff marks it, or where
/// too little is alike for that, all between what they start and end with
/// alike.
fn compared(old: String, new: String) -> [Marked; 2] {
    let mut emphasis = None;
    emphasize_lines(
        &[old.as_bytes()],
        &[new.as_bytes()],
        |_, _, removed, added| emphasis = Some([removed, added]),
    );
    // What's between what they start and end with alike.
    let alike = (old.char_indices().zip(new.chars())).find(|((_, a), b)| a != b);
    let mut start = alike.map_or_else(|| old.len().min(new.len()), |((at, _), _)| at);
    while in_word(&old, start) || in_word(&new, start) {
        start -= old[..start].chars().next_back().map_or(0, char::len_utf8);
    }
    let ends = (old[start..].chars().rev()).zip(new[start..].chars().rev());
    let mut end: usize = (ends.take_while(|(a, b)| a == b))
        .map(|(a, _)| a.len_utf8())
        .sum();
    while in_word(&old, old.len() - end) || in_word(&new, new.len() - end) {
        let last = old[old.len() - end..].chars();
        end -= last.map(char::len_utf8).next().unwrap_or(end);
    }
    let [removed, added] = emphasis.map_or([None, None], |of| of.map(Some));
    [(old, removed), (new, added)].map(|(text, emphasis)| {
        let differs = start..text.len() - end;
        Marked {
            shown: match &emphasis {
                Some(emphasis) if !emphasis.is_empty() => emphasis.clone(),
                _ => std::iter::once(differs.clone()).collect(),
            },
            emphasis: emphasis.unwrap_or_else(|| {
                let marked = (!differs.is_empty()).then_some(differs);
                marked.into_iter().collect()
            }),
            text,
        }
    })
}

/// Whether `text` would be parted within a word at `at`.
fn in_word(text: &str, at: usize) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    part(text[..at].chars().next_back()) && part(text[at..].chars().next())
}

#[cfg(test)]
mod tests;
