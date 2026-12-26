//! The viewer's state and what each event does to it. Nothing here touches
//! the terminal, threads or processes: the loop in [`super::run`] owns
//! those and carries out the [`Action`]s returned here.
//!
//! Keys go to one of two panes, the diff or the left panel; `tab` switches.
//! The left panel shows the file tree, or after `i` the comment threads.
//! On wide terminals it's beside the diff, on narrow ones (phones
//! included) an overlay over it that closes once a file is picked.
//! Every action has a key that needs neither ctrl nor a symbol, since
//! phone keyboards put symbols a layer away; mouse clicks and taps are
//! shortcuts only. Keys map to actions through the config's bindings.
//!
//! While lines are selected (`v`), moving moves the selection's end
//! instead of the view, `s` picks the side copied, and any other action
//! ends the selection first.

mod all_files;
mod checkpoint;
mod checks;
mod command_panel;
mod conflict;
mod control;
mod deciding;
mod draw;
mod explain;
mod groups;
mod jumps;
mod lens;
mod listeners;
mod marks;
mod mouse;
mod opening;
mod outline;
mod overview;
mod peek;
mod press;
mod review;
mod rounds;
mod search;
mod skim;
mod staging;
mod threads;
mod walk;

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::ops::{ControlFlow, Range};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dffy_core::annotation::Anchor;
use dffy_core::bstr::BString;
use dffy_core::conflict::Choices;
use dffy_core::diff::Whitespace;
use dffy_core::document::{File, Missing, Needle, Pos, Render, Side, Source, State};
use dffy_core::git::{
    Checkpoint, Edit, EditPlan, FileChange, FileDiff, Picked, Revisions, Snapshot, Status, Update,
};
use dffy_core::highlight::Language;
use dffy_core::watch::Notice;

pub(crate) use deciding::{Errand, Found as FoundAsked, Relation, Wrote, new_commits, relation};
pub(crate) use groups::{Kept, RunWork, Then};
pub(crate) use listeners::{HandTo, Listening};
pub(crate) use marks::{Done as MarkKept, Known};
pub(crate) use opening::Found;
use press::{Again, Pressed, Presses};
pub(crate) use rounds::{Since, rounds, since};

use super::chrome::{self};
use super::commands::Commands;
use super::comments::{self, Panel, Writes};
use super::help::Help;
use super::menu::Menu;
use super::overview::page::board::{self, walk::Walk};
use super::picker::{Paths, Pick, Picker};
use super::piped;
use super::tree::{self, Item, Tree};
use super::view::{Doc, Hit};
use super::worker::{Counted, Done, Job, PlaceJob, RenderJob};
use super::{Event, view};
use crate::config::{
    self, Background, Config, Context, DefaultDiff, Indicators, ModifiedLines, StatusBar, TreeMode,
    View,
};
use crate::control::viewer::Reply;
use crate::daemon::client;
use crate::keys::{Action as Act, Keys};
use crate::plugin::agent::{Cwd, Place as AgentPlace, Request as AgentRequest, Said as AgentSaid};
use crate::plugin::review::Naming;
use crate::plugin::{self, Program, Renderers};
use crate::print;
use crate::render::{Layout, escape, thousands};
use crate::review::Purpose;
use crate::review::ask::Asking;
use crate::review::groups::Grouping;
use crate::review::groups::request::Diff as ToRead;
use crate::review::model::compose::Compose;
use crate::review::model::{self, Comments, Hint, Part};
use crate::review::prompt;
use crate::review::session::{self, Reviewing};
use crate::term::{self, Input, Key, Mods, Screen};
use crate::theme::{self, Theme};

/// Diffs kept in memory besides the ones on screen.
const CACHE_BYTES: usize = 256 << 20;
/// Files diffed ahead of the last one on screen and behind the first.
const PREFETCH_AHEAD: usize = 4;
const PREFETCH_BEHIND: usize = 1;
const MESSAGE_TIME: Duration = Duration::from_secs(3);
const TIP_TIME: Duration = Duration::from_secs(8);
/// Choices are written to the state file once they've settled this long.
const REMEMBER_DELAY: Duration = Duration::from_millis(500);
const WHEEL_ROWS: isize = 3;
/// Said to a git operation asked for while another runs.
const STILL_EDITING: &str = "still applying; wait";
/// Said when folded lines stop a selection.
const AT_FOLD: &str = "the selection ends at folded lines";

/// Why a piped diff has no file view.
const NO_FILE_VIEW: &str = "a piped diff has only its hunks; file view needs whole files";
/// Said to a write to the comments while a post runs.
const POSTING: &str = "posting; edit once it's done";
/// Terminals at least this wide show the tree as a panel beside the diff,
/// shown from the start; narrower ones show it over the diff when asked.
const SIDE_TREE_WIDTH: usize = 100;
/// How long after the background query a light reply still switches tints.
const BACKGROUND_REPLY: Duration = Duration::from_millis(200);
/// Columns one horizontal scroll moves the code.
const SCROLL_COLUMNS: usize = 8;
/// Columns one `+` or `-` widens or narrows the tree by, and the narrowest
/// tree and diff they leave.
const TREE_STEP: usize = 4;
const MIN_TREE: usize = 20;
const MIN_DIFF: usize = 40;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Quit,
    /// Open the working tree's file at a repository-relative path, at a
    /// line, in the editor; once it exits cleanly, tell
    /// [`App::edited`].
    Edit {
        path: BString,
        line: usize,
    },
    /// Find where `path` is at snapshot `at`, the diff's `side`, and hand
    /// it to [`App::other_found`].
    OpenOther {
        path: BString,
        at: Snapshot,
        side: Side,
    },
    /// Start or stop watching.
    Watch(bool),
    /// Put `text` on the clipboard, then say `note`.
    Copy {
        text: Vec<u8>,
        note: String,
    },
    /// Put where this repository-relative path is on disk on the
    /// clipboard, from the filesystem's root.
    CopyFullPath(BString),
    /// Turn the terminal's mouse reports on or off.
    Mouse(bool),
    /// Diff again with these settings: the files were marked stale.
    Rediff {
        highlight: bool,
        whitespace: Whitespace,
    },
    /// Write a comment in the editor, starting from this text; the text
    /// written goes back through [`App::composed`].
    Compose(String),
    /// Have the user edit this, what they asked for, in the editor; what
    /// they make of it goes back through [`App::asked_edited`].
    EditAsked(String),
    /// Open this http(s) link with the platform's opener.
    Browse(String),
    /// Open a tab in the user's terminal at the working tree's root; what
    /// came of it arrives as [`Event::Terminal`].
    OpenTerminal,
    /// Take a checkpoint of the working tree; it arrives as
    /// [`Event::Checkpointed`].
    TakeCheckpoint,
    /// Ask the review plugin `request`; what it says comes back as
    /// [`Event::Review`] under `id`. A `prepare`, `pull` or `post` cancels
    /// the one before it.
    Review {
        id: u64,
        request: plugin::review::Request,
    },
    /// List `revisions` from now on, when given, reading `comments` when
    /// it's another file. `moved` is the review's head before and after, to
    /// count commits.
    Retarget {
        revisions: Option<Revisions>,
        comments: Option<PathBuf>,
        moved: Option<(String, String)>,
    },
    /// Stage or unstage `picked` lines of `diff`, as shown; what came of it
    /// arrives as [`Event::Edited`].
    EditLines {
        diff: Arc<FileDiff>,
        picked: Picked,
        edit: Edit,
    },
    /// Have the index as it was before lines of the file at `path` were
    /// staged or unstaged that were only likely meant, as `edit` does; what
    /// came of it arrives as [`Event::Edited`].
    TakeBack {
        path: BString,
        edit: Edit,
    },
    /// Discard what the question named; what came of it arrives as
    /// [`Event::Edited`].
    Discard(Box<EditPlan>),
    /// Work out what discarding `picked` lines of `diff` takes, for the
    /// question before it; that arrives as [`Event::Planned`].
    PlanDiscard {
        diff: Arc<FileDiff>,
        picked: Picked,
    },
    /// Write what `choices` resolve the conflicted working-tree file
    /// `path` to; what came of it arrives as [`Event::Resolved`].
    WriteResolution {
        path: BString,
        choices: Arc<Choices>,
    },
    /// `git add` the working-tree file `path`, marking its conflict
    /// resolved; what came of it arrives as [`Event::Edited`].
    GitAdd(BString),
    /// Put a thread's suggestion in place of its lines in the working tree;
    /// what came of it arrives as [`Event::Edited`].
    ApplySuggestion(Box<Suggestion>),
}

/// A suggestion to apply, as [`dffy_core::annotation::apply_suggestion`]
/// takes it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Suggestion {
    /// The diff shown of the file the thread is on.
    pub diff: Arc<FileDiff>,
    /// The first of the thread's lines on the diff's new side, 0-based.
    pub at: usize,
    pub anchor: Anchor,
    /// The lines that go in their place; none deletes them.
    pub lines: Vec<String>,
    /// The review checked out: HEAD must be its head.
    pub checkout: Option<Checkout>,
    /// The thread's first comment, and the comment the suggestion is of.
    pub thread: String,
    pub comment: String,
}

/// What a key does when it's pressed again, until another input comes.
#[derive(Default)]
struct Armed {
    /// `n`, at the end of a page.
    ending: Option<lens::Ending>,
    /// `d` on the focused thread.
    deleting: Option<Again>,
    /// `A`, `U` or `D`, once what was folded of what it takes shows.
    unfolded: Option<staging::Unfolded>,
    /// `U`, or `A`, once the other staged or unstaged what was only likely
    /// meant, with the file it was of.
    back: Option<(Edit, BString)>,
}

impl Armed {
    fn deadline(&self) -> Option<Instant> {
        let all = [
            self.ending.as_ref().map(|of| &of.again),
            self.deleting.as_ref(),
            self.unfolded.as_ref().map(|of| &of.again),
        ];
        all.into_iter().flatten().find_map(Again::deadline)
    }
}

/// What `y` to a question in the status bar does.
enum Confirmed {
    /// The loop runs it.
    Run(Action),
    /// Delete what clearing the resolved threads found when it asked.
    Clear(model::Cleared),
    /// Send the open threads, `count` of them when it asked, to `to`.
    Send { to: To, count: usize },
    /// Have an agent read the change.
    Read(groups::Asked),
    /// Ask a session to explain its change.
    Explain(explain::Session),
    /// Have all that's left to decide fixed, each by its id and what it
    /// said.
    FixAll(Vec<(String, String)>),
}

impl Confirmed {
    /// The key that does it.
    fn yes(&self) -> Key {
        match self {
            Self::Send { .. } | Self::Read(_) | Self::Explain(_) | Self::FixAll(_) => Key::Enter,
            Self::Run(_) | Self::Clear(_) => Key::Char('y'),
        }
    }
}

/// A suggestion being applied: what's said of it once it is, and the
/// control API's request waiting on it.
struct Applying {
    thread: String,
    comment: String,
    path: String,
    lines: usize,
    /// The lines going out, kept on the comment so they can come back;
    /// `None` when the suggestion is being taken back.
    replaced: Option<Vec<String>>,
    reply: Option<Reply>,
}

/// A review session's head, which HEAD must be to change the working tree
/// for it: its changes are there only once it's checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checkout {
    /// What the review is called, as `PR #7`.
    pub label: String,
    pub head: String,
    /// The review plugin's command that checks it out, to show.
    pub command: Option<String>,
}

/// What's handed to the user's own coding agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Handed {
    /// The thread with this first comment.
    Thread(String),
    /// The threads with these first comments, of one comments file.
    Threads(Vec<String>),
    /// Every open thread of yours in one comments file, by its first
    /// comment; `left` more of yours are in the other one the viewer reads.
    Open { roots: Vec<String>, left: usize },
    /// A check of the change, in these words.
    Check(String),
}

impl Handed {
    /// The first comments of the threads it is.
    pub(crate) fn roots(&self) -> Vec<String> {
        match self {
            Self::Thread(root) => vec![root.clone()],
            Self::Threads(roots) | Self::Open { roots, .. } => roots.clone(),
            Self::Check(_) => Vec::new(),
        }
    }
}

/// Whom the threads of a hand-over reached, and which, by their first
/// comments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reached {
    /// A session's or an agent's name.
    pub to: String,
    pub roots: Vec<String>,
}

/// Threads handed to the user's own coding agent: a session of it that
/// listens, else one the loop starts interactively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Handoff {
    pub what: Handed,
    /// The comments file it's in.
    pub file: PathBuf,
    pub checkout: Option<Checkout>,
    pub to: To,
    /// Its checkpoint is taken.
    pub checkpointed: bool,
}

impl Handoff {
    /// It, for `session` alone.
    fn to(self, session: &Listening) -> Self {
        Self {
            to: To::Session {
                number: session.number,
                name: session.name.clone(),
            },
            ..self
        }
    }
}

/// Whom threads are handed to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum To {
    /// The session that listens, whichever it is, else a new agent.
    #[default]
    Anyone,
    /// This session or nobody.
    Session { number: u64, name: String },
    /// A new agent, as the user was asked.
    NewAgent,
}

/// What saving the text box does after, with the thread it's in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OnSave {
    #[default]
    Nothing,
    Ask,
    /// A question's box left with `esc`: kept local only, as a question to
    /// an agent is, without asking.
    Keep,
    Fix,
}

/// Which uncommitted changes the diff shows: the diffs whose lines can be
/// staged, unstaged and discarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Uncommitted {
    /// Plain `dffy`: `HEAD` against the working tree, each file staged,
    /// unstaged or partly.
    Plain,
    /// `--staged`: `HEAD` against the index.
    Staged,
    /// `--unstaged`: the index against the working tree.
    Unstaged,
}

/// The left button, held down over the diff.
struct Press {
    hit: Hit,
    /// Where it went down.
    at: (usize, usize),
    /// A selection came of it (a drag, or a double or triple click), to
    /// copy when it's let go.
    selected: bool,
}

/// The diff search (`/` in the diff): the pattern, typed or confirmed, and
/// how many times each file has it. The workers find the matches, in the
/// file shown first, so typing never waits for a scan.
struct Search {
    needle: Arc<Needle>,
    /// Keys go to the pattern.
    editing: bool,
    /// Bumped with each pattern, so late results are dropped and scans of
    /// an old one stop (see [`App::live_search`]).
    id: u64,
    /// Matches per entry, once known.
    counts: Vec<Option<usize>>,
    /// Where to go once a file's matches arrive: `n`, `N` or `enter`
    /// came before them.
    pending: Option<(usize, Land)>,
    /// The match gone to in a file whose matches a refresh or reload
    /// dropped, to be the current one again when it's found anew.
    resume: Option<(usize, dffy_core::document::Hit)>,
}

/// Where a search lands once a file's matches arrive.
#[derive(Debug, Clone, Copy)]
enum Land {
    First,
    Last,
    /// As `n` (`forward`) or `N` would; with `here`, a match on the top
    /// row counts (`enter` after typing).
    Step {
        forward: bool,
        here: bool,
    },
}

/// Files whose search matches are counted per frame's jobs.
const SEARCH_AHEAD: usize = 32;

/// Clicks this close in time on one cell count as a double or triple click.
const MULTI_CLICK: Duration = Duration::from_millis(400);
/// How often a drag held past the top or bottom of the pane scrolls on.
const EDGE_SCROLL: Duration = Duration::from_millis(50);

/// Watch mode as the status bar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Watch {
    Off,
    /// Asked for; changes are picked up once it's ready.
    Starting,
    Watching,
    /// The watch limit is used up; files are polled once a second.
    Polling,
}

/// A file to render: its line diff, by which renderer, at what width and
/// for which background.
struct RenderTarget {
    file: usize,
    diff: Arc<FileDiff>,
    program: Program,
    width: usize,
    light: bool,
}

impl RenderTarget {
    fn same(&self, other: &Self) -> bool {
        (self.file, self.width, self.light) == (other.file, other.width, other.light)
            && Arc::ptr_eq(&self.diff, &other.diff)
            && self.program == other.program
    }
}

/// The thread to focus in a file once its threads are placed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seek {
    /// Its first (`m`), or with `true` its last (`M`).
    Edge(bool),
    /// The one with this root, selected in the comments panel.
    Root(String),
    /// The one with this root, just written: focused where it is.
    Saved(String),
}

/// What shows, as far as a note in the status bar can be about it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Whereabouts {
    /// The overview, while that's what shows.
    page: Option<board::Whereabouts>,
    pane: Pane,
    /// The thread selected in the comments panel.
    panel: Option<String>,
    file: usize,
    lens: Option<tree::LensOf>,
    row: Option<Item>,
    thread: Option<String>,
    /// How many marks were made.
    marked: u64,
}

/// Where keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Diff,
    /// The left panel: the tree, or the comments while [`App::panel`] is
    /// open.
    Tree,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent toggles and flags, not a state machine"
)]
pub(crate) struct App {
    doc: Doc,
    tree: Tree,
    theme: Theme,
    screen: Screen,
    description: String,
    /// The layout asked for; split renders unified on narrow screens.
    view: View,
    /// `view` is what an earlier run remembered, not this run's choice: a
    /// remembered split shows unified on phones.
    view_remembered: bool,
    status_bar: StatusBar,
    split_min_width: usize,
    wrap: bool,
    tab_width: usize,
    /// Columns the code is scrolled right by, without wrapping.
    scroll: usize,
    indicators: Indicators,
    modified_lines: ModifiedLines,
    line_numbers: bool,
    hunk_headers: bool,
    copy_decorations: bool,
    highlight: bool,
    whitespace: Whitespace,
    /// Lines of context around changes when files aren't whole, which
    /// `X` remembers as the `context` it goes back to.
    context_lines: usize,
    /// The theme's name, to reload it when the tints change.
    theme_name: String,
    /// Every theme by name, untinted, loaded on first need: stepping
    /// through themes and trying them in the theme list read no files.
    /// Opening the list loads them again, for theme files changed since.
    themes: Vec<(String, Theme)>,
    /// The terminal's background, as it said or as assumed; the tints
    /// mix into it.
    background: theme::Rgb,
    /// Color is on: themes and tints are worth switching.
    color: bool,
    /// Choices made here are remembered for the next run.
    remember: bool,
    /// Choices to remember, and when the last was made.
    remembered: Vec<(&'static str, String)>,
    remembered_at: Option<Instant>,
    commands: Option<Commands>,
    menu: Option<Menu>,
    /// The walkthrough's row that the menu is of.
    menu_row: Option<tree::PagesHeld>,
    search: Option<Search>,
    /// The last search id handed out. Kept across cleared searches, so a
    /// scan for one that's gone never reports as the next one's.
    search_id: u64,
    /// The id of the search being typed or shown, `u64::MAX` with none;
    /// workers scanning for another stop.
    live_search: Arc<AtomicU64>,
    /// Renderer plugins by file extension, from the config. Empty, nothing
    /// about rendering runs.
    renderers: Renderers,
    /// The renderers looked up on PATH so far, found or not: each name is
    /// looked up once a session, when a file of its type first wants it.
    programs: Vec<(String, Option<Program>)>,
    /// The rendering the workers should be doing, if any.
    render: Option<RenderTarget>,
    /// Bumped whenever `render` changes.
    render_id: u64,
    /// `render_id` while `render` is set, `u64::MAX` otherwise; renderers
    /// running for another id are killed.
    live_render: Arc<AtomicU64>,
    /// The pane width renderings were last asked for.
    render_width: usize,
    keys: Keys,
    /// The tree's width as `+` and `-` set it; `None` follows the screen.
    tree_width: Option<usize>,
    /// The code row last clicked or tapped, where `v` starts.
    tapped: Option<(Pos, Side)>,
    /// The comment last clicked, by its thread's root and its id, which
    /// `copy_comment` copies.
    tapped_comment: Option<(String, String)>,
    press: Option<Press>,
    /// The last click: when, where, and how many in a row.
    clicks: Option<(Instant, (usize, usize), u8)>,
    /// A drag held past the top or bottom of the pane, where it went.
    drag_edge: Option<(usize, usize)>,
    /// The terminal sends mouse reports.
    mouse: bool,
    /// Tints are on and the config leaves dark or light to the terminal.
    ask_background: bool,
    /// When the background query went out, until its reply.
    asked: Option<Instant>,
    /// The tree is asked for (`T`, `tab`).
    tree_shown: bool,
    /// The tree isn't shown for want of width alone, and is once the screen
    /// is wide.
    tree_awaits_width: bool,
    pane: Pane,
    /// The count pass should be (re)started for the current list.
    count_pass: bool,
    /// The tree's first row when the count pass last started, to start it
    /// again with the files scrolled into view first.
    count_scroll: Option<usize>,
    /// Each language a listed file has, by path, in the order they first
    /// came, and how many of them went to the pool to compile ahead.
    languages: Vec<Language>,
    prepared: usize,
    help: Option<Help>,
    picker: Option<Picker>,
    /// The picker's query id while a worker scores its other files,
    /// `u64::MAX` otherwise; a worker scoring for another stops.
    live_score: Arc<AtomicU64>,
    /// The diff's old and new sides as snapshots, which files it doesn't
    /// list open at; `None` for paths compared outside git.
    snapshots: Option<[Snapshot; 2]>,
    /// For paths compared outside git, the names of the diff's old and new
    /// versions: the paths as typed (see [`App::version_name`]).
    pub(super) versions: Option<[String; 2]>,
    /// The files at each of those snapshots, as listed for the picker.
    listed: HashMap<Snapshot, Arc<Paths>>,
    /// The snapshot a worker lists, with the listing's id, while it does.
    listing: Option<(Snapshot, u64)>,
    /// The last listing id handed out.
    list_id: u64,
    /// The listing's id while there's one, `u64::MAX` otherwise.
    live_list: Arc<AtomicU64>,
    /// The files opened from the picker outside the diff, by path, and the
    /// side each is at.
    opened: HashMap<BString, Side>,
    /// The snapshots the files in `opened` were last looked up at.
    looked_at: Option<[Snapshot; 2]>,
    /// While the tree lists every file, of the version at this side: the
    /// changed-files tree, put aside.
    all_files: Option<(Side, Tree)>,
    /// The all-files tree, put aside while the diff's files show, to come
    /// back with its folds and place.
    all_parked: Option<Tree>,
    /// The outline came in place of the all-files tree, at this side, which
    /// comes back after it.
    outline_over: Option<Side>,
    /// The files to read for the outline behind all else are others, for the
    /// loop to hand to the pool.
    outline_pass: bool,
    /// Files, at their versions, whose outlines are of other text than what
    /// shows or than what's on disk, to read again.
    outline_again: Vec<(usize, u64)>,
    /// The overview, from when it opens until the tree is the files again.
    overview: Option<Box<overview::Overview>>,
    /// Where dffy keeps what it remembers.
    state: Option<PathBuf>,
    /// Who has a reported problem to fix is to make it happen first.
    prove_fixes: bool,
    checks: checks::Checks,
    /// Work for the overview's page for the loop to take once a frame is
    /// out.
    errands: Vec<Errand>,
    /// A file outside the diff tapped in the all-files tree, or code that a
    /// page names beside the change, to open as the tap ends.
    tree_tap: Option<Item>,
    /// Where to go in a file opened outside the diff, once it's found: its
    /// path and the lines.
    land_outside: Option<(BString, Range<usize>)>,
    /// Where code that a part names beside its change was opened from.
    beside: Option<lens::Beside>,
    /// The all-files tree filter's score a worker is to do, and its last.
    tree_score: Option<all_files::TreeScore>,
    tree_last: Option<all_files::TreeLast>,
    /// The file the all-files tree reveals once it has it: the one shown
    /// as it opened.
    reveal: Option<BString>,
    /// Its id while it waits, `u64::MAX` otherwise.
    live_tree_score: Arc<AtomicU64>,
    /// The places jumps left, to go back and forward to.
    jumps: jumps::Jumps,
    /// The diff is shown reversed (`-R`): its old side is the revisions'
    /// last.
    reverse: bool,
    /// The review comments; `None` without a comments file (a piped diff,
    /// paths compared outside git without `--comments`).
    comments: Option<Comments>,
    /// The local review's file, plain `dffy`'s: a review session's
    /// comments file shows its drafts too.
    local_comments: Option<PathBuf>,
    /// The comment threads, shown in the left panel in place of the tree.
    panel: Option<Panel>,
    /// What the text box's or the editor's text becomes, while either is
    /// open.
    composing: Option<Compose>,
    /// The text box's text and where it wrote, while the editor has it:
    /// the box opens again with it when the editor fails.
    handed: Option<(String, Writes)>,
    /// A box's text whose thread is gone, for the loop to keep in a file.
    orphaned: Option<String>,
    /// Replying to an outdated thread said once the plugin's warning.
    warned_outdated: bool,
    /// A file gone to for a thread before its threads were placed, and
    /// which of them to focus once they are.
    thread_pending: Option<(usize, Seek)>,
    /// The comments changed since the pool last took their annotations.
    annotations_changed: bool,
    /// The review plugin's session: the plugin, the review shown, and what
    /// runs.
    reviewing: Reviewing,
    /// The threads asked about an agent, and what they wait on.
    asking: Asking,
    /// What agents made of the diff, and the run making more.
    grouping: Grouping,
    /// What the user read of the change.
    marks: marks::Marks,
    /// The outline shows the walkthrough's pages, when there's one, in place
    /// of its files.
    by_page: bool,
    /// What the overview says of the walkthrough kept, if there's one, and
    /// why the last one couldn't be read.
    walk: Option<Arc<Walk>>,
    walk_failed: Option<String>,
    /// Whether there's one was read since the viewer opened.
    walk_looked_for: bool,
    /// Whether `n` read on in a part, which the status bar offers until then.
    read_on: bool,
    /// What's known of asking for one.
    explaining: explain::Explaining,
    /// Work for the runs for the loop to take once a frame is out.
    run_work: Vec<RunWork>,
    /// What failed last, until a key or a click comes.
    failure: Option<String>,
    /// [`App::inputs`] when a run was asked for: the question before it
    /// waits for the list, and is dropped once another input comes.
    run_wanted: Option<u64>,
    /// The agent plugin was asked for its agents, and answered or couldn't.
    agents_listed: bool,
    /// Bumped whenever the diff shown may be another than what's kept is
    /// of.
    diffs: u64,
    /// The lists the loop was asked for in place of the one shown that
    /// haven't come.
    relisting: usize,
    /// The list shown isn't the one last asked for, or isn't whole, as that
    /// couldn't be read.
    unlisted: bool,
    /// Asks for the agent plugin, each with where its agent runs, and asks
    /// to stop, by id, for the loop to take once a frame is out.
    agent_asks: Vec<(u64, AgentRequest, Cwd)>,
    agent_stops: Vec<u64>,
    /// Where some of those run instead, by id: in a copy of the change, or
    /// with the diffs beside the working tree.
    agent_places: Vec<(u64, AgentPlace)>,
    /// How long the run that reads the change has been going.
    read_for: Option<groups::Clock>,
    /// The ends of asks that came while a post runs, by id, in order: what
    /// they write waits for the post to end.
    held_agents: Vec<(u64, AgentSaid)>,
    /// What saving the text box open does to its thread after.
    on_save: OnSave,
    /// A thread to hand to the user's coding agent, for the loop to take
    /// once a frame is out.
    handoff: Option<Handoff>,
    /// The decisions being fixed all at once, or that last were.
    fixing_all: Option<deciding::FixingAll>,
    /// The change of each thing the user decided that's still to be kept, in
    /// order.
    decided_of: VecDeque<Arc<ToRead>>,
    /// The suggestion being applied.
    applying: Option<Applying>,
    /// The reviews to pick from.
    reviews: Option<review::Picker>,
    /// The dialog that posts the review.
    posting: Option<review::Dialog>,
    /// Threads an update brought, by root, in list order: `m` goes to
    /// them first.
    new_threads: Vec<String>,
    /// The thread `enter` in the text box just saved, unfocused, and the
    /// input count then: `m` right after goes to it.
    just_saved: Option<(String, u64)>,
    /// The agent plugin was found on PATH, by `find_agent`, looked up for
    /// each ask until it is.
    agent_found: bool,
    find_agent: fn() -> bool,
    /// The file the cursor was in when a conflicted file's keys were last
    /// said, so arriving in one says them once.
    conflicts_said: Option<usize>,
    /// A quit was asked for while a post runs; the next one stops it.
    quit_armed: Option<Again>,
    /// The viewer is stopping: what's being written is saved, even while a
    /// post runs.
    leaving: bool,
    /// When the last key or click came: you're idle after a while without
    /// one, which the review plugin is told.
    last_input: Instant,
    /// Inputs a person made so far: keys, pastes, presses and wheel steps,
    /// not a release or a drag ending a press already counted.
    inputs: u64,
    /// The presses of `enter`, while that's the last key that was.
    enters: Presses,
    /// The frame that was last drawn as a question came up, or something
    /// else that `enter` goes on from: a key answers one that shows since.
    asked_at: u64,
    /// What the next key does if it's the last one again, and as that was
    /// for the input that's dealt with.
    armed: Armed,
    was_armed: Armed,
    /// [`App::inputs`] when `D` asked the loop for its discard's plan: the
    /// plan asks its question only if nothing came since.
    discard_asked: Option<u64>,
    /// The current branch, which new local comments go on; `None` on a
    /// detached HEAD.
    branch: Option<String>,
    /// HEAD's commit, as last read: a prompt says when it isn't the
    /// review's head, so the files on disk aren't the review's.
    head: Option<String>,
    /// And that commit's tree: whether the code after a change is what's
    /// checked out.
    head_tree: Option<dffy_core::git::ObjectId>,
    /// Where HEAD is from the head of the review shown, as last worked out,
    /// of those two commits; `None` while that's under way.
    relation: Option<([String; 2], Option<Relation>)>,
    /// How many commits the review's newer head on its host has after the
    /// head shown, of those two; `None` while that's counted, or when git
    /// can't tell.
    newer: Option<([String; 2], Option<usize>)>,
    /// What came to the review since the user last reviewed it, of these as
    /// [`Errand::Since`] has them; `None` while that's counted.
    since: Option<rounds::Counting>,
    /// How many of the user's comments in this file were open after each
    /// review they posted.
    rounds: Option<(PathBuf, Vec<usize>)>,
    /// The text box opened again after its save failed: `esc` now
    /// discards it.
    save_failed: bool,
    /// The narrow title's row and the columns of its previous-file arrow,
    /// file name and next-file arrow, as last drawn.
    switcher: Option<(usize, [Range<usize>; 3])>,
    /// The tree's `«` (on its border) or the diff's `»`, as last drawn.
    tree_button: Option<(usize, usize)>,
    /// The status bar's note and when it goes away.
    message: Option<(String, Instant)>,
    /// What showed as a key or a click had the note said, which is about
    /// that; `None` for one that came of something else.
    said_at: Option<Whereabouts>,
    /// The note is the first-run tip, which any key dismisses.
    tip: bool,
    /// The note says which file a move went to, or what the next key takes
    /// back, which isn't so after that.
    says_where: bool,
    enumerating: bool,
    /// The tree's totals, with the document's counts version and
    /// `enumerating` they're of: summing them on each frame is a pass over
    /// every entry, which a large range makes slow.
    totals: Option<(u64, bool, tree::Totals)>,
    /// A finished post or a failure the terminal reports until the next
    /// key or click, which means the user has seen it.
    unseen: Option<term::Status>,
    /// The program status last sent to the terminal.
    reported: Option<term::Status>,
    /// What the window title last sent names.
    titled: Option<String>,
    /// The working tree's directory name, for the window title.
    repository: Option<String>,
    /// The working tree, where a commented file the diff doesn't list is
    /// opened from; `None` for a piped diff and paths compared outside git.
    worktree: Option<PathBuf>,
    /// What the repository's diff selects, to word an empty list.
    selected: Option<(Revisions, DefaultDiff)>,
    /// The working tree's latest checkpoint, as last read or taken.
    checkpoint: Option<Checkpoint>,
    /// While the diff shows what changed since the latest checkpoint, the
    /// revisions and description it showed before.
    since_checkpoint: Option<(Revisions, String)>,
    /// The diff the viewer started on is of uncommitted changes, lines of
    /// which can be staged, unstaged and discarded.
    uncommitted: Option<Uncommitted>,
    /// A question in the status bar waiting for `y`, what `y` does, and
    /// what's said when any other input drops it.
    confirm: Option<(String, Confirmed, &'static str)>,
    /// A git operation on the working tree or the index went to the loop
    /// and hasn't said how it went: one runs at a time, so two quick
    /// presses can't race on the same lines.
    editing: bool,
    /// The operation running took a whole hunk because file view showed
    /// one side: how it went says so.
    whole_hunk: bool,
    /// The conflict `J`, `K` or a choice last went to: its file and region.
    conflict: Option<(usize, usize)>,
    /// The conflict a choice was made on, whose file's diff is on its way:
    /// once it's loaded, the view goes back to it.
    conflict_anchor: Option<(usize, usize)>,
    /// What the last press let go was on, and the file shown then, which a
    /// shift-click selects from when nothing is selected.
    anchor: Option<(usize, Hit)>,
    /// What an empty `--staged` or `--unstaged` list leaves out.
    others: Option<print::Others>,
    /// The files come from a piped diff, in its order.
    piped: bool,
    watch: Watch,
    /// The `--focus` path to start at, until a file under it arrives or
    /// the user moves.
    focus: Option<BString>,
    frame: u64,
    visible: Range<usize>,
    dirty: bool,
    /// The diff's rows on screen still show what they showed when drawn:
    /// nothing drew over them, and only scrolls of the diff happened since.
    /// The next frame copies the ones still on screen instead of laying
    /// them out again.
    kept: bool,
    /// The event being handled scrolled the diff.
    scrolled: bool,
    /// The control API's requests waiting on this view, and its
    /// subscribers.
    control: control::Control,
    /// The sessions listening for threads.
    listeners: listeners::Listeners,
    /// Go to definition: the navigators, the lookup and the peek's state.
    navigation: peek::Navigation,
    /// The changes shown alone, if some are.
    lens: Option<lens::Lens>,
    lens_lines: lens::LensLines,
    skims: skim::Skims,
}

impl App {
    /// A viewer showing `first`, or nothing yet in watch mode. `indicators`
    /// is the config's, already resolved for color.
    #[expect(clippy::too_many_lines, reason = "a line per field of the state")]
    pub(crate) fn new(
        config: &Config,
        theme: Theme,
        description: String,
        first: Option<FileChange>,
        (width, height): (usize, usize),
        indicators: Indicators,
    ) -> Self {
        let placeholder = Layout {
            split: false,
            width: Some(width),
            wrap: config.wrap,
            words: false,
            tab_width: config.tab_width,
            indicators,
            one_sided: None,
            unmerged: false,
            digits: 0,
            inline_signs: false,
            scroll: 0,
            line_numbers: config.line_numbers,
            hunk_headers: config.hunk_headers,
            modified_lines: config.modified_lines == ModifiedLines::Changed,
            read_alone: false,
            others: false,
        };
        let mut doc = Doc::new(placeholder, height);
        let share = config.keys.thread_chords(Act::Adopt).next();
        doc.set_share(share.map(|key| format!("{} shares", key.name())));
        doc.open_key =
            (config.keys.chords(false, Act::Expand).next()).map(crate::keys::Chord::name);
        doc.document.structural = config.syntax_diff;
        doc.set_rendered_mode(config.rendered);
        doc.set_highlight(config.highlight);
        doc.document.full = config.context == Context::Full;
        doc.set_reading(config.file_view.then_some(Side::New));
        doc.overview = true;
        let mut tree = Tree::default();
        let languages = first
            .iter()
            .filter_map(|f| crate::grammars().detect(&f.path, &[]))
            .cloned()
            .collect();
        if let Some(first) = first {
            tree.insert(0, &first.path, tree::Section::Changed);
            doc.document.push(first, Source::Repo);
        }
        let mut app = Self {
            doc,
            tree,
            theme,
            screen: Screen::new(width, height),
            description,
            view: config.view,
            view_remembered: false,
            status_bar: config.status_bar,
            split_min_width: config.split_min_width,
            wrap: config.wrap,
            tab_width: config.tab_width,
            scroll: 0,
            indicators,
            modified_lines: config.modified_lines,
            line_numbers: config.line_numbers,
            hunk_headers: config.hunk_headers,
            copy_decorations: config.copy_decorations,
            highlight: config.highlight,
            whitespace: config.whitespace,
            context_lines: config.context.hunk_lines(true),
            theme_name: config.theme.clone(),
            themes: Vec::new(),
            background: if config.background == Background::Light {
                theme::LIGHT_BACKGROUND
            } else {
                theme::DARK_BACKGROUND
            },
            color: true,
            remember: config.remember,
            remembered: Vec::new(),
            remembered_at: None,
            commands: None,
            menu: None,
            menu_row: None,
            search: None,
            search_id: 0,
            live_search: Arc::new(AtomicU64::new(u64::MAX)),
            renderers: config.render.allowed(),
            programs: Vec::new(),
            render: None,
            render_id: 0,
            live_render: Arc::new(AtomicU64::new(u64::MAX)),
            render_width: 0,
            keys: config.keys.clone(),
            tree_width: config.tree_width,
            tapped: None,
            tapped_comment: None,
            press: None,
            clicks: None,
            drag_edge: None,
            mouse: config.mouse,
            ask_background: indicators == Indicators::Background
                && config.background == Background::Auto,
            asked: None,
            // On a narrow screen it covers the diff, so only `show` opens
            // it there; see `App::start_tree`.
            tree_shown: config.tree == TreeMode::Show
                || (config.tree == TreeMode::Auto && width >= SIDE_TREE_WIDTH),
            tree_awaits_width: config.tree == TreeMode::Auto && width < SIDE_TREE_WIDTH,
            pane: Pane::Diff,
            count_pass: false,
            count_scroll: None,
            languages,
            prepared: 0,
            help: None,
            picker: None,
            live_score: Arc::new(AtomicU64::new(u64::MAX)),
            snapshots: None,
            versions: None,
            listed: HashMap::new(),
            listing: None,
            list_id: 0,
            live_list: Arc::new(AtomicU64::new(u64::MAX)),
            opened: HashMap::new(),
            looked_at: None,
            all_files: None,
            all_parked: None,
            outline_over: None,
            outline_pass: false,
            outline_again: Vec::new(),
            overview: None,
            state: None,
            prove_fixes: config.prove_fixes,
            checks: checks::Checks::new(config.review_with.clone()),
            errands: Vec::new(),
            tree_tap: None,
            land_outside: None,
            beside: None,
            tree_score: None,
            tree_last: None,
            reveal: None,
            live_tree_score: Arc::new(AtomicU64::new(u64::MAX)),
            jumps: jumps::Jumps::default(),
            reverse: false,
            comments: None,
            local_comments: None,
            panel: None,
            composing: None,
            handed: None,
            orphaned: None,
            warned_outdated: false,
            thread_pending: None,
            annotations_changed: false,
            reviewing: Reviewing::default(),
            asking: Asking::default(),
            grouping: Grouping::default(),
            marks: marks::Marks::default(),
            by_page: true,
            walk: None,
            walk_failed: None,
            walk_looked_for: false,
            read_on: false,
            explaining: explain::Explaining::default(),
            run_work: Vec::new(),
            failure: None,
            run_wanted: None,
            agents_listed: false,
            diffs: 0,
            relisting: 0,
            unlisted: false,
            agent_asks: Vec::new(),
            agent_stops: Vec::new(),
            agent_places: Vec::new(),
            read_for: None,
            held_agents: Vec::new(),
            on_save: OnSave::Nothing,
            handoff: None,
            fixing_all: None,
            decided_of: VecDeque::new(),
            applying: None,
            reviews: None,
            posting: None,
            new_threads: Vec::new(),
            just_saved: None,
            agent_found: false,
            find_agent: || plugin::agent::find().is_some(),
            conflicts_said: None,
            quit_armed: None,
            leaving: false,
            last_input: Instant::now(),
            inputs: 0,
            enters: Presses::default(),
            asked_at: 0,
            armed: Armed::default(),
            was_armed: Armed::default(),
            discard_asked: None,
            branch: None,
            head: None,
            head_tree: None,
            relation: None,
            newer: None,
            since: None,
            rounds: None,
            save_failed: false,
            switcher: None,
            tree_button: None,
            message: None,
            said_at: None,
            tip: false,
            says_where: false,
            enumerating: true,
            totals: None,
            unseen: None,
            reported: None,
            titled: None,
            repository: None,
            worktree: None,
            selected: None,
            checkpoint: None,
            since_checkpoint: None,
            uncommitted: None,
            confirm: None,
            editing: false,
            whole_hunk: false,
            conflict: None,
            conflict_anchor: None,
            anchor: None,
            others: None,
            piped: false,
            watch: Watch::Off,
            focus: None,
            frame: 0,
            lens: None,
            lens_lines: lens::LensLines::default(),
            skims: skim::Skims::new(config.shows),
            visible: 0..1,
            dirty: true,
            kept: false,
            scrolled: false,
            control: control::Control::default(),
            listeners: listeners::Listeners::default(),
            navigation: peek::Navigation::default(),
        };
        app.relayout();
        app
    }

    /// The diff's files are still being listed.
    pub(crate) fn listing(&self) -> bool {
        self.enumerating
    }

    /// Starts at the first file under `path` once it arrives.
    pub(crate) fn focus(&mut self, path: BString) {
        self.focus = Some(path);
        self.check_focus();
    }

    /// Jumps to the newest file if it's under the focus path.
    fn check_focus(&mut self) {
        let (Some(focus), Some(file)) =
            (&self.focus, self.doc.document.files().len().checked_sub(1))
        else {
            return;
        };
        let path = &self.doc.document.files()[file].change().path;
        if focus.is_empty()
            || path == focus
            || (path.starts_with(&focus[..]) && path.get(focus.len()) == Some(&b'/'))
        {
            self.doc.goto_file(file);
            self.focus = None;
        }
    }

    /// The version of the entry at `file` (see [`view::Entry::version`]).
    pub(crate) fn version(&self, file: usize) -> u64 {
        let files = self.doc.document.files();
        files.get(file).map_or(u64::MAX, view::Entry::version)
    }

    /// What the repository's diff selects, and the default it was picked
    /// with, for the words of an empty list.
    pub(crate) fn set_selected(&mut self, revisions: Revisions, default: DefaultDiff) {
        self.selected = Some((revisions, default));
    }

    /// The viewer started on what changed since a checkpoint: `'` goes to
    /// `plain`, plain `dffy`'s diff, described as `description`, as it goes
    /// back to the diff shown before after `'`.
    pub(crate) fn start_since_checkpoint(&mut self, plain: Revisions, description: String) {
        self.since_checkpoint = Some((plain, description));
    }

    /// The diff is of uncommitted changes, as `which` shows them.
    pub(crate) fn set_uncommitted(&mut self, which: Option<Uncommitted>) {
        self.uncommitted = which;
    }

    pub(crate) fn set_repository(&mut self, name: Option<String>) {
        self.repository = name;
    }

    pub(crate) fn set_worktree(&mut self, root: Option<PathBuf>) {
        self.worktree = root;
    }

    /// The files come from a piped diff: they keep its order.
    pub(crate) fn set_piped(&mut self) {
        self.piped = true;
        // Left as remembered, and unsaid until `l`: the next diff from git
        // opens in file view.
        if self.doc.document.reading().is_some() {
            self.doc.set_reading(None);
        }
    }

    /// With color off the theme is attributes only, and stays so.
    pub(crate) fn set_color(&mut self, color: bool) {
        self.color = color;
    }

    /// The review plugin, which `auto` finds after the first frame.
    pub(crate) fn set_review_plugin(&mut self, name: Option<String>) {
        self.reviewing.plugin = name;
    }

    /// Redraws: the naming can arrive with the command panel open.
    pub(crate) fn set_naming(&mut self, naming: Option<Naming>) {
        self.reviewing.set_naming(naming);
        self.dirty = true;
    }

    /// Shows the first-run tip until a key or about 8 seconds pass.
    pub(crate) fn show_tip(&mut self) {
        let leader = self
            .key_name(Act::Leader)
            .unwrap_or_else(|| "space".to_owned());
        let help = self.key_name(Act::Help).unwrap_or_else(|| "?".to_owned());
        self.message = Some((
            format!("tip: {leader} opens commands · {help} lists every key"),
            Instant::now() + TIP_TIME,
        ));
        self.tip = true;
        self.dirty = true;
    }

    /// `words` as one line, with the keys bound here.
    fn say(&self, words: &[Part]) -> String {
        model::say(words, |hint| hint_words(&self.keys, hint))
    }

    /// The first key bound to `action` in the diff's table.
    fn key_name(&self, action: Act) -> Option<String> {
        self.keys
            .chords(false, action)
            .next()
            .map(crate::keys::Chord::name)
    }

    /// Notes a choice made here, to remember for the next run.
    fn remember(&mut self, key: &'static str, value: impl Into<String>) {
        if !self.remember {
            return;
        }
        let value = value.into();
        match self.remembered.iter_mut().find(|(k, _)| *k == key) {
            Some(pair) => pair.1 = value,
            None => self.remembered.push((key, value)),
        }
        self.remembered_at = Some(Instant::now());
    }

    /// The choices to write to the state file: once they've settled for a
    /// moment, or all of them with `now` (at exit).
    pub(crate) fn take_remembered(&mut self, now: bool) -> Vec<(&'static str, String)> {
        let settled = self
            .remembered_at
            .is_some_and(|at| at.elapsed() >= REMEMBER_DELAY);
        if now || settled {
            self.remembered_at = None;
            std::mem::take(&mut self.remembered)
        } else {
            Vec::new()
        }
    }

    /// The choices noted and not yet taken.
    pub(crate) fn pending_remembered(&self) -> &[(&'static str, String)] {
        &self.remembered
    }

    pub(crate) fn set_context_lines(&mut self, lines: usize) {
        self.context_lines = lines;
    }

    /// Entries of a piped diff to have read: a window past the one shown,
    /// or all of them while the picker, the tree's filter or a search
    /// looks through every file.
    pub(crate) fn wanted(&self) -> usize {
        if self.picker.is_some() || self.tree.editing || self.search.is_some() {
            self.doc.document.files().len() + piped::READ_ALL_AHEAD
        } else {
            self.doc.document.pos.file + piped::READ_AHEAD
        }
    }

    /// Marks watching as asked for, or as off when it can't be had.
    pub(crate) fn set_watching(&mut self, on: bool) {
        self.watch = if on { Watch::Starting } else { Watch::Off };
        // A watch that couldn't start isn't one to start next time.
        if !on {
            self.remembered.retain(|(k, _)| *k != "watch");
        }
        self.dirty = true;
    }

    /// Whether the tree is a panel beside the diff rather than over it.
    fn side_tree(&self) -> bool {
        self.screen.width() >= SIDE_TREE_WIDTH
    }

    /// The tree panel's width when it's beside the diff.
    fn side_width(&self) -> Option<usize> {
        let total = self.screen.width();
        (self.tree_shown && self.side_tree()).then(|| {
            self.tree_width
                .unwrap_or_else(|| tree::width(total))
                .min(total.saturating_sub(MIN_DIFF))
        })
    }

    /// `+` and `-` in the tree: wider or narrower by a step, within limits
    /// that leave both panes usable.
    fn resize_tree(&mut self, wider: bool) {
        let Some(width) = self.side_width() else {
            self.message("the tree is as wide as the screen here");
            return;
        };
        let max = self.screen.width().saturating_sub(MIN_DIFF).max(MIN_TREE);
        let width = if wider {
            width + TREE_STEP
        } else {
            width.saturating_sub(TREE_STEP)
        };
        let width = width.clamp(MIN_TREE, max);
        self.tree_width = Some(width);
        self.remember("tree-width", width.to_string());
        self.relayout();
    }

    /// Whether the screen has room for the frame (see [`chrome`]). Phones lose
    /// it even when tall: three columns of border cost more there than they give.
    fn framed(&self) -> bool {
        self.screen.height() >= chrome::FRAME_MIN_ROWS && self.screen.width() >= SIDE_TREE_WIDTH
    }

    /// The first column of code: a cell after the tree beside the diff,
    /// whose right border is the frame's divider, or after the frame's left
    /// border.
    fn content_x(&self) -> usize {
        match self.side_width() {
            Some(tree) => tree + 1,
            None if self.framed() => 2,
            None => 0,
        }
    }

    /// The tree's first row and its rows, borders included: the frame's
    /// whole height, or between the title and status rows without one.
    fn tree_rows(&self) -> (usize, usize) {
        let height = self.screen.height();
        if self.framed() {
            (0, height)
        } else {
            (1, height.saturating_sub(2))
        }
    }

    /// The first row the picker covers: it leaves the status row.
    fn picker_top(&self) -> usize {
        usize::from(self.status_bar == StatusBar::Top)
    }

    /// The layout came from the state file, not from this run's flags or
    /// the config.
    pub(crate) fn set_view_remembered(&mut self, remembered: bool) {
        self.view_remembered = remembered;
        self.relayout();
    }

    /// Settles a tree that starts over the diff on a narrow screen: it
    /// takes the keys, as after `t`, unless its visibility came from the
    /// state file. `t` remembers it only beside the diff, so a remembered
    /// `show` closes it here instead.
    pub(crate) fn start_tree(&mut self, remembered: bool) {
        if !self.tree_shown || self.side_tree() {
            return;
        }
        if remembered {
            self.show_tree(false);
            self.tree_awaits_width = true;
        } else {
            self.pane = Pane::Tree;
        }
    }

    /// Whether the layout splits at this width. Split asked for still
    /// renders a hunk unified when its halves would be too thin to read
    /// ([`Layout::arrangement`]); split remembered from an earlier run renders
    /// unified on a phone-sized screen, without forgetting it.
    fn splits(&self) -> bool {
        match self.view {
            View::Split => !self.view_remembered || self.side_tree(),
            View::Unified => false,
            View::Auto => self.screen.width() >= self.split_min_width,
        }
    }

    fn relayout(&mut self) {
        // The last column is the overview's, on the frame's right border.
        let layout = Layout {
            split: self.splits(),
            width: Some(
                self.screen
                    .width()
                    .saturating_sub(self.content_x() + 1)
                    .max(1),
            ),
            wrap: self.wrap,
            words: false,
            tab_width: self.tab_width,
            indicators: self.indicators,
            one_sided: None,
            unmerged: false,
            digits: 0,
            inline_signs: false,
            scroll: if self.wrap { 0 } else { self.scroll },
            line_numbers: self.line_numbers,
            hunk_headers: self.hunk_headers,
            modified_lines: self.modified_lines == ModifiedLines::Changed,
            read_alone: false,
            others: false,
        };
        // Its rows may change under the selection, which holds them.
        let old = self.doc.layout;
        if (old.split, old.width, old.wrap, old.line_numbers)
            != (layout.split, layout.width, layout.wrap, layout.line_numbers)
        {
            self.doc.selection = None;
        }
        self.doc.height = self.screen.height().saturating_sub(2);
        self.doc.set_layout(layout);
        self.tree.set_height(self.tree_rows().1);
        self.dirty = true;
        self.kept = false;
    }

    pub(crate) fn resize(&mut self, width: usize, height: usize) {
        self.screen.resize(width, height);
        // A panel that became an overlay would cover the diff unasked.
        if !self.side_tree() && self.pane == Pane::Diff {
            self.tree_awaits_width |= self.tree_shown;
            self.tree_shown = false;
        } else if self.side_tree() && std::mem::take(&mut self.tree_awaits_width) {
            self.show_tree(true);
        }
        self.relayout();
    }

    /// Redraws everything on the next frame; the terminal was used by
    /// something else.
    /// Also after the editor, which may have reported a status and set a
    /// title of its own.
    pub(crate) fn invalidate(&mut self) {
        self.screen.invalidate();
        self.dirty = true;
        self.kept = false;
        self.reported = None;
        self.titled = None;
    }

    /// The window title and the program status report (OSC 7501), those
    /// that changed since they were last sent.
    pub(crate) fn status_report(&mut self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        if self.titled.as_ref() != Some(&self.description) {
            let shown = self.description.as_str();
            out = match &self.repository {
                Some(name) => term::window_title(&[name, shown]),
                None => term::window_title(&[shown]),
            };
            self.titled = Some(self.description.clone());
        }
        let status = self
            .review_status()
            .or_else(|| self.unseen.clone())
            .unwrap_or_else(|| {
                // A piped diff is read only as far as the viewer goes, so it
                // can stay unfinished for as long as dffy runs.
                if self.enumerating && !self.piped {
                    term::Status {
                        state: term::State::Working,
                        message: Some("Listing changes".to_owned()),
                        ..term::Status::default()
                    }
                } else {
                    term::Status::default()
                }
            });
        if self.reported.as_ref() != Some(&status) {
            out.extend_from_slice(&status.report());
            self.reported = Some(status);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Puts `text` in the status bar. It may hold a plugin's or a file's
    /// words, so it's escaped here, once, rather than at every frame.
    pub(crate) fn message(&mut self, text: impl Into<String>) {
        let text = escape(text.into().as_bytes());
        self.message = Some((text, Instant::now() + MESSAGE_TIME));
        self.said_at = None;
        (self.tip, self.says_where) = (false, false);
        self.dirty = true;
    }

    /// After a key or a click: its note is about what shows now, and one that
    /// was there `before` goes once that's something else.
    fn settle_message(&mut self, before: Option<Instant>) {
        let Some((_, until)) = &self.message else {
            self.said_at = None;
            return;
        };
        let shown = self.overview_shown();
        let now = Whereabouts {
            page: (self.overview.as_mut().filter(|_| shown))
                .map(|overview| overview.page().whereabouts()),
            pane: self.pane,
            panel: (self.panel.as_ref())
                .map(|panel| panel.selected().unwrap_or_default().to_owned()),
            file: self.doc.document.pos.file,
            lens: self.lens_of(),
            row: self.tree.item(),
            thread: self.doc.focused().map(|thread| thread.root.clone()),
            marked: self.marks.made,
        };
        if Some(*until) != before {
            self.said_at = Some(now);
        } else if self.said_at.as_ref().is_some_and(|then| *then != now) {
            (self.message, self.said_at, self.dirty) = (None, None, true);
        }
    }

    /// A failure's note, which stays until a key or a click comes. The terminal
    /// also hears about it: the user may be in another tab.
    fn failed(&mut self, text: String) {
        self.failure = Some(text.clone());
        self.unseen = Some(term::Status {
            state: term::State::Error,
            message: Some(text.clone()),
            ..term::Status::default()
        });
        self.message(text);
    }

    /// When the loop should wake up without an event.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let message = self.message.as_ref().map(|(_, until)| *until);
        // The terminal sends nothing while the pointer rests past the edge.
        let edge = self.drag_edge.map(|_| Instant::now() + EDGE_SCROLL);
        let remember = self.remembered_at.map(|at| at + REMEMBER_DELAY);
        let flash = self.commands.as_ref().and_then(Commands::deadline);
        message
            .into_iter()
            .chain(edge)
            .chain(remember)
            .chain(flash.filter(|at| *at > Instant::now()))
            .chain(self.reviewing.idle_deadline(self.last_input))
            .chain(self.reviewing.reload_deadline())
            .chain(self.reviewing.plan_deadline(self.comments.as_ref()))
            .chain(self.control.deadline())
            .chain(self.listeners.deadline())
            .chain(self.checkpoint_deadline())
            .chain(self.navigation_deadline())
            .chain(self.ticking_deadline())
            .chain(self.quiet_deadline())
            .chain(self.enters.deadline())
            .chain(self.armed.deadline())
            .chain(self.quit_armed.as_ref().and_then(Again::deadline))
            .min()
    }

    pub(crate) fn mouse(&self) -> bool {
        self.mouse
    }

    pub(crate) fn event(&mut self, event: Event) -> Option<Action> {
        let kept = std::mem::take(&mut self.kept);
        self.scrolled = false;
        if let Event::Input(input) = &event
            && !matches!(
                input,
                Input::Release { .. } | Input::Drag { .. } | Input::Background { .. }
            )
        {
            self.inputs += 1;
            if std::mem::take(&mut self.says_where) {
                (self.message, self.dirty) = (None, true);
            }
        }
        if matches!(event, Event::Input(_)) {
            self.last_input = Instant::now();
            self.reviewing.input();
        }
        // The mark of the line a jump landed on goes as the user moves: on
        // a key that moves the view, or any press, drag or wheel step.
        let keyed = matches!(&event, Event::Input(Input::Key(..) | Input::Paste(_)));
        let pointer = matches!(&event, Event::Input(input) if !keyed && !matches!(
            input,
            Input::Release { .. } | Input::Background { .. }
        ));
        let before = (self.doc.landings(), self.doc.document.pos);
        let said = self.message.as_ref().map(|(_, until)| *until);
        let mut action = self.handle(event);
        if let Some(Action::Retarget {
            revisions: Some(_), ..
        }) = &action
        {
            self.relisting += 1;
            self.forget_explained();
            self.check_kept();
        }
        self.release_held_agents();
        if matches!(
            action,
            Some(
                Action::EditLines { .. }
                    | Action::TakeBack { .. }
                    | Action::Discard(_)
                    | Action::PlanDiscard { .. }
                    | Action::WriteResolution { .. }
                    | Action::GitAdd(_)
                    | Action::ApplySuggestion(_)
            )
        ) {
            if self.editing {
                self.message(STILL_EDITING);
                action = None;
            } else {
                self.editing = true;
                if matches!(action, Some(Action::PlanDiscard { .. })) {
                    self.discard_asked = Some(self.inputs);
                }
            }
        }
        if self.lens.is_some() && !self.tree.paged() {
            self.lens_sorted();
        }
        if self.doc.document.pos.file != before.1.file {
            self.tighten_lens();
        }
        self.sync_threads();
        self.sync_page();
        self.arrive_conflicts();
        self.control_settle();
        self.listeners_settle();
        self.explain_settle();
        self.peek_settle();
        self.jump_settle();
        self.peek_sync();
        let moved = pointer || (keyed && self.doc.document.pos != before.1);
        if moved && self.doc.landings() == before.0 && self.doc.clear_landed() {
            self.dirty = true;
        }
        self.kept = kept && self.scrolled;
        // Stopping a post halfway leaves the review half sent until the
        // next post, so the first quit asks again.
        let reading = self.grouping.is_asking() || self.check_asks();
        if !self.posting_now() && !reading {
            self.quit_armed = None;
        } else if action.is_none() && self.quit_armed.as_mut().is_some_and(Again::settles) {
            action = Some(Action::Quit);
        } else if action == Some(Action::Quit) && !self.quits() {
            match self.reviewing.still_posting() {
                Some(note) => self.message(self.say(&note)),
                None => self.say_still_asking(),
            }
            action = None;
        }
        if keyed || pointer {
            self.settle_message(said);
        }
        action
    }

    /// Whether a quit that asks first was asked for again.
    fn quits(&mut self) -> bool {
        let frame = self.frame;
        if let Some(again) = &mut self.quit_armed {
            return again.press(frame);
        }
        self.quit_armed = Some(Again::new(frame));
        false
    }

    /// The viewer is stopping, a post it waited for over or given up on:
    /// the text box's text is saved, as `ctrl+c` saves it, and the post
    /// dialog's summary.
    pub(crate) fn interrupted(&mut self) {
        self.leaving = true;
        self.close_post();
        self.close_box();
        self.release_held_agents();
    }

    /// What asks said while a post ran, now that writes go on.
    fn release_held_agents(&mut self) {
        if self.held_agents.is_empty() || self.writes_held() {
            return;
        }
        for (id, said) in std::mem::take(&mut self.held_agents) {
            self.agent_said(id, said);
        }
    }

    /// Gives the diff the threads of the file shown, as placed now.
    fn sync_threads(&mut self) {
        let file = self.doc.document.pos.file;
        let threads = self
            .comments
            .as_ref()
            .zip(self.doc.document.files().get(file))
            .and_then(|(c, e)| {
                if e.is_page() {
                    Some(c.conversation())
                } else {
                    c.threads(&e.change().path)
                }
            })
            .unwrap_or_default();
        let again = self.doc.threads_file() == file;
        self.doc.set_threads(file, threads);
        if again {
            self.keep_orphaned_box();
        }
    }

    /// Nothing came before the deadline: a flash, a drag at the edge, a
    /// note or the review's wait may be over.
    fn tick(&mut self) -> Option<Action> {
        // A row's flash ends, or the checkpoint's age reads differently.
        self.dirty |= self.commands.is_some() || self.since_checkpoint.is_some() || self.ticking();
        self.dirty |= self.quiet().is_some();
        if let Some((x, y)) = self.drag_edge {
            self.drag(x, y);
            self.dirty = true;
        }
        if self
            .message
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.message = None;
            self.tip = false;
            self.dirty = true;
        }
        self.drop_idle_navigators();
        self.press_settles().or_else(|| self.review_tick())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a dispatch: an arm per event or group of them"
    )]
    fn handle(&mut self, event: Event) -> Option<Action> {
        match event {
            Event::Input(input) => return self.input(input),
            Event::Enumerated(change) => {
                if let Some(lang) = crate::grammars().detect(&change.path, &[])
                    && !self.languages.contains(lang)
                {
                    self.languages.push(lang.clone());
                }
                let file = self.doc.document.files().len();
                (self.changed_tree()).insert(file, &change.path, tree::Section::Changed);
                self.doc.document.push(change, Source::Repo);
                if let Some(comments) = &mut self.comments {
                    comments.locate_one(file, &self.doc.document.files()[file]);
                }
                self.check_focus();
                self.dirty = true;
            }
            Event::Piped(item) => {
                let file = self.doc.document.files().len();
                match item {
                    piped::Item::Commit(commit) => {
                        let change = FileChange {
                            path: commit.label().into(),
                            status: Status::Modified,
                            old: None,
                            new: None,
                            staging: None,
                        };
                        self.tree.insert_commit(file, &change.path);
                        self.doc.document.push(change, Source::Commit(commit));
                    }
                    piped::Item::File(change, piped) => {
                        self.tree.insert(file, &change.path, tree::Section::Changed);
                        self.doc.document.push(change, Source::Piped(piped));
                    }
                }
                if self.doc.document.files().len() == piped::MAX_ENTRIES {
                    self.message(format!(
                        "stopped reading at {} entries; the rest of the input isn't read",
                        thousands(piped::MAX_ENTRIES)
                    ));
                }
                self.dirty = true;
            }
            Event::EnumerationDone(error) => {
                self.enumerating = false;
                self.list_came(error.is_none());
                if let Some(error) = error {
                    self.failed(format!("listing changes failed: {error}"));
                }
                if !self.piped && self.doc.sort_by_path() {
                    // Positions moved, so a search's marks and counts are
                    // void. Work asked for by position checks the version
                    // of the entry now there.
                    if let Some(search) = &mut self.search {
                        search.counts = vec![None; self.doc.document.files().len()];
                        search.pending = None;
                        search.resume = None;
                        self.doc.document.search = None;
                    }
                    self.rebuild_tree();
                } else {
                    // With the diff's files whole, once.
                    self.build_all_files();
                }
                // Its other files left out only the diff's read so far.
                self.rebuild_picker();
                self.sync_conversation();
                self.count_pass = true;
                self.read_uses();
                self.dirty = true;
            }
            Event::Diffed(done) => self.done(done),
            Event::IndexBuilt { generation, pushed } => self.index_built(generation, &pushed),
            Event::Refreshed(update) => self.refreshed(&update),
            Event::RefreshFailed(error) => self.failed(format!("refreshing failed: {error}")),
            Event::Retargeted { asked, listed } => self.retargeted(asked, listed),
            Event::Others(others) => {
                self.others = others;
                self.dirty |= self.doc.document.files().is_empty();
            }
            Event::Watch(event) => self.watch_event(event),
            event @ (Event::Edited(_)
            | Event::Likely { .. }
            | Event::Planned(_)
            | Event::Resolved { .. }) => {
                self.edit_done(event);
            }
            Event::Comments => {
                if let Some(comments) = &mut self.comments {
                    let effects = self.reviewing.file_changed(comments, Instant::now());
                    self.review_effects(effects);
                }
            }
            Event::WalkthroughFile => {
                self.read_walkthrough();
                self.read_awaited();
                self.read_checked();
            }
            Event::Checked { subject, kept } => self.checked_read(subject, kept),
            Event::CheckTaken { id, taken } => self.check_taken(id, taken),
            Event::Walkthrough { diff, kept, read } => {
                self.marks_kept(diff, read);
                self.walkthrough_read(diff, kept.map(|kept| kept.map(|kept| *kept)));
            }
            Event::ChangesRead(files) => self.changes_read(files),
            Event::Branch(branch) => {
                self.branch_moved(branch);
                self.check_kept();
            }
            Event::Head { commit, tree } => {
                let was = std::mem::replace(&mut self.head, commit);
                self.head_tree = tree;
                // What's kept is the commit's on no branch, and a review's is
                // what's checked out's while it's that.
                let moved = self.review_shown().is_some_and(|of| {
                    of.is_checked_out(was.as_deref()) != of.is_checked_out(self.head.as_deref())
                });
                if self.branch.is_none() || moved {
                    self.check_kept();
                }
            }
            Event::Related { of, relation } => self.related(&of, relation),
            Event::NewerCounted { of, count } => self.newer_counted(&of, count),
            Event::SinceCounted { of, since } => self.since_counted(&of, since),
            Event::RoundsRead { comments, open } => self.rounds_read(comments, open),
            Event::Checkpoint(latest) => self.checkpoint_read(latest),
            Event::Checkpointed { taken, handoff } => return self.checkpointed(taken, handoff),
            Event::Tick => return self.tick(),
            Event::Review { id, said } => {
                let before = self.reviewing.reviewed();
                let action = self.review_event(id, said);
                if self.reviewing.reviewed() != before {
                    self.forget_explained();
                    self.check_kept();
                }
                return action;
            }
            Event::ReviewPush(push) => self.review_pushed(push),
            Event::ReviewMoved(count) => self.review_updated(count),
            Event::ReviewRebased { last, head } => self.reviewed_head_rebased(&last, &head),
            // An ask's end writes the comments file, so it waits for a post.
            Event::Agent { id, said }
                if self.writes_held()
                    && matches!(said, AgentSaid::Answered(_) | AgentSaid::NotInstalled) =>
            {
                self.held_agents.push((id, said));
            }
            Event::Agent { id, said } => self.agent_said(id, said),
            Event::AgentHeard { id, heard } => self.agent_heard(id, heard),
            Event::Kept {
                diff,
                subject,
                kept,
                then,
            } => self.kept_read((diff, subject), kept, then),
            Event::RunPrepared { id, prepared } => {
                let prepared = prepared.map(|prepared| *prepared);
                if self.checks_ask(id) {
                    self.check_prepared(id, prepared);
                } else {
                    self.run_prepared(id, prepared);
                }
            }
            Event::RunTaken { id, taken } => {
                self.run_taken(id, taken.map(|taken| *taken));
            }
            Event::CheckTurnedDown(kept) => {
                if let Err(why) = kept {
                    self.failed(format!("it's suggested again next time: {why}"));
                }
            }
            Event::Asked { diff, found, wrote } => self.asked_read(diff, found, wrote),
            Event::AgentLookedFor(found) => self.agent_looked_for(found),
            Event::Marked(kept) => self.marked(kept.map(|kept| *kept)),
            Event::Decided(done) => self.decided(done),
            Event::Agents(agents) => {
                let effects = self.asking.listed(agents);
                self.review_effects(effects);
                self.agents_came();
            }
            Event::Control(inbound) => return self.control(inbound),
            Event::OpeningFailed(why) => self.failed(why),
            Event::Applied(result) => self.applied(result),
            Event::AgentStarting => {
                self.message(format!("starting {}…", plugin::agent::PROGRAM));
            }
            Event::HandedOff {
                started,
                left,
                unmarked,
                reached,
            } => self.handed_off(started, left, unmarked.as_deref(), reached),
            Event::HandedBack(handoff) => self.handed_back(*handoff),
            Event::Terminal { dir, opened } => return self.terminal_opened(&dir, opened),
            // The loop handles these: they need the terminal, or may start
            // the plugin's `detect`.
            Event::Resize | Event::Interrupt | Event::Described(_) | Event::Handoff { .. } => {}
        }
        None
    }

    /// Takes a refreshed file list. A search's counts and marks stay with
    /// the files they're of, wherever those moved, unless they changed.
    fn refreshed(&mut self, update: &Update) {
        // By position, to find where each file went.
        let before: Vec<(BString, u64)> = if self.search.is_some() {
            self.doc
                .document
                .files()
                .iter()
                .map(|e| (e.change().path.clone(), e.version()))
                .collect()
        } else {
            Vec::new()
        };
        let marks = self.doc.document.search.take();
        self.doc.replace(update);
        // The last frame's files, as positions in a list that may now be
        // shorter, until the next frame says which show.
        let len = self.doc.document.files().len();
        self.visible = self.visible.start.min(len)..self.visible.end.min(len);
        if update.rescanned() {
            self.forget_listed();
            self.list_came(true);
        }
        self.navigators_refreshed();
        if let Some(search) = &mut self.search {
            let now: HashMap<&BString, (usize, u64)> = self
                .doc
                .document
                .files()
                .iter()
                .enumerate()
                .map(|(i, e)| (&e.change().path, (i, e.version())))
                .collect();
            // Where the file at `file` went; `None` when it's gone or, with
            // `same`, changed.
            let moved = |file: usize, same: bool| {
                let (path, version) = before.get(file)?;
                let &(to, current) = now.get(path)?;
                (!same || current == *version).then_some(to)
            };
            let mut counts = vec![None; self.doc.document.files().len()];
            for (file, count) in search.counts.iter().enumerate() {
                if let (Some(count), Some(to)) = (count, moved(file, true)) {
                    counts[to] = Some(*count);
                }
            }
            search.counts = counts;
            search.pending = search
                .pending
                .take()
                .and_then(|(file, land)| Some((moved(file, false)?, land)));
            let current = (marks.as_ref()).and_then(|m| Some((m.file, m.matches.get(m.current?)?)));
            search.resume = (current.or(search.resume))
                .and_then(|(file, hit)| Some((moved(file, false)?, hit)));
            self.doc.document.search = marks.and_then(|mut m| {
                m.file = moved(m.file, true)?;
                Some(m)
            });
        }
        self.rebuild_tree();
        self.rebuild_picker();
        // A list that was empty takes the page that waited for it.
        self.sync_conversation();
        self.count_pass = true;
        self.overview_stale();
        self.read_uses();
        self.sync_viewed();
        self.dirty = true;
    }

    fn watch_event(&mut self, event: client::Event) {
        if self.watch == Watch::Off {
            return;
        }
        match event {
            client::Event::Ready { backend, .. } => {
                self.watch = if backend == "polling" {
                    Watch::Polling
                } else {
                    Watch::Watching
                };
            }
            client::Event::Notice(Notice::Polling(reason)) => {
                self.watch = Watch::Polling;
                self.message(reason);
            }
            client::Event::Local(reason) => self.message(reason),
            client::Event::Notice(_) => {}
        }
        self.dirty = true;
    }

    /// Takes `file`'s diff, and where its comments landed on it.
    fn loaded(
        &mut self,
        file: usize,
        result: Result<Box<File>, String>,
        placed: Option<model::Landed>,
    ) {
        if let Some(marks) = self.doc.document.search.take_if(|m| m.file == file)
            && let Some(search) = &mut self.search
            && let Some(hit) = marks.current.and_then(|i| marks.matches.get(i))
        {
            search.resume = Some((file, hit));
        }
        let before = self.lens_diff(file);
        let shown = self.doc.document.pos.file == file;
        let top = (before.is_some() && shown).then(|| self.top_line());
        let entry = &self.doc.document.files()[file];
        let chosen = entry.choices().is_some();
        let first = matches!(entry.state(), State::Pending);
        if self.doc.load(file, result) {
            if let Some(before) = before {
                self.lens_reloaded(file, &before, top.flatten());
            }
            self.outline_matches(file);
            self.placed(file, placed);
            self.doc.document.evict(CACHE_BYTES, &self.visible);
            self.doc.normalize();
            self.conflict_loaded(file, chosen);
            self.peek_diffed(file);
            if first {
                self.page_diffed(file);
            }
            self.dirty = true;
        }
    }

    /// Takes where `file`'s comments landed on its line diff `diff`, unless
    /// it was diffed again since.
    fn placed_on(&mut self, file: usize, diff: &Arc<FileDiff>, placed: model::Landed) {
        let loaded = self.doc.document.file(file);
        if loaded.is_some_and(|l| Arc::ptr_eq(model::line_diff(l), diff)) {
            self.placed(file, Some(placed));
            self.dirty = true;
        }
    }

    /// Takes search `id`'s count of matches in `file`, unless the file shown
    /// has its matches marked.
    fn counted(&mut self, file: usize, id: u64, count: Option<usize>) {
        let marked = self
            .doc
            .document
            .search
            .as_ref()
            .is_some_and(|m| m.file == file);
        if let Some(search) = &mut self.search
            && search.id == id
            && !marked
        {
            if search.counts.len() <= file {
                search.counts.resize(file + 1, None);
            }
            search.counts[file] = Some(count.unwrap_or(0));
            self.dirty = true;
        }
    }

    /// Takes a worker's result if it's still for the file at its position:
    /// work for a file that changed or moved since it was asked for is
    /// dropped. The job for the file as it is now was asked for with the
    /// draw that followed the change, under its own key.
    #[expect(clippy::too_many_lines, reason = "a dispatch: an arm per kind of work")]
    fn done(&mut self, done: Done) {
        if let Some((file, version)) = done.file()
            && !self.doc.document.is_current(file, version)
        {
            self.outline_dropped(&done);
            return;
        }
        match done {
            Done::Search {
                file, id, count, ..
            } => self.counted(file, id, count),
            Done::Found {
                file,
                id,
                diff,
                hidden,
                reading,
                blocks_version,
                matches,
                ..
            } => self.found(
                file,
                id,
                (diff.as_ref(), &hidden, reading, blocks_version),
                matches,
            ),
            Done::Diff {
                file,
                result,
                placed,
                ..
            } => self.loaded(file, result, placed),
            Done::Placed {
                file, diff, placed, ..
            } => self.placed_on(file, &diff, placed),
            // A result for a diff since replaced is dropped, but still draws
            // again: the job running for it held back the same job for the
            // current diff, and jobs are only asked for after a draw.
            Done::Emphasis {
                file,
                diff,
                hunk,
                emphasis,
                syntax,
                ..
            } => {
                self.doc
                    .document
                    .set_emphasis(file, &diff, hunk, emphasis, syntax);
                self.dirty |= self.visible.contains(&file);
            }
            Done::GapSyntax {
                file,
                diff,
                gap,
                side,
                spans,
                ..
            } => {
                self.doc
                    .document
                    .set_gap_syntax(file, &diff, gap, side, spans);
                self.dirty |= self.visible.contains(&file);
            }
            // The definitions are in the file's syntax slot already.
            Done::Scopes { file, .. } => self.dirty |= self.visible.contains(&file),
            Done::Structural {
                file, diff, result, ..
            } => {
                if self.doc.document.set_structural(file, &diff, result) {
                    self.doc.document.evict(CACHE_BYTES, &self.visible);
                    if self.doc.document.structural {
                        self.doc.normalize();
                        self.dirty = true;
                    }
                } else {
                    self.dirty |= self.doc.document.structural && self.visible.contains(&file);
                }
            }
            Done::Rendered {
                file,
                id,
                diff,
                result,
                ..
            } if id == self.render_id => {
                self.rendered(file, &diff, result);
            }
            Done::Counts { counts } => {
                for (file, version, counts) in counts {
                    if self.doc.document.is_current(file, version) {
                        self.doc.document.set_counts(file, counts);
                    }
                }
                self.dirty |= self.tree_shown || self.overview_shown();
            }
            Done::Rendered { .. } => {}
            Done::Outline { file, result, .. } => self.outline_read(file, result),
            Done::Uses { id, answers } => self.uses_said(id, answers),
            Done::Sorted { id, sorted } => self.pages_sorted(id, sorted),
            Done::Lens {
                file,
                entries,
                lines,
                ..
            } => self.lens_told(file, entries, lines.as_deref()),
            Done::Skim { file, skimmed, .. } => self.skimmed(file, skimmed),
            Done::Overview { id, model } => self.overview_made(id, *model),
            Done::Purpose { id, purpose } => self.purpose_read(id, purpose),
            Done::Proof { id, excerpts } => self.proof_read(id, excerpts),
            done @ (Done::Listed { .. } | Done::Scored { .. }) => self.opening_done(done),
            Done::Navigator { side, id, result } => self.navigator_made(side, id, result),
            Done::Looked { id, result } => self.looked(id, result),
            Done::PeekCode { id, result } => self.code_read(id, result),
            Done::Referenced { id, result } => self.referenced(id, result),
        }
    }

    /// A rendering of `diff` arrived, or why there's none; a cancelled one
    /// (`Err(None)`) is asked for again if it's still wanted.
    fn rendered(
        &mut self,
        file: usize,
        diff: &Arc<FileDiff>,
        result: Result<Box<File>, Option<String>>,
    ) {
        let result = match result {
            Ok(loaded) => Ok(loaded),
            Err(Some(reason)) => Err(reason),
            Err(None) => return,
        };
        let failed = result.as_ref().err().cloned();
        if self.doc.set_rendered(file, diff, result) {
            self.doc.document.evict(CACHE_BYTES, &self.visible);
            if let Some(reason) = failed.filter(|_| self.doc.document.rendered()) {
                self.message(format!("{reason}; showing the lines"));
            }
            self.dirty = true;
        }
    }

    /// The count pass to start, once per list and only while the tree or
    /// the overview shows, not the comments: the files on screen in the
    /// tree first, then those near them, then the rest in order. Started
    /// again when the tree scrolls to files not counted yet.
    pub(crate) fn take_count_pass(&mut self) -> Option<Vec<Counted>> {
        let shown = (self.tree_shown && self.panel.is_none()) || self.overview_shown();
        if !shown || self.enumerating {
            return None;
        }
        let files = self.doc.document.files();
        let scrolled = self
            .count_scroll
            .is_some_and(|row| row != self.tree.scroll())
            && self
                .tree
                .files_on_screen()
                .any(|f| files.get(f).is_some_and(view::Entry::wants_counts));
        if !self.count_pass && !scrolled {
            return None;
        }
        self.count_pass = false;
        self.count_scroll = Some(self.tree.scroll());
        let mut first = self.tree.files_near_screen();
        let mut wanted: Vec<bool> = files.iter().map(view::Entry::wants_counts).collect();
        first.retain(|&f| wanted.get_mut(f).is_some_and(std::mem::take));
        let rest = (0..files.len()).filter(|&f| wanted[f]);
        Some(
            first
                .iter()
                .copied()
                .chain(rest)
                .map(|f| (f, files[f].version(), files[f].change().clone()))
                .collect(),
        )
    }

    /// The languages of listed files not handed out yet, whose queries the
    /// pool compiles ahead of their first file being drawn. Nothing while
    /// highlighting is off; those listed meanwhile come once it's on.
    pub(crate) fn take_languages(&mut self) -> Vec<Language> {
        if !(self.highlight && self.color) {
            return Vec::new();
        }
        let new = self.languages[self.prepared..].to_vec();
        self.prepared = self.languages.len();
        new
    }

    fn show_tree(&mut self, shown: bool) {
        let listing = shown && !self.tree_shown && self.all_files.is_some();
        self.tree_shown = shown;
        self.tree_awaits_width &= !self.side_tree();
        if shown {
            self.count_pass = true;
        } else {
            self.pane = Pane::Diff;
        }
        self.relayout();
        // The all-files tree lists the version's files once it shows.
        if listing {
            self.build_all_files();
        }
    }

    /// Rebuilds the tree for a new file list, its selection on the file
    /// shown, which the list keeps when it can.
    fn rebuild_tree(&mut self) {
        let at_old = (0..self.doc.document.files().len()).filter(|&f| self.opened_at_old(f));
        let (at_old, old) = (at_old.collect(), self.version_name(Side::Old));
        let files = self.doc.document.files();
        let changed = match &mut self.all_files {
            Some((_, changed)) => changed,
            None => &mut self.tree,
        };
        let kept = changed.rebuild(files);
        changed.set_at_old(at_old, old);
        self.build_all_files();
        if let Some(comments) = &mut self.comments {
            comments.locate(self.doc.document.files());
        }
        // The all-files tree doesn't follow: it revealed the file once.
        if self.all_files.is_none() {
            self.follow_rebuilt(kept);
        }
        self.lens_sorted();
    }

    /// Rebuilds the changed-files tree, which came to sort the same list
    /// another way.
    fn resort_tree(&mut self) {
        let kept = self.tree.rebuild(self.doc.document.files());
        self.follow_rebuilt(kept);
    }

    /// Puts the selection of a tree built anew on the file shown, unless
    /// the tree `kept` it and has the keys.
    fn follow_rebuilt(&mut self, kept: bool) {
        let keys = self.pane == Pane::Tree;
        if !(self.doc.document.files().is_empty() || (kept && keys)) {
            self.tree.follow(self.doc.document.pos.file, keys);
        }
    }

    /// Gives the tree the keys, its selection starting on the file at the
    /// top of the diff.
    fn focus_tree(&mut self) {
        self.leave_overview();
        if !self.tree_shown {
            self.show_tree(true);
        }
        self.pane = Pane::Tree;
        if !self.doc.document.files().is_empty() && self.all_files.is_none() {
            self.tree.follow(self.doc.document.pos.file, true);
        }
    }

    /// Whether to ask the terminal for its background (OSC 11): only for
    /// tints, and only when the config leaves it to the terminal.
    pub(crate) fn wants_background(&self) -> bool {
        self.ask_background
    }

    /// The background query went out now.
    pub(crate) fn asked_background(&mut self) {
        self.asked = Some(Instant::now());
    }

    /// The input after a question in the status bar: `y`, or `enter` where
    /// it says so, does what it asked about, and anything else keeps things
    /// as they are.
    fn answer(&mut self, input: &Input, then: Confirmed, declined: &str) -> Option<Action> {
        if *input != Input::Key(then.yes(), Mods::NONE) {
            self.message(declined);
            return None;
        }
        match then {
            Confirmed::Run(action) => return Some(action),
            Confirmed::Clear(cleared) => self.cleared(cleared),
            Confirmed::Send { to, count } => self.send_asked(&to, count),
            Confirmed::Read(asked) => self.run_asked(asked),
            Confirmed::Explain(session) => self.ask_session(session),
            Confirmed::FixAll(asked) => self.fix_all(&asked),
        }
        None
    }

    /// Asks `question` in the status bar, whose key does `then`, any other
    /// having it say `declined`.
    fn ask_user(&mut self, question: String, then: Confirmed, declined: &'static str) {
        self.message = None;
        self.confirm = Some((question, then, declined));
        self.comes_up();
    }

    /// A question came up, or something that `enter` goes on from: no press
    /// made until it shows is for it.
    fn comes_up(&mut self) {
        self.asked_at = self.frame;
        self.enters.unsettle();
        self.dirty = true;
    }

    /// Whether `enter` is for what came up: a question that it answers, the
    /// dialog that posts a review, or the list of sessions.
    fn enter_goes_on(&self) -> bool {
        (self.confirm.as_ref()).is_some_and(|(_, then, _)| then.yes() == Key::Enter)
            || self.listeners.picking.is_some()
            || self.checks.picker.is_some()
            || (self.posting.as_ref()).is_some_and(review::Dialog::enter_posts)
    }

    /// Whether what came up is left as it is by `input`: a key typed before
    /// it showed isn't its answer, nor is the `enter` that had it come up,
    /// held down. One that may be that goes on once it's known not to be
    /// ([`App::press_settles`]).
    fn question_waits(&mut self, input: &Input) -> bool {
        let Input::Key(key, mods) = input else {
            return false;
        };
        let unseen = self.asked_at == self.frame;
        if *key != Key::Enter {
            self.enters = Presses::default();
            let yes = self.confirm.as_ref().map(|(_, then, _)| then.yes());
            return unseen && yes == Some(*key);
        }
        let press = self.enters.press();
        if unseen || !self.enter_goes_on() {
            self.enters.unsettle();
        }
        self.enter_goes_on() && (unseen || *mods == Mods::NONE && press != Pressed::Own)
    }

    /// A key that may have been held down turns out to have been pressed
    /// again: does what that does.
    fn press_settles(&mut self) -> Option<Action> {
        if let Some(ending) = (self.armed.ending).take_if(|of| of.again.settles())
            && !self.turn_page(ending)
        {
            return self.dispatch(Act::NextChange);
        }
        if self.armed.deleting.as_mut().is_some_and(Again::settles) {
            self.armed.deleting = None;
            self.delete_draft();
        }
        if let Some(unfolded) = (self.armed.unfolded).take_if(|of| of.again.settles()) {
            return self.edit_unfolded(unfolded);
        }
        let goes_on = self.enters.settles() && self.enter_goes_on();
        goes_on
            .then(|| self.take_input(Input::Key(Key::Enter, Mods::NONE)))
            .flatten()
    }

    fn input(&mut self, input: Input) -> Option<Action> {
        if let Input::Background { rgb } = input {
            // A late reply is ignored: switching tints well after the
            // first paint would read as a glitch.
            if self
                .asked
                .is_some_and(|at| at.elapsed() <= BACKGROUND_REPLY)
            {
                self.background = rgb;
                self.theme.tint(rgb);
                self.dirty = true;
            }
            self.asked = None;
            return None;
        }
        // Legacy ctrl+j is the line feed, which some terminals send for
        // enter; only the text boxes take it as a key of their own.
        let input = match input {
            Input::Key(Key::Char('j'), Mods::CTRL)
                if self.doc.writing().is_none() && !self.writes_decision() =>
            {
                Input::Key(Key::Enter, Mods::NONE)
            }
            input => input,
        };
        let input = self.peek_or_click(input);
        if self.question_waits(&input) {
            return None;
        }
        self.take_input(input)
    }

    /// [`App::input`] once it's known to be meant for what shows.
    #[expect(
        clippy::too_many_lines,
        reason = "the layers input passes through, in the order they take it"
    )]
    fn take_input(&mut self, input: Input) -> Option<Action> {
        if !matches!(input, Input::Release { .. }) {
            self.was_armed = std::mem::take(&mut self.armed);
        }
        self.dirty = true;
        self.focus = None;
        self.unseen = None;
        self.failure = None;
        if std::mem::take(&mut self.tip) {
            self.message = None;
        }
        if let Some((_, action, declined)) = self.confirm.take() {
            return self.answer(&input, action, declined);
        }
        if self.doc.writing().is_some() {
            return self.writing_input(input);
        }
        if self.writes_decision() {
            return self.decision_input(input);
        }
        if self.menu.is_some() {
            return self.menu_input(&input);
        }
        if self.navigation.names().is_some() {
            return self.names_input(&input);
        }
        if self.listeners.picking.is_some() {
            return self.sessions_input(&input);
        }
        if self.checks.picker.is_some() {
            return self.checks_input(&input);
        }
        if let ControlFlow::Break(done) = self.review_input(&input) {
            return done;
        }
        if self.commands.is_some() {
            return self.commands_input(&input);
        }
        if let Some(help) = &mut self.help {
            match input {
                Input::Key(key, mods) if !help.key(&self.keys, key, mods) => self.help = None,
                Input::Scroll { delta, .. } => help.scroll_by(isize::from(delta) * WHEEL_ROWS),
                Input::Click { x, y } => help.tap(usize::from(x), usize::from(y)),
                _ => {}
            }
            return None;
        }
        if self.picker.is_some() {
            return self.picker_input(&input);
        }
        if self.overview_shown() {
            return self.overview_input(&input);
        }
        // The end of a tap leaves alone where it went.
        let moves = !matches!(input, Input::Release { .. });
        let pending = (self.doc.document.pending_land).take_if(|_| moves);
        if moves {
            self.forget_going();
        }
        let (key, mods) = match input {
            Input::Key(key, mods) => (key, mods),
            Input::Paste(text) => {
                self.paste_line(&text);
                return None;
            }
            input => return self.pointer(&input),
        };
        if self.tree.editing && !mods.contains(Mods::CTRL) {
            self.filter_key(key);
            return None;
        }
        if self.search.as_ref().is_some_and(|s| s.editing) {
            self.search_key(key, mods);
            return None;
        }
        if let ControlFlow::Break(done) = self.panel_key(key, mods) {
            return done;
        }
        // A thread scrolled off screen loses the focus: its keys would act
        // on what can't be seen.
        if self.doc.focused().is_some() && !self.doc.focused_shown() {
            self.doc.set_focus(None);
        }
        if self.pane == Pane::Diff
            && self.doc.selection.is_none()
            && let ControlFlow::Break(done) = self.peek_key(key, mods)
        {
            return done;
        }
        if self.pane == Pane::Diff
            && self.doc.selection.is_none()
            && self.doc.focused().is_some()
            && let Ok(done) = self.thread_key(key, mods)
        {
            return done;
        }
        // A conflict's keys come after a thread's; a search going on keeps
        // `n` and `N` for its matches.
        let stepping = |a: &Act| matches!(a, Act::NextConflict | Act::PrevConflict);
        let conflict = (self.pane == Pane::Diff && self.has_conflicts())
            .then(|| self.keys.conflict_action(key, mods))
            .flatten()
            .filter(|a| self.search.is_none() || !stepping(a));
        if let Some(action) = conflict
            && let ControlFlow::Break(done) = self.conflict_act(action)
        {
            return done;
        }
        let mut action = self.keys.action(self.pane == Pane::Tree, key, mods)?;
        // `esc` backs out one layer at a time: overlays (above), then the
        // search or the tree's filter, the selection, the focused thread,
        // the tree's focus, the lens; with nothing left, it says how to
        // quit, or does what it's bound to (`keybind = esc=quit`).
        let layered = self.pane == Pane::Tree
            || self.search.is_some()
            || self.doc.selection.is_some()
            || self.lens.is_some();
        if key == Key::Esc && layered {
            action = Act::Cancel;
        }
        if self.search.is_some() && self.pane == Pane::Diff {
            match action {
                Act::Cancel => {
                    self.clear_search();
                    return None;
                }
                Act::NextChange | Act::PrevChange if self.doc.selection.is_none() => {
                    self.search_step(action == Act::NextChange, false);
                    return None;
                }
                _ => {}
            }
        }
        // `n` or `N` again before the file they opened is diffed would skip
        // its changes; they wait for it instead.
        if matches!(action, Act::NextChange | Act::PrevChange)
            && pending.is_some_and(|(at, _)| at == self.doc.document.pos)
        {
            self.doc.document.pending_land = pending;
            self.message("waiting for this file's diff");
            return None;
        }
        self.dispatch(action)
    }

    /// Runs `action` as its key does in the pane with the keys: lines
    /// selected in the diff take it first. Text selected in a comment
    /// stays only for `y`.
    fn dispatch(&mut self, action: Act) -> Option<Action> {
        if self.doc.comment_selection.is_some() && action != Act::Copy {
            self.doc.comment_selection = None;
            // `esc` backs out of it alone.
            if action == Act::Cancel && self.pane == Pane::Diff {
                return None;
            }
        }
        if self.doc.selection.is_some() && self.pane == Pane::Diff {
            match self.selecting(action) {
                Ok(done) => return done,
                Err(()) => self.doc.selection = None,
            }
        }
        self.act(action)
    }

    /// A paste with no overlay open: its first line goes into the search
    /// or the left panel's filter being typed. Anywhere else it's dropped, never
    /// read as keys.
    fn paste_line(&mut self, text: &str) {
        let line = text.lines().next().unwrap_or_default();
        if self.tree.editing {
            line.chars().for_each(|c| self.filter_key(Key::Char(c)));
        } else if self.search.as_ref().is_some_and(|s| s.editing) {
            line.chars()
                .for_each(|c| self.search_key(Key::Char(c), Mods::NONE));
        } else if self.panel.as_ref().is_some_and(|p| p.editing) {
            line.chars().for_each(|c| {
                drop(self.panel_key(Key::Char(c), Mods::NONE));
            });
        }
    }

    /// The first key bound to `action` in the tree (`tree`) or the diff,
    /// skipping keys the tree's own table takes for something else.
    fn key_for(&self, tree: bool, action: Act) -> Option<String> {
        self.keys
            .chords(true, action)
            .filter(|_| tree)
            .chain(self.keys.chords(false, action))
            .find(|c| self.keys.action(tree, c.key, c.mods) == Some(action))
            .map(crate::keys::Chord::name)
    }

    /// Input while the picker is open. Letters go to the query, `j` and `k`
    /// included; arrows, `ctrl+n`/`ctrl+p`, the wheel and taps move or pick.
    fn picker_input(&mut self, input: &Input) -> Option<Action> {
        let top = self.picker_top();
        let files = self.doc.document.files();
        let picker = self.picker.as_mut()?;
        // The rows on screen are what the keys act on; files that arrived
        // since go in first so a narrowed query sees them.
        picker.catch_up(files);
        let ctrl = |mods: Mods| mods.contains(Mods::CTRL);
        let pick = match *input {
            Input::Key(Key::Esc, _) => {
                self.close_picker();
                return None;
            }
            Input::Key(Key::Char('c'), mods) if ctrl(mods) => return Some(Action::Quit),
            Input::Key(Key::Tab, _) => {
                self.picker_other_side();
                return None;
            }
            Input::Key(Key::Enter, _) => picker.file(),
            Input::Key(Key::Up, _) => {
                picker.step(-1);
                None
            }
            Input::Key(Key::Char('p'), mods) if ctrl(mods) => {
                picker.step(-1);
                None
            }
            Input::Key(Key::Down, _) => {
                picker.step(1);
                None
            }
            Input::Key(Key::Char('n'), mods) if ctrl(mods) => {
                picker.step(1);
                None
            }
            Input::Key(Key::PageUp, _) => {
                picker.step(-picker.page());
                None
            }
            Input::Key(Key::PageDown, _) => {
                picker.step(picker.page());
                None
            }
            Input::Key(Key::Backspace, _) => {
                picker.pop();
                None
            }
            Input::Paste(ref text) => {
                let line = text.lines().next().unwrap_or_default();
                for c in line
                    .chars()
                    .filter(|c| c.is_alphanumeric() || "._-/".contains(*c))
                {
                    picker.push(c);
                }
                None
            }
            Input::Key(Key::Char(c), mods)
                if !ctrl(mods) && (c.is_alphanumeric() || "._-/".contains(c)) =>
            {
                picker.push(c);
                None
            }
            Input::Scroll { delta, .. } => {
                picker.step(isize::from(delta));
                None
            }
            // The query is the picker's first row.
            Input::Click { y, .. } => usize::from(y)
                .checked_sub(top + 1)
                .and_then(|row| picker.click(row)),
            _ => None,
        };
        if pick.is_some() {
            self.close_picker();
        }
        self.picked_query();
        match pick? {
            Pick::Entry(file) => {
                self.open(file);
                None
            }
            Pick::Other(path, side) => self.open_other(path, side),
        }
    }

    /// An action while lines are selected: `Ok` with its result when the
    /// selection takes it, `Err` when it ends the selection and runs as
    /// usual.
    fn selecting(&mut self, action: Act) -> Result<Option<Action>, ()> {
        let height = isize::try_from(self.doc.height.max(1)).unwrap_or(isize::MAX);
        match action {
            Act::ScrollDown => self.select_by(1),
            Act::ScrollUp => self.select_by(-1),
            Act::PageDown => self.select_by(height),
            Act::PageUp => self.select_by(-height),
            Act::HalfPageDown => self.select_by((height / 2).max(1)),
            Act::HalfPageUp => self.select_by(-(height / 2).max(1)),
            Act::Top => self.select_by(isize::MIN + 1),
            Act::Bottom => self.select_by(isize::MAX),
            Act::Copy => {
                let done = self.copy();
                // Refused as too large, it stays for trimming.
                if done.is_some() {
                    self.doc.selection = None;
                }
                return Ok(done);
            }
            Act::CopyPrompt => {
                let done = self.copy_prompt();
                if done.is_some() {
                    self.doc.selection = None;
                }
                return Ok(done);
            }
            Act::CycleLayout if self.doc.document.reading().is_some() => {
                self.message("file view copies the version shown");
            }
            Act::CycleLayout => {
                if !self.doc.select_other_side() {
                    self.message("these rows have no lines on the other side");
                }
            }
            Act::Select | Act::Cancel => self.doc.selection = None,
            // The panel's copy acts on the selection, so opening it keeps it;
            // a comment goes on it, and staging takes its lines.
            Act::Comment
            | Act::AskAgent
            | Act::FixWithAgent
            | Act::ConfirmSendOpenThreads
            | Act::Stage
            | Act::Unstage
            | Act::Discard
            | Act::SuggestChange
            | Act::CommentInEditor
            | Act::ScrollLeft
            | Act::ScrollRight
            | Act::ScrollReset
            | Act::CopyPath
            | Act::CopyAbsolutePath
            | Act::OpenTerminal
            | Act::Help
            | Act::Leader
            | Act::StopAgent
            | Act::Quit => return Ok(self.act(action)),
            _ => return Err(()),
        }
        Ok(None)
    }

    /// Moves the selection's end by `lines` (see [`Doc::select_by`]), saying
    /// so when a fold ends it.
    pub(super) fn select_by(&mut self, lines: isize) {
        if self.doc.select_by(lines) {
            self.message(AT_FOLD);
        }
    }

    /// Whether `action` can do anything in this view, wherever the keys
    /// are; the command panel and the menu leave out those that can't, and
    /// their keys say why when pressed.
    fn applies(&self, action: Act) -> bool {
        match action {
            _ if !self.applies_on_page(action) => false,
            Act::Stage | Act::Unstage | Act::Discard => self.uncommitted_shown().is_some(),
            Act::OpenReview => !self.piped && self.reviewing.plugin.is_some(),
            Act::SinceLastReview => self.reviewing.on_review(),
            Act::WholeReview => self.reviewing.found_plain(),
            Act::OpenTerminal
            | Act::TakeCheckpoint
            | Act::GoToDefinition
            | Act::CycleOverview
            | Act::ShowOverview
            | Act::ShowOutline
            | Act::ExplainChange => !self.piped,
            Act::CopyMap
            | Act::ShowMap
            | Act::ReadChange
            | Act::CheckChange
            | Act::AcceptDecision
            | Act::CommentDecision
            | Act::AskAboutDecision
            | Act::SuggestFix
            | Act::UndoDecision
            | Act::ShowDetails
            | Act::ScrollProofDown
            | Act::ScrollProofUp
            | Act::NextProof
            | Act::PrevProof
            | Act::SendFixes => self.overview_shown(),
            Act::ToggleAllFiles => self.snapshot(Side::New).is_ok(),
            Act::SendOpenThreads | Act::ConfirmSendOpenThreads => {
                !self.piped && self.open_threads() > 0
            }
            Act::SinceCheckpoint => {
                !self.piped && (self.checkpoint.is_some() || self.since_checkpoint.is_some())
            }
            Act::JumpBack => self.jumps.can_go(false) || self.can_go_back_to_overview(),
            Act::JumpForward => self.jumps.can_go(true),
            _ => true,
        }
    }

    /// Runs `action` for the pane with the keys.
    #[expect(
        clippy::too_many_lines,
        reason = "a dispatch: an arm per action or group of them"
    )]
    fn act(&mut self, action: Act) -> Option<Action> {
        if !self.make_way(action) {
            return None;
        }
        let height = isize::try_from(self.doc.height.max(1)).unwrap_or(isize::MAX);
        let half = (height / 2).max(1);
        let tree = self.pane == Pane::Tree;
        match action {
            Act::StopAgent => return self.stop_agent(),
            Act::AskAgent => return self.ask_agent(),
            Act::FixWithAgent => return self.fix_with_agent(),
            Act::SendOpenThreads => self.send_open_threads(),
            Act::ConfirmSendOpenThreads => self.ask_to_send(),
            Act::ScrollDown
            | Act::ScrollUp
            | Act::PageDown
            | Act::PageUp
            | Act::Top
            | Act::Bottom
            | Act::Open
            | Act::Collapse
            | Act::MarkViewed
            | Act::Cancel
            | Act::TreeWider
            | Act::TreeNarrower => {
                if tree {
                    return self.tree_action(action);
                }
                self.diff_action(action);
            }
            Act::Quit => return Some(Action::Quit),
            Act::ToggleAllFiles => self.toggle_all_files(),
            Act::CycleOverview => self.cycle_overview(),
            Act::ShowOverview => self.toggle_overview(),
            Act::ShowOutline => self.toggle_outline(),
            Act::ExplainChange => self.explain_change(),
            Act::CopyMap => return self.copy_map(),
            Act::ShowMap => self.show_map(),
            Act::ReadChange => self.read_change(),
            Act::CheckChange => self.check_change(),
            Act::AcceptDecision
            | Act::CommentDecision
            | Act::AskAboutDecision
            | Act::SuggestFix
            | Act::UndoDecision
            | Act::ShowDetails
            | Act::ScrollProofDown
            | Act::ScrollProofUp
            | Act::NextProof
            | Act::PrevProof => self.decide(action),
            Act::SendFixes => self.send_fixes_now(),
            // The all-files tree's version, from the tree.
            Act::CycleLayout if tree && self.all_files.is_some() && self.panel.is_none() => {
                self.all_files_other_side();
            }
            Act::SwitchPane => {
                if tree {
                    self.leave_panel();
                } else {
                    self.focus_tree();
                }
            }
            Act::ToggleTree => self.toggle_tree(),
            Act::OpenPicker => self.open_picker(),
            Act::JumpBack | Act::JumpForward => self.jump(action == Act::JumpForward),
            Act::GoToDefinition => self.go_to_definition(),
            Act::ShowInDiff
            | Act::OtherVersion
            | Act::References
            | Act::MoreUses
            | Act::CallsOnly
            | Act::UsesInDiff
            | Act::ClosePeek => {
                return self.peek_act(action);
            }
            Act::CloseFile => self.close_file(),
            Act::FilterTree => {
                self.close_panel();
                self.focus_tree();
                self.tree.editing = true;
            }
            Act::Search => self.start_search(),
            Act::ParentFolder => {
                // From the diff or the comments, the tree starts on the file
                // shown; in the tree, each `u` climbs a folder further.
                if !tree || self.close_panel() {
                    self.focus_tree();
                }
                self.tree.select_parent();
                self.rose_in_pages();
            }
            Act::NextChange | Act::PrevChange => {
                let (before, next) = (self.doc.document.pos.file, action == Act::NextChange);
                self.change(next);
                // On past files the tree's filter hides.
                if self.doc.document.pos.file != before
                    && !self.tree.in_scope(self.doc.document.pos.file)
                {
                    self.step_file(next);
                    let now = self.doc.document.pos.file;
                    if self.tree.in_scope(now) {
                        self.note_file(if next { "→" } else { "←" }, before, now);
                    } else {
                        self.doc.goto_file(before);
                    }
                }
            }
            Act::NextFile | Act::PrevFile => self.step_file(action == Act::NextFile),
            Act::Expand | Act::ToggleFull => self.unhide(action == Act::ToggleFull),
            Act::ToggleFileView => self.toggle_file_view(),
            Act::CycleLayout if self.doc.document.reading().is_some() => self.flip_side(),
            Act::CycleLayout
            | Act::ToggleWrap
            | Act::ToggleSyntax
            | Act::ToggleRendered
            | Act::CycleIndicators
            | Act::CycleModifiedLines
            | Act::CycleShows
            | Act::CycleTheme
            | Act::ToggleHighlight
            | Act::ToggleWhitespace
            | Act::ToggleLineNumbers
            | Act::ToggleHunkHeaders
            | Act::ToggleStatusBar
            | Act::ToggleCopyDecorations => return self.set_view(action),
            Act::Leader => self.open_commands(),
            Act::ToggleWatch => {
                let on = self.watch == Watch::Off;
                self.watch = if on { Watch::Starting } else { Watch::Off };
                self.remember("watch", on.to_string());
                self.message(if on {
                    "watch on: changes show as files do"
                } else {
                    "watch off: changes don't show until it's on"
                });
                return Some(Action::Watch(on));
            }
            Act::ToggleMouse => return Some(self.toggle_mouse()),
            Act::Edit => return self.edit(),
            Act::OpenTerminal => return Some(Action::OpenTerminal),
            Act::Stage => return self.edit_lines(Edit::Stage),
            Act::Unstage => return self.edit_lines(Edit::Unstage),
            Act::Discard => return self.edit_lines(Edit::Discard),
            Act::NextConflict
            | Act::PrevConflict
            | Act::KeepCurrent
            | Act::TakeIncoming
            | Act::KeepBoth
            | Act::TakeBase
            | Act::WriteResolution => {
                // Bound in the main table: no change to go on to instead.
                if let ControlFlow::Break(done) = self.conflict_act(action) {
                    return done;
                }
                self.message("no conflict that way");
            }
            Act::Comment
            | Act::SuggestChange
            | Act::CommentFile
            | Act::Comments
            | Act::NextThread
            | Act::PrevThread
            | Act::ToggleThread
            | Act::ToggleThreads
            | Act::MoveThread
            | Act::CommentInEditor
            | Act::CommentedFiles => return self.comment_action(action),
            // Bound outside the thread's table: on the thread there is.
            Act::Reply
            | Act::EditDraft
            | Act::DeleteDraft
            | Act::Resolve
            | Act::Adopt
            | Act::ApplySuggestion
            | Act::OpenOnHost => match self.thread_act(action) {
                Ok(done) => return done,
                Err(()) if self.target_thread().is_none() => {
                    self.message("no thread here; m goes to the next");
                }
                Err(()) => {}
            },
            Act::ClearResolved => self.clear_resolved(),
            Act::ReviewPull => return self.update_review(),
            Act::ReviewPost => return self.open_post(),
            Act::OpenReview => return self.open_review_picker(),
            Act::SinceLastReview => return self.toggle_since_review(),
            Act::SinceCheckpoint => return self.toggle_since_checkpoint(),
            Act::TakeCheckpoint if self.piped => self.message("a piped diff has no working tree"),
            Act::TakeCheckpoint => return Some(Action::TakeCheckpoint),
            Act::WholeReview => return self.toggle_whole_review(),
            Act::Help if self.overview_shown() => self.help = Some(Help::over_page()),
            Act::Help => self.help = Some(Help::default()),
            Act::ScrollRight | Act::ScrollLeft | Act::ScrollReset => self.scroll_code(action),
            Act::Select => self.start_selection(),
            Act::Copy if self.doc.comment_selection.is_some() => {
                let done = self.copy();
                if done.is_some() {
                    self.doc.comment_selection = None;
                }
                return done;
            }
            Act::Copy if self.doc.selection.is_some() => return self.copy(),
            Act::Copy => self.message("nothing selected; v selects lines"),
            Act::CopyPath => return self.copy_path(),
            Act::CopyAbsolutePath => return self.copy_full_path(),
            Act::CopyComment | Act::CopyThread => {
                return self.copy_thread(action == Act::CopyThread);
            }
            Act::CopyPrompt => return self.copy_prompt(),
            Act::HalfPageDown => self.scroll_diff(half),
            Act::HalfPageUp => self.scroll_diff(-half),
        }
        None
    }

    fn scroll_diff(&mut self, rows: isize) {
        self.doc.scroll(rows);
        self.scrolled = true;
    }

    /// `M`: takes the mouse, or leaves it to the terminal's own selection.
    fn toggle_mouse(&mut self) -> Action {
        self.mouse = !self.mouse;
        self.remember("mouse", self.mouse.to_string());
        self.press = None;
        self.drag_edge = None;
        self.message(if self.mouse {
            "mouse on: drag over code to select and copy it"
        } else {
            "mouse off: the terminal selects text itself"
        });
        Action::Mouse(self.mouse)
    }

    /// A view setting changed by its key or the command panel, and
    /// remembered for the next run.
    fn set_view(&mut self, action: Act) -> Option<Action> {
        match action {
            Act::CycleLayout => {
                self.view = match self.view {
                    View::Split => View::Unified,
                    View::Unified => View::Auto,
                    View::Auto => View::Split,
                };
                self.view_remembered = false;
                self.remember("view", config::choice_name(&self.view));
                self.relayout();
                if let Some(note) = self.state_note(action) {
                    self.message(note);
                }
            }
            Act::ToggleWrap => {
                self.wrap = !self.wrap;
                self.remember("wrap", self.wrap.to_string());
                self.relayout();
                self.message(if self.wrap {
                    "long lines wrap now"
                } else {
                    "long lines are cut: < and > scroll sideways"
                });
            }
            Act::ToggleSyntax => {
                self.doc.selection = None;
                self.doc.set_structural(!self.doc.document.structural);
                self.remember("syntax-diff", self.doc.document.structural.to_string());
                if self.doc.document.structural && self.doc.document.is_partial() {
                    self.message(
                        "the syntax diff needs both whole files; a piped diff has only its hunks",
                    );
                }
            }
            Act::ToggleRendered => self.toggle_rendered(),
            Act::CycleIndicators => {
                self.indicators = match self.indicators {
                    Indicators::Auto | Indicators::Background => Indicators::Bars,
                    Indicators::Bars => Indicators::Classic,
                    Indicators::Classic => Indicators::None,
                    Indicators::None => Indicators::Background,
                };
                self.remember("indicators", config::choice_name(&self.indicators));
                self.reload_theme();
                self.relayout();
            }
            Act::CycleModifiedLines => {
                self.modified_lines = match self.modified_lines {
                    ModifiedLines::Changed => ModifiedLines::AddedRemoved,
                    ModifiedLines::AddedRemoved => ModifiedLines::Changed,
                };
                self.remember("modified-lines", config::choice_name(&self.modified_lines));
                self.relayout();
            }
            Act::CycleShows => self.cycle_shows(),
            Act::CycleTheme => self.step_theme(false),
            Act::ToggleHighlight | Act::ToggleWhitespace => return self.rediff(action),
            Act::ToggleLineNumbers => {
                self.line_numbers = !self.line_numbers;
                self.remember("line-numbers", self.line_numbers.to_string());
                self.relayout();
            }
            Act::ToggleHunkHeaders => {
                self.hunk_headers = !self.hunk_headers;
                self.remember("hunk-headers", self.hunk_headers.to_string());
                self.relayout();
            }
            Act::ToggleStatusBar => {
                self.status_bar = match self.status_bar {
                    StatusBar::Bottom => StatusBar::Top,
                    StatusBar::Top => StatusBar::Bottom,
                };
                self.remember("status-bar", config::choice_name(&self.status_bar));
            }
            Act::ToggleCopyDecorations => {
                self.copy_decorations = !self.copy_decorations;
                self.remember("copy-decorations", self.copy_decorations.to_string());
            }
            _ => {}
        }
        None
    }

    /// `r`: rendered views on or off, from a file whose type has a
    /// renderer, which turning them on also needs installed; elsewhere a
    /// hint says why not.
    fn toggle_rendered(&mut self) {
        let on = !self.doc.document.rendered();
        if let Some(hint) = self.render_hint(on) {
            self.message(hint);
            return;
        }
        self.doc.selection = None;
        self.doc.set_rendered_mode(on);
        self.remember("rendered", on.to_string());
        self.message(format!("rendered view {}", if on { "on" } else { "off" }));
    }

    /// Why `r` does nothing on the file shown, if it doesn't: it has no
    /// renderer, or, with `installed`, its renderer isn't installed.
    fn render_hint(&mut self, installed: bool) -> Option<String> {
        let entry = self.doc.document.files().get(self.doc.document.pos.file)?;
        if matches!(entry.source(), Source::Piped(_)) {
            return Some("a piped diff has only its hunks; nothing to render".to_owned());
        }
        let path = entry.change().path.clone();
        let Some(name) = self.renderers.for_path(&path).map(str::to_owned) else {
            let what = plugin::extension(&path).map_or_else(
                || escape(path.rsplit(|&b| b == b'/').next().unwrap_or(&path)),
                |ext| format!(".{}", escape(ext)),
            );
            return Some(format!("no renderer for {what} (see docs/plugins.md)"));
        };
        (installed && self.program(&name).is_none()).then(|| {
            format!(
                "{}{name} isn't installed (see docs/plugins.md)",
                plugin::PREFIX
            )
        })
    }

    /// The renderer `name`, looked up on PATH the first time it's asked
    /// for this session.
    fn program(&mut self, name: &str) -> Option<Program> {
        if let Some((_, found)) = self.programs.iter().find(|(n, _)| n == name) {
            return found.clone();
        }
        let found = plugin::find(plugin::PREFIX, name);
        self.programs.push((name.to_owned(), found.clone()));
        found
    }

    /// Columns of a pane's text, about: what renderers are asked to fit.
    fn pane_text_width(&self) -> usize {
        let layout = &self.doc.layout;
        let width = layout.width.unwrap_or(80);
        let pane = if layout.split {
            width.saturating_sub(1) / 2
        } else {
            width
        };
        let numbers = match (layout.line_numbers, layout.split) {
            (false, _) => 0,
            (true, true) => 5,
            (true, false) => 10,
        };
        pane.saturating_sub(layout.lead_width() + numbers + layout.mark_width())
            .max(20)
    }

    /// Settles what the workers should render: the file shown, when
    /// rendered views are on, its type has a renderer that's installed
    /// and it has no rendering yet. A change of target cancels the one
    /// running. A new pane width drops renderings made for the old one.
    fn update_render(&mut self) {
        if self.renderers.is_empty() {
            return;
        }
        let width = self.pane_text_width();
        if width != self.render_width {
            self.render_width = width;
            self.doc.forget_renders(width);
            self.kept = false;
        }
        let target = self.render_target(width);
        let same = match (&target, &self.render) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.render_id += 1;
            let live = if target.is_some() {
                self.render_id
            } else {
                u64::MAX
            };
            self.live_render.store(live, Ordering::Relaxed);
            self.render = target;
        }
    }

    fn render_target(&mut self, width: usize) -> Option<RenderTarget> {
        let document = &self.doc.document;
        let pos = document.pos;
        if !document.rendered() || !document.missing(pos, pos).any(|m| m == Missing::Render) {
            return None;
        }
        let file = pos.file;
        let name = self
            .renderers
            .for_path(&document.files()[file].change().path)?
            .to_owned();
        let diff = Arc::clone(document.diff_of(file)?);
        let program = self.program(&name)?;
        Some(RenderTarget {
            file,
            diff,
            program,
            width,
            light: theme::color::is_light(self.background),
        })
    }

    /// What the status bar says about the file's rendering, when rendered
    /// views are on and its type has a renderer.
    fn render_note(&self) -> Option<String> {
        if !self.doc.document.rendered() || self.renderers.is_empty() {
            return None;
        }
        let entry = self.doc.document.files().get(self.doc.document.pos.file)?;
        let name = self.renderers.for_path(&entry.change().path)?;
        match entry.render() {
            Some(Render::Failed(reason)) => Some(format!("lines: {reason}")),
            None if self
                .render
                .as_ref()
                .is_some_and(|t| t.file == self.doc.document.pos.file) =>
            {
                Some("rendering…".to_owned())
            }
            None if self
                .programs
                .iter()
                .any(|(n, found)| n == name && found.is_none()) =>
            {
                Some(format!("lines: {}{name} isn't installed", plugin::PREFIX))
            }
            _ => None,
        }
    }

    /// The next file (previous, without `forward`) the tree's filter keeps;
    /// every file without one. Stays put when there's none.
    fn step_file(&mut self, forward: bool) {
        let start = self.doc.document.pos;
        self.tighten_lens();
        loop {
            let before = self.doc.document.pos.file;
            self.doc.step_file(forward);
            let now = self.doc.document.pos.file;
            if now == before {
                if !self.tree.in_scope(now) {
                    self.doc.goto_file(start.file);
                    self.message("no more files the tree's filter keeps");
                } else if start.file == now {
                    self.say_lens_edge(forward, "file");
                }
                break;
            }
            if self.tree.in_scope(now) {
                break;
            }
        }
        self.go_on_in_lens();
    }

    /// Typing into the tree's filter: `enter` keeps it as the scope of
    /// `f`/`n`, `esc` clears it.
    fn filter_key(&mut self, key: Key) {
        let mut filter = self.tree.filter().to_owned();
        match key {
            Key::Enter => {
                self.tree.editing = false;
                return;
            }
            Key::Esc => {
                self.tree.editing = false;
                filter.clear();
            }
            Key::Backspace => {
                filter.pop();
            }
            Key::Char(c) => filter.push(c),
            _ => return,
        }
        self.tree.set_filter(&filter);
        self.score_tree_filter();
        if let Some(Item::File(file) | Item::Under { file, .. }) = self.tree.step(0) {
            self.browse(file);
        }
    }

    /// `t`: the tree shown or hidden, remembered for the next run. On a
    /// narrow screen it opens over the diff, with the keys.
    fn toggle_tree(&mut self) {
        if self.tree_shown {
            self.show_tree(false);
            self.tree_awaits_width = false;
        } else if self.side_tree() {
            self.show_tree(true);
        } else {
            self.focus_tree();
        }
        // An overlay is a moment's look, not a choice for the next run.
        if self.side_tree() {
            self.remember("tree", if self.tree_shown { "show" } else { "hide" });
        }
    }

    /// Every theme, built-in and the user's, read again.
    fn load_themes(&mut self) {
        self.themes = theme::available()
            .into_iter()
            .map(|(name, _)| {
                let theme =
                    Theme::load(&name, &mut Vec::new()).unwrap_or_else(|_| Theme::default_theme());
                (name, theme)
            })
            .collect();
    }

    /// The next theme, or with `back` the one before, made the choice.
    fn step_theme(&mut self, back: bool) {
        if !self.color {
            self.message("colors are off; themes don't show");
            return;
        }
        if self.themes.is_empty() {
            self.load_themes();
        }
        let names: Vec<&str> = self.themes.iter().map(|(n, _)| n.as_str()).collect();
        if let Some(name) = theme::step_name(&names, &self.theme_name, back).map(str::to_owned) {
            self.theme_name.clone_from(&name);
            self.remember("theme", name);
            self.reload_theme();
        }
    }

    /// The theme again, tinted for the indicators: after another theme was
    /// picked or the indicators changed.
    fn reload_theme(&mut self) {
        if !self.color {
            return;
        }
        if self.themes.is_empty() {
            self.load_themes();
        }
        let mut theme = match self.themes.iter().find(|(n, _)| *n == self.theme_name) {
            Some((_, theme)) => theme.clone(),
            None => Theme::load(&self.theme_name, &mut Vec::new())
                .unwrap_or_else(|_| Theme::default_theme()),
        };
        if self.indicators == Indicators::Background {
            theme.tint(self.background);
        }
        self.theme = theme;
        self.screen.invalidate();
    }

    /// Highlighting or whitespace toggled: every file is diffed again with
    /// the new settings.
    fn rediff(&mut self, action: Act) -> Option<Action> {
        if self.piped {
            self.message("a piped diff is shown as it came, without highlighting");
            return None;
        }
        if action == Act::ToggleHighlight {
            self.highlight = !self.highlight;
            self.doc.set_highlight(self.highlight);
            if let Some(comments) = &mut self.comments {
                comments.set_highlight(self.highlight);
            }
            self.remember("highlight", self.highlight.to_string());
        } else {
            self.whitespace = if self.whitespace == Whitespace::Exact {
                Whitespace::IgnoreAll
            } else {
                Whitespace::Exact
            };
            let all = self.whitespace == Whitespace::IgnoreAll;
            self.remember("ignore-all-space", all.to_string());
            self.remember("ignore-space-change", "false");
        }
        self.doc.document.restale();
        self.count_pass = true;
        self.overview_stale();
        self.read_uses();
        Some(Action::Rediff {
            highlight: self.highlight,
            whitespace: self.whitespace,
        })
    }

    /// `x`, or `X` (`full`): more of the unchanged lines, which a piped
    /// diff doesn't have. `x` reveals some in this file for this run; `X`
    /// switches every file and is remembered. In file view `x` opens the
    /// hidden lines of a change in place, or folds them.
    fn unhide(&mut self, full: bool) {
        if self.doc.document.is_partial() || (full && self.piped) {
            self.message("a piped diff has only its hunks; the lines between them aren't in it");
        } else if !full && self.doc.document.reading().is_some() {
            let tapped = self.take_tapped().map(|(pos, _)| pos);
            if let Ok(toggled) = self.doc.toggle_run(tapped) {
                self.say_run(toggled);
            }
        } else if full && self.doc.document.reading().is_some() {
            // The rows don't change while files show whole anyway.
            let document = &mut self.doc.document;
            document.full = !document.full;
            let full = document.full;
            self.remember("context", self.context_name(full));
            let now = if full { "whole files" } else { "changes only" };
            self.message(format!("{now} applies once file view is off"));
        } else if full {
            let before = self.doc.document.full;
            self.doc.toggle_full();
            let full = self.doc.document.full;
            if full != before {
                self.remember("context", self.context_name(full));
                self.message(if full {
                    "whole files"
                } else {
                    "changes only, with the lines around them"
                });
            }
        } else if !self.doc.expand_target() {
            self.message("no hidden lines here");
        }
    }

    /// The `context` to remember: `full`, or the lines `X` goes back to.
    fn context_name(&self, full: bool) -> String {
        if full {
            "full".to_owned()
        } else {
            self.context_lines.to_string()
        }
    }

    /// `l`: file view on, reading the new side, or off. Not remembered:
    /// the next run, perhaps in another repository, shows the diff.
    fn toggle_file_view(&mut self) {
        if self.piped {
            self.message(NO_FILE_VIEW);
            return;
        }
        let on = self.doc.document.reading().is_none();
        self.read(on.then_some(Side::New));
        if on {
            let flip = (self.key_for(false, Act::CycleLayout))
                .map(|k| format!(" · {k} shows {}", self.version_name(Side::Old)))
                .unwrap_or_default();
            let read = self.version_name(Side::New);
            self.message(format!("file view on · reading {read}{flip}"));
        } else {
            self.message("file view off: the diff again");
        }
    }

    /// What opening or folding a change's hidden lines in file view did,
    /// as [`Doc::toggle_run`] says, with the keys for what's next; that
    /// there's none on screen for `None`.
    pub(super) fn say_run(&mut self, toggled: Option<(usize, bool)>) {
        let Some(read) = self.doc.document.reading_of(self.doc.document.pos.file) else {
            return;
        };
        let flip = (self.key_for(false, Act::CycleLayout))
            .map(|k| format!(" · {k} shows {}", self.version_name(read.other())))
            .unwrap_or_default();
        let key = |does: &str| {
            (self.key_for(false, Act::Expand))
                .map(|k| format!(" · {k} {does} them"))
                .unwrap_or_default()
        };
        let what = if read == Side::New {
            "removed"
        } else {
            "added"
        };
        let said = match toggled {
            Some((n, open)) => {
                let s = if n == 1 { "" } else { "s" };
                let (now, does) = if open {
                    ("shown here", "hides")
                } else {
                    ("hidden", "shows")
                };
                format!("{n} line{s} {what} {now}{}{flip}", key(does))
            }
            None => format!("no {what} lines on screen{flip}"),
        };
        self.message(said);
    }

    /// `s` in file view: the other side.
    fn flip_side(&mut self) {
        let Some(side) = self.doc.document.reading() else {
            return;
        };
        self.read(Some(side.other()));
        self.message(format!(
            "file view · reading {}",
            self.version_name(side.other())
        ));
    }

    /// The command panel's file view row stepped forward, or with `back`
    /// backward, round the diff, file view at the newer version and at the
    /// older one.
    pub(super) fn cycle_file_view(&mut self, back: bool) {
        if self.piped {
            self.message(NO_FILE_VIEW);
            return;
        }
        let order = [None, Some(Side::New), Some(Side::Old)];
        let now = self.doc.document.reading();
        let at = order.iter().position(|&r| r == now).unwrap_or(0);
        let next = order[(at + if back { 2 } else { 1 }) % 3];
        self.read(next);
    }

    /// Reads every file on `side` alone, or both sides again. The search's
    /// matches were found on other lines, so it starts over.
    fn read(&mut self, side: Option<Side>) {
        self.doc.set_reading(side);
        if side.is_some() {
            self.leave_words();
        }
        // Rows of the side read before: another line is on them now.
        self.tapped = None;
        self.anchor = None;
        self.restart_search();
        self.dirty = true;
        self.kept = false;
    }

    /// A move while the diff has the keys; tree actions do nothing here.
    fn diff_action(&mut self, action: Act) {
        let height = isize::try_from(self.doc.height.max(1)).unwrap_or(isize::MAX);
        match action {
            Act::ScrollDown => self.scroll_diff(1),
            Act::ScrollUp => self.scroll_diff(-1),
            Act::PageDown => self.scroll_diff(height),
            Act::PageUp => self.scroll_diff(-height),
            Act::Top => self.doc.document.top(),
            Act::Bottom => self.doc.bottom(),
            // A peek without the keys is the last layer but for the lens.
            Act::Cancel if self.doc.def_peek().is_some() => self.close_peek(),
            Act::Cancel if self.lens.is_some() => self.leave_lens(),
            Act::Cancel if self.is_beside() => self.back_to_part(),
            Act::Cancel if self.esc_leads_back() && self.back_to_overview() => {}
            // Nothing left to back out of.
            Act::Cancel => {
                let quit = self
                    .key_name(Act::Quit)
                    .unwrap_or_else(|| "ctrl+c".to_owned());
                self.message(format!("press {quit} to quit"));
            }
            _ => {}
        }
    }

    /// `n` (or `N`, not `next`): the next change, saying so when it's in
    /// another file.
    fn change(&mut self, next: bool) {
        let from = self.doc.document.pos.file;
        if next && self.ends_page() {
            return;
        }
        let gone = match (&self.lens, next) {
            (Some(_), _) => self.read_lens(next),
            (None, true) => self.doc.next_change(),
            (None, false) => self.doc.prev_change(),
        };
        let arrow = if next { "→" } else { "←" };
        match gone {
            Ok(Some(file)) => self.note_file(arrow, from, file),
            Ok(None) => {}
            Err(()) if next && self.say_page_end() => {}
            Err(()) => self.say_lens_edge(next, "change"),
        }
    }

    /// Says which file `n` or `N` moved to, or which commit when it moved
    /// into another, until the next key or click.
    fn note_file(&mut self, arrow: &str, from: usize, file: usize) {
        let commit = self.doc.document.commit_of(file);
        if commit != self.doc.document.commit_of(from)
            && let Some(c) = commit
        {
            let document = &self.doc.document;
            let label = escape(&document.files()[document.commits()[c]].change().path);
            let total = self.doc.document.commits().len();
            self.message(format!("{arrow} commit {}/{total}: {label}", c + 1));
        } else {
            let path = escape(&self.doc.document.files()[file].change().path);
            self.message(format!("{arrow} now in {path}"));
        }
        self.says_where = true;
    }

    /// `<`, `>` and `0`: the code scrolls sideways, as far as the widest
    /// line on screen needs.
    fn scroll_code(&mut self, action: Act) {
        if self.wrap {
            self.message("long lines wrap; W turns wrapping off to scroll sideways");
            return;
        }
        self.scroll = match action {
            Act::ScrollRight if self.scroll + SCROLL_COLUMNS < self.doc.widest() => {
                self.scroll + SCROLL_COLUMNS
            }
            Act::ScrollLeft => self.scroll.saturating_sub(SCROLL_COLUMNS),
            Act::ScrollReset => 0,
            _ => self.scroll,
        };
        self.doc.layout.scroll = self.scroll;
    }

    /// `v`: selects from the row last tapped when it's on screen, or from
    /// the first line of code on screen.
    fn start_selection(&mut self) {
        if self.pane == Pane::Tree {
            self.pane = Pane::Diff;
            if !self.side_tree() {
                self.show_tree(false);
            }
        }
        let tapped = self.take_tapped();
        self.doc.set_focus(None);
        self.doc.comment_selection = None;
        if !self.doc.select(tapped) {
            self.message("no lines of code here to select");
        }
    }

    /// The row last tapped, if it's still on screen; used once.
    fn take_tapped(&mut self) -> Option<(Pos, Side)> {
        let tapped = self.tapped_shown();
        self.tapped = None;
        tapped
    }

    /// The row last tapped, if it's still on screen, kept for its use.
    fn tapped_shown(&mut self) -> Option<(Pos, Side)> {
        let tapped = self.tapped;
        tapped.filter(|(pos, _)| (0..self.doc.height).any(|y| self.doc.row_at(y) == Some(*pos)))
    }

    /// `y`: the selected lines on the clipboard, or the Markdown of the
    /// text selected in a comment.
    fn copy(&mut self) -> Option<Action> {
        if self.doc.comment_selection.is_some() {
            let (text, whole) = self.doc.comment_selected()?;
            if text.is_empty() {
                return None;
            }
            let note = if whole {
                "copied a comment".to_owned()
            } else {
                format!(
                    "copied {} of a comment",
                    session::plural(text.chars().count(), "char")
                )
            };
            return self.copy_text(text, note);
        }
        let copied = self.doc.selected(self.copy_decorations)?;
        if copied.text.len() > term::MAX_CLIPBOARD_BYTES {
            self.message(format!(
                "{} lines are too many to copy: {}KB, over the {}KB a copy can hold",
                copied.lines,
                copied.text.len() / 1000,
                term::MAX_CLIPBOARD_BYTES / 1000
            ));
            return None;
        }
        let (n, unit) = match copied.chars {
            Some(chars) => (chars, "char"),
            None => (copied.lines, "line"),
        };
        let mut note = format!("copied {}", session::plural(n, unit));
        if copied.decorated {
            note.push_str(" with decorations");
        }
        if copied.hidden > 0 {
            let _ = write!(note, ", {} of them hidden", copied.hidden);
        }
        if copied.missing > 0 {
            let _ = write!(
                note,
                "; {} lines between hunks aren't in the piped diff",
                copied.missing
            );
        }
        Some(Action::Copy {
            text: copied.text,
            note,
        })
    }

    /// `text` on the clipboard, saying `note`, unless it's more than a copy
    /// can hold.
    fn copy_text(&mut self, text: String, note: String) -> Option<Action> {
        if text.len() > term::MAX_CLIPBOARD_BYTES {
            self.message(format!(
                "too much to copy: {}KB, over the {}KB a copy can hold",
                text.len() / 1000,
                term::MAX_CLIPBOARD_BYTES / 1000
            ));
            return None;
        }
        Some(Action::Copy {
            text: text.into_bytes(),
            note,
        })
    }

    /// `copy_comment`: the focused thread's comment last clicked, else its
    /// first, as written; `copy_thread` (`whole`): the thread, each comment
    /// under its author and date.
    fn copy_thread(&mut self, whole: bool) -> Option<Action> {
        let Some(thread) = self.target_thread() else {
            self.message("no thread focused to copy; m goes to the next");
            return None;
        };
        if whole {
            let note = format!(
                "copied a thread of {}",
                session::plural(thread.comments.len(), "comment")
            );
            return self.copy_text(model::text::thread_text(&thread), note);
        }
        let clicked = self
            .tapped_comment
            .as_ref()
            .filter(|(root, _)| *root == thread.root)
            .and_then(|(_, id)| thread.comments.iter().find(|n| n.id == *id));
        let text = clicked
            .or_else(|| thread.comments.first())?
            .text
            .trim_end_matches(['\n', '\r']);
        self.copy_text(text.to_owned(), "copied a comment".to_owned())
    }

    /// `copy_prompt`: the focused thread, else the selected lines, as a
    /// prompt for a coding agent.
    fn copy_prompt(&mut self) -> Option<Action> {
        let made = if let Some(thread) = self.target_thread() {
            (self.thread_prompt(&thread.root, &thread.at, false))
                .map(|made| made.map(|(made, what)| (made, what.to_owned())))
        } else if self.doc.selection.is_some() {
            self.doc
                .comment_target(None)
                .and_then(|(file, side, lines)| {
                    let n = lines.len();
                    let loaded = self.doc.document.file(file)?;
                    let made = prompt::selection(
                        model::line_diff(loaded),
                        side,
                        lines,
                        prompt::Definitions::Found(model::line_scopes(loaded)),
                    );
                    Some(Ok((made, session::plural(n, "line"))))
                })
        } else {
            Some(Err(
                "nothing to copy as a prompt: focus a thread, or v selects lines",
            ))
        };
        match made? {
            Ok((made, what)) => {
                let mut note = format!("copied {what} as a prompt");
                if made.trimmed {
                    let _ = write!(note, ", cut to fit {}KB", prompt::MAX_BYTES >> 10);
                }
                self.copy_text(made.text, note)
            }
            Err(why) => {
                self.message(why);
                None
            }
        }
    }

    /// The thread with first comment `root`, shown `at`, as a prompt, on
    /// its file's diff when it's loaded, for an agent that reads the
    /// working tree, or with `copied` a copy of the change.
    fn thread_prompt(
        &self,
        root: &str,
        at: &model::At,
        copied: bool,
    ) -> Option<Result<(prompt::Prompt, &'static str), &'static str>> {
        let comments = self.comments.as_ref()?;
        let list = comments.thread(root);
        if list.is_empty() {
            return Some(Err(
                "a thread on another branch can't be made a prompt; move it here first",
            ));
        }
        let file = (comments.home_of(root))
            .and_then(|path| comments.file_of(path.as_bytes()))
            .and_then(|file| self.doc.document.file(file));
        let diff = file.map(model::line_diff);
        let definitions =
            prompt::Definitions::Found(file.map(model::line_scopes).unwrap_or_default());
        // A review opened by its id, as the changes to the working tree
        // check: the one plain `dffy` found is the branch checked out.
        let elsewhere = !copied
            && (self.checkout())
                .zip(self.head.as_ref())
                .is_some_and(|(checkout, head)| *head != checkout.head);
        let fixes = list[0].purpose == Some(Purpose::Fix);
        let says = prompt::Says {
            elsewhere,
            prove: fixes.then_some(self.prove_fixes),
        };
        let made = prompt::thread(&list, at, diff.map(|d| &**d), definitions, says);
        Some(Ok((made, "a thread")))
    }

    /// What came of `open_terminal`: where no tab opened at `dir`, a `cd`
    /// there goes on the clipboard instead.
    fn terminal_opened(&mut self, dir: &Path, opened: Result<String, String>) -> Option<Action> {
        match opened {
            Ok(note) => {
                self.message(note);
                None
            }
            Err(why) => {
                let cd = crate::terminal::cd(dir);
                Some(Action::Copy {
                    note: format!("{why}; copied {}", escape(&cd)),
                    text: cd,
                })
            }
        }
    }

    /// `Y`: the path of the file shown, as the repository has it.
    fn copy_path(&mut self) -> Option<Action> {
        let entry = self.doc.document.files().get(self.doc.document.pos.file)?;
        let path = match &entry.source() {
            Source::Commit(commit) => commit.id.as_ref()?.as_bytes().into(),
            Source::Page { .. } => {
                self.message("the conversation has no path");
                return None;
            }
            _ => entry.change().path.clone(),
        };
        Some(Action::Copy {
            note: format!("copied {}", escape(&path)),
            text: path.into(),
        })
    }

    /// Where the file shown is on disk, which the loop knows.
    fn copy_full_path(&mut self) -> Option<Action> {
        let entry = self.doc.document.files().get(self.doc.document.pos.file)?;
        if entry.is_commit() {
            self.message(if entry.is_page() {
                "the conversation has no file on disk"
            } else {
                "a commit has no file on disk"
            });
            return None;
        }
        Some(Action::CopyFullPath(entry.change().path.clone()))
    }

    /// An action while the tree has the keys.
    fn tree_action(&mut self, action: Act) -> Option<Action> {
        let moved = match action {
            Act::ScrollDown => self.tree.step(1),
            Act::ScrollUp => self.tree.step(-1),
            Act::PageDown => self.tree.page(true),
            Act::PageUp => self.tree.page(false),
            Act::Top => self.tree.step(isize::MIN),
            Act::Bottom => self.tree.step(isize::MAX),
            Act::Open if self.open_lens() => None,
            Act::Open => {
                match self.tree.item() {
                    Some(Item::File(file)) => self.open_file_row(file),
                    Some(Item::Under { file, at }) => self.open_under(file, at),
                    Some(Item::Path(i)) => return self.open_all_path(i),
                    Some(
                        Item::Dir { open } | Item::Commit { open, .. } | Item::Page { open, .. },
                    ) => self.tree.set_open(!open),
                    // The overview says the rest of who wrote it.
                    Some(Item::Author) => self.show_page(),
                    Some(Item::Beside) => return self.open_beside(false),
                    None if self.tree.paged() => self.message("no change here to go to"),
                    None => {}
                }
                None
            }
            Act::Collapse => {
                match self.tree.item() {
                    Some(
                        Item::Dir { open: true }
                        | Item::Commit { open: true, .. }
                        | Item::Page { open: true, .. },
                    ) => self.tree.set_open(false),
                    _ if self.tree.close_fold() || self.tree.close_file() => {}
                    _ => {
                        self.tree.select_parent();
                        self.rose_in_pages();
                    }
                }
                None
            }
            Act::MarkViewed => self.mark_row(),
            Act::Cancel if !self.tree.filter().is_empty() || self.tree.limited() => {
                self.tree.set_commented(None);
                self.tree.set_filter("");
                self.score_tree_filter();
                self.message("tree filter cleared");
                None
            }
            Act::Cancel if self.esc_leads_back() && self.back_to_overview() => None,
            Act::Cancel if !self.side_tree() => {
                self.show_tree(false);
                None
            }
            Act::Cancel => {
                self.pane = Pane::Diff;
                None
            }
            Act::TreeWider | Act::TreeNarrower => {
                self.resize_tree(action == Act::TreeWider);
                None
            }
            _ => None,
        };
        if let Some(item) = moved {
            self.show_row(item);
        }
        None
    }

    /// Shows `file` in the diff and gives the diff the keys; an overlay
    /// tree closes. Another file than the one shown is a jump, which back
    /// returns from.
    fn open(&mut self, file: usize) {
        self.leave_for(file);
        self.show_entry(file);
    }

    /// [`App::open`] with the jump, if it's one, kept already.
    fn show_entry(&mut self, file: usize) {
        self.leave_lens_for(file);
        self.doc.goto_file(file);
        self.leave_panel();
    }

    /// Gives the diff the keys; a left panel over it closes.
    fn leave_panel(&mut self) {
        self.leave_overview();
        self.pane = Pane::Diff;
        if !self.side_tree() {
            self.show_tree(false);
        }
    }

    /// `e`: the file in the editor at the line last tapped, as `v` starts
    /// there, else at the top line.
    fn edit(&mut self) -> Option<Action> {
        let tapped = self.take_tapped().map(|(pos, _)| pos);
        let file = tapped.map_or(self.doc.document.pos.file, |pos| pos.file);
        let entry = self.doc.document.files().get(file)?;
        if entry.is_commit() {
            self.message(if entry.is_page() {
                "the conversation has no file to open"
            } else {
                "a commit has no file to open"
            });
            return None;
        }
        let change = &entry.change();
        if change.new.is_none() {
            self.message("this file is deleted; there's nothing to open");
            return None;
        }
        let path = change.path.clone();
        // The new side's line, the next one after a row of the old side's
        // alone.
        let line = match tapped {
            Some(pos) => self.doc.line_at(pos),
            None => self.doc.line_at_top(),
        };
        Some(Action::Edit { path, line })
    }

    /// The editor exited cleanly on the working tree's file at `path`
    /// (see [`Action::Edit`]), having `changed` it or not. Says so when
    /// the view shows another version of it, and reads a changed one again
    /// where the view shows the working tree's: a file opened outside the
    /// diff here, which a refresh may not reach. Returns whether the
    /// diff's list is to be read again for it.
    pub(crate) fn edited(&mut self, path: &BString, changed: bool) -> bool {
        let (file, shown) = if let Some(file) = self.listed_entry(path.as_ref()) {
            let side = self.doc.document.reading_of(file).unwrap_or(Side::New);
            (file, self.snapshot(side).ok().map(|at| (side, at)))
        } else if let Some(file) = self.unchanged_file(path.as_ref()) {
            // One opened for its comments shows the working tree's.
            let side = self.opened.get(path).copied();
            (file, side.and_then(|s| Some((s, self.snapshot(s).ok()?))))
        } else {
            return false;
        };
        if let Some((side, _)) = shown.filter(|&(_, at)| at != Snapshot::Worktree) {
            // The version's name last, where a cut takes it.
            let name = self.version_name(side);
            self.message(format!("editing the working tree · view: {name}"));
        }
        if !changed {
            return false;
        }
        let entry = &self.doc.document.files()[file];
        let on_disk = [entry.change().old, entry.change().new]
            .iter()
            .any(|side| matches!(side, Some(dffy_core::git::Side::Worktree { .. })));
        if !on_disk {
            return false;
        }
        if entry.is_unchanged() {
            self.doc.document.reread(file);
            self.dirty = true;
            return false;
        }
        true
    }

    /// The name of the version the diff's `side` is (see
    /// [`App::side_name`]); for two paths compared, the path as typed;
    /// `old version` or `new version` for a piped diff.
    pub(super) fn version_name(&self, side: Side) -> String {
        match (self.snapshot(side), &self.versions) {
            (Ok(at), _) => self.side_name(side, at),
            (Err(_), Some(names)) => names[side.index()].clone(),
            (Err(_), None) if side == Side::Old => "old version".to_owned(),
            (Err(_), None) => "new version".to_owned(),
        }
    }

    /// What the version the diff's `side` is means, in a few plain words,
    /// for where one is picked: `your files now` for the working tree,
    /// `staged` for the index, `last commit` for HEAD, else `before` or
    /// `after` for the older or newer revision. `None` for paths compared
    /// outside git and a piped diff, whose names say it all.
    pub(super) fn version_meaning(&self, side: Side) -> Option<&'static str> {
        let at = self.snapshot(side).ok()?;
        Some(match at {
            Snapshot::Worktree => "your files now",
            Snapshot::Index => "staged",
            Snapshot::Tree(_) if self.side_name(side, at) == "HEAD" => "last commit",
            Snapshot::Tree(_) if side == Side::Old => "before",
            Snapshot::Tree(_) => "after",
        })
    }

    /// The version the diff's `side` is, named, and with what it means
    /// where there's that (see [`App::version_meaning`]):
    /// `HEAD · last commit`.
    pub(super) fn version_choice(&self, side: Side) -> String {
        let name = self.version_name(side);
        match self.version_meaning(side) {
            Some(meaning) => format!("{name} · {meaning}"),
            None => name,
        }
    }

    /// The name of `at`, the diff's `side`, as typed where it can be:
    /// `working tree`, `index`, `HEAD`, `v6.1`, `abc1234^` for the parent
    /// of a commit shown, the merge base of `a...b` or `--merge-base`, a
    /// long id cut short. What the view shows where nothing names it.
    pub(super) fn side_name(&self, side: Side, at: Snapshot) -> String {
        match at {
            Snapshot::Index => return "index".to_owned(),
            Snapshot::Worktree => return "working tree".to_owned(),
            Snapshot::Tree(_) => {}
        }
        let short = |rev: &str| -> String {
            let id = rev.len() >= 12 && rev.bytes().all(|b| b.is_ascii_hexdigit());
            if id {
                rev[..7].to_owned()
            } else {
                rev.to_owned()
            }
        };
        // `-R` takes the revisions typed the other way round.
        let typed_side = if self.reverse { side.other() } else { side };
        let typed = self.selected.as_ref().and_then(|(revisions, _)| {
            let or_head = |r: &str| {
                if r.is_empty() {
                    "HEAD".to_owned()
                } else {
                    short(r)
                }
            };
            let base = |a: &str, b: &str| format!("merge base of {a} and {b}");
            let (old, new) = match revisions.revs.as_slice() {
                _ if revisions.since_checkpoint.is_some() => {
                    ("checkpoint".to_owned(), String::new())
                }
                [] => ("HEAD".to_owned(), String::new()),
                [one] if one.ends_with("^!") => {
                    let commit = short(one.trim_end_matches("^!"));
                    (format!("{commit}^"), commit)
                }
                [one] if one.contains("...") => {
                    let (a, b) = one.split_once("...")?;
                    (base(&or_head(a), &or_head(b)), or_head(b))
                }
                [one] if one.contains("..") => {
                    let (a, b) = one.split_once("..")?;
                    (or_head(a), or_head(b))
                }
                [one] if revisions.merge_base => (base(&short(one), "HEAD"), String::new()),
                [one] => (short(one), String::new()),
                [a, b, ..] if revisions.merge_base => (base(&short(a), &short(b)), short(b)),
                [a, b, ..] => (short(a), short(b)),
            };
            Some(match typed_side {
                Side::Old => old,
                Side::New => new,
            })
        });
        typed
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.description.clone())
    }

    /// The search's scan of the file shown, once it's diffed (a page has
    /// only its comments) and until its matches are in for the lines it
    /// shows now.
    fn find_job(&self) -> Option<Job> {
        let search = self.search.as_ref().filter(|s| !s.needle.text.is_empty())?;
        let file = self.doc.document.pos.file;
        let document = &self.doc.document;
        let (diff, hidden) = if document.files().get(file)?.is_page() {
            (None, Vec::new())
        } else {
            let diff = Arc::clone(document.diff_of(file)?);
            (Some(diff), document.hidden_lines(file)?)
        };
        let blocks_version = document.blocks_version(file);
        let reading = document.reading_in(file);
        if (document.search.as_ref()).is_some_and(|m| {
            m.file == file
                && m.hidden == hidden
                && m.blocks_version == blocks_version
                && m.reading == reading
        }) {
            return None;
        }
        Some(Job::Find {
            file,
            version: self.version(file),
            diff,
            hidden,
            reading,
            blocks: document.search_blocks(file),
            blocks_version,
            needle: Arc::clone(&search.needle),
            id: search.id,
            live: Arc::clone(&self.live_search),
        })
    }

    /// Work for the pool, most wanted first: go to definition's lookup and
    /// what it waits on, then [`App::file_jobs`], then the peek's text
    /// search and search for uses, which read many files, then the
    /// outline's. The listing and score of the files the diff doesn't list
    /// come first while the picker covers the diff, else after the diffs on
    /// screen.
    pub(crate) fn jobs(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = (self.peek_jobs().chain(self.file_jobs()))
            .chain(self.peek_late_jobs())
            .collect();
        let on_screen =
            |j: &Job| matches!(j, Job::Diff { file, .. } if self.visible.contains(file));
        let first = jobs.iter().position(on_screen).unwrap_or(0);
        let after = first + jobs[first..].iter().take_while(|j| on_screen(j)).count();
        let at = if self.picker.is_some() { 0 } else { after };
        let end = self.doc.document.files().len();
        let near = self.visible.start.saturating_sub(PREFETCH_BEHIND)
            ..(self.visible.end + PREFETCH_AHEAD).min(end);
        jobs.splice(
            at..at,
            (self.skim_jobs(near).into_iter())
                .chain(self.lens_jobs())
                .chain(self.opening_jobs()),
        );
        if self.tree.outlined() {
            jobs.extend(self.overview_jobs());
            jobs.extend(self.outline_jobs());
        }
        jobs
    }

    /// The files' work, most wanted first: diffs of files on screen,
    /// comments placed again on files loaded, the search's scan of the
    /// file shown, emphasis for hunks on screen,
    /// highlighting of revealed lines on screen, the definitions of the
    /// file shown once it's highlighted, syntax diffs of files on
    /// screen when that view is on, the peek's code, diffs of nearby
    /// files, then the search's counts of the other files.
    fn file_jobs(&self) -> Vec<Job> {
        let files = self.doc.document.files();
        let highlight = self.comments.as_ref().is_some_and(Comments::highlight);
        // Only a file on screen leaves its lost code to a placement after.
        let diff = |file: usize| {
            files[file].wants_diff().then(|| Job::Diff {
                file,
                version: files[file].version(),
                change: files[file].change().clone(),
                piped: match &files[file].source() {
                    Source::Piped(piped) => Some(Arc::clone(piped)),
                    Source::Repo | Source::Commit(_) | Source::Page { .. } | Source::Unchanged => {
                        None
                    }
                },
                choices: files[file].choices().cloned(),
                unchanged: files[file].is_unchanged(),
                paint: highlight && !self.visible.contains(&file),
            })
        };
        let mut jobs: Vec<Job> = self.visible.clone().filter_map(diff).collect();
        // Comments placed again after they changed, on a file loaded.
        let pending = (self.comments.as_ref()).map_or_else(Vec::new, |c| c.pending(files));
        jobs.extend(pending.iter().filter_map(|&file| {
            let comments = self.comments.as_ref()?;
            Some(Job::Place(PlaceJob {
                file,
                version: files[file].version(),
                annotated: comments.annotated(&files[file].change().path)?,
                diff: Arc::clone(model::line_diff(files[file].file()?)),
                paint: highlight,
            }))
        }));
        jobs.extend(self.find_job());
        let mut structural = None;
        for (file, missing) in self.doc.missing() {
            let Some(loaded) = files.get(file).and_then(|e| e.file()) else {
                continue;
            };
            let version = files[file].version();
            let diff = Arc::clone(loaded.diff());
            match missing {
                Missing::Emphasis(hunk) => jobs.push(Job::Emphasis {
                    file,
                    version,
                    hunk,
                    diff,
                    syntax: loaded.syntax().cloned(),
                }),
                Missing::GapSyntax(gap, side) => {
                    jobs.extend(loaded.syntax().map(|syntax| Job::GapSyntax {
                        file,
                        version,
                        gap,
                        side,
                        lines: loaded.gap_lines(gap, side),
                        diff,
                        syntax: Arc::clone(syntax),
                    }));
                }
                Missing::Scopes => {
                    jobs.extend(loaded.syntax().map(|syntax| Job::Scopes {
                        file,
                        version,
                        diff,
                        syntax: Arc::clone(syntax),
                    }));
                }
                Missing::Structural => {
                    structural = Some(Job::Structural {
                        file,
                        version,
                        diff,
                    });
                }
                // The render target, settled before the frame, asks for it.
                Missing::Render => {}
            }
        }
        jobs.extend(self.render.as_ref().map(|target| {
            Job::Render(RenderJob {
                file: target.file,
                version: self.version(target.file),
                diff: Arc::clone(&target.diff),
                program: target.program.clone(),
                width: target.width,
                light: target.light,
                id: self.render_id,
                live: Arc::clone(&self.live_render),
            })
        }));
        jobs.extend(structural.into_iter().chain(self.peek_code_job()));
        let ahead = self.visible.end..(self.visible.end + PREFETCH_AHEAD).min(files.len());
        let behind = self.visible.start.saturating_sub(PREFETCH_BEHIND)..self.visible.start;
        let near = behind.start..ahead.end;
        jobs.extend(ahead.chain(behind).filter_map(diff));
        // Diffs of files with comments, to place them: the panel lists
        // those not found on a line.
        jobs.extend(
            pending
                .into_iter()
                .filter(|f| !near.contains(f))
                .filter_map(diff),
        );
        jobs.extend(self.search_jobs());
        jobs
    }
}

/// How `hint` reads with the key that does it here, as `p to update`;
/// `None` when no key does.
pub(super) fn hint_words(keys: &Keys, hint: Hint) -> Option<String> {
    let key = |action| {
        keys.chords(false, action)
            .next()
            .map(crate::keys::Chord::name)
    };
    Some(match hint {
        Hint::Update => format!("{} to update", key(Act::ReviewPull)?),
        Hint::Submit => format!("{} submits", key(Act::ReviewPost)?),
        Hint::OpenPosted => format!("{} opens it", review::OPEN_POSTED),
        Hint::GoToUnposted => format!("{} goes to them", review::GO_TO_UNPOSTED),
        Hint::StepThreads => format!(
            "{}/{} go between threads",
            key(Act::NextThread)?,
            key(Act::PrevThread)?
        ),
        Hint::StopPosting => format!("{} again stops it", key(Act::Quit)?),
        Hint::OtherBranches => format!("{} lists them", comments::OTHER_BRANCHES),
        Hint::Comment => format!("{} comments on the line at the top", key(Act::Comment)?),
    })
}

#[cfg(test)]
mod tests;
