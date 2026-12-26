//! What a coding agent makes of a diff, through the agent plugin
//! ([`crate::plugin::agent`]): as a [`Summary`], it reads the whole change
//! and says what it is ([`summary`]) and what to decide before it goes in
//! ([`decisions`]), and writes pages to read it by ([`walkthrough`]), which
//! whoever wrote the change may have done before. This module owns the runs,
//! what they take of an answer ([`answer`]) and the results kept on disk
//! ([`kept`]). What the user read of a change is kept beside those
//! ([`read`]).
//!
//! A change is an [`Entry`], told apart by a hash of itself rather than by
//! its place, so what's said holds for whatever of the diff stayed as it
//! was. [`sorted::Sorted`] is the one way to read a walkthrough, and it puts
//! every entry somewhere.
//!
//! A frontend runs one so, and only when the user asks:
//!
//! 1. [`Grouping::summarize`] with an id from
//!    [`super::ask::Asking::next_id`]. One runs at a time. [`Reading::with`]
//!    takes what the checks say ([`decisions::Check`]) and what was asked
//!    for.
//! 2. [`Reading::prepare`], on a thread of its own: it reads the diff, and
//!    copies it where the agent can't read it in the working tree.
//! 3. [`Grouping::ask`] with what that gave. It returns an [`Ask`] to hand
//!    to [`crate::plugin::agent::Plugin::ask_in`], which runs in its copy
//!    when it has one.
//! 4. [`Grouping::take_asks`] after that, and after each
//!    [`Grouping::said`], for more of them: a change may be read by several
//!    agents, some of them at once.
//! 5. [`Grouping::heard`], [`Grouping::opened`] and [`Grouping::used`] with
//!    what the plugin hears on the way, and [`Grouping::said`] with what it
//!    says, for an id that [`Grouping::runs`]. After the first, what there
//!    is to show of a summary may be more.
//! 6. [`Taking::take`], on a thread of its own, of the answer that the last
//!    gives, or of what [`Grouping::stop`] does when the user stops it:
//!    it writes files.
//! 7. [`Grouping::taken`] with what came of it.
//!
//! [`Grouping::show_summary`] brings back what was kept, which
//! [`Subject::kept_summary`] reads, without a run.

mod answer;
pub(crate) mod decisions;
pub(crate) mod findings;
mod kept;
pub(crate) mod owners;
pub(crate) mod pieces;
pub(crate) mod read;
mod readers;
pub(crate) mod request;
pub(crate) mod rounds;
pub(crate) mod sorted;
pub(crate) mod summary;
pub(crate) mod took;
pub(crate) mod walkthrough;

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use dffy_core::bstr::{BStr, BString};
use dffy_core::cache::digest;
use dffy_core::diff::LineKind;
use dffy_core::document::Side;
use dffy_core::git::{FileDiff, Head, Repo, Revisions, Snapshot};
use dffy_core::outline::{self, Outline, Place};

use self::decisions::raised::Carried;
use self::decisions::settle::Code;
use self::decisions::{Deciding, Marks};
use self::kept::Kept;
use self::owners::Owners;
use self::readers::{Asks, run_of};
use self::request::{Prepared, Reading};
use self::summary::pages::Paging;
use self::summary::{Described, Summary, order};
use self::took::Took;
use self::walkthrough::Walkthrough;
use super::model::Comments;
use super::session::{Effect, Reviewing};
use crate::copy::ChangeCopy;
use crate::encode;
use crate::ours::Ours;
use crate::plugin::agent::{self, Agent, Cwd, Request, Said, Used};
use crate::plugin::json::Value;

/// One of a diff's changes, which a page may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub path: BString,
    pub what: What,
    /// Names it within its file.
    id: String,
    /// Of what changed: another one, another change.
    hash: u64,
    /// Of all that changes in its file, the same whether or not its
    /// definitions could be read: another one, the file changed.
    file: u64,
    /// How many lines change in its file, on both sides.
    lines: usize,
    /// Of its code after the change, or before it when it's gone: the same
    /// however much of it a diff changes. 0 where nothing bounds that.
    text: u64,
    /// How many lines change on that side.
    size: usize,
    /// Of each line it takes out, ascending, of code that's still there.
    gone: Arc<[u64]>,
}

impl Entry {
    /// Whether `other` is the same change, of the diff as it was before.
    pub(crate) fn is(&self, other: &Self) -> bool {
        self.name() == other.name()
    }

    /// What it's the same change by.
    pub(crate) fn name(&self) -> (&BStr, &str) {
        (self.path.as_ref(), &self.id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    /// The definition at this index of [`Outline::items`].
    Item(usize),
    /// The file's changed lines outside its definitions.
    Outside,
    /// The whole file: none of its definitions changed, or they aren't
    /// known.
    File,
}

/// What changed in the file of `diff`, whose outline is `outline`: never
/// nothing. A type listed only to hold its members isn't a change.
pub(crate) fn entries(diff: &FileDiff, outline: &Outline) -> Vec<Entry> {
    let file = outline::digest(diff, outline::changed_lines(diff));
    let lines = outline::changed_lines(diff).count();
    let entry = |what, id: String, hash, (text, size)| Entry {
        path: diff.change.path.clone(),
        what,
        id,
        hash,
        file,
        lines,
        text,
        size,
        gone: Arc::default(),
    };
    let on = |side| {
        let lines = outline::changed_lines(diff).filter(move |(of, _)| *of == side);
        lines.map(|(_, line)| line).collect::<Vec<usize>>()
    };
    let (old, new) = (on(Side::Old), on(Side::New));
    // A minified file has all of its items on one line.
    let mut texts: HashMap<(bool, usize, usize), u64> = HashMap::new();
    let mut code = |place: &Place| {
        let (text, changed) = match place.side {
            Side::Old => (&diff.old, &old),
            Side::New => (&diff.new, &new),
        };
        let on = &place.lines;
        let before = |line: usize| changed.partition_point(|&at| at < line);
        let text = *(texts.entry((place.side == Side::New, on.start, on.end)))
            .or_insert_with(|| hash(&text.bytes()[text.offset(on.start)..text.offset(on.end)]));
        (text, before(on.end) - before(on.start))
    };
    let digests = outline::item_digests(diff, &outline.items);
    let items = outline.items.iter().zip(digests).enumerate();
    let mut out: Vec<Entry> = items
        .filter(|(_, (item, _))| item.mark.is_some())
        .map(|(i, (item, hash))| {
            let code = code(&item.place);
            entry(What::Item(i), encode::item_id(&item.id), hash, code)
        })
        .collect();
    if out.is_empty() {
        let now = if diff.new.is_empty() {
            &diff.old
        } else {
            &diff.new
        };
        // A binary file's isn't there to tell by.
        let text = if now.is_empty() { 0 } else { hash(now.bytes()) };
        let code = (text, lines);
        out.push(entry(What::File, "file".to_owned(), file, code));
    } else if !outline.outside.is_empty() {
        let lines = (outline.outside.iter())
            .flat_map(|place| place.lines.clone().map(|line| (place.side, line)));
        let size = lines.clone().count();
        let hash = outline::digest(diff, lines);
        out.push(entry(What::Outside, "outside".to_owned(), hash, (0, size)));
    }
    if !(old.is_empty() || diff.new.is_empty()) {
        let whats: Vec<What> = out.iter().map(|entry| entry.what).collect();
        for (entry, gone) in out.iter_mut().zip(gone(diff, outline, &whats)) {
            entry.gone = gone.into();
        }
    }
    out
}

/// [`Entry::gone`] of each of a file's changes, `whats`.
fn gone(diff: &FileDiff, outline: &Outline, whats: &[What]) -> Vec<Vec<u64>> {
    let owners = Owners::new(diff, Some(outline), whats);
    let mut out = vec![Vec::new(); whats.len()];
    for line in diff.hunks.iter().flat_map(|hunk| &hunk.lines) {
        if line.kind == LineKind::Removed
            && let Some(at) = owners.of(line)
        {
            out[at].push(hash(diff.old.line(line.old)));
        }
    }
    for gone in &mut out {
        gone.sort_unstable();
    }
    out
}

/// The one change of the file at `path`, whose diff couldn't be read.
pub(crate) fn unread(path: BString) -> Entry {
    Entry {
        path,
        what: What::File,
        id: "file".to_owned(),
        hash: 0,
        file: 0,
        lines: 0,
        text: 0,
        size: 0,
        gone: Arc::default(),
    }
}

fn hash(bytes: &[u8]) -> u64 {
    let id = digest(bytes);
    (id.as_bytes().iter().take(8)).fold(0, |hash, &b| hash << 8 | u64::from(b))
}

/// What a diff lists.
pub(crate) struct Listing<'a> {
    pub revisions: &'a Revisions,
    /// Its old and its new side, which `revisions` came to; `None` outside
    /// git.
    pub snapshots: Option<[Snapshot; 2]>,
    /// The only paths it lists, all without any.
    pub paths: &'a [BString],
}

/// Which diff an agent reads, and where what comes of it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Subject {
    key: String,
    /// The directory [`Kept::FILE`] is under; `None` outside git, where
    /// nothing is kept.
    store: Option<PathBuf>,
    /// Which of what's kept there is dffy's own.
    ours: Ours,
    /// Of a piece, the change it's of, with which what's kept of it goes.
    change: Option<String>,
    /// What names the change it's of from one commit to the next: its key,
    /// but of a diff between two trees, the revisions as they were given,
    /// as the trees are others after a commit.
    lineage: String,
}

/// What a review's [`Subject::key`] starts with.
const REVIEW: &str = "review ";

/// And that of a diff between two trees, and its lineage's.
const RANGE: &str = "range ";
const REVISIONS: &str = "revisions ";

impl Subject {
    /// The diff of `listing` in `repo`, or of the review that `reviewing`
    /// shows, dffy's state being in the directory `state`.
    pub(crate) fn new(
        repo: &Repo,
        listing: &Listing,
        reviewing: &Reviewing,
        state: Option<&Path>,
    ) -> Self {
        let key = key(listing, reviewing.reviewed().as_deref(), || checkout(repo));
        Self {
            lineage: lineage(listing, &key),
            key,
            store: super::shared_dir(repo),
            ours: Ours::of(repo, state),
            change: None,
        }
    }

    /// The diff of `revisions` in `repo`, whose sides are `snapshots`, or the
    /// one that a viewer gave this `name`: a command's.
    pub(crate) fn of_command(
        repo: &Repo,
        (revisions, snapshots): (&Revisions, Option<[Snapshot; 2]>),
        name: Option<String>,
    ) -> Self {
        let listing = Listing {
            revisions,
            snapshots,
            paths: &[],
        };
        let key = name.unwrap_or_else(|| key(&listing, None, || checkout(repo)));
        Self {
            lineage: lineage(&listing, &key),
            key,
            store: super::shared_dir(repo),
            ours: Ours::of(repo, None),
            change: None,
        }
    }

    /// What's kept of it is kept as: its key, and of a piece, its change's.
    fn kept_as(&self) -> (&str, Option<&str>) {
        (&self.key, self.change.as_deref())
    }

    /// Whether it's a review's, which has an author to ask.
    fn is_review(&self) -> bool {
        self.key.starts_with(REVIEW)
    }

    /// Whether it lists only the paths that a viewer was given.
    pub(crate) fn is_of_paths(&self) -> bool {
        // As [`key`] writes them, which no branch or review is named as.
        self.key.contains(" -- \"")
    }

    /// Whether it's a piece of a change that's read in pieces.
    pub(crate) fn is_piece(&self) -> bool {
        self.change.is_some()
    }

    /// The pages that a run wrote of it, a piece; `Err` when the file can't
    /// be read.
    pub(crate) fn kept_pages(&self) -> Result<Option<Walkthrough>, String> {
        self.read()
    }

    /// What's kept of it. It reads and parses a file that holds other diffs'
    /// results too, so it's work for another thread than one that draws.
    fn read<T: Kept>(&self) -> Result<Option<T>, String> {
        Ok(self.read_as()?.map(|(result, _)| result))
    }

    /// What's kept of it, and that as the file has it.
    fn read_as<T: Kept>(&self) -> Result<Option<(T, String)>, String> {
        (self.store.as_deref()).map_or(Ok(None), |dir| kept::read_as(&dir.join(T::FILE), &self.key))
    }

    /// Keeps `result` of it, and gives it as the file has it, if there's
    /// one to keep it in.
    fn keep<T: Kept>(&self, result: &T) -> Result<Option<String>, String> {
        let dir = self.store.as_deref();
        dir.map(|dir| kept::put_in(&dir.join(T::FILE), self.kept_as(), result))
            .transpose()
    }

    /// The results that keeping one of `T` of it would let go, as more
    /// changes would be kept than are: none outside git.
    fn dropping_of<T: Kept>(&self) -> Result<Vec<Value>, String> {
        let change = self.change.as_deref().unwrap_or(&self.key);
        let dir = self.store.as_deref();
        dir.map_or(Ok(Vec::new()), |dir| {
            kept::dropping(&dir.join(T::FILE), change)
        })
    }
}

/// What `repo`'s working tree has checked out: its branch, which no other
/// worktree has, or on a detached HEAD, the worktree and the commit.
fn checkout(repo: &Repo) -> String {
    if let Some(branch) = super::current_branch(repo) {
        return format!("branch {branch}");
    }
    let commit = match repo.head() {
        Ok(Head::Detached(id)) => id.to_string(),
        _ => "HEAD".to_owned(),
    };
    let dir = repo.git_dir().map(Path::canonicalize);
    match dir {
        Some(Ok(dir)) => format!("detached {commit} in {}", dir.display()),
        _ => format!("detached {commit}"),
    }
}

/// What names the diff of `listing`, of the review `review` or of a working
/// tree that has `checkout`, from one look at it to the next. A review's
/// stays the same as commits come, and that of a working tree's changes as
/// they're edited and committed. Any other commit is named by its tree, as
/// what names it may name another later.
fn key(listing: &Listing, review: Option<&str>, checkout: impl FnOnce() -> String) -> String {
    let Listing {
        revisions,
        snapshots,
        paths,
    } = listing;
    let mut key = match (review, snapshots) {
        (Some(review), _) => format!("{REVIEW}{review}"),
        (None, Some([Snapshot::Tree(old), Snapshot::Tree(new)])) => format!("{RANGE}{old}..{new}"),
        _ => {
            let mut key = checkout();
            let uncommitted = revisions.revs.is_empty() && revisions.since_checkpoint.is_none();
            let sides = snapshots.iter().flatten().filter(|_| !uncommitted);
            for side in sides {
                if let Snapshot::Tree(tree) = side {
                    let _ = write!(key, " {tree}");
                }
            }
            let reversed = matches!(
                snapshots,
                Some([Snapshot::Worktree, _] | [Snapshot::Index, Snapshot::Tree(_)])
            );
            for (on, flag) in [
                (revisions.staged, " --staged"),
                (revisions.unstaged, " --unstaged"),
                (revisions.since_checkpoint.is_some(), " --since-checkpoint"),
                (reversed, " -R"),
            ] {
                if on {
                    key.push_str(flag);
                }
            }
            key
        }
    };
    if !paths.is_empty() {
        key.push_str(" --");
    }
    for path in *paths {
        let _ = write!(key, " {path:?}");
    }
    key
}

/// What names the change of `listing`, whose diff `key` names, from one
/// commit to the next: a diff between two trees by the revisions as given,
/// so that `main..topic` is the same change after a push, and `v1..v2`
/// another than `v3..v4`. Any other's key does already, as does one of
/// two trees that no revision was given for.
fn lineage(listing: &Listing, key: &str) -> String {
    let revisions = listing.revisions;
    if !key.starts_with(RANGE) || revisions.revs.is_empty() {
        return key.to_owned();
    }
    let mut out = format!("{REVISIONS}{}", revisions.revs.join(" "));
    if revisions.merge_base {
        out.push_str(" --merge-base");
    }
    if !listing.paths.is_empty() {
        out.push_str(" --");
    }
    for path in listing.paths {
        let _ = write!(out, " {path:?}");
    }
    out
}

/// Whether `revs` name two commits to compare, as `a..b`, `a b` and `a^!`
/// do, rather than one to compare the working tree or the index with.
fn is_range(revs: &[String]) -> bool {
    match revs {
        [] => false,
        [rev] => rev.contains("..") || rev.contains("^!") || rev.contains("^-"),
        _ => true,
    }
}

/// One of a run's asks, for the frontend to hand to the agent plugin.
#[derive(Debug)]
pub(crate) struct Ask {
    pub id: u64,
    pub request: Request,
    /// Where its agent runs.
    pub cwd: Cwd,
    /// Where it runs instead, when that's a copy of the change.
    pub copy: Option<ChangeCopy>,
    /// A directory beside the working tree for it to read too.
    pub beside: Option<PathBuf>,
}

/// Where the summary of the diff shown stands.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State<'a> {
    /// None, and none asked for.
    Idle,
    /// What the run making it is doing: `asking claude… thinking…`.
    Asking(String),
    Done(&'a Summary),
    /// The last run failed, saying this; what's from before it stays.
    Failed(&'a str),
}

/// What agents made of the diff shown, and the run making more of it.
#[derive(Default)]
pub(crate) struct Grouping {
    shown: Option<Subject>,
    summary: Made,
    /// What an agent wrote to read the diff by, of whichever change it's of:
    /// a file keeps it, and [`Grouping::walk`] says what that has.
    walkthrough: Option<Arc<Walkthrough>>,
    /// None of its pages has anything in the diff shown.
    elsewhere: bool,
    /// What a run wrote to read the piece shown by.
    of_piece: Option<Arc<Walkthrough>>,
    /// What the user did about its decisions.
    marks: Marks,
    /// And of that what's to keep, the first of which is being kept.
    deciding: VecDeque<Deciding>,
    /// One at a time, of `shown` or of what was shown before.
    run: Option<Run>,
    /// What it's still to ask.
    asks: Vec<Ask>,
}

/// What's known of the summary of the diff shown.
#[derive(Default)]
struct Made {
    result: Option<Arc<Summary>>,
    /// Why the last run gave none.
    failed: Option<String>,
}

impl Made {
    /// Takes what's `kept`, which another dffy may have asked for since.
    fn show(&mut self, kept: Option<Summary>) {
        if let Some(kept) = kept.filter(|kept| self.result.as_deref() != Some(kept)) {
            self.result = Some(Arc::new(kept));
        }
    }

    /// Where it stands, `asking` being what the run making it does.
    fn state(&self, asking: Option<String>) -> State<'_> {
        match (asking, &self.failed, &self.result) {
            (Some(words), ..) => State::Asking(words),
            (_, Some(why), _) => State::Failed(why),
            (.., Some(result)) => State::Done(result),
            _ => State::Idle,
        }
    }
}

struct Run {
    id: u64,
    subject: Subject,
    stage: Stage,
    /// Whose words it gives.
    agent: Option<Agent>,
    /// When it started, RFC 3339.
    at: String,
    started: Instant,
    /// How long it took to find something to decide.
    first: Option<Duration>,
    /// What was known of the change before.
    earlier: Option<Arc<Summary>>,
}

enum Stage {
    /// The diff is read; the flag stops that.
    Reading(Arc<AtomicBool>),
    Asked(Box<Asks>),
    /// Its [`Taking`] is under way, which nothing stops: the answer is paid
    /// for.
    Taking,
}

impl Run {
    fn name(&self) -> &str {
        self.agent.as_ref().map_or("the agent", |a| a.name.as_str())
    }

    /// What it's doing, `summary` being what its agents said of a change so
    /// far.
    fn words(&self, summary: Option<&Summary>) -> String {
        match &self.stage {
            Stage::Reading(_) => "reading the changes…".to_owned(),
            Stage::Taking => format!("keeping {}'s answer…", self.name()),
            Stage::Asked(asks) => {
                let said = summary.filter(|_| asks.said_some());
                let opened = said.and_then(Summary::read_files);
                let raised = said.and_then(Summary::raised).unwrap_or_default();
                let agent = self.agent.as_ref().map(|agent| agent.name.as_str());
                let opened = opened.map(decisions::Read::brief);
                asks.words(agent, opened.as_deref(), raised.len())
            }
        }
    }

    /// Its agents' answers to take, or what they said so far.
    fn take(&mut self) -> Option<Taking> {
        match std::mem::replace(&mut self.stage, Stage::Taking) {
            Stage::Asked(asks) => Some(Taking {
                took: Took::new((self.started.elapsed(), self.first), &asks.used()),
                asks,
                agent: self.agent.clone(),
                subject: self.subject.clone(),
                earlier: self.earlier.take(),
            }),
            stage => {
                self.stage = stage;
                None
            }
        }
    }
}

/// What the readers of `asks` said so far of what was `described`, `by`
/// being their agent's name and its mark, and `at` when. With that go the
/// decisions of `earlier` that they didn't come to, and those that are the
/// same as one of its.
fn told(
    asks: &Asks,
    described: &Described,
    by: (&str, Option<&str>),
    at: String,
    earlier: Option<&Summary>,
) -> (Summary, Vec<Carried>) {
    let mut said = Summary::of(&asks.readers, described, by, at);
    let Some(earlier) = earlier else {
        return (said, Vec::new());
    };
    let load = |path: &BStr, side| described.text(path, side);
    let mut code = Code::new(&load, described.changes());
    let carried = said.follow(earlier, &mut code);
    said.keep_of(earlier, &mut code);
    if let Some(before) = &described.again {
        said.rest(before, described);
    }
    (said, carried)
}

impl Grouping {
    /// The diff shown is `subject`, with nothing of another's.
    pub(crate) fn turn_to(&mut self, subject: Subject) {
        if !self.shows(&subject) {
            self.summary = Made::default();
            self.of_piece = None;
            self.marks = Marks::default();
            self.shown = Some(subject);
        }
    }

    /// The diff shown, once what's kept of it was read.
    pub(crate) fn shown_subject(&self) -> Option<&Subject> {
        self.shown()
    }

    /// The diff shown.
    fn shown(&self) -> Option<&Subject> {
        self.shown.as_ref()
    }

    /// Whether the diff shown is `subject`.
    pub(crate) fn shows(&self, subject: &Subject) -> bool {
        self.shown.as_ref() == Some(subject)
    }

    /// Starts run `id` to have an agent read `subject`, the diff shown,
    /// whose review `comments` describe, and write the pages to read it by
    /// unless somebody else did; what's to be said when one runs already.
    /// What the checks say and what was asked for are [`Reading::with`]'s.
    pub(crate) fn summarize(
        &mut self,
        id: u64,
        subject: Subject,
        comments: Option<&Comments>,
    ) -> Result<Reading, Vec<Effect>> {
        if let Some(run) = &self.run {
            let words = format!("{} is reading a change already", run.name());
            return Err(vec![Effect::Say(words)]);
        }
        self.turn_to(subject.clone());
        self.summary.failed = None;
        let paging = self.paging();
        let stop = Arc::new(AtomicBool::new(false));
        self.run = Some(Run {
            id,
            subject,
            stage: Stage::Reading(Arc::clone(&stop)),
            agent: None,
            at: super::timestamp(SystemTime::now()),
            started: Instant::now(),
            first: None,
            earlier: self.summary.result.clone(),
        });
        let description = comments.and_then(Comments::description);
        let reading = Reading::new(stop, description.map(str::to_owned), paging);
        Ok(reading.after(self.summary.result.clone()))
    }

    /// What a run of the diff shown is to write pages with: none where
    /// there's a walkthrough of the change that no run wrote, which is left
    /// alone.
    fn paging(&self) -> Option<Paging> {
        self.writes_pages().then_some(())?;
        let piece = self.shown.as_ref().filter(|subject| subject.is_piece());
        Some(match piece {
            Some(piece) => Paging::of_piece(piece, self.of_piece.clone()),
            None => Paging::new(self.whole().cloned()),
        })
    }

    /// Whether a run would write pages to read the diff shown by. Of a piece
    /// they're kept by themselves.
    pub(crate) fn writes_pages(&self) -> bool {
        let piece = self.shown.as_ref().is_some_and(Subject::is_piece);
        self.whole().is_none_or(|of| of.run) && (piece || self.other_walkthrough().is_none())
    }

    /// The walkthrough that no run wrote of the change shown, while the diff
    /// has nothing that it names.
    pub(crate) fn other_walkthrough(&self) -> Option<&Arc<Walkthrough>> {
        (self.walkthrough.as_ref()).filter(|of| self.elsewhere && !of.run)
    }

    /// Run `id` read the diff, or couldn't: its first ask, of the default
    /// agent. [`Grouping::take_asks`] gives the others. Nothing for a run no
    /// longer wanted.
    pub(crate) fn ask(
        &mut self,
        id: u64,
        prepared: Result<Prepared, String>,
    ) -> (Option<Ask>, Vec<Effect>) {
        let Some(run) = self.run.as_mut().filter(|run| run.id == id) else {
            return (None, Vec::new());
        };
        let mut asks = match prepared {
            Ok(prepared) => Asks::new(prepared),
            Err(why) => return (None, self.fail(why)),
        };
        let mut next = asks.next(id).into_iter();
        let first = next.next();
        self.asks = next.collect();
        run.stage = Stage::Asked(Box::new(asks));
        (first, vec![Effect::Redraw])
    }

    /// The other asks to make now, each of them once.
    pub(crate) fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Whether ask `id` is one of the run's, which [`Grouping::said`] takes
    /// what the plugin says of.
    pub(crate) fn runs(&self, id: u64) -> bool {
        let (run, _) = run_of(id);
        self.run.as_ref().is_some_and(|of| of.id == run)
    }

    /// What ask `id` is of, until its answers are taken, and its number
    /// there. One that was stopped still says that it was.
    fn asked(&mut self, id: u64) -> Option<(&mut Asks, usize, &mut Option<Agent>)> {
        let (id, number) = run_of(id);
        let run = self.run.as_mut().filter(|run| run.id == id)?;
        match &mut run.stage {
            Stage::Asked(asks) => Some((asks, number, &mut run.agent)),
            Stage::Reading(_) | Stage::Taking => None,
        }
    }

    /// What the plugin said of ask `id`. The answers are the frontend's to
    /// take, on another thread, and what comes of that
    /// [`Grouping::taken`]'s.
    pub(crate) fn said(&mut self, id: u64, said: Said) -> (Option<Taking>, Vec<Effect>) {
        let Some((asks, number, by)) = self.asked(id) else {
            return (None, Vec::new());
        };
        match said {
            Said::Asking(agent) => *by = Some(agent),
            Said::Progress(progress) => asks.progress(number, progress),
            Said::Answered(answer) => {
                if !asks.end(number, answer.map(|answer| answer.text)) {
                    return (None, Vec::new());
                }
                return self.answered();
            }
            Said::NotInstalled => {
                let why = format!("{} (see docs/plugins.md)", agent::missing());
                return (None, self.fail(why));
            }
            Said::Checks(_) => {}
        }
        (None, vec![Effect::Redraw])
    }

    /// One of the run's asks ended: the next ones are made, or its answers
    /// are there to take.
    fn answered(&mut self) -> (Option<Taking>, Vec<Effect>) {
        let Some(run) = &mut self.run else {
            return (None, Vec::new());
        };
        let id = run.id;
        let Stage::Asked(asks) = &mut run.stage else {
            return (None, Vec::new());
        };
        if asks.raised_some() {
            run.first.get_or_insert_with(|| run.started.elapsed());
        }
        if !asks.ended() {
            self.asks.extend(asks.next(id));
            self.show_told();
            return (None, vec![Effect::Redraw]);
        }
        if let Some(why) = asks.failed().filter(|_| !asks.said_some()) {
            let why = why.to_owned();
            return (None, self.fail(why));
        }
        if asks.unordered() {
            let (at, described) = (run.at.clone(), &asks.described);
            let (said, _) = told(asks, described, ("", None), at, run.earlier.as_deref());
            let raised = said.raised().unwrap_or_default();
            let shares = asks.readers.iter().any(|reader| reader.share > 0);
            let several = shares || described.again.is_some();
            let raised = if order::is_needed(raised, several) {
                raised
            } else {
                &[]
            };
            let pages = asks.pages_to_join();
            if !raised.is_empty() || !pages.is_empty() {
                let ask = asks.order(id, raised, (&pages, &said.text));
                self.asks.push(ask);
                self.show_told();
                return (None, vec![Effect::Redraw]);
            }
        }
        (run.take(), vec![Effect::Redraw])
    }

    /// Ask `id`'s agent said `words` more, before its answer: what it says
    /// of a change shows as it comes.
    pub(crate) fn heard(&mut self, id: u64, words: &str) -> Vec<Effect> {
        let Some((asks, number, _)) = self.asked(id) else {
            return Vec::new();
        };
        let new = asks.hear(number, words);
        let raised = asks.raised_some();
        if let Some(run) = &mut self.run
            && raised
        {
            run.first.get_or_insert_with(|| run.started.elapsed());
        }
        if new && self.show_told() {
            vec![Effect::Redraw]
        } else {
            Vec::new()
        }
    }

    /// Shows what the run's agents said so far of the diff shown; false
    /// when that's nothing.
    fn show_told(&mut self) -> bool {
        let run = self.run.as_ref();
        let Some(run) = run.filter(|run| self.shown.as_ref() == Some(&run.subject)) else {
            return false;
        };
        let Stage::Asked(asks) = &run.stage else {
            return false;
        };
        if !asks.said_some() {
            return false;
        }
        let mark = run.agent.as_ref().and_then(|agent| agent.mark.as_deref());
        let (by, at) = ((run.name(), mark), run.at.clone());
        let (said, carried) = told(asks, &asks.described, by, at, run.earlier.as_deref());
        for Carried { id, was, digest } in carried {
            self.marks.carry(&id, was, digest);
        }
        self.summary.result = Some(Arc::new(said));
        true
    }

    /// Ask `id`'s agent opened these files of where it ran, as
    /// [`crate::plugin::agent::Plugin::ask_in`] says just before it answers.
    pub(crate) fn opened(&mut self, id: u64, files: Vec<String>) {
        if let Some((asks, number, _)) = self.asked(id)
            && let Some(reader) = asks.readers.get_mut(number)
        {
            reader.opened = Some(files);
        }
    }

    /// Ask `id`'s agent was stopped at its turns, as the plugin says just
    /// before it answers.
    pub(crate) fn out_of_turns(&mut self, id: u64) {
        if let Some((asks, number, _)) = self.asked(id) {
            asks.out_of_turns(number);
        }
    }

    /// Has run `id` be going for so long, and have found something to decide
    /// after so long.
    #[cfg(test)]
    pub(crate) fn ran_for(&mut self, id: u64, [time, first]: [Duration; 2]) {
        if let Some(run) = self.run.as_mut().filter(|run| run.id == id) {
            run.started -= time;
            run.first = Some(first);
        }
    }

    /// Ask `id`'s agent used this, as its answer says, or its failure.
    pub(crate) fn used(&mut self, id: u64, used: Used) {
        if let Some((asks, number, _)) = self.asked(id) {
            asks.use_up(number, used);
        }
    }

    /// What came of the answers of the run that ask `id` is of.
    pub(crate) fn taken(&mut self, id: u64, taken: Result<Taken, String>) -> Vec<Effect> {
        if !self.runs(id) {
            return Vec::new();
        }
        let taken = match taken {
            Ok(taken) => taken,
            Err(why) => return self.fail(why),
        };
        let run = self.run.take();
        let mut out = vec![Effect::Say(taken.words)];
        if self.shown.as_ref() == run.as_ref().map(|run| &run.subject) {
            if taken.ended.is_some() {
                self.summary.failed.clone_from(&taken.ended);
            }
            if let Some(marks) = taken.marks.filter(|_| self.deciding.is_empty()) {
                self.marks = marks;
            }
            self.summary.result = Some(taken.summary);
            if let Some(pages) = taken.pages {
                if self.shown.as_ref().is_some_and(Subject::is_piece) {
                    self.of_piece = Some(pages);
                } else {
                    (self.walkthrough, self.elsewhere) = (Some(pages), false);
                }
            }
        }
        let failures = taken.ended.into_iter().chain(taken.failures);
        out.extend(failures.map(Effect::Fail));
        out.push(Effect::Redraw);
        out
    }

    /// Stops the run: what it was still to say is ignored. Not once it
    /// answered. What it said of a change until then is the frontend's to
    /// take, as an answer is.
    pub(crate) fn stop(&mut self) -> (Option<(u64, Taking)>, Vec<Effect>) {
        let Some(run) = &mut self.run else {
            return (None, Vec::new());
        };
        let mut out = Vec::new();
        let doing = match &run.stage {
            Stage::Reading(stop) => {
                stop.store(true, Ordering::Relaxed);
                "reading the changes".to_owned()
            }
            Stage::Asked(asks) => {
                self.asks.clear();
                out.push(Effect::StopAgents(asks.going(run.id)));
                let doing = format!("asking {}", run.name());
                if asks.said_some() {
                    out.push(Effect::Say(format!("stopped {doing}")));
                    out.push(Effect::Redraw);
                    let taking = run.take();
                    return (taking.map(|taking| (run.id, taking)), out);
                }
                doing
            }
            Stage::Taking => return (None, vec![Effect::Say(run.words(None))]),
        };
        self.run = None;
        out.push(Effect::Say(format!("stopped {doing}")));
        out.push(Effect::Redraw);
        (None, out)
    }

    /// Whether a run is going.
    pub(crate) fn busy(&self) -> bool {
        self.run.is_some()
    }

    /// Whether agents are at it, whose words are paid for.
    pub(crate) fn is_asking(&self) -> bool {
        let stage = self.run.as_ref().map(|run| &run.stage);
        matches!(stage, Some(Stage::Asked(_)))
    }

    /// The agent that the run asks, once the plugin said which.
    pub(crate) fn reader(&self) -> Option<&str> {
        Some(&self.run.as_ref()?.agent.as_ref()?.name)
    }

    /// What the run is doing.
    pub(crate) fn asking(&self) -> Option<String> {
        let run = self.run.as_ref()?;
        let shown = self.shows(&run.subject);
        Some(run.words(self.summary.result.as_deref().filter(|_| shown)))
    }

    /// How far the run's agents are, for a line that says whose they are and
    /// what they found: `thinking…`.
    pub(crate) fn step(&self) -> Option<String> {
        match &self.run.as_ref()?.stage {
            Stage::Asked(asks) => asks.step(),
            Stage::Reading(_) | Stage::Taking => None,
        }
    }

    /// That what the run's agents said is being put in order, or kept, once
    /// that's all that's left of it.
    pub(crate) fn ends(&self) -> Option<String> {
        let run = self.run.as_ref()?;
        match &run.stage {
            Stage::Asked(asks) => asks.orders(Some(run.name())),
            Stage::Taking => Some(run.words(None)),
            Stage::Reading(_) => None,
        }
    }

    /// What's kept to read the change shown by is this now. Returns whether
    /// that's another than before.
    pub(crate) fn walk(&mut self, kept: Option<Walkthrough>) -> bool {
        if self.walkthrough.as_deref() == kept.as_ref() {
            return false;
        }
        self.walkthrough = kept.map(Arc::new);
        self.elsewhere = false;
        true
    }

    /// Whether the diff shown has something that the walkthrough kept names:
    /// not a later one on the same branch. Returns whether that's news.
    pub(crate) fn set_elsewhere(&mut self, elsewhere: bool) -> bool {
        std::mem::replace(&mut self.elsewhere, elsewhere) != elsewhere
    }

    /// What a run wrote to read the piece shown by is `kept`.
    pub(crate) fn show_pages(&mut self, kept: Option<Walkthrough>) {
        if self.of_piece.as_deref() != kept.as_ref() {
            self.of_piece = kept.map(Arc::new);
        }
    }

    /// The walkthrough of the change shown: of a piece, the pages a run
    /// wrote of it, unless somebody else wrote one of all of the change.
    pub(crate) fn walkthrough(&self) -> Option<&Arc<Walkthrough>> {
        if self.shows_pages_of_piece() {
            self.of_piece.as_ref()
        } else {
            self.whole()
        }
    }

    /// What's kept to read the change shown by, though the diff may have
    /// nothing that it names.
    pub(crate) fn kept_walkthrough(&self) -> Option<&Arc<Walkthrough>> {
        self.walkthrough.as_ref()
    }

    /// Whether [`Grouping::walkthrough`] is of the piece shown alone.
    pub(crate) fn shows_pages_of_piece(&self) -> bool {
        self.of_piece.is_some() && self.whole().is_none_or(|of| of.run)
    }

    /// The walkthrough of all of the change.
    fn whole(&self) -> Option<&Arc<Walkthrough>> {
        self.walkthrough.as_ref().filter(|_| !self.elsewhere)
    }

    /// The run, as work for the program status.
    pub(crate) fn work(&self) -> Option<String> {
        Some(format!("Asking {}", self.run.as_ref()?.name()))
    }

    /// Ends the run, which gave nothing.
    fn fail(&mut self, why: String) -> Vec<Effect> {
        let Some(run) = self.run.take() else {
            return Vec::new();
        };
        self.asks.clear();
        if self.shows(&run.subject) {
            self.summary.failed = Some(why.clone());
        }
        vec![Effect::Fail(why), Effect::Redraw]
    }
}

/// A run's answers, to take.
pub(crate) struct Taking {
    asks: Box<Asks>,
    agent: Option<Agent>,
    subject: Subject,
    /// [`Run::earlier`].
    earlier: Option<Arc<Summary>>,
    took: Took,
}

/// What came of an answer.
pub(crate) struct Taken {
    summary: Arc<Summary>,
    /// What it wrote to read the change by.
    pages: Option<Arc<Walkthrough>>,
    /// What's said of it.
    words: String,
    /// Why its run failed, after it said some of it.
    ended: Option<String>,
    /// What the user did about its decisions, if that's kept otherwise now.
    marks: Option<Marks>,
    /// What of it isn't kept, and why.
    failures: Vec<String>,
}

impl Taken {
    /// What of it isn't kept, and why.
    pub(crate) fn failures(self) -> Vec<String> {
        self.failures
    }
}

impl Taking {
    /// Reads the answers, what the readers said in the order that the last
    /// ask put it, and keeps that and the pages they wrote; why there's
    /// nothing to keep. It waits for the locks of the files it writes, so
    /// it's work for another thread than one that draws.
    pub(crate) fn take(self) -> Result<Taken, String> {
        let agent = self.agent.as_ref();
        let name = agent.map_or("the agent", |a| a.name.as_str());
        let (asks, described) = (&self.asks, &self.asks.described);
        if !asks.said_some() && described.again.is_none() {
            return Err(not_asked_for(name, &asks.readers[0].telling.why()));
        }
        let mut failures = Vec::new();
        let earlier = match &self.earlier {
            Some(earlier) => Some(Arc::clone(earlier)),
            None => (self.subject.kept_summary())
                .unwrap_or_else(|e| {
                    failures.push(format!("what you decided isn't kept: {e}"));
                    None
                })
                .map(Arc::new),
        };
        let mark = agent.and_then(|a| a.mark.as_deref());
        let at = super::timestamp(SystemTime::now());
        let (mut summary, carried) = told(asks, described, (name, mark), at, earlier.as_deref());
        summary.end(asks.in_order());
        // Of the pages' alone: what's dropped of the summary keeps a change
        // from being ready, and pages have no say in that.
        let (mut unused, mut unpaged) = (Vec::new(), false);
        let pages = asks.pages(name, &summary.text).and_then(|written| {
            (unused, unpaged) = (written.dropped, written.none);
            let pages = written.pages?;
            match written.of.keep(&pages) {
                Ok(true) => Some(Arc::new(pages)),
                // Somebody wrote one meanwhile, which stays.
                Ok(false) => None,
                Err(e) => {
                    failures.push(format!("{name}'s parts aren't kept: {e}"));
                    Some(Arc::new(pages))
                }
            }
        });
        let mut took = self.took;
        took.read = Some((described.lines, described.shares.len()));
        summary.took = Some(took);
        let some = if summary.is_partial() { "some of " } else { "" };
        let mut words = vec![format!("{name} read {some}the change")];
        words.extend(summary.gaps().iter().cloned());
        unused.splice(..0, summary.dropped.iter().cloned());
        words.extend(not_used(&unused));
        words.extend(unpaged.then(|| "it wrote no parts to read it by".to_owned()));
        let marks = if carried.is_empty() {
            Ok(None)
        } else {
            self.subject.decide(|marks| {
                for Carried { id, was, digest } in &carried {
                    marks.carry(id, *was, *digest);
                }
            })
        };
        let marks = marks.unwrap_or_else(|e| {
            failures.push(format!("what you decided isn't kept: {e}"));
            None
        });
        // What was accepted and isn't raised any more is done with.
        let load = |path: &BStr, side| described.text(path, side);
        let mut code = Code::new(&load, described.changes());
        let decided = self.subject.kept_marks().unwrap_or_default();
        summary.forget(&mut code, |of| decided.accepts(of));
        if let Err(e) = self.subject.keep_summary(&summary) {
            failures.push(format!("what {name} said isn't kept: {e}"));
        }
        Ok(Taken {
            summary: Arc::new(summary),
            pages,
            words: words.join(" · "),
            ended: asks.failed().map(str::to_owned),
            marks,
            failures,
        })
    }
}

/// Why `name`'s answer is no result.
fn not_asked_for(name: &str, why: &str) -> String {
    format!("{name}'s answer isn't what it was asked for: {why}")
}

/// What's said of the `dropped` parts of an answer.
fn not_used(dropped: &[String]) -> Option<String> {
    (!dropped.is_empty()).then(|| format!("not used: {}", dropped.join(", ")))
}

/// The one of `files` that has `path` on `side`.
fn having<'d>(files: &'d [FileDiff], path: &str, side: Side) -> Option<&'d FileDiff> {
    let path = path.as_bytes();
    let now = || files.iter().find(|diff| diff.change.path == path);
    match side {
        Side::New => now(),
        // A file new at the path had nothing there, unlike one that was
        // renamed from it.
        Side::Old => (files.iter())
            .find(|diff| diff.change.old_path() == path && !diff.old.is_empty())
            .or_else(now),
    }
}

#[cfg(test)]
pub(crate) mod tests;
