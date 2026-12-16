//! What a coding agent makes of a diff, through the agent plugin
//! ([`crate::plugin::agent`]). As [`Groups`], it sorts the changes into
//! named groups by risk, explains each, and says what problems it found. As
//! a [`Summary`], it reads the whole change and says what it is
//! ([`summary`]) and what to decide before it goes in ([`decisions`]). This
//! module owns the runs, the prompt the groups' sends ([`request`]), what it
//! takes of the answer ([`answer`]), the results kept on disk ([`kept`]) and
//! the threads the problems become. What the user looked at of a diff is
//! kept beside those ([`looked`]).
//!
//! What's sorted is an [`Entry`], a change told apart by a hash of itself
//! rather than by its place, so an answer holds for whatever of the diff
//! stayed as it was. [`Sorted`] is the one way to read an answer, and it
//! puts every entry somewhere.
//!
//! A frontend runs one so, and only when the user asks:
//!
//! 1. [`Grouping::start`] for the groups or [`Grouping::summarize`] for the
//!    summary, with an id from [`super::ask::Asking::next_id`]. One runs at
//!    a time, whichever it is. A summary's [`Reading::with`] takes what the
//!    checks say ([`decisions::Check`]) and what was asked for.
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
//! [`Grouping::show`] and [`Grouping::show_summary`] bring back what was
//! kept, which [`Subject::kept`] and [`Subject::kept_summary`] read,
//! without a run.

mod answer;
pub(crate) mod decisions;
mod kept;
pub(crate) mod looked;
pub(crate) mod pieces;
mod readers;
pub(crate) mod request;
pub(crate) mod summary;
pub(crate) mod took;

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::cache::digest;
use dffy_core::document::Side;
use dffy_core::git::{FileDiff, Head, Repo, Revisions, Snapshot};
use dffy_core::outline::{self, Outline};

use self::answer::Problem;
use self::decisions::raised::Carried;
use self::decisions::settle::Code;
use self::decisions::{Deciding, Marks};
use self::kept::Kept;
use self::looked::{Looked, Marking};
use self::readers::{Asks, run_of};
use self::request::{Asked, Changes, Prepared, Reading};
use self::summary::{Described, Summary, order};
use self::took::Took;
use super::model::{Comments, compose};
use super::session::{Effect, Reviewing, plural, read_back};
use super::{Change, Comment, Op, Target};
use crate::copy::ChangeCopy;
use crate::encode;
use crate::ours::Ours;
use crate::plugin::agent::{self, Agent, Cwd, Request, Said, Used};
use crate::plugin::json::Value;

/// One of a diff's changes, which a group holds.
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
}

impl Entry {
    /// Whether `other` is the same change, of the diff as it was before.
    pub(crate) fn is(&self, other: &Self) -> bool {
        (&self.path, &self.id) == (&other.path, &other.id)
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
    let entry = |what, id: String, hash| Entry {
        path: diff.change.path.clone(),
        what,
        id,
        hash,
        file,
    };
    let digests = outline::item_digests(diff, &outline.items);
    let items = outline.items.iter().zip(digests).enumerate();
    let mut out: Vec<Entry> = items
        .filter(|(_, (item, _))| item.mark.is_some())
        .map(|(i, (item, hash))| entry(What::Item(i), encode::item_id(&item.id), hash))
        .collect();
    if out.is_empty() {
        out.push(entry(What::File, "file".to_owned(), file));
    } else if !outline.outside.is_empty() {
        let lines = (outline.outside.iter())
            .flat_map(|place| place.lines.clone().map(|line| (place.side, line)));
        let hash = outline::digest(diff, lines);
        out.push(entry(What::Outside, "outside".to_owned(), hash));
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
    }
}

fn hash(bytes: &[u8]) -> u64 {
    let id = digest(bytes);
    (id.as_bytes().iter().take(8)).fold(0, |hash, &b| hash << 8 | u64::from(b))
}

/// How much a group could break, most first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    High,
    Medium,
    Low,
}

impl Risk {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::High, Self::Medium, Self::Low]
            .into_iter()
            .find(|risk| risk.name() == name)
    }
}

/// A group's words, the agent's: Markdown, which may hold anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub title: String,
    pub risk: Risk,
    /// Why that risk, a sentence.
    pub reason: String,
    pub explanation: String,
}

/// What an agent made of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Groups {
    /// Whose words they are.
    pub agent: String,
    /// How it ran, as its replies are labeled.
    pub mark: Option<String>,
    /// When it answered, RFC 3339.
    pub at: String,
    /// What of its answer wasn't used, a few words each.
    pub dropped: Vec<String>,
    /// The riskiest first.
    listed: Vec<Group>,
    /// Where it put each change it was told of.
    put: Vec<Put>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Put {
    path: String,
    /// [`Entry::id`].
    id: String,
    /// [`Entry::hash`].
    hash: u64,
    /// [`Entry::file`]; `None` in what was kept without it.
    file: Option<u64>,
    to: To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum To {
    /// The group at this index.
    Group(usize),
    LeftOut,
    NotSent,
}

/// Why no group holds a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The agent put it in none.
    LeftOut,
    /// Its code didn't fit in what the agent was sent.
    NotSent,
    /// It's new, or it changed, since the agent answered.
    Changed,
}

/// A diff's changes in an agent's groups, each in one of them or among the
/// rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sorted {
    groups: Vec<(Group, Vec<usize>)>,
    rest: Vec<(usize, Why)>,
}

impl Sorted {
    /// `entries`, all the diff has now, sorted as `groups` has them. An
    /// entry is in the group it was put in while its hash is the same; a
    /// group none of whose entries are left isn't there.
    ///
    /// A file whose changes are all as they were is told so by its
    /// [`Entry::file`], however its definitions were read then and now: one
    /// read cut short has the whole file as its one entry. An entry not
    /// among those put goes where its file's were, to the riskiest of
    /// their groups, else among those left out or not sent.
    pub(crate) fn new<'a>(groups: &Groups, entries: impl IntoIterator<Item = &'a Entry>) -> Self {
        let put: HashMap<(&str, &str), &Put> = (groups.put.iter())
            .map(|put| ((put.path.as_str(), put.id.as_str()), put))
            .collect();
        // By path, where the file's changes went, when they all were of the
        // same file hash.
        let mut files: HashMap<&str, Option<(u64, To)>> = HashMap::new();
        for put in &groups.put {
            let file = files
                .entry(put.path.as_str())
                .or_insert_with(|| put.file.map(|file| (file, put.to)));
            *file = file
                .filter(|&(file, _)| put.file == Some(file))
                .map(|(file, to)| (file, riskier(to, put.to)));
        }
        let mut sorted: Vec<(Group, Vec<usize>)> = (groups.listed.iter())
            .map(|group| (group.clone(), Vec::new()))
            .collect();
        let mut rest = Vec::new();
        for (i, entry) in entries.into_iter().enumerate() {
            let path = entry.path.to_str_lossy();
            let to = (put.get(&(&*path, entry.id.as_str())))
                .filter(|put| put.hash == entry.hash)
                .map(|put| put.to)
                .or_else(|| {
                    let (file, to) = files.get(&*path).copied().flatten()?;
                    (file == entry.file).then_some(to)
                });
            let why = match to {
                Some(To::Group(group)) if group < sorted.len() => {
                    sorted[group].1.push(i);
                    continue;
                }
                Some(To::Group(_) | To::LeftOut) => Why::LeftOut,
                Some(To::NotSent) => Why::NotSent,
                None => Why::Changed,
            };
            rest.push((i, why));
        }
        sorted.retain(|(_, entries)| !entries.is_empty());
        Self {
            groups: sorted,
            rest,
        }
    }

    /// The groups, the riskiest first, each with its entries by index.
    pub(crate) fn groups(&self) -> &[(Group, Vec<usize>)] {
        &self.groups
    }

    /// The entries in none, by index: `Not sorted`.
    pub(crate) fn rest(&self) -> &[(usize, Why)] {
        &self.rest
    }
}

/// Of two places changes went, the one a change of both goes: the riskier
/// group, as groups are listed riskiest first.
fn riskier(a: To, b: To) -> To {
    match (a, b) {
        (To::Group(a), To::Group(b)) => To::Group(a.min(b)),
        (To::Group(_), _) => a,
        (_, To::Group(_)) => b,
        (To::LeftOut, _) | (_, To::LeftOut) => To::LeftOut,
        (To::NotSent, To::NotSent) => To::NotSent,
    }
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

/// Which diff is sorted, and where what comes of it is kept.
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

    /// What's kept of it is kept as: its key, and of a piece, its change's.
    fn kept_as(&self) -> (&str, Option<&str>) {
        (&self.key, self.change.as_deref())
    }

    /// Whether it's a review's, which has an author to ask.
    fn is_review(&self) -> bool {
        self.key.starts_with(REVIEW)
    }

    /// The groups kept of it; `Err` when the file can't be read. It reads
    /// and parses a file that holds other diffs' results too, so it's work
    /// for another thread than one that draws.
    pub(crate) fn kept(&self) -> Result<Option<Groups>, String> {
        self.read()
    }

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

/// Where the groups of the diff shown stand, or its summary.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State<'a, T = Groups> {
    /// None, and none asked for.
    Idle,
    /// What the run making it is doing: `asking claude… thinking…`.
    Asking(String),
    Done(&'a T),
    /// The last run failed, saying this; what's from before it stays.
    Failed(&'a str),
}

/// What a run makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    Groups,
    Summary,
}

/// What agents made of the diff shown, and the run making more of it.
#[derive(Default)]
pub(crate) struct Grouping {
    shown: Option<Subject>,
    groups: Made<Groups>,
    summary: Made<Summary>,
    looked: Looked,
    /// The marks to keep, the first of which is being kept.
    marking: VecDeque<Marking>,
    /// What the user did about its decisions.
    marks: Marks,
    /// And of that what's to keep, the first of which is being kept.
    deciding: VecDeque<Deciding>,
    /// One at a time, of `shown` or of what was shown before.
    run: Option<Run>,
    /// What it's still to ask.
    asks: Vec<Ask>,
}

/// What's known of one kind of result of the diff shown.
struct Made<T> {
    result: Option<Arc<T>>,
    /// Why the last run gave none.
    failed: Option<String>,
}

impl<T> Default for Made<T> {
    fn default() -> Self {
        Self {
            result: None,
            failed: None,
        }
    }
}

impl<T: PartialEq> Made<T> {
    /// Takes what's `kept`, which another dffy may have asked for since.
    fn show(&mut self, kept: Option<T>) {
        if let Some(kept) = kept.filter(|kept| self.result.as_deref() != Some(kept)) {
            self.result = Some(Arc::new(kept));
        }
    }

    /// Where it stands, `asking` being what the run making it does.
    fn state(&self, asking: Option<String>) -> State<'_, T> {
        match (asking, &self.failed, &self.result) {
            (Some(words), ..) => State::Asking(words),
            (_, Some(why), _) => State::Failed(why),
            (.., Some(result)) => State::Done(result),
            _ => State::Idle,
        }
    }
}

struct Run {
    job: Job,
    id: u64,
    subject: Subject,
    /// Where its problems' threads go, as the run started: the file, and
    /// the branch they're on.
    threads: Option<(PathBuf, Option<String>)>,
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
                threads: self.threads.take(),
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
    /// The diff shown is `subject` from here, and `kept` what
    /// [`Subject::kept`] said of it, which another dffy may have asked for
    /// since.
    pub(crate) fn show(&mut self, subject: Subject, kept: Option<Groups>) {
        self.turn_to(subject);
        self.groups.show(kept);
    }

    /// The diff shown is `subject`, with nothing of another's.
    fn turn_to(&mut self, subject: Subject) {
        if !self.shows(&subject) {
            (self.groups, self.summary) = (Made::default(), Made::default());
            self.looked = Looked::default();
            self.marks = Marks::default();
            self.shown = Some(subject);
        }
    }

    /// The diff shown.
    fn shown(&self) -> Option<&Subject> {
        self.shown.as_ref()
    }

    /// Whether the diff shown is `subject`.
    pub(crate) fn shows(&self, subject: &Subject) -> bool {
        self.shown.as_ref() == Some(subject)
    }

    /// Starts run `id` to sort the changes of `subject`, the diff shown,
    /// whose problems become threads in `comments`' file; what's to be said
    /// when one runs already.
    pub(crate) fn start(
        &mut self,
        id: u64,
        subject: Subject,
        comments: Option<&Comments>,
    ) -> Result<Reading, Vec<Effect>> {
        self.begin(Job::Groups, id, subject, comments)
    }

    /// Starts run `id` to make `job` of `subject`.
    fn begin(
        &mut self,
        job: Job,
        id: u64,
        subject: Subject,
        comments: Option<&Comments>,
    ) -> Result<Reading, Vec<Effect>> {
        if let Some(run) = &self.run {
            let doing = match run.job {
                Job::Groups => "sorting changes",
                Job::Summary => "reading a change",
            };
            return Err(vec![Effect::Say(format!(
                "{} is {doing} already",
                run.name()
            ))]);
        }
        self.turn_to(subject.clone());
        *self.failed(job) = None;
        let stop = Arc::new(AtomicBool::new(false));
        self.run = Some(Run {
            job,
            id,
            subject,
            threads: comments.map(|c| {
                let branch = c.others_branch().map(str::to_owned);
                (c.file().to_owned(), branch)
            }),
            stage: Stage::Reading(Arc::clone(&stop)),
            agent: None,
            at: super::timestamp(SystemTime::now()),
            started: Instant::now(),
            first: None,
            earlier: self.summary.result.clone(),
        });
        let description = comments.and_then(Comments::description);
        let reading = Reading::new(job, stop, description.map(str::to_owned));
        Ok(reading.after(self.summary.result.clone()))
    }

    /// Why the last run that makes `job` gave nothing.
    fn failed(&mut self, job: Job) -> &mut Option<String> {
        match job {
            Job::Groups => &mut self.groups.failed,
            Job::Summary => &mut self.summary.failed,
        }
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
                let why = format!("{} isn't on PATH (see docs/plugins.md)", agent::PROGRAM);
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
        if let Asked::Summary(described) = &asks.asked
            && asks.unordered()
        {
            let at = run.at.clone();
            let (said, _) = told(asks, described, ("", None), at, run.earlier.as_deref());
            let raised = said.raised().unwrap_or_default();
            let shares = asks.readers.iter().any(|reader| reader.share > 0);
            let several = shares || described.again.is_some();
            if order::is_needed(raised, several) {
                let ask = asks.order(id, raised);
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
        let Asked::Summary(described) = &asks.asked else {
            return false;
        };
        if !asks.said_some() {
            return false;
        }
        let mark = run.agent.as_ref().and_then(|agent| agent.mark.as_deref());
        let (by, at) = ((run.name(), mark), run.at.clone());
        let (said, carried) = told(asks, described, by, at, run.earlier.as_deref());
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

    /// What came of the answers of the run that ask `id` is of. `comments`
    /// is read again when that's the file its problems' threads went in.
    pub(crate) fn taken(
        &mut self,
        id: u64,
        taken: Result<Taken, String>,
        comments: Option<&mut Comments>,
    ) -> Vec<Effect> {
        if !self.runs(id) {
            return Vec::new();
        }
        let taken = match taken {
            Ok(taken) => taken,
            Err(why) => return self.fail(why),
        };
        let run = self.run.take();
        let mut out = Vec::new();
        if let Some((file, roots)) = taken.threads
            && let Some(comments) = comments.filter(|comments| comments.file() == file)
        {
            out.extend(read_back(comments.reread()));
            if !roots.is_empty() {
                out.push(Effect::NewThreads(roots));
            }
        }
        out.push(Effect::Say(taken.words));
        if self.shown.as_ref() == run.as_ref().map(|run| &run.subject) {
            if taken.ended.is_some() {
                self.summary.failed.clone_from(&taken.ended);
            }
            if let Some(marks) = taken.marks.filter(|_| self.deciding.is_empty()) {
                self.marks = marks;
            }
            match taken.result {
                Answered::Groups(groups) => self.groups.result = Some(groups),
                Answered::Summary(summary) => self.summary.result = Some(summary),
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

    /// Where the groups stand.
    pub(crate) fn state(&self) -> State<'_> {
        self.groups.state(self.asking(Job::Groups))
    }

    /// What the run is doing, if it makes `job`.
    fn asking(&self, job: Job) -> Option<String> {
        let run = self.run.as_ref().filter(|run| run.job == job)?;
        let shown = self.shows(&run.subject);
        Some(run.words(self.summary.result.as_deref().filter(|_| shown)))
    }

    /// The groups of the diff shown, whatever a run is doing.
    pub(crate) fn groups(&self) -> Option<&Groups> {
        self.groups.result.as_deref()
    }

    /// [`Grouping::groups`], to share with another thread.
    pub(crate) fn shared(&self) -> Option<&Arc<Groups>> {
        self.groups.result.as_ref()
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
            *self.failed(run.job) = Some(why.clone());
        }
        vec![Effect::Fail(why), Effect::Redraw]
    }
}

/// A run's answers, to take.
pub(crate) struct Taking {
    asks: Box<Asks>,
    agent: Option<Agent>,
    subject: Subject,
    /// [`Run::threads`].
    threads: Option<(PathBuf, Option<String>)>,
    /// [`Run::earlier`].
    earlier: Option<Arc<Summary>>,
    took: Took,
}

/// What came of an answer.
pub(crate) struct Taken {
    result: Answered,
    /// What's said of it.
    words: String,
    /// Why its run failed, after it said some of it.
    ended: Option<String>,
    /// What the user did about its decisions, if that's kept otherwise now.
    marks: Option<Marks>,
    /// What of it isn't kept, and why.
    failures: Vec<String>,
    /// The file its problems changed the threads of, and the new ones'
    /// first comments.
    threads: Option<(PathBuf, Vec<String>)>,
}

impl Taken {
    /// What of it isn't kept, and why.
    pub(crate) fn failures(self) -> Vec<String> {
        self.failures
    }
}

/// An answer's result.
enum Answered {
    Groups(Arc<Groups>),
    Summary(Arc<Summary>),
}

impl Taking {
    /// Reads the answers, keeps the groups and leaves the problems as
    /// threads, or keeps the summary; why there's nothing to keep. It waits
    /// for the locks of the files it writes, so it's work for another
    /// thread than one that draws.
    pub(crate) fn take(self) -> Result<Taken, String> {
        let agent = self.agent.as_ref();
        let name = agent.map_or("the agent", |a| a.name.as_str());
        match &self.asks.asked {
            Asked::Groups(changes) => match &self.asks.readers[0].end {
                Some(Ok(text)) => self.sorted(text, changes, agent, name),
                Some(Err(why)) => Err(why.clone()),
                None => Err(request::STOPPED.to_owned()),
            },
            Asked::Summary(described) => self.summed(described, agent, name),
        }
    }

    /// [`Taking::take`] of what its readers said of what was `described`,
    /// in the order that the last ask put it.
    fn summed(
        &self,
        described: &Described,
        agent: Option<&Agent>,
        name: &str,
    ) -> Result<Taken, String> {
        let asks = &self.asks;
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
        let mut took = self.took;
        took.read = Some((described.lines, described.shares.len()));
        summary.took = Some(took);
        let some = if summary.is_partial() { "some of " } else { "" };
        let mut words = vec![format!("{name} read {some}the change")];
        words.extend(summary.gaps().iter().cloned());
        words.extend(not_used(&summary.dropped));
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
            result: Answered::Summary(Arc::new(summary)),
            words: words.join(" · "),
            ended: asks.failed().map(str::to_owned),
            marks,
            failures,
            threads: None,
        })
    }

    /// [`Taking::take`] of `agent`'s groups of `changes`, which `text` says.
    fn sorted(
        &self,
        text: &str,
        changes: &Changes,
        agent: Option<&Agent>,
        name: &str,
    ) -> Result<Taken, String> {
        let mut answer =
            answer::parse(text, changes.sent.len()).map_err(|why| not_asked_for(name, &why))?;
        let found = Found {
            agent,
            key: &self.subject.key,
            problems: std::mem::take(&mut answer.problems),
        };
        let placed = found.placed(&changes.files);
        answer.dropped.misplaced = placed.iter().filter(|of| of.is_none()).count();
        let whole = answer.dropped.extra == 0;
        let written = found.write(self.threads.as_ref(), placed, |c| {
            whole && was_sent(c, changes)
        });
        let groups = Groups {
            agent: name.to_owned(),
            mark: agent.and_then(|a| a.mark.clone()),
            at: super::timestamp(SystemTime::now()),
            dropped: answer.dropped.words(),
            listed: answer.groups,
            put: (changes.sent.iter().zip(answer.to))
                .chain(changes.left_out.iter().map(|entry| (entry, To::NotSent)))
                .map(|(entry, to)| Put {
                    path: entry.path.to_str_lossy().into_owned(),
                    id: entry.id.clone(),
                    hash: entry.hash,
                    file: Some(entry.file),
                    to,
                })
                .collect(),
        };
        let mut words = vec![groups.words(name)];
        let mut failures = Vec::new();
        let mut new = None;
        match written {
            Ok(written) => {
                new = written.new;
                words.extend(written.said);
            }
            Err(e) => failures.push(format!("{name}'s problems aren't kept: {e}")),
        }
        words.extend(not_used(&groups.dropped));
        if let Err(e) = self.subject.keep(&groups) {
            failures.push(format!("{name}'s groups aren't kept: {e}"));
        }
        Ok(Taken {
            result: Answered::Groups(Arc::new(groups)),
            words: words.join(" · "),
            ended: None,
            marks: None,
            failures,
            threads: (self.threads.as_ref())
                .map(|(file, _)| file.clone())
                .zip(new),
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

impl Groups {
    /// For the benchmarks: `entries` in `n` groups, each taking its turn.
    pub(crate) fn dealt<'a>(entries: impl IntoIterator<Item = &'a Entry>, n: usize) -> Self {
        let words = "What it does, and why that may break what calls it. ".repeat(4);
        Self {
            agent: "bench".to_owned(),
            mark: None,
            at: "2026-01-01T00:00:00Z".to_owned(),
            dropped: Vec::new(),
            listed: (0..n)
                .map(|i| Group {
                    title: format!("Group {i}"),
                    risk: Risk::Medium,
                    reason: words.clone(),
                    explanation: words.clone(),
                })
                .collect(),
            put: (entries.into_iter().enumerate())
                .map(|(i, entry)| Put {
                    path: entry.path.to_str_lossy().into_owned(),
                    id: entry.id.clone(),
                    hash: entry.hash,
                    file: Some(entry.file),
                    to: To::Group(i % n),
                })
                .collect(),
        }
    }

    /// `claude sorted 12 of 14 changes`.
    fn words(&self, name: &str) -> String {
        let sorted = (self.put.iter())
            .filter(|put| matches!(put.to, To::Group(_)))
            .count();
        format!(
            "{name} sorted {sorted} of {}",
            plural(self.put.len(), "change")
        )
    }
}

/// The problems an agent found in a diff, to leave as threads.
struct Found<'a> {
    agent: Option<&'a Agent>,
    /// [`Subject::key`], which marks them.
    key: &'a str,
    problems: Vec<Problem>,
}

/// A problem as a thread's first comment, with its line's index and the
/// diff that has it; `None` when no file of the diff has that line.
type Placed<'d> = Option<(Comment, usize, &'d FileDiff)>;

/// What came of leaving problems as threads.
#[derive(Default)]
struct Written {
    /// The new ones' first comments, if that changed the file.
    new: Option<Vec<String>>,
    /// What to say of it.
    said: Option<String>,
}

impl Found<'_> {
    /// Each problem, on its line of `files`.
    fn placed<'d>(&self, files: &'d [FileDiff]) -> Vec<Placed<'d>> {
        (self.problems.iter())
            .map(|problem| self.comment(problem, files))
            .collect()
    }

    /// Leaves each problem that's `placed` as a thread in the file `threads`
    /// names, unless one already open there says it, and resolves those of
    /// the same diff's earlier runs that nobody took up, on code that `sent`
    /// says the agent was sent.
    fn write(
        &self,
        threads: Option<&(PathBuf, Option<String>)>,
        placed: Vec<Placed>,
        sent: impl Fn(&Comment) -> bool,
    ) -> Result<Written, String> {
        let Some((file, branch)) = threads else {
            return if placed.iter().all(Option::is_none) {
                Ok(Written::default())
            } else {
                Err("there's no comments file".to_owned())
            };
        };
        let _lock = super::lock(file)?;
        let mut review = super::read(file)?;
        let mut earlier: Vec<&Comment> = (review.comments.iter())
            .filter(|c| c.problem.as_deref() == Some(self.key))
            .filter(|c| c.in_reply_to.is_none() && !c.resolved)
            .filter(|c| c.on_branch(branch.as_deref()))
            .collect();
        let mut ops = Vec::new();
        let mut known = 0;
        for (comment, line, diff) in placed.into_iter().flatten() {
            if let Some(at) = (earlier.iter()).position(|c| says(c, &comment, line, diff)) {
                earlier.remove(at);
                known += 1;
                continue;
            }
            ops.push(Op::Add {
                comment: Box::new(Comment {
                    branch: branch.clone(),
                    ..comment
                }),
                reply_to: None,
            });
        }
        let added = ops.len();
        // One with a reply is being talked about, one without an author was
        // made yours, and you asked for one that a decision is fixed by.
        let untouched = (earlier.into_iter()).filter(|c| {
            !c.author.is_empty()
                && c.reference.is_none()
                && c.purpose != Some(super::Purpose::Fix)
                && sent(c)
                && !(review.comments.iter()).any(|r| r.in_reply_to.as_ref() == Some(&c.id))
        });
        ops.extend(untouched.map(|c| Op::Set {
            target: Target::Id(c.id.clone()),
            change: Box::new(Change {
                resolved: Some(true),
                ..Change::default()
            }),
        }));
        let resolved = ops.len() - added;
        let words: Vec<String> = [
            (added, "problem", "found"),
            (known, "problem", "found before"),
            (resolved, "earlier one", "resolved"),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, what, how)| format!("{} {how}", plural(n, what)))
        .collect();
        let said = (!words.is_empty()).then(|| words.join(", "));
        let mut written = Written { said, new: None };
        if !ops.is_empty() {
            let ids = review.apply(ops, SystemTime::now())?;
            super::replace(file, review.encode().as_bytes())?;
            written.new = Some(ids.into_iter().take(added).flatten().collect());
        }
        Ok(written)
    }

    /// `problem` on its line of `files`.
    fn comment<'d>(&self, problem: &Problem, files: &'d [FileDiff]) -> Placed<'d> {
        let line = problem.line.checked_sub(1)?;
        let diff = having(files, &problem.path, problem.side)?;
        let comment = compose::draft(&diff.change, diff, problem.side, line..line + 1).ok()?;
        let comment = Comment {
            text: problem.text.clone(),
            author: self
                .agent
                .map_or_else(|| "agent".to_owned(), |a| a.name.clone()),
            label: self.agent.and_then(|a| a.mark.clone()),
            local_only: true,
            problem: Some(self.key.to_owned()),
            ..comment
        };
        Some((comment, line, diff))
    }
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

/// Whether the agent was sent the code that the thread starting with `c` is
/// on: all that changed in its file, with its lines among that. They aren't
/// once they're committed. Lines no longer in the file are no problem any
/// more, unless they're the old side's, which is then another.
fn was_sent(c: &Comment, changes: &Changes) -> bool {
    let path = c.path.as_bytes().as_bstr();
    let mut files = changes.files.iter();
    let diff = files.find(|diff| diff.change.path == path);
    let Some(diff) = diff.filter(|_| changes.whole.contains(path)) else {
        return false;
    };
    match (c.range(), place(c, diff)) {
        (None, _) | (Some((super::Side::New, _)), None) => true,
        (Some((super::Side::Old, _)), None) => false,
        (Some((side, _)), Some(lines)) => diff.hunks.iter().any(|hunk| {
            let (start, len) = match side {
                super::Side::Old => (hunk.old_start, hunk.old_len),
                super::Side::New => (hunk.new_start, hunk.new_len),
            };
            lines.start < start + len && start < lines.end
        }),
    }
}

/// Where the lines `c` was written on are in its side of `diff` now.
fn place(c: &Comment, diff: &FileDiff) -> Option<Range<usize>> {
    let (side, lines) = c.range()?;
    let text = match side {
        super::Side::Old => &diff.old,
        super::Side::New => &diff.new,
    };
    c.anchor.as_ref()?.place(text, lines.start)
}

/// Whether the open thread starting with `earlier` says what `comment`
/// does, on the same line, `line` of its side of `diff`. The words must be
/// the same: another problem may be on the line.
fn says(earlier: &Comment, comment: &Comment, line: usize, diff: &FileDiff) -> bool {
    let Some((side, _)) = earlier.range() else {
        return false;
    };
    let words = |text: &str| {
        text.split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    (&earlier.path, side) == (&comment.path, comment.side)
        && words(&earlier.text) == words(&comment.text)
        && place(earlier, diff).is_some_and(|now| now.start == line)
}

#[cfg(test)]
mod tests;
