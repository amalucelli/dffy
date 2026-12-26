//! The comment threads a frontend shows: the comments file as last read,
//! merged with the local review's drafts on a review session, split by
//! branch, and each path's threads placed on a version of its diff.
//!
//! Comments on lines are the core's annotations: the core places them on
//! each file's diff off the main thread (see [`Comments::annotated`] and
//! [`Comments::pending`]), and the threads are made here from where they
//! landed, again at once when only the comments' text or standing changed.
//! Never while drawing. Files with comments are diffed in the background so
//! every thread finds its row, or is known not to. What a frontend draws of
//! them, and how, is its own, as are the keys its words name (see [`Hint`]).

pub(crate) mod compose;
pub(crate) mod drafts;
pub(crate) mod reload;
pub(crate) mod snapshot;
pub(crate) mod snippet;
pub(crate) mod text;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dffy_core::annotation::{Annotated, Annotation, AnnotationSet, Placement, Since};
use dffy_core::bstr::BString;
use dffy_core::document::{self, File, Side};
use dffy_core::git::{FileDiff, Status};
use dffy_core::highlight::Scopes;
use dffy_core::view::{Spans, Syntax};

use self::reload::{Stamp, Stat};
use self::snippet::{paint_gone, snippet};
use self::text::{epoch, summary};
use crate::review::{self, Comment, Review};

/// An action words point to, by what it does: a frontend says it with the
/// key that does it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hint {
    /// Fetch the review's new commits and threads.
    Update,
    /// Post the review, which submits what waits on the host.
    Submit,
    /// Open the review just posted on its host.
    OpenPosted,
    /// From the post dialog, go to the drafts that won't post as they are.
    GoToUnposted,
    /// Go to the next thread, or the one before.
    StepThreads,
    /// Quit again, stopping the post that runs.
    StopPosting,
    /// In the comments panel, list the threads on other branches.
    OtherBranches,
    /// Comment on the line at the top.
    Comment,
}

/// A piece of what the status bar, a note or a row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Text(String),
    Hint(Hint),
}

/// `words` as one line, each hint as `hint` reads it, with a frontend's
/// keys; a hint it has no words for is left out. Parts are joined with
/// ` · `, or a space after one ending in a colon.
pub(crate) fn say(words: &[Part], hint: impl Fn(Hint) -> Option<String>) -> String {
    let mut out = String::new();
    for part in words {
        let hinted;
        let text = match part {
            Part::Text(text) => text,
            Part::Hint(h) => match hint(*h) {
                Some(said) => {
                    hinted = said;
                    &hinted
                }
                None => continue,
            },
        };
        if !out.is_empty() {
            out.push_str(if out.ends_with(':') { " " } else { " · " });
        }
        out.push_str(text);
    }
    out
}

/// How a thread shows, least pressing first: a thread with a draft in it
/// is a draft, though its root is posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Look {
    Resolved,
    Open,
    Draft,
}

/// Where a comment stands with the host. Only a review session's file
/// (one a review plugin keeps) is posted; in any other, nothing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It has a `ref`: the host's, so its text doesn't change here.
    Posted,
    /// Yours, in a review session, not posted yet: what `P` posts.
    Draft,
    /// Someone else's, an agent's, in a review session, without a `ref`:
    /// `P` leaves it, since it would post under your name. Or yours, kept
    /// local, as a mention that asked an agent.
    Unposted,
    /// Outside a review session.
    Kept,
}

impl Standing {
    /// The word a comment's heading says of where it lives, when that's
    /// news: a posted comment is the usual case, so only the others say.
    /// One kept here is `private`, as nobody else sees it until it's made
    /// a draft.
    pub(crate) fn word(self) -> Option<&'static str> {
        match self {
            Self::Draft => Some("draft"),
            Self::Unposted => Some("private"),
            Self::Posted | Self::Kept => None,
        }
    }
}

/// Where `c` stands, `root` its thread's first comment when it's a reply,
/// in a review session's file or not: a reply is a draft only as
/// [`crate::review::Review::drafts`] has it.
pub(crate) fn standing(c: &Comment, root: Option<&Comment>, session: bool) -> Standing {
    match (&c.reference, session) {
        (Some(_), _) => Standing::Posted,
        (None, false) => Standing::Kept,
        (None, true) if c.draft() && root.is_none_or(Comment::takes_replies) => Standing::Draft,
        (None, true) => Standing::Unposted,
    }
}

/// Where a thread shows on its file's diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum At {
    /// On the whole file: under the file's first row.
    File,
    /// Under the row showing the last of `lines` (0-based) of `side`, in
    /// the line diff (a rendered view maps its rows to them).
    Line { side: Side, lines: Range<usize> },
    /// Its lines changed since it was written: under the last of `lines`,
    /// what's in their place, or where they were removed the line next to
    /// them, which it isn't about.
    Changed {
        side: Side,
        lines: Range<usize>,
        since: Since,
    },
    /// Its lines weren't found: under the file's last row.
    Lost,
    /// A general comment, on the review rather than a file: on the review's
    /// conversation page, with the integration's words for what it is.
    Conversation {
        kind: Option<String>,
        label: Option<String>,
    },
}

impl At {
    /// Where the core placed a thread's lines.
    pub(super) fn of(placement: &Placement) -> Self {
        match placement {
            Placement::Placed { side, lines, .. } => Self::Line {
                side: *side,
                lines: lines.clone(),
            },
            Placement::Changed {
                side, lines, since, ..
            } => Self::Changed {
                side: *side,
                lines: lines.clone(),
                since: *since,
            },
            Placement::Lost { .. } => Self::Lost,
        }
    }

    /// The lines it's under the last of, whether they're the ones it was
    /// written on or not.
    pub(crate) fn under(&self) -> Option<(Side, &Range<usize>)> {
        match self {
            Self::Line { side, lines } | Self::Changed { side, lines, .. } => Some((*side, lines)),
            Self::File | Self::Lost | Self::Conversation { .. } => None,
        }
    }

    /// Whether the lines it was written on aren't there as they were.
    pub(crate) fn is_gone(&self) -> bool {
        matches!(self, Self::Changed { .. } | Self::Lost)
    }
}

/// A comment as its thread shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ThreadComment {
    pub id: String,
    /// Empty means you.
    pub author: String,
    pub created: String,
    /// Markdown.
    pub text: String,
    /// [`summary`] of the text.
    pub summary: String,
    pub suggestion: Option<String>,
    /// Words after its author, as given: how an agent's reply was made,
    /// `read-only sandbox`. A general comment's are its thread's, in
    /// [`At::Conversation`].
    pub label: Option<String>,
    pub standing: Standing,
    /// On the host, but only for you: in a review not submitted yet.
    pub pending: bool,
    /// For a draft, what posting it does, when that's news: refused
    /// before, waiting for its lines, or going on the whole file.
    pub posting: Option<Posting>,
    /// Its suggestion is in the working tree already.
    pub applied: bool,
}

/// What posting a draft does, in the words its heading says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Posting {
    /// It won't go as it is: refused before, or left out by the plan.
    pub warn: bool,
    /// Which may hold the host's: escaped where they're drawn.
    pub words: String,
}

impl ThreadComment {
    /// On the host: its text can't change here.
    pub(crate) fn posted(&self) -> bool {
        self.standing == Standing::Posted
    }
}

/// A thread placed on its file, as the diff draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Thread {
    /// The id of its first comment.
    pub root: String,
    pub at: At,
    pub look: Look,
    pub resolved: bool,
    pub outdated: bool,
    /// The first comment on its host.
    pub url: Option<String>,
    /// The first comment, then the replies in the order they were added.
    pub comments: Vec<ThreadComment>,
    /// The commented lines' text, which a suggestion replaces.
    pub lines: Vec<String>,
    /// For a thread whose lines changed since or weren't found, the code it
    /// was written on.
    pub snippet: Option<Snippet>,
    /// A draft of the local review's file, shown on a review session's
    /// diff.
    pub local: bool,
    /// The branch of a thread written on a branch other than the current
    /// one, which only the comments panel lists.
    pub branch: Option<String>,
}

impl Thread {
    /// Whether it holds a comment that posting leaves, as an agent's, that
    /// `A` makes yours.
    pub(crate) fn unposted(&self) -> bool {
        self.comments
            .iter()
            .any(|n| n.standing == Standing::Unposted)
    }

    /// Its last comment with a suggestion, the one applying picks by
    /// default.
    pub(crate) fn suggestion(&self) -> Option<&ThreadComment> {
        (self.comments.iter().rev()).find(|n| n.suggestion.is_some())
    }

    /// Whether applying takes back its last suggestion, applied already,
    /// its lines where the thread is; when they aren't, as after a discard,
    /// it applies again.
    pub(crate) fn reverts(&self) -> bool {
        !self.at.is_gone() && self.suggestion().is_some_and(|n| n.applied)
    }
}

/// The code a thread was written on, drawn at the top of its box when its
/// lines aren't there as they were, with their numbers in the file as it was
/// then: those of one that's lost between their context, which the diff has
/// around one whose lines changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snippet {
    /// What became of the lines: `line 145 not found`, `old lines 140–141
    /// changed since then`, `line 7 removed since then`.
    pub heading: String,
    pub rows: Vec<CodeRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeRow {
    /// 1-based.
    pub number: usize,
    /// `+` or `-` on a commented line, a space on context.
    pub sign: &'static str,
    /// Context around the commented lines, drawn dimmed.
    pub context: bool,
    /// The text as written, each piece with its syntax.
    pub pieces: Vec<(Option<Syntax>, String)>,
}

/// Where a path's annotations landed on its diff, as [`land`] places them.
#[derive(Debug, Clone)]
pub(crate) struct Landed {
    /// The annotation set's generation they were placed at.
    pub generation: u64,
    pub placements: Vec<Placement>,
    /// The syntax runs of the code of each annotation whose lines aren't
    /// there as they were, by its id, for its thread's snippet; `None` while
    /// there are some and their code isn't parsed.
    pub painted: Option<HashMap<String, Spans>>,
}

/// Places `annotated` on `diff`, a line diff, and with `paint` parses the
/// code of those whose lines changed or are lost in their file's language.
/// That takes milliseconds for each, so the diff of a file on screen is
/// placed without it and a placement of its own paints after (see
/// [`Comments::pending`]).
pub(crate) fn land(annotated: &Annotated, diff: &FileDiff, paint: bool) -> Landed {
    let placements = dffy_core::annotation::place(&annotated.annotations, diff);
    let gone = (placements.iter()).any(|p| At::of(p).is_gone());
    let painted = match (gone, paint) {
        (false, _) => Some(HashMap::new()),
        (true, true) => Some(paint_gone(&annotated.annotations, &placements)),
        (true, false) => None,
    };
    Landed {
        generation: annotated.generation,
        placements,
        painted,
    }
}

/// Where a path's comments were placed on one version of its entry, and
/// the threads made from them.
pub(super) struct Placed {
    version: u64,
    /// The annotation set's generation the placements were made at.
    generation: u64,
    placements: Vec<Placement>,
    painted: Option<HashMap<String, Spans>>,
    pub(super) threads: Arc<[Thread]>,
    /// Local drafts not placed yet: out of view.
    hidden: Vec<String>,
    /// Local drafts whose lines changed or weren't found: shown, but not
    /// posted, as the review's diff doesn't have the lines they're about.
    lost_local: Vec<String>,
}

/// The comments file shown and, on a review session's, the drafts of the
/// local review's file (your comments without a ref, and their threads).
/// A local draft shows on this diff where it places, else lost under its
/// file's last row, marked `branch draft`;
/// edits, replies and deletes in its thread go to the local file, and
/// posting moves it to the session's first (see [`Comments::move_local`]).
///
/// The local review's file holds every branch's threads: only those on
/// `branch` and on none are shown, the rest kept apart for the panel's
/// "other branches" group. A review session's own file isn't split so.
pub(crate) struct Comments {
    path: PathBuf,
    /// The local review's file, when it isn't `path`.
    local: Option<PathBuf>,
    /// `path` is a review session's: your comments without a ref in it
    /// are drafts.
    session: bool,
    /// The current branch; `None` on a detached HEAD.
    branch: Option<String>,
    /// New threads go to `local`, not `path`: on the review plain `dffy`
    /// found, where they're the working tree's until posted.
    new_local: bool,
    /// `path`'s comments, then `local`'s drafts.
    pub(super) review: Review,
    /// The ids of the comments in `review` from `local`.
    pub(super) from_local: HashSet<String>,
    /// The threads on other branches, roots first, as the files have them;
    /// not in `review`.
    others: Vec<Comment>,
    /// The ids in `others` from `local`, whose writes go there.
    others_local: HashSet<String>,
    /// What posting each draft does, by id, when that's news: the words
    /// its heading says.
    plans: HashMap<String, Posting>,
    /// Renamed files in the list, by new path: their old path.
    renamed: HashMap<BString, BString>,
    /// Each path's comments, replies included, as indices into `review`.
    by_path: HashMap<BString, Vec<usize>>,
    /// Each comment's index in `review`, by id.
    index: HashMap<String, usize>,
    /// Each thread's replies, in file order, as indices into `review`, by
    /// its first comment's id.
    replies: HashMap<String, Vec<usize>>,
    /// The line comments of `review`, which core places on each file's
    /// diff.
    annotations: AnnotationSet,
    pub(super) placed: HashMap<BString, Placed>,
    /// Lost threads' code is highlighted.
    highlight: bool,
    /// Where each commented path is in the list, when it is.
    pub(super) located: HashMap<BString, usize>,
    /// Commented paths not in the list that the viewer found missing from
    /// the working tree.
    pub(super) gone: HashSet<BString>,
    /// What stat said of `path` and `local` just before the last read.
    stats: Vec<Option<Stat>>,
    /// The stamps of the bytes of `path` and `local` the last read parsed.
    stamps: Vec<Option<Stamp>>,
    /// Changes whenever the threads listed or placed may have: what the
    /// panel's list is kept against.
    pub(super) generation: u64,
    /// The general comments' threads, made when the conversation page or
    /// the panel first shows them after a read.
    conversation: OnceCell<Arc<[Thread]>>,
    /// See [`Comments::drafts_key`].
    drafts_key: u64,
    /// [`Comments::count`] at the generation it was counted at: the status
    /// bar asks every frame.
    counted: Cell<Option<(u64, [usize; 3])>>,
    /// [`Comments::host_pending`] at the generation it was counted at: the
    /// status bar asks every frame.
    pending_counted: Cell<Option<(u64, usize)>>,
    /// [`Comments::tally`] of every path, at the generation it was counted
    /// at: the tree asks for each row it draws, every frame.
    tallied: RefCell<Option<(u64, Tallies)>>,
    /// How many general comments [`Comments::conversation`] shows, for the
    /// tree's row.
    general_len: usize,
}

/// [`Comments::tally`] by path.
type Tallies = HashMap<BString, (usize, Look)>;

impl Comments {
    /// No comments until [`Comments::reload`] reads `path`, and `local`'s
    /// drafts when it's another file. `branch` is the current branch.
    pub(crate) fn new(
        path: PathBuf,
        local: Option<PathBuf>,
        session: bool,
        branch: Option<String>,
    ) -> Self {
        // Compared as the files they name: posting moves drafts from `local`
        // to `path`, and one file under two spellings would wait forever on
        // its own lock. A file not written yet is named by its directory.
        let real = |p: &Path| {
            p.canonicalize()
                .ok()
                .or_else(|| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?)))
        };
        Self {
            local: local.filter(|l| *l != path && real(l).is_none_or(|l| Some(l) != real(&path))),
            path,
            session,
            branch,
            new_local: false,
            review: Review::default(),
            from_local: HashSet::new(),
            others: Vec::new(),
            others_local: HashSet::new(),
            plans: HashMap::new(),
            renamed: HashMap::new(),
            by_path: HashMap::new(),
            index: HashMap::new(),
            replies: HashMap::new(),
            annotations: AnnotationSet::default(),
            placed: HashMap::new(),
            highlight: false,
            located: HashMap::new(),
            gone: HashSet::new(),
            stats: Vec::new(),
            stamps: Vec::new(),
            generation: 0,
            conversation: OnceCell::new(),
            drafts_key: 0,
            counted: Cell::new(None),
            pending_counted: Cell::new(None),
            tallied: RefCell::new(None),
            general_len: 0,
        }
    }

    /// The files read: the comments file, then the local review's.
    pub(crate) fn sources(&self) -> Vec<PathBuf> {
        std::iter::once(&self.path)
            .chain(&self.local)
            .cloned()
            .collect()
    }

    /// Whether `c` is a local draft that isn't placed yet: out of view.
    pub(super) fn hides(&self, c: &Comment) -> bool {
        // Checked per comment as the status bar draws.
        !self.from_local.is_empty()
            && self.from_local.contains(&c.id)
            && (self.placed_thread(c)).is_none_or(|(root, p)| p.hidden.contains(root))
    }

    /// Whether `c` is a local draft whose lines changed or weren't found: in
    /// view, but posting leaves it in the local file, as the review's diff
    /// doesn't have the lines it's about.
    pub(super) fn lost_local(&self, c: &Comment) -> bool {
        !self.from_local.is_empty()
            && self.from_local.contains(&c.id)
            && (self.placed_thread(c)).is_some_and(|(root, p)| p.lost_local.contains(root))
    }

    /// The id of the first comment of `c`'s thread, and where the file that
    /// shows the thread was placed, once it is. A reply names no old path,
    /// so the file is its root's to say.
    fn placed_thread<'a>(&'a self, c: &'a Comment) -> Option<(&'a String, &'a Placed)> {
        let root = match &c.in_reply_to {
            Some(id) => self.find(id)?,
            None => c,
        };
        Some((&root.id, self.placed.get(self.home(root).as_bytes())?))
    }

    pub(crate) fn notice(&self) -> Option<&str> {
        self.review.notice.as_deref()
    }

    /// Takes the file as a review session's, or not. Returns the paths
    /// whose threads changed for it, none when it didn't change.
    pub(crate) fn set_session(&mut self, session: bool) -> Vec<BString> {
        if self.session == session {
            return Vec::new();
        }
        self.session = session;
        self.generation += 1;
        self.conversation = OnceCell::new();
        self.general_len = self.general().count();
        let paths: Vec<BString> = self.by_path.keys().cloned().collect();
        self.remake(&paths);
        paths
    }

    /// Lost threads' code is highlighted from the next threads made.
    pub(crate) fn set_highlight(&mut self, on: bool) {
        self.highlight = on;
    }

    pub(crate) fn highlight(&self) -> bool {
        self.highlight
    }

    /// Where `c` stands, a reply a draft only as [`crate::review::Review::drafts`]
    /// has it.
    fn standing(&self, c: &Comment) -> Standing {
        let root = c.in_reply_to.as_deref().and_then(|r| self.find(r));
        standing(c, root, self.session)
    }

    /// New threads go to the local review's file rather than the
    /// comments file, when there's one.
    pub(crate) fn set_new_local(&mut self, on: bool) {
        self.new_local = on && self.local.is_some();
    }

    /// Whether new threads written now go on the current branch: they go
    /// to the local review's file, which keeps branches apart.
    pub(crate) fn branched(&self) -> bool {
        !self.session || self.new_local
    }

    /// The path whose entry shows the thread with root `root` (see
    /// [`Comments::homes`]); empty for a general comment's.
    pub(crate) fn home_of(&self, root: &str) -> Option<&str> {
        self.find(root).map(|c| self.home(c))
    }

    /// The file the thread with root `root` is in.
    pub(crate) fn file_with(&self, root: &str) -> &Path {
        match &self.local {
            Some(local) if self.from_local.contains(root) || self.others_local.contains(root) => {
                local
            }
            _ => &self.path,
        }
    }

    /// The branch a thread someone else starts now is on, as it goes to
    /// [`Comments::file`]: none in a review session's, which keeps no
    /// branches apart.
    pub(crate) fn others_branch(&self) -> Option<&str> {
        self.branch.as_deref().filter(|_| !self.session)
    }

    /// The file a thread you start now goes in, and the branch it's on.
    pub(crate) fn for_yours(&self) -> (&Path, Option<&str>) {
        let file = match &self.local {
            Some(local) if self.new_local => local,
            _ => &self.path,
        };
        (file, self.branch.as_deref().filter(|_| self.branched()))
    }

    /// The id that the comment which had `id` has now: another once its
    /// thread moved to a review's file. `None` when it's gone.
    pub(crate) fn now_at<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        let all = || self.review.comments.iter().chain(&self.others);
        all()
            .find(|c| c.id == id)
            .or_else(|| all().find(|c| c.moved_from.as_deref() == Some(id)))
            .map(|c| c.id.as_str())
    }

    /// The review's own description, as its host has it.
    pub(crate) fn description(&self) -> Option<&str> {
        self.general()
            .find(|c| c.kind.as_deref() == Some("description"))
            .map(|c| c.text.as_str())
    }

    /// The first comments of the threads for what reviewers found on the
    /// files listed.
    pub(crate) fn findings(&self) -> impl Iterator<Item = &Comment> {
        let firsts = (self.review.comments.iter())
            .filter(|c| c.finding.is_some() && c.in_reply_to.is_none());
        firsts.filter(|c| self.located.contains_key(self.home(c).as_bytes()))
    }

    /// The first comments of the threads on the review's host, on its files,
    /// but for those of a review not submitted yet.
    pub(super) fn hosted(&self) -> impl Iterator<Item = &Comment> {
        self.review.comments.iter().filter(|c| c.starts_on_host())
    }

    /// The comments file.
    pub(crate) fn file(&self) -> &Path {
        &self.path
    }

    /// The local review's file, when it's read beside [`Comments::file`].
    pub(crate) fn local_file(&self) -> Option<&Path> {
        self.local.as_deref()
    }

    /// How many open threads of yours are in view, by the file each is in:
    /// [`Comments::file`], then [`Comments::local_file`]. `dffy comments
    /// prompt --open` gives one file's.
    pub(crate) fn open_threads_of_yours(&self) -> (usize, usize) {
        let threads = self.review.open_threads_of_yours(review::Branches::All);
        let local = (threads.iter())
            .filter(|thread| self.from_local.contains(&thread[0].id))
            .count();
        (threads.len() - local, local)
    }

    /// The first comments of the open threads of yours that
    /// [`Comments::open_threads_of_yours`] counts in [`Comments::file`], or
    /// with `local` in [`Comments::local_file`].
    pub(crate) fn open_roots_of_yours(&self, local: bool) -> Vec<String> {
        let threads = self.review.open_threads_of_yours(review::Branches::All);
        let roots = threads.into_iter().map(|thread| &thread[0].id);
        let of = |root: &&String| self.from_local.contains(*root) == local;
        roots.filter(of).cloned().collect()
    }

    /// Whether `root` starts a thread on another branch.
    pub(crate) fn elsewhere(&self, root: &str) -> bool {
        self.others.iter().any(|c| c.id == root)
    }

    /// `roots` in the order the threads are listed: by file, then line.
    pub(crate) fn in_order(&self, roots: &HashSet<String>) -> Vec<String> {
        review::threads(
            self.review
                .comments
                .iter()
                .filter(|c| roots.contains(&c.id)),
        )
        .into_iter()
        .map(|c| c.id.clone())
        .collect()
    }

    /// Finds the commented paths in the list `files`, after it changed
    /// order or content.
    pub(crate) fn locate<B>(&mut self, files: &[document::Entry<B>]) {
        self.generation += 1;
        self.located.clear();
        self.renamed.clear();
        if self.by_path.is_empty() {
            return;
        }
        for (i, entry) in files.iter().enumerate() {
            self.note_entry(i, entry);
        }
    }

    /// Notes `entry`, just listed at `file`, if it has comments.
    pub(crate) fn locate_one<B>(&mut self, file: usize, entry: &document::Entry<B>) {
        if self.note_entry(file, entry) {
            self.generation += 1;
        }
    }

    /// Notes where `entry` is when it has comments, and a rename's old
    /// path; returns whether it has.
    fn note_entry<B>(&mut self, file: usize, entry: &document::Entry<B>) -> bool {
        let change = entry.change();
        if entry.is_commit() || !self.by_path.contains_key(&change.path) {
            return false;
        }
        self.located.insert(change.path.clone(), file);
        if let Status::Renamed { from, .. } = &change.status {
            self.renamed.insert(change.path.clone(), from.clone());
        }
        true
    }

    /// Whether the thread starting with `root`, indexed under `key`, shows
    /// on that path's entry. An old side's comment shows on its file's
    /// entry when the diff pairs the rename, else on its old path's entry
    /// when the list has one.
    fn homes(&self, root: &Comment, key: &[u8]) -> bool {
        self.home(root).as_bytes() == key
    }

    /// The path whose entry shows the thread starting with `root` (see
    /// [`Comments::homes`]).
    pub(super) fn home<'a>(&self, root: &'a Comment) -> &'a str {
        let Some(old) = root
            .old_path
            .as_deref()
            .filter(|_| matches!(root.range(), Some((review::Side::Old, _))))
        else {
            return &root.path;
        };
        let paired = self.renamed.get(root.path.as_bytes()).map(|f| &f[..]) == Some(old.as_bytes());
        if paired || !self.located.contains_key(old.as_bytes()) {
            &root.path
        } else {
            old
        }
    }

    pub(crate) fn file_of(&self, path: &[u8]) -> Option<usize> {
        self.located.get(path).copied()
    }

    /// Whether the comments on `path`, as they are now, were looked for in its
    /// entry of `files` as that is now.
    pub(crate) fn is_placed<B>(&self, path: &[u8], files: &[document::Entry<B>]) -> bool {
        let entry = self.file_of(path).and_then(|file| files.get(file));
        entry.zip(self.placed.get(path)).is_some_and(|(entry, of)| {
            of.version == entry.version() && self.annotations.is_current(path, of.generation)
        })
    }

    /// Notes whether `path`, a commented file not in the list, was found
    /// missing from the working tree, for the panel to say.
    pub(crate) fn set_gone(&mut self, path: &[u8], gone: bool) {
        let changed = if gone {
            self.gone.insert(path.into())
        } else {
            self.gone.remove(path)
        };
        if changed {
            self.generation += 1;
        }
    }

    /// The files in the list with comments, in list order; not those whose
    /// only comments are local drafts that didn't place.
    pub(crate) fn files(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .located
            .iter()
            .filter(|&(path, _)| self.placed.get(path).is_none_or(|p| !p.threads.is_empty()))
            .map(|(_, &file)| file)
            .collect();
        out.sort_unstable();
        out
    }

    /// Every path with comments, less those whose only comments are local
    /// drafts known not to place.
    pub(crate) fn paths(&self) -> HashSet<BString> {
        self.by_path
            .keys()
            .filter(|&path| {
                !path.is_empty() && self.placed.get(path).is_none_or(|p| !p.threads.is_empty())
            })
            .cloned()
            .collect()
    }

    /// The files whose comments aren't placed on their entry as it is now,
    /// were placed before they changed, or wait for their lost code to be
    /// painted, in list order: each is placed once its diff is in.
    pub(crate) fn pending<B>(&self, files: &[document::Entry<B>]) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .located
            .iter()
            .filter(|&(path, &file)| {
                files.get(file).is_some_and(|e| {
                    self.placed.get(path).is_none_or(|p| {
                        p.version != e.version()
                            || !self.annotations.is_current(path, p.generation)
                            || self.highlight && p.painted.is_none()
                    })
                })
            })
            .map(|(_, &file)| file)
            .collect();
        out.sort_unstable();
        out
    }

    /// The line comments, as the core places them.
    pub(crate) fn annotations(&self) -> &AnnotationSet {
        &self.annotations
    }

    /// What to place on `path`'s diff, when it has comments: its line
    /// comments as annotations, none when it has only file comments.
    pub(crate) fn annotated(&self, path: &[u8]) -> Option<Annotated> {
        if !self.by_path.contains_key(path) {
            return None;
        }
        Some(
            self.annotations
                .on(path)
                .cloned()
                .unwrap_or_else(|| Annotated {
                    generation: self.annotations.generation(),
                    annotations: Arc::new([]),
                }),
        )
    }

    /// Takes where `path`'s comments landed on version `version` of its
    /// entry, and makes its threads. Returns the placements taken, and
    /// whether local drafts came into view or left it, which changes what
    /// posting sends; `None`, taking nothing, when the comments changed
    /// since they were placed.
    pub(crate) fn place(
        &mut self,
        path: &[u8],
        version: u64,
        landed: Landed,
    ) -> Option<(&[Placement], bool)> {
        let Landed {
            generation,
            placements,
            painted,
        } = landed;
        if !self.by_path.contains_key(path) || !self.annotations.is_current(path, generation) {
            return None;
        }
        let before = self.local_in_view(path);
        self.placed.insert(
            path.into(),
            Placed {
                version,
                generation,
                placements,
                painted,
                threads: Arc::new([]),
                hidden: Vec::new(),
                lost_local: Vec::new(),
            },
        );
        self.remake(&[path.into()]);
        let moved = before != self.local_in_view(path);
        if moved {
            self.key_drafts();
        }
        Some((&self.placed.get(path)?.placements, moved))
    }

    /// The roots of the local drafts on `path` in view.
    fn local_in_view(&self, path: &[u8]) -> Vec<String> {
        if self.from_local.is_empty() {
            return Vec::new();
        }
        (self.by_path.get(path).into_iter().flatten())
            .map(|&i| &self.review.comments[i])
            .filter(|c| c.in_reply_to.is_none() && self.from_local.contains(&c.id))
            .filter(|c| !self.hides(c) && !self.lost_local(c))
            .map(|c| c.id.clone())
            .collect()
    }

    /// [`Comments::place`] without a diff to find lines in, on a version of
    /// `path`'s entry whose diff failed or that has no line comments: those
    /// it has are lost. Their code is parsed here, on a diff that failed
    /// only.
    pub(crate) fn place_without_diff(&mut self, path: &[u8], version: u64) {
        let Some(annotated) = self.annotated(path) else {
            return;
        };
        let placements: Vec<Placement> = (annotated.annotations.iter())
            .map(|a| Placement::Lost { id: a.id.clone() })
            .collect();
        // No placement job can paint a file without a diff later.
        let painted = Some(if self.highlight {
            paint_gone(&annotated.annotations, &placements)
        } else {
            HashMap::new()
        });
        let landed = Landed {
            generation: annotated.generation,
            placements,
            painted,
        };
        self.place(path, version, landed);
    }

    /// Makes the threads of each of `paths` placed, from its comments as
    /// they are now and its last placements. A line comment not placed yet
    /// is left out until it is.
    fn remake(&mut self, paths: &[BString]) {
        for path in paths {
            let Some(placed) = self.placed.get(path) else {
                continue;
            };
            let found: HashMap<&str, &Placement> =
                placed.placements.iter().map(|p| (p.id(), p)).collect();
            let mut threads = Vec::new();
            let (mut hidden, mut lost_local) = (Vec::new(), Vec::new());
            let indices = self.by_path.get(path).map_or(&[][..], Vec::as_slice);
            let roots = review::threads(indices.iter().map(|&i| &self.review.comments[i]));
            for comment in roots
                .into_iter()
                .filter(|c| c.in_reply_to.is_none() && self.homes(c, path))
            {
                let local = self.from_local.contains(&comment.id);
                let at = match (comment.range(), found.get(comment.id.as_str())) {
                    (None, _) => At::File,
                    (Some(_), Some(placement)) => {
                        let at = At::of(placement);
                        if local && at.is_gone() {
                            lost_local.push(comment.id.clone());
                        }
                        at
                    }
                    (Some(_), None) if !local => continue,
                    (Some(_), _) => {
                        hidden.push(comment.id.clone());
                        continue;
                    }
                };
                let painted = (placed.painted.as_ref())
                    .and_then(|p| p.get(&comment.id))
                    .filter(|_| self.highlight);
                threads.push(self.thread_of(comment, at, painted));
            }
            if let Some(placed) = self.placed.get_mut(path) {
                placed.threads = threads.into();
                placed.hidden = hidden;
                placed.lost_local = lost_local;
            }
        }
        if !paths.is_empty() {
            self.generation += 1;
        }
    }

    /// The thread whose first comment is `root`, shown `at`. `painted`
    /// colors the code of one whose lines aren't there as they were (see
    /// [`land`]).
    pub(super) fn thread_of(&self, root: &Comment, at: At, painted: Option<&Spans>) -> Thread {
        self.thread_from(root, self.thread(&root.id), at, painted)
    }

    /// The thread of `comments`, `root` first, shown `at`.
    fn thread_from(
        &self,
        root: &Comment,
        comments: Vec<&Comment>,
        at: At,
        painted: Option<&Spans>,
    ) -> Thread {
        let local = self.from_local.contains(&root.id);
        let lost = local && at.is_gone();
        Thread {
            root: root.id.clone(),
            look: self.look(root),
            resolved: root.resolved,
            outdated: root.outdated,
            url: root.url.clone(),
            comments: comments
                .into_iter()
                .map(|c| ThreadComment {
                    id: c.id.clone(),
                    author: c.author.clone(),
                    created: c.created.clone(),
                    text: c.text.clone(),
                    summary: summary(&c.text),
                    suggestion: c.suggestion.clone(),
                    label: c.label.clone().filter(|_| !c.path.is_empty()),
                    standing: self.standing(c),
                    pending: c.pending,
                    posting: self.posting(c, lost),
                    applied: c.applied.is_some(),
                })
                .collect(),
            lines: root
                .anchor
                .as_ref()
                .map(|a| a.lines.clone())
                .unwrap_or_default(),
            snippet: snippet(root, &at, painted),
            local,
            branch: None,
            at,
        }
    }

    /// The threads on other branches, for the comments panel: each with
    /// its branch, on its file.
    pub(super) fn elsewhere_threads(&self) -> Vec<Thread> {
        self.others
            .iter()
            .filter(|c| c.in_reply_to.is_none())
            .map(|root| {
                let comments = std::iter::once(root)
                    .chain(
                        self.others
                            .iter()
                            .filter(|c| c.in_reply_to.as_ref() == Some(&root.id)),
                    )
                    .collect();
                let at = if root.range().is_some() {
                    At::Lost
                } else {
                    At::File
                };
                Thread {
                    branch: root.branch.clone(),
                    ..self.thread_from(root, comments, at, None)
                }
            })
            .collect()
    }

    /// The threads of `path`, once placed.
    pub(crate) fn threads(&self, path: &[u8]) -> Option<Arc<[Thread]>> {
        self.placed.get(path).map(|p| Arc::clone(&p.threads))
    }

    /// The general comments that start a thread, in file order; none
    /// outside a review session, where nothing comes from a host.
    fn general(&self) -> impl Iterator<Item = &Comment> {
        self.by_path
            .get(&b""[..])
            .filter(|_| self.session)
            .into_iter()
            .flatten()
            .map(|&i| &self.review.comments[i])
            .filter(|c| c.in_reply_to.is_none())
    }

    /// How many general comments the conversation page shows, counted
    /// when the comments are read.
    pub(crate) fn conversation_len(&self) -> usize {
        self.general_len
    }

    /// The conversation page's threads, one per general comment: the
    /// review's description first, then the rest by when they were written.
    /// Made on the first call after a read.
    pub(crate) fn conversation(&self) -> Arc<[Thread]> {
        Arc::clone(self.conversation.get_or_init(|| {
            #[cfg(test)]
            CONVERSED.with(|n| n.set(n.get() + 1));
            let mut roots: Vec<&Comment> = self.general().collect();
            // Stable: comments of one time, or none, keep the file's order.
            roots.sort_by_key(|c| {
                (
                    c.kind.as_deref() != Some("description"),
                    epoch(&c.created).unwrap_or(u64::MAX),
                )
            });
            roots
                .into_iter()
                .map(|c| {
                    let at = At::Conversation {
                        kind: c.kind.clone(),
                        label: c.label.clone(),
                    };
                    self.thread_of(c, at, None)
                })
                .collect()
        }))
    }

    /// How many comments `path` has, and how the most pressing thread
    /// among them looks.
    pub(crate) fn tally(&self, path: &[u8]) -> Option<(usize, Look)> {
        let mut tallied = self.tallied.borrow_mut();
        if tallied
            .as_ref()
            .is_none_or(|(generation, _)| *generation != self.generation)
        {
            let mut all = HashMap::new();
            for (path, comments) in &self.by_path {
                let mut shown = 0;
                let mut look = None;
                for c in comments.iter().map(|&i| &self.review.comments[i]) {
                    if self.hides(c) {
                        continue;
                    }
                    shown += 1;
                    if c.in_reply_to.is_none() {
                        look = look.max(Some(self.look(c)));
                    }
                }
                if shown > 0 {
                    all.insert(path.clone(), (shown, look.unwrap_or(Look::Open)));
                }
            }
            *tallied = Some((self.generation, all));
        }
        tallied.as_ref()?.1.get(path).copied()
    }

    /// Threads in the file shown and the local drafts in view, and the
    /// drafts among their comments. General comments aren't threads.
    pub(crate) fn counts(&self) -> (usize, usize) {
        let [threads, drafts, _] = self.count();
        (threads, drafts)
    }

    /// Changes whenever the threads listed or placed may have, so that what's
    /// made of them is made again only then.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether posting has drafts to send.
    pub(crate) fn any_goes(&self) -> bool {
        self.count()[2] > 0
    }

    /// [`Comments::counts`], then how many of the drafts posting sends.
    fn count(&self) -> [usize; 3] {
        if let Some((generation, counts)) = self.counted.get()
            && generation == self.generation
        {
            return counts;
        }
        let counts = [
            (self.review.comments.iter())
                .filter(|c| !self.hides(c))
                .filter(|c| c.in_reply_to.is_none() && !c.path.is_empty())
                .count(),
            self.drafts_shown().count(),
            self.drafts().count(),
        ];
        self.counted.set(Some((self.generation, counts)));
        counts
    }

    fn look(&self, root: &Comment) -> Look {
        if root.resolved {
            return Look::Resolved;
        }
        if std::iter::once(root)
            .chain(self.replies_of(root))
            .any(|c| self.standing(c) == Standing::Draft)
        {
            Look::Draft
        } else {
            Look::Open
        }
    }

    /// The replies in the thread whose first comment is `root`, in file
    /// order: on its path, as a file whose ids repeat may have another
    /// thread's under the same id.
    fn replies_of<'a>(&'a self, root: &'a Comment) -> impl Iterator<Item = &'a Comment> {
        (self.replies.get(&root.id).into_iter().flatten())
            .map(|&i| &self.review.comments[i])
            .filter(|c| c.path == root.path)
    }

    fn find(&self, id: &str) -> Option<&Comment> {
        self.index.get(id).map(|&i| &self.review.comments[i])
    }

    /// What clearing the resolved threads shown removes: a thread with
    /// nothing on the host goes whole; from one on the host, only its
    /// comments not posted, as the host would bring the rest back on the
    /// next update. General comments, threads on other branches and local
    /// drafts out of view stay.
    pub(crate) fn clear_resolved(&self) -> Cleared {
        let mut cleared = Cleared::default();
        let roots = (self.review.comments.iter())
            .filter(|c| c.in_reply_to.is_none() && !c.path.is_empty() && c.resolved)
            .filter(|c| !self.hides(c));
        for root in roots {
            let thread = self.thread(&root.id);
            let gone = if thread.iter().all(|c| c.reference.is_none()) {
                cleared.threads += 1;
                vec![root]
            } else {
                cleared.kept += 1;
                // Replies only: a root the host deleted under posted
                // replies, without its ref, takes them with it.
                let unposted: Vec<&Comment> = (thread.into_iter())
                    .filter(|c| c.reference.is_none() && c.in_reply_to.is_some())
                    .collect();
                cleared.comments += unposted.len();
                unposted
            };
            for c in gone {
                let batch = usize::from(self.from_local.contains(&c.id));
                cleared.ops[batch].push(review::Op::Rm(review::Target::Id(c.id.clone())));
            }
        }
        cleared
    }

    pub(crate) fn thread_root(&self, id: &str) -> Option<String> {
        self.find(id)
            .map(|c| c.in_reply_to.clone().unwrap_or_else(|| id.to_owned()))
    }

    /// The thread whose root is `root`, root first, replies in file order;
    /// empty when it's gone.
    pub(crate) fn thread(&self, root: &str) -> Vec<&Comment> {
        let Some(first) = self.find(root) else {
            return Vec::new();
        };
        std::iter::once(first)
            .chain(self.replies_of(first))
            .collect()
    }
}

/// What [`Comments::clear_resolved`] removes.
#[derive(Debug, Default)]
pub(crate) struct Cleared {
    /// Threads that go whole.
    pub threads: usize,
    /// Comments not posted that go from threads on the host.
    pub comments: usize,
    /// Resolved threads on the host, which stay.
    pub kept: usize,
    /// The removals, by the file they're in: the comments file's, then the
    /// local review's, each to apply as one write.
    pub ops: [Vec<review::Op>; 2],
}

/// The source the comments' annotations name, in the core and in
/// `--json`'s and MCP's `annotations`.
pub(crate) const SOURCE: &str = "comments";

/// `c` as core places it, when it's on lines.
fn annotation(c: &Comment) -> Option<Annotation> {
    let (side, lines) = c.range()?;
    Some(Annotation {
        id: c.id.clone(),
        source: SOURCE,
        path: c.path.as_bytes().into(),
        old_path: c.old_path.as_deref().map(|p| p.as_bytes().into()),
        side: match side {
            review::Side::Old => Side::Old,
            review::Side::New => Side::New,
        },
        lines,
        anchor: c.anchor.clone(),
    })
}

/// The line diff of a loaded file, the source of a rendered view: what
/// comments are anchored in.
pub(crate) fn line_diff(file: &File) -> &Arc<FileDiff> {
    file.rendered().map_or_else(|| file.diff(), |r| r.source())
}

/// The definitions of each side of [`line_diff`] found already, for the
/// scope line. A rendered view's are of what it draws, not of its source.
pub(crate) fn line_scopes(file: &File) -> [Option<&Scopes>; 2] {
    (file.rendered().is_none())
        .then(|| file.syntax()?.get()?.scopes())
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    static CONVERSED: Cell<usize> = const { Cell::new(0) };
}

/// Times the conversation's threads were made on this thread, to tell that
/// they aren't until something shows them.
#[cfg(test)]
pub(crate) fn conversed_count() -> usize {
    CONVERSED.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use dffy_core::diff::{Options, Text, hunks};
    use dffy_core::git::FileChange;

    use super::snippet::painted_count;
    use super::*;

    pub(super) fn text(s: &str) -> Text {
        Text::new(s.as_bytes().to_vec())
    }

    /// Two spellings of one file are one source, so posting never moves
    /// drafts from the file into itself, whose second lock never comes.
    #[test]
    fn the_local_review_is_dropped_when_it_is_the_comments_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let real = dir.path().join("real");
        std::fs::create_dir(&real).expect("mkdir");
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&real, &alias).expect("symlink");
        let path = real.join("comments.json");
        let sources =
            |local: PathBuf| Comments::new(path.clone(), Some(local), true, None).sources();
        let alone = std::slice::from_ref(&path);
        assert_eq!(
            sources(alias.join("comments.json")),
            alone,
            "not written yet"
        );
        std::fs::write(&path, "").expect("write");
        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&path, &link).expect("symlink");
        assert_eq!(sources(link), alone);
        let other = real.join("other.json");
        assert_eq!(sources(other.clone()), [path.clone(), other]);
    }

    /// On a review session's diff, a thread places on the lines its anchor
    /// finds, a draft in it makes it a draft, and one whose lines are gone
    /// shows where it was with its code; so does a local draft that finds
    /// no line, counted but left out of what posting sends.
    #[test]
    fn threads_place_by_their_anchors_and_merge_the_local_drafts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (path, local) = (dir.path().join("7.json"), dir.path().join("local.json"));
        let anchored = |id: &str, line: usize, text: &str, rest: &str| {
            format!(
                r#"{{"id":"{id}","path":"a.rs","side":"new","start":{{"old":null,"new":{line}}},"end":{{"old":null,"new":{line}}},"text":"x","created":"2026-11-17T10:00:00Z","anchor":{{"before":[],"lines":["{text}"],"after":[]}}{rest}}}"#
            )
        };
        let file =
            |comments: &[String]| format!(r#"{{"version":1,"comments":[{}]}}"#, comments.join(","));
        std::fs::write(
            &path,
            file(&[
                anchored("p1", 2, "two", r#","author":"ana","ref":"h:1""#),
                r#"{"id":"r1","path":"a.rs","text":"Yes","author":"","created":"2026-11-17T11:00:00Z","in_reply_to":"p1"}"#.to_owned(),
                anchored("p2", 8, "gone", r#","author":"bo","ref":"h:2""#),
            ]),
        )
        .expect("write");
        std::fs::write(
            &local,
            file(&[
                anchored("l1", 3, "three", r#","author":"""#),
                anchored("l2", 3, "nowhere", r#","author":"""#),
            ]),
        )
        .expect("write");
        let mut comments = Comments::new(path, Some(local), true, None);
        assert_eq!(comments.reload(), Ok(Some(vec![BString::from("a.rs")])));
        let annotated = comments.annotated(b"a.rs").expect("commented");
        let landed = land(&annotated, &new_file("one\ntwo\nthree\n"), false);
        assert!(comments.place(b"a.rs", 1, landed).is_some(), "current");
        let threads = comments.threads(b"a.rs").expect("placed");
        let at = |t: &Thread| (t.root.clone(), t.at.clone(), t.look, t.local);
        let line = |lines| At::Line {
            side: Side::New,
            lines,
        };
        assert_eq!(
            threads.iter().map(at).collect::<Vec<_>>(),
            [
                ("p1".to_owned(), line(1..2), Look::Draft, false),
                ("l1".to_owned(), line(2..3), Look::Draft, true),
                ("l2".to_owned(), At::Lost, Look::Draft, true),
                ("p2".to_owned(), At::Lost, Look::Open, false),
            ]
        );
        assert_eq!(
            threads[0]
                .comments
                .iter()
                .map(|n| n.standing)
                .collect::<Vec<_>>(),
            [Standing::Posted, Standing::Draft]
        );
        let snippet = threads[3].snippet.as_ref().expect("its code");
        assert_eq!(snippet.heading, "line 8 not found");
        assert_eq!(comments.counts(), (4, 3));
        assert_eq!(comments.local_drafts(), 1, "l2 has no lines to post on");
    }

    /// A lost thread's code is highlighted where it's placed, off the
    /// thread that makes its threads: making them again parses nothing.
    #[test]
    fn lost_code_is_highlighted_where_it_is_placed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("comments.json");
        std::fs::write(
            &path,
            r#"{"version":1,"comments":[{"id":"g","path":"a.rs","side":"new","start":{"old":null,"new":9},"end":{"old":null,"new":9},"text":"x","created":"2026-11-17T10:00:00Z","anchor":{"before":[],"lines":["fn gone() {}"],"after":[]}}]}"#,
        )
        .expect("write");
        let mut comments = Comments::new(path, None, false, None);
        comments.set_highlight(true);
        comments.reload().expect("read");
        let annotated = comments.annotated(b"a.rs").expect("commented");
        let landed = std::thread::spawn(move || land(&annotated, &new_file("one\n"), true))
            .join()
            .expect("placed");
        let before = painted_count();
        assert!(comments.place(b"a.rs", 1, landed).is_some());
        let threads = comments.threads(b"a.rs").expect("placed");
        let code = &threads[0].snippet.as_ref().expect("its code").rows[0];
        assert!(code.pieces.iter().any(|(s, _)| s.is_some()), "{code:?}");
        assert_eq!(painted_count(), before);
    }

    /// A branch draft whose lines a fix rewrote shows on what took their
    /// place, with the code it was written on, and counts, but isn't posted
    /// there: the record of a range picked across both sides, with a reply,
    /// as the viewer and MCP wrote them.
    #[test]
    fn a_branch_draft_whose_lines_changed_shows_there_and_stays() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (path, local) = (dir.path().join("7.json"), dir.path().join("local.json"));
        let branch = "amalucelli/eng-8180-lookup-for-groups-for-google-calendar";
        std::fs::write(&path, r#"{"version":1,"comments":[]}"#).expect("write");
        let draft = r#"{"id":"4d9ab2cd9bd04fab","path":"pkg/go/domains/integrations/google/verify.go","side":"new","start":{"old":null,"new":225},"end":{"old":226,"new":229},"text":"this should be used sqldb here too","author":"","resolved":false,"anchor":{"before":["\t}","\tupd.Set(sqldb.NewField(\"scope_gap_at\", svc.clock.Now()))"],"lines":["\tupd.SetExpr(","\t\t\"scope_gap_scopes\",","\t\t\"ARRAY(SELECT DISTINCT unnest(COALESCE(scope_gap_scopes, '{}'::text[]) || ?::text[]) ORDER BY 1)\",","\t\tpq.Array(scopes),","\t)"],"after":["\tif _, err := tx.ExecContext(ctx, upd.Stmt(), upd.Args()...); err != nil {","\t\treturn svc.wrapWrite(err, \"google_integration.record_scope_gap.exec\")"]},"distance":0,"branch":"amalucelli/eng-8180-lookup-for-groups-for-google-calendar"}"#;
        let reply = r#"{"id":"5e1","path":"pkg/go/domains/integrations/google/verify.go","text":"Done. No raw SQL now.","author":"dffy mcp","created":"2026-11-24T10:00:00Z","in_reply_to":"4d9ab2cd9bd04fab"}"#;
        std::fs::write(
            &local,
            format!(r#"{{"version":1,"comments":[{draft},{reply}]}}"#),
        )
        .expect("write");
        let file = "pkg/go/domains/integrations/google/verify.go";
        let mut comments = Comments::new(path, Some(local), true, Some(branch.to_owned()));
        comments.reload().expect("read");
        // The code as the fix left it: the commented block is now a locked
        // read and a plain field.
        let mut code = "// pad\n".repeat(220);
        code.push_str(
            "\t}\n\tupd.Set(sqldb.NewField(\"scope_gap_at\", svc.clock.Now()))\n\
             \tupd.Set(sqldb.NewField(\"scope_gap_scopes\", pq.Array(merged)))\n\
             \tif _, err := tx.ExecContext(ctx, upd.Stmt(), upd.Args()...); err != nil {\n\
             \t\treturn svc.wrapWrite(err, \"google_integration.record_scope_gap.exec\")\n\t}\n",
        );
        let mut diff = new_file(&code);
        diff.change.path = file.into();
        let annotated = comments.annotated(file.as_bytes()).expect("commented");
        let landed = land(&annotated, &diff, false);
        assert!(
            comments.place(file.as_bytes(), 1, landed).is_some(),
            "current"
        );
        let threads = comments.threads(file.as_bytes()).expect("placed");
        let shown: Vec<_> = threads.iter().map(|t| (t.root.as_str(), &t.at)).collect();
        let at = At::Changed {
            side: Side::New,
            lines: 222..223,
            since: Since::Edited,
        };
        assert_eq!(shown, [("4d9ab2cd9bd04fab", &at)]);
        let snippet = threads[0].snippet.as_ref().expect("its code");
        assert_eq!(snippet.heading, "lines 225–229 changed since then");
        assert_eq!(snippet.rows.len(), 5, "without the context the diff has");
        let posting = threads[0].comments[0].posting.as_ref();
        assert_eq!(
            posting.map(|p| p.words.as_str()),
            Some("stays on the branch: its lines aren't here")
        );
        assert_eq!(threads[0].comments.len(), 2, "with its reply");
        assert_eq!(comments.counts().0, 1, "counted");
        let tally = comments.tally(file.as_bytes()).map(|(n, _)| n);
        assert_eq!(tally, Some(2), "the tree counts it");
        assert_eq!(comments.local_drafts(), 0, "no lines here to post it on");
    }

    /// A branch draft on a renamed file's old side, in a diff listing the
    /// rename as a deletion and an addition, is the old path's: out of view
    /// until that file is placed, and kept from posting, its replies too,
    /// when its lines aren't there.
    #[test]
    fn a_lost_branch_draft_on_a_renames_old_side_stays_local() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (path, local) = (dir.path().join("7.json"), dir.path().join("local.json"));
        std::fs::write(&path, r#"{"version":1,"comments":[]}"#).expect("write");
        let draft = |id: &str, line: usize, text: &str| {
            format!(
                r#"{{"id":"{id}","path":"new.rs","old_path":"old.rs","side":"old","start":{{"old":{line},"new":null}},"end":{{"old":{line},"new":null}},"text":"x","author":"","created":"2026-11-17T10:00:00Z","anchor":{{"before":[],"lines":["{text}"],"after":[]}}}}"#
            )
        };
        let reply = r#"{"id":"r","path":"new.rs","text":"y","author":"","created":"2026-11-17T10:00:00Z","in_reply_to":"lost"}"#;
        let drafts = [
            draft("here", 1, "one"),
            draft("lost", 2, "gone"),
            reply.to_owned(),
        ];
        let json = format!(r#"{{"version":1,"comments":[{}]}}"#, drafts.join(","));
        std::fs::write(&local, json).expect("write");
        let mut comments = Comments::new(path, Some(local), true, None);
        comments.reload().expect("read");
        let file = |path: &str, status: Status, old: &str, new: &str| {
            let (old, new) = (text(old), text(new));
            FileDiff {
                change: FileChange {
                    path: path.into(),
                    status,
                    old: None,
                    new: None,
                    staging: None,
                },
                hunks: hunks(&old, &new, &Options::default()),
                old,
                new,
                binary: false,
                too_large: false,
                note: None,
            }
        };
        let files = [
            file("new.rs", Status::Added, "", "one\ntwo\n"),
            file("old.rs", Status::Deleted, "one\ntwo\n", ""),
        ];
        let mut doc = document::Document::<()>::default();
        for diff in &files {
            doc.push(diff.change.clone(), document::Source::Repo);
        }
        comments.locate(doc.files());
        let place = |comments: &mut Comments, diff: &FileDiff| {
            let path = diff.change.path.as_slice();
            let landed = land(&comments.annotated(path).expect("commented"), diff, false);
            assert!(comments.place(path, 1, landed).is_some(), "current");
        };
        let sent = |comments: &Comments| -> Vec<String> {
            comments.drafts().map(|(id, ..)| id.to_owned()).collect()
        };
        place(&mut comments, &files[0]);
        assert_eq!(comments.counts(), (0, 0), "old.rs isn't placed yet");
        assert_eq!(sent(&comments), [""; 0]);

        place(&mut comments, &files[1]);
        let threads = comments.threads(b"old.rs").expect("placed");
        let shown: Vec<_> = (threads.iter())
            .map(|t| (t.root.as_str(), t.at == At::Lost))
            .collect();
        assert_eq!(shown, [("here", false), ("lost", true)]);
        let says = |t: &Thread| -> Vec<Option<(bool, String)>> {
            (t.comments.iter())
                .map(|c| c.posting.clone().map(|p| (p.warn, p.words)))
                .collect()
        };
        let lost = Some((
            true,
            "stays on the branch: its lines aren't here".to_owned(),
        ));
        assert_eq!(says(&threads[0]), [None]);
        assert_eq!(says(&threads[1]), [lost.clone(), lost]);
        assert_eq!(comments.counts(), (2, 3));
        assert_eq!(sent(&comments), ["here"]);
        assert_eq!(comments.local_drafts(), 1);
        assert_eq!(comments.local_roots(), ["here"]);
        assert_eq!(comments.local_in_view(b"old.rs"), ["here"]);
    }

    /// `a.rs`, added with `new`.
    fn new_file(new: &str) -> FileDiff {
        let (old, new) = (text(""), text(new));
        FileDiff {
            change: FileChange {
                path: "a.rs".into(),
                status: Status::Added,
                old: None,
                new: None,
                staging: None,
            },
            hunks: hunks(&old, &new, &Options::default()),
            old,
            new,
            binary: false,
            too_large: false,
            note: None,
        }
    }

    /// A comment's text changing makes its threads again at once, from
    /// where they were placed; a new comment on lines shows once it's
    /// placed, and placements made before it came are refused.
    #[test]
    fn threads_are_made_again_at_once_and_new_lines_wait_for_their_placement() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("comments.json");
        let comment = |id: &str, line: usize, anchored: &str, text: &str| {
            format!(
                r#"{{"id":"{id}","path":"a.rs","side":"new","start":{{"old":null,"new":{line}}},"end":{{"old":null,"new":{line}}},"text":"{text}","created":"2026-11-17T10:00:00Z","anchor":{{"before":[],"lines":["{anchored}"],"after":[]}}}}"#
            )
        };
        let write = |comments: &[String]| {
            let json = format!(r#"{{"version":1,"comments":[{}]}}"#, comments.join(","));
            std::fs::write(&path, json).expect("write");
        };
        let diff = new_file("one\ntwo\nthree\n");
        let shown = |comments: &Comments| -> Vec<(String, String)> {
            let threads = comments.threads(b"a.rs").expect("placed");
            (threads.iter())
                .map(|t| (t.root.clone(), t.comments[0].text.clone()))
                .collect()
        };
        write(&[comment("a", 2, "two", "First")]);
        let mut comments = Comments::new(path.clone(), None, false, None);
        comments.reload().expect("read");
        let first = comments.annotated(b"a.rs").expect("commented");
        let landed = land(&first, &diff, false);
        assert!(comments.place(b"a.rs", 1, landed.clone()).is_some());

        write(&[comment("a", 2, "two", "Edited")]);
        comments.reload().expect("read");
        assert_eq!(shown(&comments), [("a".to_owned(), "Edited".to_owned())]);
        let same = comments.annotated(b"a.rs").expect("commented");
        assert_eq!(same.generation, first.generation, "the lines didn't move");

        write(&[
            comment("a", 2, "two", "Edited"),
            comment("b", 3, "three", "New"),
        ]);
        comments.reload().expect("read");
        assert_eq!(shown(&comments), [("a".to_owned(), "Edited".to_owned())]);
        assert!(
            comments.place(b"a.rs", 1, landed).is_none(),
            "placed before b came"
        );
        let now = comments.annotated(b"a.rs").expect("commented");
        assert!(
            comments
                .place(b"a.rs", 1, land(&now, &diff, false))
                .is_some()
        );
        assert_eq!(
            shown(&comments),
            [
                ("a".to_owned(), "Edited".to_owned()),
                ("b".to_owned(), "New".to_owned())
            ]
        );
    }
}
