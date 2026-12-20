//! Work off the UI thread: the change set, which streams the changed files
//! as the core finds them, pairs renames once it has them all, and then
//! keeps them current; and a small pool that diffs files and places their
//! annotations on them, computes emphasis and syntax spans for the hunks on
//! screen and then the shown file's definitions for the scope line, and
//! syntax-diffs the files on screen when that view is on. It also makes go
//! to definition's requests to the navigator helper, the process that holds
//! the index and builds it, and reads the outlines of the files the change
//! outline shows, and tells apart the lines of each change of those a lens
//! shows. When it has nothing else to do, the pool compiles the highlight queries of the languages in the list,
//! so a language's first file doesn't wait for its query, then counts
//! every file's lines for the file tree, then with the outline on reads
//! the rest of the diff's outlines. Results come back as [`Event`]s.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::ops::{ControlFlow, Range};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use dffy_core::annotation::{Annotated, AnnotationSet};
use dffy_core::bstr::{BStr, BString};
use dffy_core::cache::Cache;
use dffy_core::conflict::Choices;
use dffy_core::diff::{Emphasis, Options, Text};
use dffy_core::document::{
    self, BlockId, Counts, File, Lines, Matches, Needle, Prepare, Shows, SyntaxSlot,
};
use dffy_core::git::{
    ChangeSet, FileChange, FileDiff, Repo, Revisions, Side, Snapshot, StatStore, Status, Update,
    WhichCheckpoint,
};
use dffy_core::highlight::{self, HunkSyntax, Language, Registry};
use dffy_core::navigate;
use dffy_core::outline::{Mentions, Outline};
use dffy_core::structural::{Structural, Unavailable};
use dffy_core::view::Spans;
use dffy_core::watch::MAX_BATCH;

use super::Event;
use super::overview::proof::{Excerpt, Wanted};
use super::overview::{Facts, Gather, Model, Purpose, Sides, Whole};
use super::picker::Paths;
use super::piped::PipedFile;
use super::skim::{SkimJob, Skimmed};
use super::tree::Placing;
use super::uses::{Answer, Ask, Links};
use super::view;
use crate::navigator::client::{self, Cancel, Helper, Helpers, Opened, Pushed, Refused};
use crate::plugin::{self, Program};
use crate::print;
use crate::review::groups::findings::Others;
use crate::review::groups::owners::lines_of;
pub(crate) use crate::review::groups::sorted::Changed;
use crate::review::groups::sorted::Sorted;
use crate::review::groups::summary::Summary;
use crate::review::groups::walkthrough::{Found, NamesIn, Walkthrough, Which};
use crate::review::groups::{Entry, Subject, entries};
use crate::review::model::{self, Thread};

/// What to bring the file list up to date with.
pub(crate) enum Request {
    /// These repository-relative paths changed in the working tree.
    Refresh(Vec<BString>),
    /// Anything may have changed, git state included.
    Rescan,
    /// List these revisions instead, from now on.
    Retarget(Revisions),
}

/// What the change set lists, to count what it leaves out when it lists
/// nothing (see [`crate::print::others`]).
pub(crate) struct Selected {
    pub repo: Repo,
    pub revisions: Revisions,
    pub paths: Vec<BString>,
}

/// Streams the changes as [`Event::Enumerated`], then
/// [`Event::EnumerationDone`], then the list with renames paired as
/// [`Event::Refreshed`] if there are any, then serves [`Request`]s one at a
/// time with [`Event::Refreshed`]. Serving them in order on one thread means each
/// result is at least as new as the one before. Requests that queue up
/// while one runs are merged, and [`Event::Retargeted`] follows those for
/// other revisions. Whenever the list is empty, [`Event::Others`] follows
/// with what `selected` leaves out. Stops once nobody listens or asks.
pub(crate) fn changes(
    mut set: ChangeSet,
    mut selected: Selected,
    tx: Sender<Event>,
) -> io::Result<Sender<Request>> {
    let (requests, rx) = mpsc::channel();
    thread::Builder::new()
        .name("dffy-changes".into())
        .spawn(move || {
            let others = |selected: &Selected, empty: bool| {
                let others = empty
                    .then(|| print::others(&selected.repo, &selected.revisions, &selected.paths))
                    .flatten();
                tx.send(Event::Others(others)).is_ok()
            };
            let mut empty = true;
            let result = set.enumerate(|change| {
                empty = false;
                match tx.send(Event::Enumerated(change)) {
                    Ok(()) => ControlFlow::Continue(()),
                    Err(_) => ControlFlow::Break(()),
                }
            });
            if tx
                .send(Event::EnumerationDone(result.err().map(|e| e.to_string())))
                .is_err()
                || !others(&selected, empty)
            {
                return;
            }
            let renamed = set.renamed().map_err(|e| format!("finding renames: {e}"));
            let renamed = refreshed(renamed);
            if renamed.is_some_and(|event| tx.send(event).is_err()) {
                return;
            }
            // Read again on each rescan, which git's state changing asks for,
            // so a checkout moves the comments shown to its branch.
            let mut branch = crate::review::current_branch(&selected.repo);
            let mut head = crate::review::head_commit(&selected.repo);
            let latest = |repo: &Repo| repo.checkpoint(WhichCheckpoint::Latest).ok();
            let mut checkpoint = latest(&selected.repo);
            if checkpoint.is_some() && tx.send(Event::Checkpoint(checkpoint)).is_err() {
                return;
            }
            while let Ok(first) = rx.recv() {
                let mut paths = Vec::new();
                let mut rescan = false;
                let mut asked = 0;
                for request in std::iter::once(first).chain(rx.try_iter()) {
                    match request {
                        Request::Refresh(p) => paths.extend(p),
                        Request::Rescan => rescan = true,
                        Request::Retarget(revisions) => {
                            set.set_revisions(revisions.clone());
                            selected.revisions = revisions;
                            rescan = true;
                            asked += 1;
                        }
                    }
                }
                paths.sort_unstable();
                paths.dedup();
                if rescan {
                    let now = crate::review::current_branch(&selected.repo);
                    if now != branch {
                        branch.clone_from(&now);
                        if tx.send(Event::Branch(now)).is_err() {
                            return;
                        }
                    }
                    let now = crate::review::head_commit(&selected.repo);
                    if now != head {
                        head.clone_from(&now);
                        let tree = selected.repo.head_tree().ok();
                        if tx.send(Event::Head { commit: now, tree }).is_err() {
                            return;
                        }
                    }
                    let now = latest(&selected.repo);
                    if now != checkpoint {
                        checkpoint = now;
                        if tx.send(Event::Checkpoint(now)).is_err() {
                            return;
                        }
                    }
                }
                let result = if rescan || paths.len() > MAX_BATCH {
                    set.rescan()
                } else {
                    set.refresh(&paths)
                };
                let listed = result.is_ok();
                if let Ok(Some(update)) = &result {
                    empty = update.files.is_empty();
                }
                let event = refreshed(result.map_err(|e| e.to_string()));
                let retargeted = (asked > 0).then_some(Event::Retargeted { asked, listed });
                // A list that stayed empty may leave out something else.
                if (event.into_iter().chain(retargeted)).any(|event| tx.send(event).is_err())
                    || (empty && !others(&selected, true))
                {
                    return;
                }
            }
        })?;
    Ok(requests)
}

/// What reading the list again came to; nothing when it's the same.
fn refreshed(update: Result<Option<Update>, String>) -> Option<Event> {
    match update {
        Ok(update) => update.map(Event::Refreshed),
        Err(why) => Some(Event::RefreshFailed(why)),
    }
}

/// Work for the pool. Each job carries the version its file's entry had
/// when it was asked for (see [`view::Entry::version`]); its result is
/// taken only while the entry still has it, so a refresh voids the work
/// of the files it touched and no other.
pub(crate) enum Job {
    /// The file's diff, with its annotations placed on it as the diff
    /// comes (see [`Pool::annotate`]), so they show with its first frame.
    Diff {
        file: usize,
        version: u64,
        change: FileChange,
        /// A piped file's patch to read back, instead of the repository.
        piped: Option<Arc<PipedFile>>,
        /// The choices made on a conflicted file, to preview.
        choices: Option<Arc<Choices>>,
        /// A file the diff doesn't list, shown whole (see
        /// [`Source::Unchanged`](dffy_core::document::Source::Unchanged)).
        unchanged: bool,
        /// The code of the annotations lost is parsed with the placement
        /// (see [`model::land`]); else a [`Job::Place`] does it after.
        paint: bool,
    },
    /// The file's annotations placed on its line diff `diff`, after they
    /// changed since it was loaded.
    Place(PlaceJob),
    /// Emphasis, and syntax spans when the file has a slot for them.
    Emphasis {
        file: usize,
        version: u64,
        hunk: usize,
        diff: Arc<FileDiff>,
        syntax: Option<SyntaxSlot>,
    },
    Structural {
        file: usize,
        version: u64,
        diff: Arc<FileDiff>,
    },
    /// How many times the diff search's `needle` (search `id`) occurs in
    /// `within` of a file not on screen and in the text of its `threads`.
    /// Stops once `live` holds another search's id.
    Search {
        file: usize,
        version: u64,
        within: Within,
        threads: Arc<[Thread]>,
        needle: Arc<Needle>,
        id: u64,
        live: Arc<AtomicU64>,
    },
    /// The diff search's matches in the shown file's visible lines (its
    /// hunks and the unchanged lines not `hidden`) and in the text of its
    /// `blocks`, the comments' (version `blocks_version`), as `reading` says
    /// when the file is read on one side alone; without a `diff`, a
    /// sheet's, in its blocks alone.
    Find {
        file: usize,
        version: u64,
        diff: Option<Arc<FileDiff>>,
        hidden: Vec<Range<usize>>,
        reading: Option<document::Reading>,
        blocks: Vec<document::Block>,
        blocks_version: u64,
        needle: Arc<Needle>,
        id: u64,
        live: Arc<AtomicU64>,
    },
    /// Syntax runs for the `lines` of `side` of a gap someone revealed.
    GapSyntax {
        file: usize,
        version: u64,
        gap: usize,
        side: document::Side,
        lines: Range<usize>,
        diff: Arc<FileDiff>,
        syntax: SyntaxSlot,
    },
    /// The definitions the file's highlighting, ready in `syntax`, left to
    /// find; they land in the slot itself.
    Scopes {
        file: usize,
        version: u64,
        diff: Arc<FileDiff>,
        syntax: SyntaxSlot,
    },
    Render(RenderJob),
    /// Every file at `snapshot`, for the picker. Stops once `live` holds
    /// another id.
    ListPaths {
        snapshot: Snapshot,
        id: u64,
        live: Arc<AtomicU64>,
    },
    /// The picker's `query` scored against `candidates`, positions in
    /// `paths`, for query `id`. Stops once `live` holds another id.
    Score {
        paths: Arc<Paths>,
        candidates: Arc<[usize]>,
        query: String,
        id: u64,
        live: Arc<AtomicU64>,
    },
    /// A go-to-definition navigator for one side of the diff, held by the
    /// navigator helper (docs/navigate.md), which the first such job
    /// starts: it lists everything that differs between the diff's
    /// snapshots, whatever paths the view lists, then that side's files.
    /// The helper builds its index and pushes how far it is.
    Navigator(NavigatorJob),
    /// Where a name is defined, or with `text` the lines using it.
    Lookup(LookupJob),
    /// A file's lines, highlighted, for the peek.
    PeekCode(PeekCodeJob),
    /// The next files of a search for a name's uses, for about 50ms, so
    /// what it finds streams in and other work comes between.
    References(ReferencesJob),
    /// The definitions the file's changes are of and the names they use.
    Outline {
        file: usize,
        version: u64,
        change: FileChange,
        /// The line diff shown, if it's at hand: the file may be another by
        /// now. Without, it's diffed here and let go, so the ones kept to
        /// show stay.
        diff: Option<Arc<FileDiff>>,
        /// It's for the overview too, which takes more of it.
        sides: Option<Arc<Sides>>,
    },
    /// What the outline's rows say of uses.
    Uses(UsesJob),
    /// The outline's changes on a walkthrough's pages.
    Sort(SortJob),
    /// The lines of each of a file's changes, for a lens.
    Lens(LensJob),
    /// The lines of a file that may fold.
    Skim(SkimJob),
    /// What the overview says of the change.
    Overview(OverviewJob),
    /// What the commits of `revisions` say the change is for, as `id`.
    Purpose {
        id: u64,
        revisions: Revisions,
    },
    /// The code that a decision is about, as `id`.
    Proof {
        id: u64,
        wanted: Arc<Vec<Wanted>>,
    },
}

/// What of a file a [`Job::Search`] counts matches in: its hunks, or where
/// it's read alone, every line of that side.
pub(crate) enum Within {
    /// None of it: a sheet has only its threads.
    Nothing,
    /// This diff, as the reading says it's read.
    Diff(Arc<FileDiff>, Option<document::Reading>),
    /// The diff of this change, read first, and what of it.
    Change(FileChange, Option<Arc<PipedFile>>, Part),
}

/// What shows of a file that's still to diff.
pub(crate) enum Part {
    All,
    /// This side, read alone.
    Side(document::Side),
    /// These of its changed lines.
    Some(Shows),
}

/// A file read for the outline.
pub(crate) struct Read {
    pub outline: Outline,
    pub mentions: Mentions,
    /// Its changes, as a walkthrough's pages hold them.
    pub entries: Vec<Entry>,
    /// What the overview takes of it, when it's for that too.
    pub facts: Option<Box<Facts>>,
}

/// Puts together what `gather` has for the overview, as `id`.
#[derive(Clone)]
pub(crate) struct OverviewJob {
    pub id: u64,
    pub gather: Arc<Gather>,
    /// What the outline's files say of uses.
    pub links: Arc<Links>,
    /// Every file is read, imports found among these.
    pub whole: Option<Arc<Sides>>,
    /// And the code the change leaves alone is to be read too.
    pub places: bool,
    /// What an agent says of it.
    pub summary: Option<Arc<Summary>>,
    /// All that changes, once every file is read.
    pub now: Arc<Vec<Changed>>,
    /// The diff, by which its pieces are kept, once that's known.
    pub subject: Option<Subject>,
    /// The files of the piece shown, if one is.
    pub only: Option<Arc<HashSet<BString>>>,
    /// What else there is to settle.
    pub others: Arc<Others>,
}

/// Finds the changes of `files` on the pages of `by`, as `id`.
#[derive(Clone)]
pub(crate) struct SortJob {
    pub id: u64,
    pub by: Arc<Walkthrough>,
    pub names: Arc<NamesIn>,
    pub files: Arc<Vec<Changed>>,
    /// By their place among `files`, those that the pages name something in.
    pub named: Arc<HashMap<usize, FileChange>>,
    /// The line diffs of those, where they're at hand.
    pub diffs: HashMap<usize, Arc<FileDiff>>,
    pub found: Arc<FoundIn>,
    /// The diff's new side, for the code that pages name beside the change.
    pub side: Option<Snapshot>,
}

/// What the pages of a walkthrough name in each file, by its path, with the
/// changes it was found among: each is looked through once as it's read.
pub(crate) type FoundIn = Mutex<HashMap<BString, (Arc<[Entry]>, Arc<Found>)>>;

impl SortJob {
    /// Where they are, or the files that aren't what their outlines were read
    /// from any more, whose lines those say nothing of.
    fn run(&self, repo: Option<&Repo>, settings: &Settings) -> Result<Placing, Vec<BString>> {
        let changed = RefCell::new(Vec::new());
        let mut sorted = Sorted::new(&self.by, &self.files, |k| {
            let change = self.named.get(&k)?;
            let file = &self.files[k];
            let found = || self.found.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((entries, found)) = found().get(&change.path)
                && Arc::ptr_eq(entries, &file.entries)
            {
                return Some(Arc::clone(found));
            }
            let diff = self.diffs.get(&k).cloned().or_else(|| {
                let diff = repo?.file_diff(change.clone(), &settings.options);
                Some(Arc::new(diff.ok()?))
            });
            let outline = file.outline.as_ref().zip(diff.as_ref());
            if outline.is_some_and(|(outline, diff)| !outline.is_of(diff)) {
                changed.borrow_mut().push(change.path.clone());
                return None;
            }
            let made = Arc::new(self.by.find(&self.names, file, diff.as_deref()));
            let kept = (Arc::clone(&file.entries), Arc::clone(&made));
            found().insert(change.path.clone(), kept);
            Some(made)
        });
        let changed = changed.into_inner();
        if !changed.is_empty() {
            return Err(changed);
        }
        sorted.find_beside(&self.files, |name| {
            let Which::Unchanged { lines, anchor } = &name.which else {
                return None;
            };
            let (repo, path) = (repo?, BStr::new(&name.path));
            let side = repo.side_at(self.side?, path).ok()??;
            let text = Text::new(repo.load(path, &side).ok()?);
            Some(anchor.place(&text, lines.start).same()?.start)
        });
        Ok(Placing::new(Arc::clone(&self.files), sorted))
    }
}

/// Tells apart the lines of `entries`, all that changes in a file as its
/// `outline` has it.
pub(crate) struct LensJob {
    pub file: usize,
    pub version: u64,
    pub change: FileChange,
    /// Its line diff, if that's at hand.
    pub diff: Option<Arc<FileDiff>>,
    pub outline: Arc<Outline>,
    pub entries: Arc<[Entry]>,
}

impl LensJob {
    /// The lines of each of its changes, `None` for the whole file, as
    /// everything is of a file that can't be diffed. None at all when the
    /// file isn't what its outline was read from any more.
    fn run(self, repo: Option<&Repo>, settings: &Settings) -> Done {
        let read = || {
            let change = self.change.clone();
            repo?
                .file_diff(change, &settings.options)
                .map(Arc::new)
                .ok()
        };
        let diff = self.diff.clone().or_else(read);
        Done::Lens {
            file: self.file,
            version: self.version,
            lines: match diff {
                None => Some(self.entries.iter().map(|_| None).collect()),
                Some(diff) if self.outline.is_of(&diff) => {
                    Some(lines_of(&diff, &self.outline, &self.entries))
                }
                Some(_) => None,
            },
            entries: self.entries,
        }
    }
}

/// Asks `links` what it knows of the uses of the files of `asks`, as `id`.
#[derive(Clone)]
pub(crate) struct UsesJob {
    pub id: u64,
    pub links: Arc<Links>,
    pub asks: Arc<Vec<Ask>>,
}

/// The viewer's navigator helper across its restarts.
pub(crate) type HelperSlot = Arc<Mutex<Helpers>>;

/// Why a go-to-definition job has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unanswered {
    Cancelled,
    /// The navigator asked of, or the helper holding it, is gone: it's
    /// made again.
    Gone,
    /// The helper can't start, as said.
    Unavailable(String),
    Failed(String),
}

impl From<Refused> for Unanswered {
    fn from(r: Refused) -> Self {
        match r.code {
            client::CANCELLED => Self::Cancelled,
            client::GONE => Self::Gone,
            _ if r.helper_gone() => Self::Gone,
            _ => Self::Failed(r.message),
        }
    }
}

pub(crate) struct ReferencesJob {
    pub helper: Helper,
    pub navigator: u64,
    /// The helper's search, started by the first of its jobs.
    pub search: Arc<Mutex<Option<u64>>>,
    pub name: String,
    pub origin: navigate::Origin,
    /// Which uses it keeps.
    pub filter: navigate::Filter,
    /// It goes on past the first files with a use, counting the rest.
    pub past_cap: bool,
    pub id: u64,
    pub cancel: Arc<Cancel>,
}

/// What a step of a search for a name's uses found.
pub(crate) struct Referenced {
    pub hits: Vec<navigate::Reference>,
    /// Files with a use found so far.
    pub files: usize,
    pub searched: navigate::Progress,
    pub done: bool,
    /// The navigator's index was complete when the step started: its
    /// files' definitions were told apart from uses.
    pub indexed: bool,
}

/// How long a step of a search for a name's uses runs before it hands
/// what it found back.
const REFERENCES_STEP: std::time::Duration = std::time::Duration::from_millis(50);

/// How long a step of the text search runs before the lookup checks
/// whether it was cancelled meanwhile; the helper stops it sooner.
const TEXT_STEP: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) struct NavigatorJob {
    pub side: document::Side,
    pub snapshots: [Snapshot; 2],
    pub helper: HelperSlot,
    pub id: u64,
}

pub(crate) struct LookupJob {
    pub helper: Helper,
    pub navigator: u64,
    pub name: String,
    pub origin: navigate::Origin,
    /// Where the name is used in the asking file, when that's known.
    pub at: Option<navigate::Use>,
    /// The whole-word text search, for a name with no definition found.
    pub text: bool,
    pub id: u64,
    pub cancel: Arc<Cancel>,
}

#[derive(Clone)]
pub(crate) struct PeekCodeJob {
    pub path: BString,
    pub side: Side,
    pub language: Option<Language>,
    pub id: u64,
}

/// A lookup's answer, as the peek shows it.
pub(crate) struct Looked {
    pub candidates: Vec<navigate::Candidate>,
    /// Found in all, beyond those listed.
    pub total: usize,
    pub progress: navigate::Progress,
    /// Text matches: lines using the name, not definitions.
    pub text: bool,
    /// The text search went through every file.
    pub complete: bool,
    /// The first line of each of the first [`LISTED_LINES`] candidates,
    /// trimmed; `None` where the file couldn't be read.
    pub lines: Vec<Option<String>>,
}

/// A file's lines for the peek, read and highlighted once for every
/// definition shown in it.
pub(crate) struct Code {
    pub lines: Vec<String>,
    /// Syntax runs, by line; `None` unhighlighted.
    pub spans: Option<Spans>,
}

/// Candidates whose line the lookup reads for the list.
const LISTED_LINES: usize = 50;

/// Lines the text search stops at.
pub(crate) const TEXT_MATCHES: usize = 200;

/// The rendered view of a file's line diff `diff`, by `program`, for a
/// pane `width` columns wide. Stops once `live` holds another id.
pub(crate) struct RenderJob {
    pub file: usize,
    pub version: u64,
    pub diff: Arc<FileDiff>,
    pub program: Program,
    pub width: usize,
    pub light: bool,
    pub id: u64,
    pub live: Arc<AtomicU64>,
}

pub(crate) struct PlaceJob {
    pub file: usize,
    pub version: u64,
    pub annotated: Annotated,
    pub diff: Arc<FileDiff>,
    /// The code of those lost is parsed (see [`model::land`]).
    pub paint: bool,
}

impl PlaceJob {
    pub(crate) fn run(self) -> Done {
        Done::Placed {
            file: self.file,
            version: self.version,
            placed: model::land(&self.annotated, &self.diff, self.paint),
            diff: self.diff,
        }
    }
}

/// What a job is for, to tell whether it's already running: the file's
/// position and version, and what of it. A job for an older version of a
/// file never holds back the one for its current version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    file: usize,
    version: u64,
    of: Of,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    Diff,
    /// With the generation of the annotations placed.
    Place(u64),
    Emphasis(usize),
    Structural,
    GapSyntax(usize, document::Side),
    Scopes,
    Outline,
    Lens,
    Skim,
    /// With the search's id: a running scan for an older search doesn't
    /// hold back one for the new.
    Search(u64),
    Find(u64),
    Render(u64),
    /// Not a file's: its key's file and version are [`NO_FILE`].
    ListPaths(u64),
    Score(u64),
    Navigator(u64),
    Lookup(u64),
    PeekCode(u64),
    References(u64),
    Uses(u64),
    Sort(u64),
    Overview(u64),
    Purpose(u64),
    Proof(u64),
}

/// The file and version of a key for work no file has.
const NO_FILE: usize = usize::MAX;

impl Job {
    fn key(&self) -> Key {
        let (file, version, of) = match self {
            Self::Diff { file, version, .. } => (file, version, Of::Diff),
            Self::Place(job) => (&job.file, &job.version, Of::Place(job.annotated.generation)),
            Self::Emphasis {
                file,
                version,
                hunk,
                ..
            } => (file, version, Of::Emphasis(*hunk)),
            Self::Structural { file, version, .. } => (file, version, Of::Structural),
            Self::GapSyntax {
                file,
                version,
                gap,
                side,
                ..
            } => (file, version, Of::GapSyntax(*gap, *side)),
            Self::Scopes { file, version, .. } => (file, version, Of::Scopes),
            Self::Outline { file, version, .. } => (file, version, Of::Outline),
            Self::Lens(job) => (&job.file, &job.version, Of::Lens),
            Self::Skim(job) => (&job.file, &job.version, Of::Skim),
            Self::Search {
                file, version, id, ..
            } => (file, version, Of::Search(*id)),
            Self::Find {
                file, version, id, ..
            } => (file, version, Of::Find(*id)),
            Self::Render(job) => (&job.file, &job.version, Of::Render(job.id)),
            Self::ListPaths { id, .. } => (&NO_FILE, &0, Of::ListPaths(*id)),
            Self::Score { id, .. } => (&NO_FILE, &0, Of::Score(*id)),
            Self::Navigator(job) => (&NO_FILE, &0, Of::Navigator(job.id)),
            Self::Lookup(job) => (&NO_FILE, &0, Of::Lookup(job.id)),
            Self::PeekCode(job) => (&NO_FILE, &0, Of::PeekCode(job.id)),
            Self::References(job) => (&NO_FILE, &0, Of::References(job.id)),
            Self::Uses(job) => (&NO_FILE, &0, Of::Uses(job.id)),
            Self::Sort(job) => (&NO_FILE, &0, Of::Sort(job.id)),
            Self::Overview(job) => (&NO_FILE, &0, Of::Overview(job.id)),
            Self::Purpose { id, .. } => (&NO_FILE, &0, Of::Purpose(*id)),
            Self::Proof { id, .. } => (&NO_FILE, &0, Of::Proof(*id)),
        };
        Key {
            file: *file,
            version: *version,
            of,
        }
    }
}

/// A finished job, with the position and version of the file it was asked
/// for (see [`Job`]).
pub(crate) enum Done {
    Diff {
        file: usize,
        version: u64,
        result: Result<Box<File>, String>,
        /// Where the job's annotations landed on the diff.
        placed: Option<model::Landed>,
    },
    /// Where the file's annotations landed on its line diff `diff`, as for
    /// [`Done::Diff`]: the file may have been diffed again since, within
    /// the version.
    Placed {
        file: usize,
        version: u64,
        diff: Arc<FileDiff>,
        placed: model::Landed,
    },
    Emphasis {
        file: usize,
        version: u64,
        /// The diff `hunk` is of: the file may have been diffed again since,
        /// within the version.
        diff: Arc<FileDiff>,
        hunk: usize,
        emphasis: Vec<Emphasis>,
        syntax: Option<HunkSyntax>,
    },
    Structural {
        file: usize,
        version: u64,
        /// The diff it was computed from: the file may have been diffed
        /// again since.
        diff: Arc<FileDiff>,
        result: Option<Result<Structural, Unavailable>>,
    },
    GapSyntax {
        file: usize,
        version: u64,
        /// The diff `gap` is of, as for [`Done::Emphasis`].
        diff: Arc<FileDiff>,
        gap: usize,
        side: document::Side,
        spans: Option<Spans>,
    },
    /// The file's definitions are found, in its syntax slot.
    Scopes { file: usize, version: u64 },
    /// The file's outline, or why there's none.
    Outline {
        file: usize,
        version: u64,
        result: Result<Read, String>,
    },
    /// What the outline's rows say of uses, as ask `id` wanted it.
    Uses { id: u64, answers: Vec<Answer> },
    /// The outline's changes on their pages, as sort `id` wanted them and
    /// [`SortJob::run`] says.
    Sorted {
        id: u64,
        sorted: Result<Box<Placing>, Vec<BString>>,
    },
    /// The lines of each of the file's `entries`, as [`LensJob::run`] says.
    Lens {
        file: usize,
        version: u64,
        entries: Arc<[Entry]>,
        lines: Option<Arc<[Option<Lines>]>>,
    },
    /// What may fold of the file, as [`SkimJob::run`] says.
    Skim {
        file: usize,
        version: u64,
        skimmed: Option<Skimmed>,
    },
    /// What the overview says, as ask `id` wanted it.
    Overview { id: u64, model: Box<Model> },
    /// What ask `id` found the change is for.
    Purpose { id: u64, purpose: Purpose },
    /// The code that ask `id` wanted.
    Proof { id: u64, excerpts: Vec<Excerpt> },
    /// A file's matches of search `id`; `None` when it can't be read.
    Search {
        file: usize,
        version: u64,
        id: u64,
        count: Option<usize>,
    },
    /// The matches of search `id` in the file shown, as `diff` with
    /// `hidden` lines, read on `reading`, and its blocks of
    /// `blocks_version` have them; `None` when the scan was stopped.
    Found {
        file: usize,
        version: u64,
        id: u64,
        diff: Option<Arc<FileDiff>>,
        hidden: Vec<Range<usize>>,
        reading: Option<document::Reading>,
        blocks_version: u64,
        matches: Option<Matches>,
    },
    /// The rendered view of `diff` for render `id`: why there's none as
    /// `Err(Some(..))`, or `Err(None)` when it was cancelled.
    Rendered {
        file: usize,
        version: u64,
        id: u64,
        diff: Arc<FileDiff>,
        result: Result<Box<File>, Option<String>>,
    },
    /// Line counts from the background pass, a chunk at a time, each with
    /// its file's position and version. A file that can't be read counts
    /// as nothing changed.
    Counts { counts: Vec<(usize, u64, Counts)> },
    /// The files at `snapshot` for listing `id`, or why they can't be
    /// listed: `Err(None)` when it was stopped.
    Listed {
        snapshot: Snapshot,
        id: u64,
        result: Result<Arc<Paths>, Option<String>>,
    },
    /// The matches of query `id` among the candidates it was asked for,
    /// best first; `None` when it was stopped.
    Scored {
        id: u64,
        matches: Option<Vec<(i64, usize)>>,
    },
    /// The navigator of `side` asked for as `id`, with the generation of
    /// the helper holding it, or why there's none.
    Navigator {
        side: document::Side,
        id: u64,
        result: Result<(u64, Opened), Unanswered>,
    },
    /// Lookup `id`'s answer.
    Looked {
        id: u64,
        result: Result<Looked, Unanswered>,
    },
    /// The peek's code for request `id`, or why there's none.
    PeekCode {
        id: u64,
        result: Result<Code, String>,
    },
    /// A step of reference search `id`.
    Referenced {
        id: u64,
        result: Result<Referenced, Unanswered>,
    },
}

impl Done {
    /// The job this answers, as [`Job::key`] names it; a chunk of the count
    /// pass answers none. A key that differs from the job's leaves the job
    /// counted as running, never to be asked again.
    fn job(&self) -> Option<Key> {
        let (file, version, of) = match *self {
            Self::Diff { file, version, .. } => (file, version, Of::Diff),
            Self::Placed {
                file,
                version,
                placed: model::Landed { generation, .. },
                ..
            } => (file, version, Of::Place(generation)),
            Self::Emphasis {
                file,
                version,
                hunk,
                ..
            } => (file, version, Of::Emphasis(hunk)),
            Self::Structural { file, version, .. } => (file, version, Of::Structural),
            Self::GapSyntax {
                file,
                version,
                gap,
                side,
                ..
            } => (file, version, Of::GapSyntax(gap, side)),
            Self::Scopes { file, version } => (file, version, Of::Scopes),
            Self::Outline { file, version, .. } => (file, version, Of::Outline),
            Self::Lens { file, version, .. } => (file, version, Of::Lens),
            Self::Skim { file, version, .. } => (file, version, Of::Skim),
            Self::Search {
                file, version, id, ..
            } => (file, version, Of::Search(id)),
            Self::Found {
                file, version, id, ..
            } => (file, version, Of::Find(id)),
            Self::Rendered {
                file, version, id, ..
            } => (file, version, Of::Render(id)),
            Self::Counts { .. } => return None,
            Self::Listed { id, .. } => (NO_FILE, 0, Of::ListPaths(id)),
            Self::Scored { id, .. } => (NO_FILE, 0, Of::Score(id)),
            Self::Navigator { id, .. } => (NO_FILE, 0, Of::Navigator(id)),
            Self::Looked { id, .. } => (NO_FILE, 0, Of::Lookup(id)),
            Self::PeekCode { id, .. } => (NO_FILE, 0, Of::PeekCode(id)),
            Self::Referenced { id, .. } => (NO_FILE, 0, Of::References(id)),
            Self::Uses { id, .. } => (NO_FILE, 0, Of::Uses(id)),
            Self::Sorted { id, .. } => (NO_FILE, 0, Of::Sort(id)),
            Self::Overview { id, .. } => (NO_FILE, 0, Of::Overview(id)),
            Self::Purpose { id, .. } => (NO_FILE, 0, Of::Purpose(id)),
            Self::Proof { id, .. } => (NO_FILE, 0, Of::Proof(id)),
        };
        Some(Key { file, version, of })
    }

    /// The position and version of the file this is for; `None` for a
    /// chunk of the count pass, whose files carry their own, and for work
    /// no file has.
    pub(crate) fn file(&self) -> Option<(usize, u64)> {
        self.job()
            .filter(|k| k.file != NO_FILE)
            .map(|k| (k.file, k.version))
    }
}

/// Files counted per [`Done::Counts`]: enough to keep events few, few
/// enough that counts appear steadily.
const COUNT_CHUNK: usize = 32;

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    /// How many jobs wait, read between the files of a chunk of the count
    /// pass without taking the lock. Changed only under it.
    waiting: AtomicUsize,
    /// How many jobs are being run, likewise.
    running: AtomicUsize,
    /// Where the count pass finds files counted before and keeps the rest;
    /// `None` without a disk cache.
    stats: Option<StatStore>,
}

impl Shared {
    fn new(queue: Queue) -> Self {
        let stats = queue.settings.cache.clone().map(StatStore::new);
        Self {
            queue: Mutex::new(queue),
            ready: Condvar::new(),
            waiting: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            stats,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Queue {
    waiting: VecDeque<Job>,
    /// Jobs taken by a worker whose result the viewer hasn't taken yet
    /// ([`Pool::finish`]). Until then the result may still make the job
    /// unwanted, so asking for it again would run it twice; from then on
    /// the viewer's next ask is the one that counts.
    running: Vec<Key>,
    /// Workers at the outline's jobs, and how many may be at a time: fewer
    /// than there are where there are several. A parse can take seconds,
    /// and the diff's jobs, which come before any of the outline's, would
    /// wait for one if each worker had one.
    outlining: usize,
    outliners: usize,
    /// Languages whose highlight queries to compile ahead of their first
    /// file being highlighted, taken only when nothing is waiting, one at a
    /// time: a compile can take 140ms (Swift), and three at once would
    /// leave no worker for what comes on screen meanwhile.
    preparing: VecDeque<Language>,
    /// A worker is compiling one of `preparing`.
    compiling: bool,
    /// The count pass, taken only when nothing is waiting or to compile.
    /// It's set once per list rather than with every frame's jobs, since it
    /// covers every file.
    counting: VecDeque<Counted>,
    /// Which count pass `counting` is, so a chunk of a replaced one doesn't
    /// hand its uncounted files back to the new one.
    pass: u64,
    /// Chunks of the count pass being counted.
    chunks: usize,
    /// The rest of the diff's outlines, read for what their files use: taken
    /// one at a time and only when there's nothing else to do. Set once per
    /// list, as the count pass is.
    reading: VecDeque<Counted>,
    /// They're read for the overview too, imports found among these. That
    /// waits for all of them, so the threads that count read them as well.
    reading_for: Option<Arc<Sides>>,
    /// How many of the threads that count are reading, and how many may at
    /// a time: a core is left for the UI.
    spares_reading: usize,
    spares: usize,
    /// The files and versions whose outlines were taken as jobs meanwhile,
    /// not to be read twice.
    read: HashSet<(usize, u64)>,
    /// What jobs are done with; set before any job is.
    settings: Settings,
    /// The viewer's annotations as last published, read as each diff
    /// comes so one in flight when they change still gets them.
    annotations: Arc<AnnotationSet>,
}

impl Queue {
    fn new(settings: Settings) -> Self {
        Self {
            annotations: Arc::default(),
            waiting: VecDeque::new(),
            running: Vec::new(),
            outlining: 0,
            outliners: 1,
            preparing: VecDeque::new(),
            compiling: false,
            counting: VecDeque::new(),
            pass: 0,
            chunks: 0,
            reading: VecDeque::new(),
            reading_for: None,
            spares_reading: 0,
            spares: 0,
            read: HashSet::new(),
            settings,
        }
    }

    /// The next of [`Queue::reading`] to read.
    fn next_read(&mut self) -> Option<Job> {
        let read = &self.read;
        let next = std::iter::from_fn(|| self.reading.pop_front())
            .find(|(file, version, _)| !read.contains(&(*file, *version)));
        let sides = self.reading_for.clone();
        if self.reading.is_empty() {
            self.reading_for = None;
        }
        let (file, version, change) = next?;
        Some(Job::Outline {
            file,
            version,
            change,
            diff: None,
            sides,
        })
    }
}

/// A file for the count pass, or to read the outline of: its position,
/// version and change.
pub(crate) type Counted = (usize, u64, FileChange);

pub(crate) struct Pool {
    shared: Arc<Shared>,
    /// The threads that only count, started with the first count pass so
    /// they don't hold up the first paint: how many, and what with.
    counters: Mutex<Option<(usize, Repo, Sender<Event>)>>,
}

#[derive(Clone)]
pub(crate) struct Settings {
    pub options: Options,
    /// Files get syntax slots only with this set.
    pub highlight: bool,
    /// What highlighting and the syntax diff detect languages with.
    pub grammars: &'static Registry,
    pub cache: Option<Cache>,
}

impl Settings {
    /// The core's per-file work, with these grammars and cache.
    fn prepare(&self) -> Prepare<'_> {
        File::prepare(self.grammars, self.cache.as_ref())
    }
}

impl Pool {
    /// Without a repository (a piped diff), only piped files are diffed.
    pub(crate) fn new(
        repo: Option<&Repo>,
        settings: &Settings,
        tx: &Sender<Event>,
    ) -> io::Result<Self> {
        let cores = thread::available_parallelism().map_or(2, std::num::NonZero::get);
        // One core stays free for the UI and the enumeration.
        let threads = cores.saturating_sub(1).clamp(1, 3);
        let shared = Arc::new(Shared::new(Queue {
            outliners: threads.saturating_sub(1).max(1),
            spares: cores.saturating_sub(threads + 1),
            ..Queue::new(settings.clone())
        }));
        for _ in 0..threads {
            let (shared, repo, tx) = (Arc::clone(&shared), repo.cloned(), tx.clone());
            thread::Builder::new()
                .name("dffy-diff".into())
                .spawn(move || work(&shared, repo.as_ref(), &tx, false))?;
        }
        // The count pass also takes the cores left over, the UI's included:
        // it starts once the list is complete, and these threads stop
        // between files whenever a job waits or runs.
        let counters = repo
            .filter(|_| cores > threads)
            .map(|r| (cores - threads, r.clone(), tx.clone()));
        Ok(Self {
            shared,
            counters: Mutex::new(counters),
        })
    }

    /// Diffs and highlights with these from the next job on.
    pub(crate) fn set(&self, highlight: bool, whitespace: dffy_core::diff::Whitespace) {
        let mut queue = self.shared.lock();
        queue.settings.highlight = highlight;
        queue.settings.options.whitespace = whitespace;
    }

    /// Replaces the waiting jobs with `jobs`, most wanted first. Jobs that
    /// are running, or whose result the viewer hasn't taken yet, aren't
    /// queued again.
    pub(crate) fn replace(&self, jobs: Vec<Job>) {
        let mut queue = self.shared.lock();
        let Queue {
            waiting, running, ..
        } = &mut *queue;
        waiting.clear();
        waiting.extend(jobs.into_iter().filter(|j| !running.contains(&j.key())));
        self.shared.waiting.store(waiting.len(), Ordering::Relaxed);
        self.shared.ready.notify_all();
    }

    /// Places `annotations` on the diffs that come from now on.
    pub(crate) fn annotate(&self, annotations: AnnotationSet) {
        self.shared.lock().annotations = Arc::new(annotations);
    }

    /// The viewer took `done`: its job may be asked for again.
    pub(crate) fn finish(&self, done: &Done) {
        if let Some(job) = done.job() {
            self.shared.lock().running.retain(|k| *k != job);
        }
    }

    /// Compiles the highlight queries of `languages` once nothing else is
    /// waiting, in order.
    pub(crate) fn prepare(&self, languages: Vec<Language>) {
        self.shared.lock().preparing.extend(languages);
        self.shared.ready.notify_all();
    }

    /// Writes the counts kept for the disk cache now, or waits for the
    /// write under way. The pool writes them itself after each pass.
    pub(crate) fn flush(&self) {
        if let Some(stats) = &self.shared.stats {
            stats.flush();
        }
    }

    /// Reads the outlines of `files`, in order, whenever there's nothing
    /// else to do, in place of those it was reading; an empty list stops.
    /// With `sides` they're for the overview too.
    pub(crate) fn read(&self, files: Vec<Counted>, sides: Option<Arc<Sides>>) {
        let mut queue = self.shared.lock();
        queue.reading_for = sides.filter(|_| !files.is_empty());
        queue.reading = files.into();
        queue.read = HashSet::new();
        self.shared.ready.notify_all();
    }

    /// Replaces the count pass with `files`, in the order to count them;
    /// an empty list cancels it.
    pub(crate) fn count(&self, files: Vec<Counted>) {
        let counters = self
            .counters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((n, repo, tx)) = counters {
            // Counting reads each blob once: a cache of them would only
            // hold copies.
            for _ in 0..n {
                let (shared, repo, tx) = (
                    Arc::clone(&self.shared),
                    repo.without_object_cache(),
                    tx.clone(),
                );
                // One that can't start leaves the count pass to the others.
                drop(
                    thread::Builder::new()
                        .name("dffy-count".into())
                        .spawn(move || work(&shared, Some(&repo), &tx, true)),
                );
            }
        }
        let mut queue = self.shared.lock();
        queue.counting = files.into();
        queue.pass += 1;
        self.shared.ready.notify_all();
    }
}

/// What a worker takes next, a job, a query to compile, a chunk of the
/// count pass (of pass `u64`) or a file to read behind all else, with the
/// settings to do it with.
enum Work {
    Job(Job, Settings),
    Prepare(Language),
    Count(Vec<Counted>, u64, Settings),
    /// A job that doesn't count as running, which would keep the count pass
    /// to fewer threads for as long as there are files to read.
    Read(Job, Settings),
}

/// Waits for the next job, or with none waiting a query to compile, then a
/// chunk of the count pass, then a file to read. A `counter` takes only
/// chunks and the files the overview waits for, and only while no job waits
/// or runs.
fn next(shared: &Shared, counter: bool) -> Work {
    let mut q = shared.lock();
    loop {
        if !counter {
            let outline = (q.waiting.front()).is_some_and(|job| {
                matches!(
                    job,
                    Job::Outline { .. } | Job::Uses(_) | Job::Sort(_) | Job::Overview(_)
                )
            });
            if outline && q.outlining >= q.outliners {
                // Free for what comes before it.
                q = shared.ready.wait(q).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            if let Some(job) = q.waiting.pop_front() {
                q.outlining += usize::from(outline);
                shared.waiting.store(q.waiting.len(), Ordering::Relaxed);
                shared.running.fetch_add(1, Ordering::Relaxed);
                q.running.push(job.key());
                if let Job::Outline { file, version, .. } = &job
                    && !q.reading.is_empty()
                {
                    q.read.insert((*file, *version));
                }
                return Work::Job(job, q.settings.clone());
            }
            if !q.compiling
                && let Some(language) = q.preparing.pop_front()
            {
                q.compiling = true;
                return Work::Prepare(language);
            }
        }
        let idle = !counter || q.waiting.is_empty() && shared.running.load(Ordering::Relaxed) == 0;
        if idle && !q.counting.is_empty() {
            let n = q.counting.len().min(COUNT_CHUNK);
            let chunk = q.counting.drain(..n).collect();
            q.chunks += 1;
            return Work::Count(chunk, q.pass, q.settings.clone());
        }
        let reads = if counter {
            idle && q.reading_for.is_some() && q.spares_reading < q.spares
        } else {
            q.outlining < q.outliners
        };
        if reads && let Some(job) = q.next_read() {
            if counter {
                q.spares_reading += 1;
            } else {
                q.outlining += 1;
            }
            q.running.push(job.key());
            return Work::Read(job, q.settings.clone());
        }
        q = shared.ready.wait(q).unwrap_or_else(PoisonError::into_inner);
    }
}

/// Whether `change` is a conflicted file shown as its working-tree file,
/// or as gone from it: one whose conflicts can be resolved there.
fn in_worktree_conflict(change: &FileChange) -> bool {
    change.status == Status::Unmerged
        && matches!(change.new, Some(Side::Worktree { .. }) | None)
        && !matches!(change.old, Some(Side::Worktree { .. }))
}

/// A file's diff: a piped file's read back, or diffed from `repo`; for a
/// conflicted file, with its conflicts, or the preview of `choices`; for an
/// `unchanged` one, its every line.
fn diff(
    repo: Option<&Repo>,
    settings: &Settings,
    change: FileChange,
    piped: Option<Arc<PipedFile>>,
    choices: Option<Arc<Choices>>,
    unchanged: bool,
) -> Result<Box<File>, String> {
    let options = &settings.options;
    match (piped, repo) {
        (Some(piped), _) => super::piped::read(&piped, change)
            .map(Box::new)
            .map_err(|e| format!("reading the diff back failed: {e}")),
        (None, Some(repo)) => repo
            .file_diff(change, options)
            .map(|fd| {
                let prepare = settings.prepare();
                let (whitespace, highlight) = (options.whitespace, settings.highlight);
                Box::new(if unchanged {
                    prepare.unchanged(fd, highlight)
                } else if in_worktree_conflict(&fd.change) {
                    let conflicts = repo.conflicts(&fd);
                    prepare.conflicted(fd, conflicts, choices, whitespace, highlight)
                } else {
                    prepare.file(fd, whitespace, highlight)
                })
            })
            .map_err(|e| e.to_string()),
        (None, None) => Err("there's no repository to diff this file in".to_owned()),
    }
}

/// Each file's added and removed lines, for the tree, until a job waits
/// (or for a `counter`, runs); a file that can't be read counts as nothing
/// changed. Returns the counts and the files left uncounted.
fn count(
    shared: &Shared,
    repo: Option<&Repo>,
    settings: &Settings,
    files: Vec<Counted>,
    counter: bool,
) -> (Vec<(usize, u64, Counts)>, Vec<Counted>) {
    let whitespace = settings.options.whitespace;
    let mut out = Vec::with_capacity(files.len());
    let mut files = files.into_iter();
    for (file, version, change) in files.by_ref() {
        let stat = repo
            .and_then(|r| match &shared.stats {
                Some(stats) => stats.stat(r, &change, whitespace).ok(),
                None => r.stat(&change, whitespace).ok(),
            })
            .unwrap_or_default();
        out.push((
            file,
            version,
            Counts {
                added: stat.added,
                removed: stat.removed,
            },
        ));
        if shared.waiting.load(Ordering::Relaxed) > 0
            || counter && shared.running.load(Ordering::Relaxed) > 0
        {
            break;
        }
    }
    (out, files.collect())
}

/// Takes work until nobody listens. A job stays in the running list after
/// it's done, until the viewer takes its result ([`Pool::finish`]).
fn work(shared: &Shared, repo: Option<&Repo>, tx: &Sender<Event>, counter: bool) {
    loop {
        let (done, pass_done) = match next(shared, counter) {
            Work::Job(job, settings) => {
                let paint = matches!(job, Job::Diff { paint: true, .. });
                let mut done = run_pushing(job, repo, &settings, Some(tx));
                if let Done::Diff {
                    result: Ok(loaded),
                    placed,
                    ..
                } = &mut done
                {
                    let annotations = Arc::clone(&shared.lock().annotations);
                    *placed = place_on(&annotations, loaded, paint);
                }
                let mut q = shared.lock();
                shared.running.fetch_sub(1, Ordering::Relaxed);
                let outline = matches!(
                    done,
                    Done::Outline { .. }
                        | Done::Uses { .. }
                        | Done::Sorted { .. }
                        | Done::Overview { .. }
                );
                q.outlining -= usize::from(outline);
                if outline || !q.counting.is_empty() {
                    shared.ready.notify_all();
                }
                (done, false)
            }
            Work::Read(job, settings) => {
                let done = run(job, repo, &settings);
                let mut q = shared.lock();
                if counter {
                    q.spares_reading -= 1;
                } else {
                    q.outlining -= 1;
                }
                shared.ready.notify_all();
                (done, false)
            }
            Work::Prepare(language) => {
                language.prepare();
                language.prepare_scopes();
                shared.lock().compiling = false;
                shared.ready.notify_all();
                continue;
            }
            Work::Count(files, pass, settings) => {
                let (counts, left) = count(shared, repo, &settings, files, counter);
                let mut q = shared.lock();
                if pass == q.pass {
                    for file in left.into_iter().rev() {
                        q.counting.push_front(file);
                    }
                }
                q.chunks -= 1;
                (
                    Done::Counts { counts },
                    q.chunks == 0 && q.counting.is_empty(),
                )
            }
        };
        if tx.send(Event::Diffed(done)).is_err() {
            return;
        }
        if pass_done && let Some(stats) = &shared.stats {
            stats.flush();
        }
    }
}

pub(crate) fn run(job: Job, repo: Option<&Repo>, settings: &Settings) -> Done {
    run_pushing(job, repo, settings, None)
}

/// [`run`], with what a navigator helper this job starts pushes of its
/// index going to `pushes` as [`Event::IndexBuilt`].
#[expect(clippy::too_many_lines, reason = "an arm per kind of job")]
pub(crate) fn run_pushing(
    job: Job,
    repo: Option<&Repo>,
    settings: &Settings,
    pushes: Option<&Sender<Event>>,
) -> Done {
    match job {
        Job::Diff {
            file,
            version,
            change,
            piped,
            choices,
            unchanged,
            ..
        } => Done::Diff {
            file,
            version,
            result: diff(repo, settings, change, piped, choices, unchanged),
            placed: None,
        },
        Job::Place(job) => job.run(),
        Job::Emphasis {
            file,
            version,
            hunk,
            diff,
            syntax,
        } => {
            let (emphasis, syntax) = settings.prepare().emphasis(&diff, hunk, syntax.as_ref());
            Done::Emphasis {
                file,
                version,
                hunk,
                emphasis,
                syntax,
                diff,
            }
        }
        Job::Search {
            file,
            version,
            within,
            threads,
            needle,
            id,
            live,
        } => {
            // Only their text counts here.
            let blocks = view::thread_blocks(&threads, |i, _| u32::try_from(i).ok().map(BlockId));
            let stop = || live.load(Ordering::Relaxed) != id;
            let find = |diff: &FileDiff, reading: Option<&document::Reading>| {
                // Read alone, a file shows whole: nothing is hidden.
                let hidden = reading.and_then(|r| r.side).map(|_| &[][..]);
                document::find(diff, hidden, reading, &blocks, &needle, stop)
            };
            let found = match within {
                Within::Nothing => document::find_blocks(&blocks, &needle, stop),
                Within::Diff(diff, reading) => find(&diff, reading.as_ref()),
                Within::Change(change, piped, part) => {
                    (diff(repo, settings, change, piped, None, false).ok()).and_then(|read| {
                        let reading = match part {
                            Part::All => None,
                            // Which hunks show otherwise is of the diff shown.
                            Part::Side(side) => Some(document::Reading {
                                side: Some(side),
                                opened: Vec::new(),
                                folded: Arc::default(),
                                structural: None,
                            }),
                            Part::Some(shows) => read.reading(shows),
                        };
                        find(read.diff(), reading.as_ref())
                    })
                }
            };
            Done::Search {
                file,
                version,
                id,
                count: found.map(|m| m.len()),
            }
        }
        Job::Find {
            file,
            version,
            diff,
            hidden,
            reading,
            blocks,
            blocks_version,
            needle,
            id,
            live,
        } => Done::Found {
            file,
            version,
            id,
            matches: find(
                diff.as_deref(),
                (&hidden, reading.as_ref()),
                &blocks,
                &needle,
                || live.load(Ordering::Relaxed) != id,
            ),
            diff,
            hidden,
            reading,
            blocks_version,
        },
        Job::Structural {
            file,
            version,
            diff,
        } => Done::Structural {
            file,
            version,
            result: settings.prepare().structural(&diff),
            diff,
        },
        Job::GapSyntax {
            file,
            version,
            gap,
            side,
            lines,
            diff,
            syntax,
        } => Done::GapSyntax {
            file,
            version,
            gap,
            side,
            spans: settings.prepare().gap_syntax(&diff, &syntax, side, lines),
            diff,
        },
        Job::Scopes {
            file,
            version,
            diff,
            syntax,
        } => {
            settings.prepare().scopes(&diff, &syntax);
            Done::Scopes { file, version }
        }
        Job::Render(job) => Done::Rendered {
            file: job.file,
            version: job.version,
            id: job.id,
            result: render(&job, settings),
            diff: job.diff,
        },
        Job::ListPaths { snapshot, id, live } => Done::Listed {
            snapshot,
            id,
            result: match repo {
                Some(repo) => {
                    Paths::list(repo, snapshot, || live.load(Ordering::Relaxed) != id).map(Arc::new)
                }
                None => Err(Some("there's no repository to list".to_owned())),
            },
        },
        Job::Score {
            paths,
            candidates,
            query,
            id,
            live,
        } => Done::Scored {
            id,
            matches: paths.score(&query, &candidates, || live.load(Ordering::Relaxed) != id),
        },
        Job::Navigator(job) => Done::Navigator {
            side: job.side,
            id: job.id,
            result: navigator(&job, repo, settings, pushes),
        },
        Job::Lookup(job) => Done::Looked {
            id: job.id,
            result: lookup(&job, repo),
        },
        Job::PeekCode(job) => Done::PeekCode {
            id: job.id,
            result: peek_code(&job, repo),
        },
        Job::References(job) => Done::Referenced {
            id: job.id,
            result: references(&job),
        },
        Job::Outline {
            file,
            version,
            change,
            diff,
            sides,
        } => Done::Outline {
            file,
            version,
            result: outline(repo, settings, (change, diff), sides.as_deref()),
        },
        Job::Uses(job) => Done::Uses {
            id: job.id,
            answers: job.links.answer(&job.asks),
        },
        Job::Sort(job) => Done::Sorted {
            id: job.id,
            sorted: job.run(repo, settings).map(Box::new),
        },
        Job::Lens(job) => job.run(repo, settings),
        Job::Skim(job) => job.run(repo, &settings.options),
        Job::Overview(job) => {
            let whole = job.whole.as_deref().map(|sides| Whole {
                sides,
                options: &settings.options,
                places: job.places,
                subject: job.subject.as_ref(),
                only: job.only.as_deref(),
                others: &job.others,
            });
            let said = (job.summary.as_deref(), &job.now[..]);
            let gather = job.gather;
            let model = gather.model(&job.links, whole.as_ref(), said, repo, settings.grammars);
            Done::Overview {
                id: job.id,
                model: Box::new(model),
            }
        }
        Job::Purpose { id, revisions } => Done::Purpose {
            id,
            purpose: repo.map_or(Purpose::Nothing, |repo| Purpose::read(repo, &revisions)),
        },
        Job::Proof { id, wanted } => Done::Proof {
            id,
            excerpts: Excerpt::read(
                &wanted,
                repo,
                (settings.options.whitespace, settings.highlight),
                settings.grammars,
            ),
        },
    }
}

/// A [`Job::Outline`]'s outline, of the diff as it's shown.
fn outline(
    repo: Option<&Repo>,
    settings: &Settings,
    (change, diff): (FileChange, Option<Arc<FileDiff>>),
    sides: Option<&Sides>,
) -> Result<Read, String> {
    let repo = repo.ok_or("there's no repository to read this file from")?;
    let (options, grammars) = (&settings.options, settings.grammars);
    let mut diff = match diff {
        Some(diff) => Arc::unwrap_or_clone(diff),
        None => (repo.file_diff(change, options)).map_err(|e| e.to_string())?,
    };
    repo.identify(&mut diff);
    let Some(sides) = sides else {
        return Read::of(&diff, grammars);
    };
    let (outline, facts) =
        (sides.read(&diff, (repo, options), grammars)).map_err(|e| e.to_string())?;
    Ok(Read::new(&diff, outline, Some(Box::new(facts)), grammars))
}

impl Read {
    pub(crate) fn of(diff: &FileDiff, grammars: &Registry) -> Result<Self, String> {
        let outline = Outline::of(diff, grammars).map_err(|e| e.to_string())?;
        Ok(Self::new(diff, outline, None, grammars))
    }

    fn new(
        diff: &FileDiff,
        outline: Outline,
        facts: Option<Box<Facts>>,
        grammars: &Registry,
    ) -> Self {
        Self {
            mentions: Mentions::of(diff, &outline, grammars),
            entries: entries(diff, &outline),
            outline,
            facts,
        }
    }
}

/// A step of a [`Job::References`]: its search started by the first, then
/// the files the helper gets through in [`REFERENCES_STEP`], at least one.
/// The search's id is never held across a request to the helper.
fn references(job: &ReferencesJob) -> Result<Referenced, Unanswered> {
    let kept = *job.search.lock().unwrap_or_else(PoisonError::into_inner);
    let id = if let Some(id) = kept {
        id
    } else {
        let origin = (job.origin.path.as_slice(), job.origin.language.name());
        let id = (job.helper).start_search(
            job.navigator,
            "references",
            &job.name,
            origin,
            (0, job.filter),
        )?;
        let mut search = job.search.lock().unwrap_or_else(PoisonError::into_inner);
        match *search {
            // Another step started one meanwhile: that one goes on.
            Some(other) => {
                drop(search);
                job.helper.close_search(id);
                other
            }
            None => *search.insert(id),
        }
    };
    // Its peek closed while the search started, before there was an id to
    // close it by.
    if kept.is_none() && job.cancel.is_set() {
        job.helper.close_search(id);
        return Err(Unanswered::Cancelled);
    }
    let step = (job.helper).step_references(
        id,
        (REFERENCES_STEP, None, job.past_cap),
        Some(&job.cancel),
    )?;
    if job.cancel.is_set() {
        return Err(Unanswered::Cancelled);
    }
    Ok(Referenced {
        hits: step.hits,
        files: step.files,
        searched: step.searched,
        done: step.done,
        indexed: step.indexed,
    })
}

/// The helper to ask, with its generation: the one in `slot`, or one
/// started now in the repository's working tree when there's none or the
/// one of generation `gone` failed and nothing replaced it yet. What it
/// pushes goes to `pushes`, tagged with its generation.
fn helper(
    slot: &HelperSlot,
    (repo, settings): (&Repo, &Settings),
    gone: Option<(u64, &str)>,
    pushes: Option<&Sender<Event>>,
) -> Result<(u64, Helper), Unanswered> {
    let unavailable =
        |why: String| Unanswered::Unavailable(format!("definitions unavailable: {why}"));
    let root = repo
        .workdir()
        .or_else(|| repo.git_dir())
        .ok_or_else(|| unavailable("there's no repository to look names up in".to_owned()))?;
    let cache = (settings.cache.as_ref()).ok_or_else(|| unavailable(NO_CACHE.to_owned()))?;
    let mut helpers = slot.lock().unwrap_or_else(PoisonError::into_inner);
    helpers
        .get(gone, |generation| {
            let forward = pushes.cloned().map(|tx| {
                Box::new(move |pushed: Pushed| {
                    tx.send(Event::IndexBuilt { generation, pushed }).ok();
                }) as Box<dyn Fn(Pushed) + Send>
            });
            Helper::start(root, cache, 1, forward)
        })
        .map_err(Unanswered::Unavailable)
}

/// A [`Job::Navigator`]'s navigator, held by the helper, and the helper's
/// generation: what differs between the diff's snapshots listed whole,
/// past any path the view filters by. A helper gone is started again,
/// once, unless the helpers keep exiting.
fn navigator(
    job: &NavigatorJob,
    repo: Option<&Repo>,
    settings: &Settings,
    pushes: Option<&Sender<Event>>,
) -> Result<(u64, Opened), Unanswered> {
    let repo = repo.ok_or_else(|| {
        Unanswered::Unavailable("there's no repository to look names up in".to_owned())
    })?;
    let open = |helper: &Helper| helper.open(job.snapshots, job.side, settings.options.whitespace);
    let (generation, first) = helper(&job.helper, (repo, settings), None, pushes)?;
    match open(&first) {
        Err(refused) if refused.helper_gone() => {
            let gone = Some((generation, refused.message.as_str()));
            let (generation, again) = helper(&job.helper, (repo, settings), gone, pushes)?;
            match open(&again) {
                Ok(opened) => Ok((generation, opened)),
                Err(refused) if refused.helper_gone() => Err(Unanswered::Unavailable(format!(
                    "definitions unavailable: {}",
                    refused.message
                ))),
                Err(refused) => Err(Unanswered::Failed(refused.message)),
            }
        }
        Err(refused) => Err(Unanswered::Failed(refused.message)),
        Ok(opened) => Ok((generation, opened)),
    }
}

/// A [`Job::Lookup`]'s answer: the definitions found, or the text
/// search's lines, with the first line of each of the first.
fn lookup(job: &LookupJob, repo: Option<&Repo>) -> Result<Looked, Unanswered> {
    let repo = repo.ok_or_else(|| {
        Unanswered::Unavailable("there's no repository to look names up in".to_owned())
    })?;
    let cancel = &*job.cancel;
    let origin = (job.origin.path.as_slice(), job.origin.language.name());
    let mut looked = if job.text {
        let search = (job.helper).start_search(
            job.navigator,
            "text",
            &job.name,
            origin,
            (TEXT_MATCHES, navigate::Filter::default()),
        )?;
        let mut candidates = Vec::new();
        let done = loop {
            let step = (job.helper).step_text(search, TEXT_STEP, Some(cancel));
            let step = match step {
                Ok(step) => step,
                Err(e) => {
                    job.helper.close_search(search);
                    return Err(e.into());
                }
            };
            candidates.extend(step.hits);
            if step.done || cancel.is_set() {
                break step.done;
            }
        };
        job.helper.close_search(search);
        let progress = job.helper.progress(job.navigator)?.progress;
        Looked {
            total: candidates.len(),
            candidates,
            progress,
            text: true,
            complete: done,
            lines: Vec::new(),
        }
    } else {
        let found = (job.helper).lookup(job.navigator, &job.name, origin, job.at, Some(cancel))?;
        Looked {
            candidates: found.candidates,
            total: found.total,
            progress: found.progress,
            text: false,
            complete: true,
            lines: Vec::new(),
        }
    };
    if cancel.is_set() {
        return Err(Unanswered::Cancelled);
    }
    let listed = &looked.candidates[..looked.candidates.len().min(LISTED_LINES)];
    let mut read: Option<(&BString, Option<Text>)> = None;
    looked.lines = listed
        .iter()
        .map(|c| {
            if read.as_ref().is_none_or(|(path, _)| **path != c.path) {
                let text = repo.load(c.path.as_ref(), &c.side).ok().map(Text::new);
                read = Some((&c.path, text));
            }
            let text = read.as_ref()?.1.as_ref()?;
            (c.start < text.len()).then(|| {
                let line = String::from_utf8_lossy(text.line(c.start));
                line.trim().chars().take(200).collect()
            })
        })
        .collect();
    Ok(looked)
}

/// Why go-to-definition is off: its index lives in the disk cache.
pub(crate) const NO_CACHE: &str =
    "go to definition keeps its index in the disk cache, which is off here";

/// A [`Job::PeekCode`]'s lines.
fn peek_code(job: &PeekCodeJob, repo: Option<&Repo>) -> Result<Code, String> {
    let repo = repo.ok_or("there's no repository to read the file from")?;
    let bytes = (repo.load(job.path.as_ref(), &job.side)).map_err(|e| e.to_string())?;
    if dffy_core::git::is_binary(&bytes) {
        return Err("it's binary".to_owned());
    }
    let text = Text::new(bytes);
    let spans = (job.language.as_ref())
        .and_then(|lang| {
            highlight::parse(
                lang.of_text(&job.path, text.bytes()),
                text.bytes(),
                highlight::PARSE_BUDGET,
            )
        })
        .map(|parsed| parsed.spans(&text, 0..text.len()));
    let lines = (0..text.len())
        .map(|i| {
            let line = text.line(i);
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line)).into_owned()
        })
        .collect();
    Ok(Code { lines, spans })
}

/// The matches of a [`Job::Find`]: in `diff` with `hidden` lines, read on
/// `reading`, and in `blocks`, or without a diff in a sheet's `blocks`
/// alone.
pub(crate) fn find(
    diff: Option<&FileDiff>,
    (hidden, reading): (&[Range<usize>], Option<&document::Reading>),
    blocks: &[document::Block],
    needle: &Needle,
    cancelled: impl Fn() -> bool,
) -> Option<Matches> {
    match diff {
        Some(diff) => document::find(diff, Some(hidden), reading, blocks, needle, cancelled),
        None => document::find_blocks(blocks, needle, cancelled),
    }
}

/// Where `annotations` on `loaded`'s path land on its line diff, with
/// `paint` the code of those lost parsed (see [`model::land`]); `None`
/// when the path has none.
pub(crate) fn place_on(
    annotations: &AnnotationSet,
    loaded: &File,
    paint: bool,
) -> Option<model::Landed> {
    let diff = model::line_diff(loaded);
    let annotated = annotations.on(&diff.change.path)?;
    Some(model::land(annotated, diff, paint))
}

/// A side's text for a renderer: `None` for a side the file doesn't have.
fn side_text(present: bool, side: &Text) -> Result<Option<&str>, Option<String>> {
    present
        .then(|| std::str::from_utf8(side.bytes()))
        .transpose()
        .map_err(|_| Some("not UTF-8 text, so not rendered".to_owned()))
}

/// The job's diff rendered and diffed block by block. A side that isn't
/// whole UTF-8 text is never sent: the line diff stays.
fn render(job: &RenderJob, settings: &Settings) -> Result<Box<File>, Option<String>> {
    let RenderJob {
        diff,
        program,
        width,
        light,
        id,
        live,
        ..
    } = job;
    if diff.binary || diff.too_large {
        return Err(Some("binary or too large to render".to_owned()));
    }
    let change = &diff.change;
    let request = plugin::Request {
        path: &String::from_utf8_lossy(&change.path),
        old: side_text(change.old.is_some(), &diff.old)?,
        new: side_text(change.new.is_some(), &diff.new)?,
        width: *width,
        light: *light,
    };
    let lines = [diff.old.len(), diff.new.len()];
    let cancelled = || live.load(Ordering::Relaxed) != *id;
    match plugin::render(program, &request, lines, settings.cache.as_ref(), cancelled) {
        Ok(sides) => Ok(Box::new(view::rendered::build(
            Arc::clone(diff),
            sides,
            settings.grammars,
            settings.options.context,
            *width,
        ))),
        Err(plugin::Failure::Cancelled) => Err(None),
        Err(failure) => Err(Some(format!(
            "{}{} {failure}",
            plugin::PREFIX,
            program.name
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dffy_core::diff::{Options, Text, Whitespace, hunks};
    use dffy_core::git::{Mode, Side, Status};

    use super::*;

    fn modified() -> Arc<FileDiff> {
        let (old, new) = (Text::new(b"old\n".to_vec()), Text::new(b"new\n".to_vec()));
        let side = Some(Side::Worktree {
            mode: Mode::File,
            id: None,
        });
        Arc::new(FileDiff {
            change: FileChange {
                path: "notes.txt".into(),
                status: Status::Modified,
                old: side,
                new: side,
                staging: None,
            },
            hunks: hunks(&old, &new, &Options::default()),
            old,
            new,
            binary: false,
            too_large: false,
            note: None,
        })
    }

    /// The peek's code of a C++ header is highlighted as C++, though its
    /// name says C.
    #[test]
    fn a_cpp_headers_peeked_code_is_cpp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        let source = b"namespace a {\nclass DB : public Base {\n  virtual int x() = 0;\n};\n}\n";
        std::fs::write(dir.path().join("db.h"), source).expect("write");
        let repo = Repo::discover(dir.path()).expect("repo");
        let job = PeekCodeJob {
            path: "db.h".into(),
            side: Side::Worktree {
                mode: Mode::File,
                id: None,
            },
            language: crate::grammars().detect(b"db.h", b"").cloned(),
            id: 0,
        };
        let code = peek_code(&job, Some(&repo)).expect("reads");
        let text = Text::new(source.to_vec());
        let spans = |name| {
            let lang = crate::grammars().named(name).expect("bundled");
            let parsed = highlight::parse(lang, text.bytes(), Duration::MAX).expect("parses");
            format!("{:?}", parsed.spans(&text, 0..text.len()))
        };
        assert_ne!(spans("c"), spans("cpp"));
        assert_eq!(
            format!("{:?}", code.spans.expect("highlighted")),
            spans("cpp")
        );
    }

    /// A list of other revisions asked for is said to be dealt with when it
    /// comes, when it's the one shown already and when it can't be had.
    #[test]
    fn every_list_of_other_revisions_is_dealt_with() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        for text in ["one\n", "two\n"] {
            std::fs::write(dir.path().join("a.txt"), text).expect("write");
            git(&["add", "-A"]);
            git(&["commit", "-q", "-m", "a"]);
        }
        let revisions = |rev: &str| Revisions {
            revs: vec![rev.to_owned()],
            ..Revisions::default()
        };
        let range = revisions("HEAD^..HEAD");
        let repo = Repo::discover(dir.path()).expect("repo");
        let spec = repo.resolve_revisions(&range).expect("resolves");
        let set = ChangeSet::new(repo.clone(), spec, range.clone(), &[], false);
        let selected = Selected {
            repo,
            revisions: range.clone(),
            paths: Vec::new(),
        };
        let (tx, rx) = mpsc::channel();
        let requests = changes(set, selected, tx).expect("starts");
        let comes_of = |revisions: Revisions| {
            (requests.send(Request::Retarget(revisions))).expect("listens");
            let mut came = Vec::new();
            loop {
                match rx.recv_timeout(Duration::from_secs(10)).expect("answers") {
                    Event::Refreshed(update) => came.push(update.files.len().to_string()),
                    Event::RefreshFailed(_) => came.push("failed".to_owned()),
                    Event::Retargeted { asked, listed } => return (came, asked, listed),
                    _ => {}
                }
            }
        };
        assert_eq!(comes_of(range), (vec![], 1, true));
        assert_eq!(
            comes_of(revisions("HEAD^")),
            (vec!["1".to_owned()], 1, true)
        );
        assert_eq!(
            comes_of(revisions("nope")),
            (vec!["failed".to_owned()], 1, false)
        );
    }

    /// Compiling queries ahead waits for every job asked for, takes one
    /// worker at a time, and comes before the count pass.
    #[test]
    fn queries_compile_after_the_jobs_one_at_a_time_before_the_count_pass() {
        let diff = modified();
        let grammars = crate::grammars();
        let lang = |name| grammars.named(name).expect("bundled").clone();
        let queue = Queue {
            waiting: VecDeque::from([Job::Emphasis {
                file: 0,
                version: 0,
                hunk: 0,
                diff: Arc::clone(&diff),
                syntax: None,
            }]),
            preparing: VecDeque::from([lang("swift"), lang("kotlin")]),
            counting: VecDeque::from([(0, 0, diff.change.clone())]),
            ..Queue::new(Settings {
                options: Options::default(),
                highlight: true,
                grammars,
                cache: None,
            })
        };
        let shared = Shared::new(queue);
        let taken = |work: Work| match work {
            Work::Job(..) => "job".to_owned(),
            Work::Prepare(language) => language.name().to_owned(),
            Work::Count(..) => "count".to_owned(),
            Work::Read(..) => "read".to_owned(),
        };
        assert_eq!(taken(next(&shared, false)), "job");
        assert_eq!(taken(next(&shared, false)), "swift");
        assert_eq!(
            taken(next(&shared, false)),
            "count",
            "a second compile at once"
        );
        shared.lock().compiling = false;
        assert_eq!(taken(next(&shared, false)), "kotlin");
    }

    /// The threads that only count stay off the count pass while a job
    /// waits or runs, and a worker counting a chunk hands the rest back
    /// once a job waits.
    #[test]
    fn counting_yields_to_jobs() {
        let diff = modified();
        let files = (0..4).map(|i| (i, 0, diff.change.clone()));
        let shared = Shared::new(Queue {
            counting: files.collect(),
            ..Queue::new(Settings {
                options: Options::default(),
                highlight: false,
                grammars: crate::grammars(),
                cache: None,
            })
        });
        shared.running.store(1, Ordering::Relaxed);
        let shared = Arc::new(shared);
        let waiter = Arc::clone(&shared);
        let counter = thread::spawn(move || matches!(next(&waiter, true), Work::Count(..)));
        thread::sleep(Duration::from_millis(100));
        assert!(!counter.is_finished(), "counted while a job ran");
        {
            let _q = shared.lock();
            shared.running.store(0, Ordering::Relaxed);
            shared.ready.notify_all();
        }
        assert!(counter.join().expect("counter"), "counts once idle");

        shared.waiting.store(1, Ordering::Relaxed);
        let chunk: Vec<Counted> = (10..13).map(|i| (i, 0, diff.change.clone())).collect();
        let settings = shared.lock().settings.clone();
        let (done, left) = count(&shared, None, &settings, chunk, false);
        assert_eq!(done.len(), 1, "stops after the file it's on");
        assert_eq!(left.iter().map(|f| f.0).collect::<Vec<_>>(), [11, 12]);
    }

    /// However many outlines wait, a worker is left for the diff's jobs,
    /// which come first once there are any.
    #[test]
    fn outlines_leave_a_worker_for_the_diff() {
        let diff = modified();
        let outline = || Job::Outline {
            file: 0,
            version: 0,
            change: diff.change.clone(),
            diff: None,
            sides: None,
        };
        let shared = Arc::new(Shared::new(Queue {
            waiting: VecDeque::from([outline(), outline()]),
            ..Queue::new(Settings {
                options: Options::default(),
                highlight: false,
                grammars: crate::grammars(),
                cache: None,
            })
        }));
        let outlines = |work: Work| matches!(work, Work::Job(Job::Outline { .. }, _));
        assert!(outlines(next(&shared, false)));
        let free = Arc::clone(&shared);
        let worker = thread::spawn(move || match next(&free, false) {
            Work::Job(job, _) => matches!(job, Job::Structural { .. }),
            _ => false,
        });
        thread::sleep(Duration::from_millis(100));
        assert!(!worker.is_finished(), "a second outline at once");
        {
            let mut q = shared.lock();
            q.waiting.push_front(Job::Structural {
                file: 0,
                version: 0,
                diff: Arc::clone(&diff),
            });
            shared.ready.notify_all();
        }
        assert!(worker.join().expect("worker"), "the diff's job");
        shared.lock().outlining = 0;
        assert!(outlines(next(&shared, false)), "one ended");
    }

    /// The rest of the diff is read for the outline behind every job and the
    /// count pass, which it doesn't hold up, a worker left free, and no file
    /// twice.
    #[test]
    fn files_are_read_behind_all_else() {
        let diff = modified();
        let file = |i: usize| (i, 0, diff.change.clone());
        let shared = Shared::new(Queue {
            waiting: VecDeque::from([Job::Outline {
                file: 1,
                version: 0,
                change: diff.change.clone(),
                diff: None,
                sides: None,
            }]),
            counting: VecDeque::from([file(0)]),
            reading: (0..3).map(file).collect(),
            outliners: 2,
            ..Queue::new(Settings {
                options: Options::default(),
                highlight: false,
                grammars: crate::grammars(),
                cache: None,
            })
        });
        let taken = |work: Work| match work {
            Work::Job(Job::Outline { file, .. }, _) => format!("job {file}"),
            Work::Read(Job::Outline { file, .. }, _) => format!("read {file}"),
            Work::Count(..) => "count".to_owned(),
            Work::Job(..) | Work::Read(..) | Work::Prepare(_) => "other".to_owned(),
        };
        assert_eq!(taken(next(&shared, false)), "job 1");
        assert_eq!(taken(next(&shared, false)), "count");
        // The job ended, and the viewer took it.
        shared.running.store(0, Ordering::Relaxed);
        shared.lock().outlining = 0;
        assert_eq!(taken(next(&shared, false)), "read 0");
        assert_eq!(taken(next(&shared, false)), "read 2", "1 was a job");
        shared.lock().counting.push_back(file(3));
        assert_eq!(taken(next(&shared, true)), "count", "counted meanwhile");
        shared.lock().reading.push_back(file(4));
        let shared = Arc::new(shared);
        let free = Arc::clone(&shared);
        let worker = thread::spawn(move || taken(next(&free, false)));
        thread::sleep(Duration::from_millis(100));
        assert!(!worker.is_finished(), "a third at once");
        {
            let mut q = shared.lock();
            q.waiting.push_front(Job::Structural {
                file: 0,
                version: 0,
                diff: Arc::clone(&diff),
            });
            shared.ready.notify_all();
        }
        assert_eq!(worker.join().expect("worker"), "other", "the diff's job");
    }

    /// The threads that count read for the overview, which waits for every
    /// file, a few at a time, and not for the outline alone.
    #[test]
    fn the_counting_threads_read_for_the_overview() {
        let diff = modified();
        let shared = Shared::new(Queue {
            reading: (0..4).map(|i| (i, 0, diff.change.clone())).collect(),
            reading_for: Some(Arc::new(Sides::new(None))),
            spares: 1,
            ..Queue::new(Settings {
                options: Options::default(),
                highlight: false,
                grammars: crate::grammars(),
                cache: None,
            })
        });
        let reads = |work: Work| matches!(work, Work::Read(Job::Outline { .. }, _));
        assert!(reads(next(&shared, true)));
        let shared = Arc::new(shared);
        for (reading_for, spares) in [(true, 1), (false, 2)] {
            {
                let mut q = shared.lock();
                q.spares = spares;
                q.reading_for = reading_for.then(|| Arc::new(Sides::new(None)));
            }
            let counting = Arc::clone(&shared);
            let counter = thread::spawn(move || matches!(next(&counting, true), Work::Count(..)));
            thread::sleep(Duration::from_millis(100));
            assert!(!counter.is_finished(), "one too many, or none wanted");
            shared
                .lock()
                .counting
                .push_back((9, 0, diff.change.clone()));
            shared.ready.notify_all();
            assert!(counter.join().expect("counter"));
        }
    }

    /// What files are read for the overview with goes once the last of them
    /// is taken.
    #[test]
    fn what_the_overview_reads_with_goes_with_the_last_file() {
        let diff = modified();
        let sides = Arc::new(Sides::new(None));
        let mut queue = Queue::new(Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        });
        queue.reading = (0..2).map(|i| (i, 0, diff.change.clone())).collect();
        queue.reading_for = Some(Arc::clone(&sides));
        for held in [2, 1] {
            let job = queue.next_read().expect("a file");
            assert!(matches!(job, Job::Outline { sides: Some(_), .. }));
            drop(job);
            assert_eq!(Arc::strong_count(&sides), held);
        }
        assert!(queue.next_read().is_none());
    }

    /// An outline is of the diff as it's shown: ignoring whitespace, a
    /// function only indented isn't changed.
    #[test]
    fn an_outline_ignores_the_whitespace_the_diff_does() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        let file = d.join("a.rs");
        std::fs::write(&file, "fn a() {\nx();\n}\n").expect("write");
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .status()
                .expect("git runs")
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "a.rs"]);
        git(&["commit", "-q", "-m", "base"]);
        std::fs::write(&file, "fn a() {\n    x();\n}\n\nfn b() {}\n").expect("write");
        let repo = Repo::discover(d).expect("repo");
        let spec = repo.resolve(&[], false, false).expect("resolves");
        let mut change = None;
        repo.for_each_change(&spec, &[], |c| {
            change = Some(c);
            ControlFlow::Continue(())
        })
        .expect("lists");
        let change = change.expect("a change");
        let items = |whitespace| {
            let settings = Settings {
                options: Options {
                    whitespace,
                    ..Options::default()
                },
                highlight: false,
                grammars: crate::grammars(),
                cache: None,
            };
            let job = Job::Outline {
                file: 0,
                version: 0,
                change: change.clone(),
                diff: None,
                sides: None,
            };
            let Done::Outline { result, .. } = run(job, Some(&repo), &settings) else {
                panic!("an outline job answers as one")
            };
            let items = result.expect("reads").outline.items;
            (items.iter())
                .map(|item| item.id.name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(items(Whitespace::Exact), ["a", "b"]);
        assert_eq!(items(Whitespace::IgnoreAll), ["b"]);
    }

    /// Which hunks of a file are opened is of the diff it's shown by: a
    /// search that reads the file anew has none of them.
    #[test]
    fn a_search_of_a_file_read_anew_has_no_hunk_opened() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::write(d.join("a"), "needle\n").expect("write");
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .status()
                .expect("git runs")
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "a"]);
        git(&["commit", "-q", "-m", "base"]);
        std::fs::write(d.join("a"), "needle needle\n").expect("write");
        let repo = Repo::discover(d).expect("repo");
        let spec = repo.resolve(&[], false, false).expect("resolves");
        let mut change = None;
        repo.for_each_change(&spec, &[], |c| {
            change = Some(c);
            ControlFlow::Continue(())
        })
        .expect("lists");
        let change = change.expect("a change");
        let settings = Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        };
        let read = diff(Some(&repo), &settings, change.clone(), None, None, false);
        let read = Arc::clone(read.expect("diffs").diff());
        let side = document::Side::New;
        let reading = document::Reading {
            side: Some(side),
            opened: vec![0],
            folded: Arc::default(),
            structural: None,
        };
        let shown = Within::Diff(read, Some(reading));
        let anew = Within::Change(change, None, Part::Side(side));
        for (within, found) in [(shown, 3), (anew, 2)] {
            let job = Job::Search {
                file: 0,
                version: 0,
                within,
                threads: Arc::default(),
                needle: Arc::new(Needle::new("needle")),
                id: 0,
                live: Arc::default(),
            };
            let Done::Search { count, .. } = run(job, Some(&repo), &settings) else {
                panic!("a search answers as one")
            };
            assert_eq!(count, Some(found));
        }
    }

    /// A search for the uses of `f` seen from `a.c`, not started yet.
    fn uses_of_f(helper: &Helper, navigator: u64) -> ReferencesJob {
        ReferencesJob {
            helper: helper.clone(),
            navigator,
            search: Arc::new(Mutex::new(None)),
            name: "f".to_owned(),
            origin: navigate::Origin {
                path: "a.c".into(),
                language: crate::grammars().named("c").expect("bundled").clone(),
            },
            filter: navigate::Filter::default(),
            past_cap: true,
            id: 3,
            cancel: Arc::new(Cancel::default()),
        }
    }

    /// Go to definition's jobs ask the navigator helper, which the first
    /// navigator job starts: one without the disk cache says it's
    /// unavailable, the helper pushes how far its build is up to its end,
    /// and a search's steps go on until it's done.
    #[test]
    fn navigator_jobs_go_through_the_helper() {
        client::use_program(crate::navigator::built_program());
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .status()
                .expect("git runs")
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        for name in ["a.c", "b.c", "c.c"] {
            std::fs::write(
                d.join(name),
                "int f(void)\n{\n\treturn 0;\n}\nint g = f();\n",
            )
            .expect("write");
        }
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "base"]);
        let repo = Repo::discover(d).expect("repo");
        let spec = repo.resolve(&[], false, false).expect("resolves");
        let cache_dir = tempfile::tempdir().expect("tempdir");
        let settings = Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: Some(Cache::new(cache_dir.path().to_owned(), 1 << 20)),
        };
        let make = |settings: &Settings, helper: &HelperSlot| {
            let job = Job::Navigator(NavigatorJob {
                side: document::Side::New,
                snapshots: spec.snapshots(false).expect("snapshots"),
                helper: Arc::clone(helper),
                id: 0,
            });
            let (tx, rx) = mpsc::channel();
            let Done::Navigator { result, .. } = run_pushing(job, Some(&repo), settings, Some(&tx))
            else {
                panic!("a navigator job answers as one")
            };
            (result, rx)
        };
        let none = Settings {
            cache: None,
            ..settings
        };
        let (unavailable, _) = make(&none, &Arc::default());
        assert!(
            matches!(&unavailable, Err(Unanswered::Unavailable(why)) if why.starts_with("definitions unavailable")),
            "{unavailable:?}"
        );

        let slot: HelperSlot = Arc::default();
        let (opened, pushes) = make(&settings, &slot);
        let (generation, opened) = opened.expect("opens");
        let helper = slot.lock().expect("lock").current().expect("started").1;
        // The helper pushes how far the build is, its end last.
        loop {
            match pushes.recv_timeout(Duration::from_secs(30)) {
                Ok(Event::IndexBuilt {
                    generation: g,
                    pushed,
                }) if g == generation && pushed.navigator == opened.navigator => {
                    if !pushed.built.building {
                        assert!(pushed.built.progress.complete());
                        break;
                    }
                }
                Ok(_) => {}
                Err(e) => panic!("no push: {e}"),
            }
        }

        let job = uses_of_f(&helper, opened.navigator);
        let mut hits = 0;
        loop {
            let step = references(&job).expect("steps");
            hits += step.hits.len();
            if step.done {
                break;
            }
        }
        assert!(hits >= 3, "{hits} uses");

        // Its peek closed while its search started: the helper drops it.
        let left = uses_of_f(&helper, opened.navigator);
        left.cancel.cancel();
        let step = references(&left);
        assert!(matches!(step, Err(Unanswered::Cancelled)));
        let id = left.search.lock().expect("lock").expect("started");
        let gone = helper.step_references(id, (Duration::ZERO, None, true), None);
        assert_eq!(gone.err().map(|e| e.code), Some(client::GONE));
        helper.close();
    }

    /// A job's result either makes the job unwanted (it's stored) or wanted
    /// again (it's for a diff since replaced, and the draw that follows asks
    /// for the current diff's job under the same key). So a finished job
    /// holds back the same job until the viewer takes its result: an ask in
    /// between would run it twice (a renderer started twice), and one after
    /// must go through (or the file stays without highlighting).
    #[test]
    fn a_done_job_is_held_back_until_the_viewer_takes_its_result() {
        let (tx, rx) = mpsc::channel();
        let settings = Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        };
        let pool = Pool::new(None, &settings, &tx).expect("pool");
        let diff = modified();
        let ask = || {
            pool.replace(vec![Job::Emphasis {
                file: 0,
                version: 0,
                hunk: 0,
                diff: Arc::clone(&diff),
                syntax: None,
            }]);
        };
        let result = || match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Diffed(done @ Done::Emphasis { .. })) => Some(done),
            _ => None,
        };
        ask();
        let done = result().expect("the job's result");
        ask();
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "asked again before the viewer took its result, it ran again"
        );
        pool.finish(&done);
        ask();
        assert!(result().is_some(), "asked again after, it runs");
    }

    /// A placement answers its job, generation included: the same job is
    /// held back until the viewer takes it, while one for annotations that
    /// changed since runs at once.
    #[test]
    fn a_placement_is_held_back_by_its_generation() {
        let (tx, rx) = mpsc::channel();
        let settings = Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        };
        let pool = Pool::new(None, &settings, &tx).expect("pool");
        let diff = modified();
        let ask = |generation| {
            let annotation = dffy_core::annotation::Annotation {
                id: "a".to_owned(),
                source: "test",
                path: "notes.txt".into(),
                old_path: None,
                side: document::Side::New,
                lines: 0..1,
                anchor: None,
            };
            pool.replace(vec![Job::Place(PlaceJob {
                file: 0,
                version: 0,
                annotated: Annotated {
                    generation,
                    annotations: Arc::new([annotation]),
                },
                diff: Arc::clone(&diff),
                paint: false,
            })]);
        };
        let result = || match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Diffed(done @ Done::Placed { .. })) => Some(done),
            _ => None,
        };
        ask(1);
        let done = result().expect("placed");
        assert!(
            matches!(&done, Done::Placed { placed, .. } if placed.generation == 1 && placed.placements.len() == 1)
        );
        ask(1);
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "asked again before the viewer took it, it ran again"
        );
        ask(2);
        assert!(result().is_some(), "the annotations changed: it runs");
        pool.finish(&done);
        ask(1);
        assert!(result().is_some(), "taken, it may run again");
    }
}
