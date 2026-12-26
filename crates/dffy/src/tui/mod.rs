//! The full-screen viewer. Everything it reacts to arrives as an [`Event`]
//! on one channel: input, resizes and signals, changed files and refreshed
//! file lists from the change-set thread, diffs from the worker pool, and
//! the watch's state.
//!
//! In watch mode, changed paths go straight from the watch to the
//! change-set thread, which re-evaluates them and sends the new list; the
//! loop here only applies it.

mod app;
mod chrome;
mod commands;
mod comments;
mod editor;
mod fuzzy;
mod help;
mod markdown;
mod menu;
pub(crate) mod overview;
mod peek;
pub(crate) mod picker;
pub(crate) mod piped;
pub(crate) mod skim;
mod textbox;
mod tree;
pub(crate) mod uses;
pub(crate) mod view;
pub(crate) mod worker;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dffy_core::bstr::{BString, ByteSlice};
use dffy_core::conflict::Choices;
use dffy_core::diff::Options;
use dffy_core::git::{
    Applied, ChangeSet, Checkpoint, DiffSpec, Edit, EditPlan, FileChange, FileDiff, NewSide,
    ObjectId, Picked, Repo, Revisions, Side, Snapshot, Update,
};
use dffy_core::watch::{Change, Notice, Plain, Root, Watcher};

pub(crate) use app::{
    Action, App, Checkout, Errand, FoundAsked, HandTo, Handed, Handoff, Kept, Known, Listening,
    MarkKept, Reached, Relation, RunWork, Suggestion, Then, To, Uncommitted, Wrote,
};
pub(crate) use tree::bench_all_files;
pub(crate) use worker::Done;

use crate::control::viewer::{Inbound, Reply};
use crate::control::{object, text};
use crate::daemon::client::{self, Subscription};
use crate::pager::stdin::Stdin;
use crate::plugin::agent;
use crate::plugin::review::{self, Listed, Said};
use crate::print::{self, Plan};
use crate::render::{Canvas, escape};
use crate::review::groups::decisions;
use crate::review::groups::findings::checks::{Checked, Taken as CheckTaken};
use crate::review::groups::read::ReadMarks;
use crate::review::groups::request::Prepared;
use crate::review::groups::walkthrough::Walkthrough;
use crate::review::groups::{Subject, Taken};
use crate::review::prompt;
use crate::state;
use crate::term::{self, Input, Reader, Signal, Tty};
use crate::theme::{BUILTIN, Role, Theme};
use crate::{Ctx, Error};
use dffy_core::cache::Cache;
use worker::Request;

pub(crate) enum Event {
    Input(Input),
    Resize,
    /// SIGINT, SIGTERM or SIGHUP, or the terminal went away.
    Interrupt,
    Enumerated(FileChange),
    /// Carries the error message if the enumeration failed.
    EnumerationDone(Option<String>),
    Refreshed(Update),
    RefreshFailed(String),
    /// The last `asked` lists of other revisions the changes thread was
    /// asked for are dealt with: the list is the last one's if it's
    /// `listed`, else it couldn't be.
    Retargeted {
        asked: usize,
        listed: bool,
    },
    /// The watch started, degraded or moved in-process; changes themselves
    /// bypass the loop.
    Watch(client::Event),
    Diffed(Done),
    /// How far an index of the navigator helper of generation `generation`
    /// is built, as it pushed it.
    IndexBuilt {
        generation: u64,
        pushed: crate::navigator::client::Pushed,
    },
    /// The next commit or file of a piped diff; [`Event::EnumerationDone`]
    /// follows the last.
    Piped(piped::Item),
    /// The list is empty, and this is what the view leaves out of the
    /// uncommitted changes, if it shows only part of them.
    Others(Option<print::Others>),
    /// A comments file may have changed on disk.
    Comments,
    /// The file that walkthroughs are kept in may have, or the one that what's
    /// read is, or which checks were made.
    WalkthroughFile,
    /// What's kept of the change shown as [`App::diffs`] was `diff`, or why
    /// that can't be read.
    Walkthrough {
        diff: u64,
        kept: Result<Option<Box<Walkthrough>>, String>,
        read: Result<ReadMarks, String>,
    },
    /// What changes in files that the user read some of.
    ChangesRead(Vec<Known>),
    /// The branch comments are written on now, as read when git's state
    /// changed: HEAD moved to another, or detached (`None`).
    Branch(Option<String>),
    /// HEAD's commit and its tree, read then too, when it moved.
    Head {
        commit: Option<String>,
        tree: Option<ObjectId>,
    },
    /// The working tree's latest checkpoint, read after the list and on
    /// each rescan, when it changed.
    Checkpoint(Option<Checkpoint>),
    /// A checkpoint was taken, by hand or as a Fix with agent `handoff`
    /// started, or why not.
    Checkpointed {
        taken: Result<Checkpoint, String>,
        handoff: bool,
    },
    /// Lines were staged, unstaged or discarded, or a file added, as the
    /// note says, or why not.
    Edited(Result<String, String>),
    /// `edit` staged or unstaged lines of the file at `path`, as the note
    /// says, that were only likely those meant.
    Likely {
        path: BString,
        edit: Edit,
        note: String,
    },
    /// What discarding lines would do, or why it can't.
    Planned(Result<Box<EditPlan>, String>),
    /// The conflicted file `path` was written as its choices resolve it,
    /// with how many conflicts kept their markers, or why not.
    Resolved {
        path: BString,
        result: Result<usize, String>,
    },
    /// The review plugin's request `id` said this.
    Review {
        id: u64,
        said: Said,
    },
    /// The review plugin said this on its own.
    ReviewPush(review::Push),
    /// How many commits a review's update moved its head by, when git
    /// could tell.
    ReviewMoved(Option<usize>),
    /// Git says the head of your last review, `last`, isn't an ancestor of
    /// the review's `head`, as after a rebase.
    ReviewRebased {
        last: String,
        head: String,
    },
    /// The review plugin's naming, asked for after the first frame; `None`
    /// when it can't initialize.
    Described(Option<review::Described>),
    /// The agent plugin's ask `id` said this.
    Agent {
        id: u64,
        said: agent::Said,
    },
    /// And this, on the way to what it ends with.
    AgentHeard {
        id: u64,
        heard: agent::Heard,
    },
    /// What's kept of `subject`, the diff shown as [`App::diffs`] was
    /// `diff`, of what agents made of it, read for what `then` says.
    Kept {
        diff: u64,
        subject: Subject,
        kept: Kept,
        then: Then,
    },
    /// The diff was read for run `id` of an agent, or why not.
    RunPrepared {
        id: u64,
        prepared: Result<Box<Prepared>, String>,
    },
    /// Run `id`'s answer was taken, or why not.
    RunTaken {
        id: u64,
        taken: Result<Box<Taken>, String>,
    },
    /// Which checks were made of `subject`, or why that can't be read.
    Checked {
        subject: Subject,
        kept: Result<Checked, String>,
    },
    /// Check `id`'s answer was taken, or why not.
    CheckTaken {
        id: u64,
        taken: Result<CheckTaken, String>,
    },
    /// That a suggested check was turned down is kept, or why not.
    CheckTurnedDown(Result<(), String>),
    /// Where HEAD's commit is from the review's head, of `of`, which are
    /// those two; `None` when that can't be told.
    Related {
        of: [String; 2],
        relation: Option<Relation>,
    },
    /// How many commits the second of `of` has after the first; `None`
    /// when git can't tell.
    NewerCounted {
        of: [String; 2],
        count: Option<usize>,
    },
    /// What came to the review since the user last reviewed it, `of` these
    /// as [`Errand::Since`] has them, or why that can't be told.
    SinceCounted {
        of: [String; 3],
        since: Result<app::Since, String>,
    },
    /// How many of the user's comments in the file `comments` were open
    /// after each review they posted, the first of them first, or why that
    /// can't be read or kept.
    RoundsRead {
        comments: PathBuf,
        open: Result<Vec<usize>, String>,
    },
    /// What the diff shown as [`App::diffs`] was `diff` was asked for, or
    /// why that can't be read.
    Asked {
        diff: u64,
        found: Result<FoundAsked, String>,
        /// What the user wrote of it was to be kept first.
        wrote: bool,
    },
    /// The agent plugin was looked for on PATH, and found or not.
    AgentLookedFor(bool),
    /// A mark was kept, with all there are, or why not.
    Marked(Result<Box<MarkKept>, String>),
    /// What the user did about a decision was kept, or why not.
    Decided(Result<decisions::Done, String>),
    /// The agent plugin initialized, listing its agents, or couldn't.
    Agents(Result<agent::Ready, String>),
    /// A request from the control API, or what's subscribed to now.
    Control(Inbound),
    /// What [`Opening::at`] asked of the view failed, as the control API
    /// would have answered.
    OpeningFailed(String),
    /// A tab opened in the user's terminal at `dir`, as the note says, or
    /// why not.
    Terminal {
        dir: PathBuf,
        opened: Result<String, String>,
    },
    /// A suggestion went in place of lines of its file, or why not. Its
    /// anchor is left out when the diff shown doesn't have the new lines:
    /// HEAD's version of the file, which the write didn't change.
    Applied(Result<dffy_core::annotation::Applied, String>),
    /// The agent plugin said which agent takes a thread and how to start
    /// it, or why none: on `seed`, the thread's prompt, in `dir`, the
    /// working tree; `open` your open threads, how many and how many more
    /// stay in the other comments file, else `roots` the threads it names.
    Handoff {
        seed: String,
        dir: PathBuf,
        to: Result<agent::Handoff, String>,
        open: Option<(usize, usize)>,
        roots: Vec<String>,
    },
    /// The agent plugin hasn't initialized, so a thread handed to it waits
    /// for it.
    AgentStarting,
    /// A session got the threads handed to it, or the coding agent they
    /// were handed to started, as the note says, or why not; `left`, when
    /// it was handed your open threads, how many stay in the other comments
    /// file.
    HandedOff {
        started: Result<String, String>,
        left: Option<usize>,
        /// Why a session's hand-over has no checkpoint to show its turn.
        unmarked: Option<String>,
        /// Whom the threads it named reached, once they did.
        reached: Option<Reached>,
    },
    /// The session it was handed to was called away as its checkpoint was
    /// taken.
    HandedBack(Box<Handoff>),
    /// Nothing happened before the app's deadline.
    Tick,
}

/// Events handled in one go before drawing, at most; a burst (thousands
/// of files from the enumeration) still gets frames out.
const BATCH_TIME: Duration = Duration::from_millis(8);

/// Why a git operation on the working tree can't run.
const NO_WORKTREE: &str = "there's no working tree to change";

/// A checkpoint of `repo`'s working tree, taken now, as the event that
/// says so.
fn checkpoint(repo: Option<&Repo>, handoff: bool) -> Event {
    let taken = repo.map_or_else(
        || Err(NO_WORKTREE.to_owned()),
        |repo| repo.take_checkpoint().map_err(|e| e.to_string()),
    );
    Event::Checkpointed { taken, handoff }
}

/// How many of your open threads stay in the other comments file, when
/// `handoff` is of them all.
fn left_of(handoff: &Handoff) -> Option<usize> {
    match handoff.what {
        Handed::Thread(_) | Handed::Threads(_) | Handed::Check(_) => None,
        Handed::Open { left, .. } => Some(left),
    }
}

/// Answers `session` with `seed`, the prompt of `handoff`, once its
/// checkpoint of `repo` is taken; hands it back when the session was called
/// away meanwhile. Its checkpoint then stands: the turn it starts is the
/// session's, whichever view's threads it's for.
fn deliver(
    (reply, session): (Reply, &Listening),
    repo: &Repo,
    (handoff, seed): (Handoff, String),
    events: &mpsc::Sender<Event>,
) {
    let mut unmarked = None;
    if !handoff.checkpointed {
        let taken = checkpoint(Some(repo), true);
        if let Event::Checkpointed {
            taken: Err(why), ..
        } = &taken
        {
            unmarked = Some(why.clone());
        }
        events.send(taken).ok();
    }
    if reply.cancelled() {
        let back = Handoff {
            to: To::Session {
                number: session.number,
                name: session.name.clone(),
            },
            checkpointed: unmarked.is_none(),
            ..handoff
        };
        events.send(Event::HandedBack(Box::new(back))).ok();
        return;
    }
    reply.send(Ok(object(vec![("prompt", text(seed))])));
    let what = match &handoff.what {
        Handed::Open { roots, .. } if roots.len() == 1 => "1 thread".to_owned(),
        Handed::Threads(roots) | Handed::Open { roots, .. } => format!("{} threads", roots.len()),
        Handed::Thread(_) => "the thread".to_owned(),
        Handed::Check(_) => "the check".to_owned(),
    };
    let handed = Event::HandedOff {
        started: Ok(format!(
            "sent {what} to {}{}",
            session.name, session.told_apart
        )),
        left: left_of(&handoff),
        unmarked,
        reached: Some(Reached {
            to: session.name.clone(),
            roots: handoff.what.roots(),
        }),
    };
    events.send(handed).ok();
}

/// Why the working tree isn't for changing on `checkout`'s behalf: HEAD
/// isn't the review's head, so its changes aren't what's there.
fn checked_out(repo: &Repo, checkout: Option<&Checkout>) -> Result<(), String> {
    let Some(checkout) = checkout else {
        return Ok(());
    };
    let head = repo.resolve_show("HEAD").map(|(id, _)| id.to_string());
    if head.is_ok_and(|head| head == checkout.head) {
        return Ok(());
    }
    // The plugin's command is its words: escaped where it's drawn.
    Err(match &checkout.command {
        Some(command) => format!("check out {} first: {command}", checkout.label),
        None => format!("check out {} first: HEAD isn't its head", checkout.label),
    })
}

/// Puts `s` in place of its lines in the working tree, once HEAD is its
/// review's head when it has one. A review, or a range ending at HEAD,
/// shows HEAD's version of the file, which the working tree was made from.
fn apply(repo: &Repo, s: &Suggestion) -> Result<dffy_core::annotation::Applied, String> {
    checked_out(repo, s.checkout.as_ref())?;
    let change = &s.diff.change;
    let at_head = match change.new {
        _ if s.checkout.is_some() => true,
        Some(Side::Object { id, .. }) => {
            let head = repo
                .head_tree()
                .and_then(|tree| repo.side_at(Snapshot::Tree(tree), change.path.as_ref()));
            head.map_err(|e| e.to_string())?.and_then(|side| side.id()) == Some(id)
        }
        _ => false,
    };
    let new_side = if at_head {
        NewSide::Head
    } else {
        NewSide::AsShown
    };
    let lines: Vec<&str> = s.lines.iter().map(String::as_str).collect();
    let mut applied =
        dffy_core::annotation::apply_suggestion(repo, &s.diff, new_side, s.at, &s.anchor, &lines)
            .map_err(|e| e.to_string())?;
    if at_head {
        applied.anchor = None;
    }
    Ok(applied)
}

/// The theme the TUI draws with: attributes only when color is off, since
/// the grid has no "plain" mode the way print output does.
pub(crate) fn theme(ctx: &Ctx) -> Theme {
    if ctx.color_out {
        ctx.theme.clone()
    } else {
        Theme::parse(BUILTIN[1].0, BUILTIN[1].1, &mut Vec::new())
    }
}

/// Applies `ctx` to a new app. Returns what the state file is to record:
/// that the first-run tip was shown, when it shows. [`Session::hand_off`]
/// writes it once the first frames are out, as the write waits for the
/// disk; a second viewer started before then shows the tip too.
fn prepare(app: &mut App, ctx: &Ctx) -> Vec<(&'static str, String)> {
    app.set_color(ctx.color_out);
    app.set_view_remembered(ctx.sources.get("view") == crate::config::Source::LastUsed);
    app.start_tree(ctx.sources.get("tree") == crate::config::Source::LastUsed);
    app.set_context_lines(ctx.context_lines);
    if !ctx.config.tips || ctx.tip_shown {
        return Vec::new();
    }
    app.show_tip();
    vec![(state::TIP_SHOWN, "true".to_owned())]
}

/// How the review plugin's command (`dffy pr`) starts the viewer.
pub(crate) enum ReviewStart {
    /// On the review whose `prepare`, a request of `client`'s, named
    /// `session` and goes on as `run`, saying the rest on `rest`.
    Open {
        plugin: String,
        client: review::Plugin,
        session: Box<review::Session>,
        run: review::Run,
        rest: mpsc::Receiver<Said>,
    },
    /// With the picker of `reviews` open, for a branch without a review.
    Pick {
        plugin: String,
        client: review::Plugin,
        reviews: Vec<Listed>,
    },
    /// Plain `dffy` on a branch: the review plugin, once it has initialized,
    /// looks for the branch's review, whose comments and status join what
    /// the viewer shows, if there's one.
    Detect,
}

/// Where the viewer starts, as its command line says.
#[derive(Default)]
pub(crate) struct Opening {
    /// `--focus`: the first file under this path.
    pub focus: Option<BString>,
    /// `--goto` or `--thread`: the control API's request that shows it,
    /// asked of the view once the first frame is out and the diff's files
    /// are listed, as a path the list hasn't reached yet can't be told
    /// from one outside the diff. A failure goes to the status bar.
    pub at: Option<crate::control::viewer::Command>,
}

/// Runs the viewer on `tty` for `plan` until the user quits. An empty diff
/// prints [`print::empty_message`] instead, without taking over the screen,
/// unless watching, opening a review or starting at a place: then the viewer
/// waits for changes. Looking for the branch's review doesn't hold an empty
/// diff open.
#[expect(
    clippy::too_many_lines,
    reason = "the viewer's startup in order: workers, change set, first file, session"
)]
pub(crate) fn run(
    tty: &Tty,
    plan: Plan,
    revisions: Revisions,
    Opening { focus, at }: Opening,
    description: String,
    start: Option<ReviewStart>,
    ctx: &Ctx,
) -> Result<ExitCode, Error> {
    let (tx, rx) = mpsc::channel();
    let settings = worker::Settings {
        options: Options {
            context: ctx.context_lines,
            whitespace: ctx.config.whitespace,
        },
        highlight: ctx.highlight(),
        grammars: crate::grammars(),
        cache: ctx.cache.clone(),
    };
    let pool = worker::Pool::new(Some(&plan.repo), &settings, &tx)?;
    let files = Some(plan.repo.clone());
    let root = plan.repo.watch_root().ok();
    let compared = plan.repo.compared_roots();
    let commit = plan.commit.as_ref().map(|info| {
        Arc::new(dffy_core::patch::Commit::new(
            info.id.to_string(),
            print::commit_lines(info),
        ))
    });
    let (repo, selected, paths) = (plan.repo.clone(), revisions.clone(), plan.paths.clone());
    // A view of a working tree registers for the control API; one of paths
    // compared outside git has no repository to be found by.
    let register = repo
        .workdir()
        .zip(repo.common_dir())
        .map(|(worktree, shared)| crate::control::viewer::Info {
            worktree: worktree.to_owned(),
            repository: shared.to_owned(),
            diff: description.clone(),
        });
    // Started since a checkpoint, `'` goes to plain `dffy`'s diff, whose
    // lines stage unless it's reversed.
    let back = revisions.since_checkpoint.map(|_| {
        let whole = Revisions {
            unstaged: ctx.config.default_diff == crate::config::DefaultDiff::Unstaged,
            ..Revisions::default()
        };
        let staged = (!plan.reverse).then_some(if whole.unstaged {
            Uncommitted::Unstaged
        } else {
            Uncommitted::Plain
        });
        (crate::describe(&whole, plan.reverse), whole, staged)
    });
    let uncommitted = match &back {
        Some((.., staged)) => *staged,
        None => uncommitted(&plan.spec, &revisions, plan.reverse),
    };
    let (snapshots, reverse) = (plan.spec.snapshots(plan.reverse), plan.reverse);
    let mut set = ChangeSet::new(plan.repo, plan.spec, revisions, &plan.paths, plan.reverse);
    if ctx.config.renames {
        set = set.with_renames(ctx.cache.clone());
    }
    let leftovers = worker::Selected {
        repo: repo.clone(),
        revisions: selected.clone(),
        paths: paths.clone(),
    };
    let requests = worker::changes(set, leftovers, tx.clone())?;
    let watch = ctx.config.watch;
    // The screen is taken only once there's a file to show, so an empty
    // diff never flashes it.
    let first = loop {
        match rx.recv() {
            Ok(Event::Enumerated(change)) => break Some(change),
            Ok(Event::EnumerationDone(Some(error))) => return Err(Error::fatal(error)),
            Ok(Event::EnumerationDone(None)) | Err(_) => {
                // A commit without changes still has its header to show.
                let opened = start
                    .as_ref()
                    .is_some_and(|p| !matches!(p, ReviewStart::Detect));
                if watch || commit.is_some() || opened || at.is_some() {
                    break None;
                }
                let mut c = Canvas::default();
                let mut message =
                    print::empty_message(&repo, &selected, &paths, ctx.config.default_diff);
                message.extend(open_comments(&repo));
                c.line(Role::Dim, &message);
                let mut out = Vec::new();
                c.write_to(&mut out, ctx.out_theme())?;
                io::stdout().lock().write_all(&out)?;
                return Ok(ExitCode::SUCCESS);
            }
            Ok(_) => {}
        }
    };
    let empty = first.is_none();
    let mut app = App::new(
        &ctx.config,
        theme(ctx),
        description,
        None,
        tty.size(),
        ctx.indicators(),
    );
    app.versions = plan.versions;
    app.set_state(state::path().and_then(|file| Some(file.parent()?.to_owned())));
    app.set_disk_cache(ctx.cache.is_some());
    let unwritten = prepare(&mut app, ctx);
    // Not in `prepare`: a piped diff has no review, so the plugin isn't
    // asked to describe itself for one. Unless parsing needed the
    // description, it's asked for once the first frame is out, as an
    // uncached `describe` runs the plugin.
    let described = ctx.review.get();
    if let Some(described) = described {
        app.set_naming(described.as_ref().ok().map(|d| d.naming.clone()));
    }
    let review_name = ctx.review_name.get().cloned().flatten();
    app.set_review_plugin(review_name.clone());
    app.set_selected(selected, ctx.config.default_diff);
    app.set_uncommitted(uncommitted);
    if let Some((description, whole, _)) = back {
        app.start_since_checkpoint(whole, description);
    }
    app.set_repository(
        repo.workdir()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned()),
    );
    app.set_worktree(repo.workdir().map(Path::to_owned));
    app.set_snapshots(snapshots);
    app.set_reverse(reverse);
    if ctx.config.all_files {
        app.start_all_files();
    }
    if let Some(commit) = commit {
        app.event(Event::Piped(piped::Item::Commit(commit)));
    }
    if let Some(first) = first {
        app.event(Event::Enumerated(first));
    }
    if empty {
        app.event(Event::EnumerationDone(None));
    }
    if let Some(focus) = focus {
        app.focus(focus);
    }
    let unread = Unread {
        given: ctx.comments.clone(),
        review: matches!(start, Some(ReviewStart::Open { .. })),
    };
    let mut review_run = None;
    let mut detect = None;
    let mut detect_described = false;
    let mut client = None;
    match start {
        Some(ReviewStart::Detect) => match described {
            Some(Ok(d)) => detect = Some(app.detect_review(d.program.name.clone())),
            Some(Err(_)) => {}
            None => detect_described = true,
        },
        Some(ReviewStart::Open {
            plugin,
            client: running,
            session,
            run,
            rest,
        }) => {
            running.watch(Some(&session.id));
            client = Some(running);
            let id = app.start_review(plugin, *session);
            let events = tx.clone();
            std::thread::Builder::new()
                .name("dffy-review-rest".into())
                .spawn(move || {
                    for said in rest {
                        if events.send(Event::Review { id, said }).is_err() {
                            return;
                        }
                    }
                })?;
            review_run = Some(run);
        }
        Some(ReviewStart::Pick {
            plugin,
            client: running,
            reviews,
        }) => {
            client = Some(running);
            app.pick_review(plugin, reviews);
        }
        None => {}
    }
    if let Some(client) = &client {
        let events = tx.clone();
        client.on_push(move |push| events.send(Event::ReviewPush(push)).is_ok());
    }

    state::flush_on_panic();
    crate::plugin::stop_on_panic();
    term::install_panic_hook();
    let mut session = Session {
        watching: None,
        unread: Some(unread),
        unwritten,
        describe: described.is_none() && ctx.may_review(),
        detect,
        detect_described,
        review_run,
        plugin: client,
        review_name,
        cache: ctx.cache.clone(),
        tty,
        reader: None,
        pool: &pool,
        suspended: Arc::new(AtomicBool::new(false)),
        files,
        root,
        compared,
        local: Vec::new(),
        requests,
        events: tx.clone(),
        watch: None,
        tmux_clipboard: std::cell::OnceCell::new(),
        gate: None,
        register,
        control: None,
        at,
        agent: None,
        agent_config: ctx.config.agent.clone(),
        asks: HashMap::new(),
        taking: None,
        checking: None,
        keeping: Vec::new(),
        unkept: Vec::new(),
        paths,
        keep_prompts: ctx.config.keep_prompts,
    };
    if watch {
        app.set_watching(true);
        session.set_watch(&mut app, true);
    }
    let result = session.interact(&mut app, tx, &rx);
    term::restore();
    // Off the alternate screen, so it stays once the viewer is gone.
    for note in app.unposted_note().iter().chain(&session.unkept) {
        eprintln!("{}", escape(note.as_bytes()));
    }
    crate::asked::expire(&repo);
    result?;
    Ok(ExitCode::SUCCESS)
}

/// What an empty diff's message adds when the local review's file has
/// threads left open on this branch, and how to see them: read only on
/// the way out, with no frame waiting on it.
fn open_comments(repo: &Repo) -> Option<String> {
    let file = crate::review::local_file_read_only(repo)?;
    let comments = crate::review::read(&file).ok()?;
    let branch = crate::review::current_branch(repo);
    let select = crate::review::Select {
        resolved: Some(false),
        branches: crate::review::Branches::On(branch.as_deref()),
        ..crate::review::Select::default()
    };
    let open = (comments.selected(&select).iter())
        .filter(|c| c.in_reply_to.is_none() && !c.path.is_empty())
        .count();
    let s = if open == 1 { "" } else { "s" };
    (open > 0).then(|| {
        format!(" · {open} open comment{s} · dffy comments lists them, dffy HEAD~1.. shows them")
    })
}

/// Which uncommitted changes `spec` lists, if it lists them as plain `dffy`,
/// `--staged` or `--unstaged` do: the diffs whose lines can be staged.
fn uncommitted(spec: &DiffSpec, revisions: &Revisions, reverse: bool) -> Option<Uncommitted> {
    if reverse || !revisions.revs.is_empty() || revisions.merge_base {
        return None;
    }
    match spec {
        DiffSpec::Uncommitted { .. } => Some(Uncommitted::Plain),
        DiffSpec::IndexToWorktree { .. } => Some(Uncommitted::Unstaged),
        DiffSpec::TreeToIndex { .. } => Some(Uncommitted::Staged),
        DiffSpec::TreeToWorktree { .. }
        | DiffSpec::TreeToTree { .. }
        | DiffSpec::Paths
        | DiffSpec::Checkpoint { .. } => None,
    }
}

/// Runs the viewer on `tty` for the diff arriving on `stdin`, read only as
/// far ahead of the user as [`piped::READ_AHEAD`] entries. Nothing waits
/// for the end of the input.
pub(crate) fn run_piped(tty: &Tty, stdin: Stdin, ctx: &Ctx) -> Result<ExitCode, Error> {
    let (tx, rx) = mpsc::channel();
    let settings = worker::Settings {
        options: Options::default(),
        highlight: false,
        grammars: crate::grammars(),
        cache: None,
    };
    let pool = worker::Pool::new(None, &settings, &tx)?;
    let gate = Arc::new(piped::Gate::new(piped::READ_AHEAD));
    piped::feed(stdin, tx.clone(), Arc::clone(&gate))?;
    let first = loop {
        match rx.recv() {
            Ok(Event::Piped(item)) => break item,
            Ok(Event::EnumerationDone(Some(error))) => return Err(Error::fatal(error)),
            Ok(Event::EnumerationDone(None)) | Err(_) => return Ok(ExitCode::SUCCESS),
            Ok(_) => {}
        }
    };
    let mut app = App::new(
        &ctx.config,
        theme(ctx),
        "stdin".to_owned(),
        None,
        tty.size(),
        ctx.indicators(),
    );
    app.set_piped();
    let unwritten = prepare(&mut app, ctx);
    app.event(Event::Piped(first));
    state::flush_on_panic();
    term::install_panic_hook();
    let mut session = Session {
        watching: None,
        unread: None,
        unwritten,
        describe: false,
        detect: None,
        detect_described: false,
        review_run: None,
        plugin: None,
        review_name: None,
        cache: None,
        tty,
        reader: None,
        pool: &pool,
        suspended: Arc::new(AtomicBool::new(false)),
        files: None,
        root: None,
        compared: Vec::new(),
        local: Vec::new(),
        requests: mpsc::channel().0,
        events: tx.clone(),
        watch: None,
        tmux_clipboard: std::cell::OnceCell::new(),
        gate: Some(gate),
        register: None,
        control: None,
        at: None,
        agent: None,
        agent_config: agent::Settings::default(),
        asks: HashMap::new(),
        taking: None,
        checking: None,
        keeping: Vec::new(),
        unkept: Vec::new(),
        paths: Vec::new(),
        keep_prompts: false,
    };
    let result = session.interact(&mut app, tx, &rx);
    term::restore();
    result?;
    Ok(ExitCode::SUCCESS)
}

/// Sends [`Event::Comments`] when one of the files `comments` is written,
/// created or replaced, dffy's own writes included, and
/// [`Event::WalkthroughFile`] when one of `walkthroughs` is, until the returned
/// handle is dropped or the loop is gone. Each file's directory is watched,
/// created first if missing as writing the file would, so a write through a
/// temporary file and a rename shows; the watcher's debounce makes a burst
/// of writes one event. A file that can't be watched goes without: its
/// reloads then come from dffy's own writes and review plugin runs only.
///
/// The watches start on a thread of their own, as starting one waits on
/// the OS, and one of each event follows once they're in place: read the
/// files before calling this, and a write in between isn't missed.
fn watch_kept(
    comments: Vec<PathBuf>,
    walkthroughs: Vec<PathBuf>,
    events: mpsc::Sender<Event>,
) -> Option<JoinHandle<Vec<Watcher>>> {
    let event = |walks: bool| {
        if walks {
            Event::WalkthroughFile
        } else {
            Event::Comments
        }
    };
    let walks = !walkthroughs.is_empty();
    let comments = comments.into_iter().map(|path| (path, false));
    let files: Vec<(PathBuf, bool)> = comments
        .chain(walkthroughs.into_iter().map(|path| (path, true)))
        .collect();
    std::thread::Builder::new()
        .name("dffy-kept-watch".into())
        .spawn(move || {
            let watchers = files
                .iter()
                .filter_map(|&(ref path, walks)| {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir).ok();
                    }
                    let events = events.clone();
                    Watcher::start(Root::file(path).ok()?, move |notice| match notice {
                        Notice::Changed(_) | Notice::Rescan => events.send(event(walks)).is_ok(),
                        Notice::Polling(_) => true,
                    })
                    .ok()
                })
                .collect();
            events.send(Event::Comments).ok();
            if walks {
                events.send(Event::WalkthroughFile).ok();
            }
            watchers
        })
        .ok()
}

/// How long a signal to stop waits for a post running to end, as killing
/// it leaves the review half sent until the next post.
const POST_GRACE: Duration = Duration::from_secs(30);

/// A signal or the terminal going away stops the viewer: a post running
/// is cancelled, as the second `q` does, and may end first (see
/// [`finish_post`]); then the text box's text and the post dialog's
/// summary are saved. The terminal may be gone, so nothing is drawn.
fn stop(app: &mut App, run: Option<&review::Run>, rx: &mpsc::Receiver<Event>) {
    if app.posting_now()
        && let Some(run) = run
    {
        run.cancel();
    }
    finish_post(app, rx);
    app.interrupted();
}

/// Waits for the post running, if any, to end, for up to [`POST_GRACE`],
/// taking only what review plugins say: its refs are written as it ends.
fn finish_post(app: &mut App, rx: &mpsc::Receiver<Event>) {
    let until = Instant::now() + POST_GRACE;
    while app.posting_now() {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(event @ (Event::Review { .. } | Event::Comments)) => {
                app.event(event);
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// Opens `url` with the platform's opener, detached from the terminal;
/// says so when it can't start.
fn browse(app: &mut App, url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let started = Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match started {
        // Reaped off the loop: openers return at once, but a slow one
        // shouldn't hold a frame.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            app.message("opened in the browser");
        }
        Err(e) => app.message(format!("couldn't run {opener}: {e}")),
    }
}

/// Writes `text` to a new file at `path` that only you can read.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    // Left over from a run that crashed; `create_new` then refuses to
    // follow a link put in its place.
    std::fs::remove_file(path).ok();
    std::fs::File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
}

/// The watch's sink: changes go to the change-set thread, the watch's
/// state to the loop. Returns false once either is gone.
fn route(
    root: &Root,
    requests: &mpsc::Sender<Request>,
    events: &mpsc::Sender<Event>,
    event: client::Event,
) -> bool {
    match event {
        client::Event::Notice(Notice::Changed(paths)) => {
            let mut worktree = Vec::new();
            let mut git = false;
            for path in &paths {
                match root.classify(path) {
                    Some(Change::Worktree(rel)) => worktree.push(rel),
                    Some(Change::Git) => git = true,
                    None => {}
                }
            }
            let request = if git {
                Request::Rescan
            } else if worktree.is_empty() {
                return true;
            } else {
                Request::Refresh(worktree)
            };
            requests.send(request).is_ok()
        }
        client::Event::Notice(Notice::Rescan) => requests.send(Request::Rescan).is_ok(),
        // Whatever changed before the watch was ready went unseen.
        client::Event::Ready { .. } => {
            requests.send(Request::Rescan).is_ok() && events.send(Event::Watch(event)).is_ok()
        }
        event => events.send(Event::Watch(event)).is_ok(),
    }
}

/// [`route`] for a path compared outside git: changes in a folder refresh
/// the same relative paths on both sides; a file's re-lists its one entry.
fn route_compared(
    root: &Root,
    requests: &mpsc::Sender<Request>,
    events: &mpsc::Sender<Event>,
    notice: Notice,
) -> bool {
    let request = match notice {
        Notice::Changed(paths) => {
            let changed: Vec<BString> = paths
                .iter()
                .filter_map(|path| match root.classify(path) {
                    Some(Change::Worktree(rel)) => Some(rel),
                    _ => None,
                })
                .collect();
            if changed.is_empty() {
                return true;
            }
            if matches!(root.plain, Some(Plain::File(_))) {
                Request::Rescan
            } else {
                Request::Refresh(changed)
            }
        }
        Notice::Rescan => Request::Rescan,
        notice @ Notice::Polling(_) => {
            return events
                .send(Event::Watch(client::Event::Notice(notice)))
                .is_ok();
        }
    };
    requests.send(request).is_ok()
}

/// What the viewer's comments files are found from.
struct Unread {
    /// `--comments`.
    given: Option<PathBuf>,
    /// The viewer opens on a review, whose file it reads instead, the
    /// local review's showing its drafts on it.
    review: bool,
}

struct Session<'a> {
    /// The comments files' watches, one per file, as the thread starting
    /// them returns them; see [`watch_kept`]. Never joined: dropping the
    /// handle drops the watches once the thread ends, which stops them.
    watching: Option<JoinHandle<Vec<Watcher>>>,
    /// What the comments files are found from, found, read and watched
    /// only once the first frame is out: finding the local review's file
    /// may move it, and its parse and the watch thread aren't the first
    /// frame's either.
    unread: Option<Unread>,
    /// What [`prepare`] left for the state file.
    unwritten: Vec<(&'static str, String)>,
    /// The review plugin's naming is still to be asked for, once the first
    /// frame is out; see [`Event::Described`].
    describe: bool,
    /// The `detect` request for the branch's review, made once the first
    /// frame is out: starting the plugin takes a fork and exec.
    detect: Option<Action>,
    /// Plain `dffy` on a branch waits for the plugin to initialize to
    /// `detect`: a plugin that can't isn't asked.
    detect_described: bool,
    /// The last `prepare`, `pull` or `post` made.
    review_run: Option<review::Run>,
    /// The review plugin's process, started on first use, for the viewer's
    /// life.
    plugin: Option<review::Plugin>,
    /// The review plugin, and the cache its naming goes in. `None` under an
    /// `auto` that `describe` resolves.
    review_name: Option<String>,
    cache: Option<Cache>,
    tty: &'a Tty,
    reader: Option<Reader>,
    pool: &'a worker::Pool,
    suspended: Arc<AtomicBool>,
    /// Where the files `e` opens are; `None` for a piped diff.
    files: Option<Repo>,
    /// `None` without a working tree to watch.
    root: Option<Root>,
    /// The paths compared outside git that are on disk, watched instead of
    /// `root`.
    compared: Vec<Root>,
    /// Their watchers, in-process: the broker shares watches by
    /// repository, and these aren't in one.
    local: Vec<Watcher>,
    requests: mpsc::Sender<Request>,
    events: mpsc::Sender<Event>,
    watch: Option<Subscription>,
    /// tmux's `set-clipboard`, asked at the first copy: `None` outside tmux
    /// or when it can't be read.
    tmux_clipboard: std::cell::OnceCell<Option<String>>,
    /// How far a piped diff's parser may read.
    gate: Option<Arc<piped::Gate>>,
    /// What the view registers as for the control API, once the first
    /// frame is out; `None` once it did, and for a view that doesn't.
    register: Option<crate::control::viewer::Info>,
    /// The registration, for the viewer's life.
    control: Option<crate::control::viewer::Registration>,
    /// [`Opening::at`], until it's asked of the view.
    at: Option<crate::control::viewer::Command>,
    /// The agent plugin's process, started on the first ask, for the
    /// viewer's life, and the config's `agent` it's given.
    agent: Option<agent::Plugin>,
    agent_config: agent::Settings,
    /// The asks it runs, by id, to stop.
    asks: HashMap<u64, agent::Run>,
    /// The threads that keep an agent's answer, of a read and of a check, for
    /// the quit to wait for: the answer is paid for.
    taking: Option<JoinHandle<Option<()>>>,
    checking: Option<JoinHandle<Option<()>>>,
    /// The threads that keep the user's marks and words, for the quit to
    /// wait for too, and what of those wasn't kept, said after it.
    keeping: Vec<JoinHandle<()>>,
    unkept: Vec<String>,
    /// The only paths the diff lists, all without any.
    paths: Vec<BString>,
    /// What the user asks an agent for may be shown.
    keep_prompts: bool,
}

impl Session<'_> {
    /// Takes over the terminal and runs the event loop; the caller restores
    /// the terminal however this ends.
    fn interact(
        &mut self,
        app: &mut App,
        tx: mpsc::Sender<Event>,
        rx: &mpsc::Receiver<Event>,
    ) -> io::Result<()> {
        self.tty.enter()?;
        if !app.mouse() {
            self.tty.write(term::MOUSE_OFF)?;
        }
        // Asked before the first frame, never waited for: the reply comes
        // in as input, or never.
        if app.wants_background() {
            self.tty.write(term::QUERY_BACKGROUND)?;
            app.asked_background();
        }
        let input = tx.clone();
        self.reader =
            Some(self.tty.spawn_reader(move |i| {
                input.send(i.map_or(Event::Interrupt, Event::Input)).is_ok()
            })?);
        // An editor started with `e` shares the process group, so its Ctrl-C
        // reaches dffy too; it's the editor's.
        let signals = Arc::clone(&self.suspended);
        term::on_signals(move |signal| match signal {
            Signal::Resize => tx.send(Event::Resize).is_ok(),
            Signal::Interrupt if signals.load(Ordering::Relaxed) => true,
            Signal::Interrupt => tx.send(Event::Interrupt).is_ok(),
        })?;
        let result = self.run(app, rx);
        if let Some(plugin) = &self.plugin {
            plugin.close();
        }
        // What agents said so far of a change is paid for.
        app.leave_run();
        // Before stop_all, which kills the plugin outright: it stops the
        // agents it runs, in process groups of their own, only as it exits.
        for run in self.asks.values() {
            run.cancel();
        }
        if let Some(agent) = &self.agent {
            agent.close();
        }
        crate::plugin::stop_all();
        // One that came as a post held it, then one being kept.
        for work in app.take_run_work() {
            let unkept = match work {
                RunWork::Take { taking, .. } => taking.take().map(Taken::failures),
                RunWork::TakeCheck { taking, .. } => taking.take().map(CheckTaken::failures),
                _ => continue,
            };
            self.unkept.extend(unkept.unwrap_or_else(|why| vec![why]));
        }
        for thread in [self.taking.take(), self.checking.take()]
            .into_iter()
            .flatten()
        {
            thread.join().ok();
        }
        self.keep_all(app, rx);
        let remembered = app.take_remembered(true);
        if !remembered.is_empty() {
            state::write(&remembered);
        }
        state::stage(&[]);
        result
    }

    fn set_watch(&mut self, app: &mut App, on: bool) {
        self.watch = None;
        self.local.clear();
        if !on {
            return;
        }
        if !self.compared.is_empty() {
            self.watch_compared(app);
            return;
        }
        let Some(root) = self.root.clone() else {
            app.set_watching(false);
            app.message("there's no working tree to watch");
            return;
        };
        let (requests, events, routing) =
            (self.requests.clone(), self.events.clone(), root.clone());
        match client::subscribe(root, move |event| {
            route(&routing, &requests, &events, event)
        }) {
            Ok(subscription) => self.watch = Some(subscription),
            Err(e) => {
                app.set_watching(false);
                app.message(format!("couldn't watch: {e}"));
            }
        }
    }

    fn watch_compared(&mut self, app: &mut App) {
        let mut count = 0;
        let mut backend = "";
        for root in &self.compared {
            let (requests, events, routing) =
                (self.requests.clone(), self.events.clone(), root.clone());
            match Watcher::start(root.clone(), move |notice| {
                route_compared(&routing, &requests, &events, notice)
            }) {
                Ok(watcher) => {
                    count += watcher.watches();
                    backend = watcher.backend();
                    self.local.push(watcher);
                }
                Err(e) => {
                    self.local.clear();
                    app.set_watching(false);
                    app.message(format!("couldn't watch: {e}"));
                    return;
                }
            }
        }
        let ready = client::Event::Ready {
            backend: backend.to_owned(),
            watches: u32::try_from(count).unwrap_or(u32::MAX),
        };
        // Whatever changed before the watches were in place went unseen.
        self.requests.send(Request::Rescan).ok();
        self.events.send(Event::Watch(ready)).ok();
    }

    /// Starts what waits for a frame to be out: the review plugin's
    /// naming, the comments file and its watch, `detect`, and the control
    /// API's registration.
    fn start_deferred(&mut self, app: &mut App) -> io::Result<()> {
        if let Some(info) = self.register.take() {
            let events = self.events.clone();
            let registered = crate::control::viewer::register(info, move |inbound| {
                events.send(Event::Control(inbound)).is_ok()
            });
            match registered {
                Ok(registration) => self.control = Some(registration),
                Err(e) => app.message(format!("dffy ctl can't reach this viewer: {e}")),
            }
        }
        if std::mem::take(&mut self.describe) {
            // Unresolved only under `auto`, as a name or `none` resolves
            // before the viewer starts.
            if self.review_name.is_none() {
                self.review_name = crate::plugin::Review::Auto.resolve(self.cache.as_ref());
                app.set_review_plugin(self.review_name.clone());
            }
            // `detect` needs the plugin running anyway, so it's the one
            // asked; otherwise the cache, else a plugin started for it
            // alone, answers.
            match self.review_name.clone() {
                None => self.detect_described = false,
                Some(_) if self.detect_described => {
                    self.plugin().ok();
                }
                Some(name) => {
                    let (events, cache) = (self.events.clone(), self.cache.clone());
                    std::thread::Builder::new()
                        .name("dffy-review-describe".into())
                        .spawn(move || {
                            let described = crate::describe_review(&name, cache.as_ref(), false);
                            events.send(Event::Described(described.ok())).ok();
                        })?;
                }
            }
        }
        if let Some(unread) = self.unread.take() {
            // A local file that can't be had, as when moving an old one
            // failed, leaves the viewer without it rather than without the
            // diff.
            let default = match self.files.as_ref().map(crate::review::local_file) {
                Some(Ok(file)) => file,
                Some(Err(e)) => {
                    app.message(format!("no local comments: {e}"));
                    None
                }
                None => None,
            };
            // Absolute: review plugins get it, and run from the working
            // tree's root.
            let absolute = |path: PathBuf| std::path::absolute(&path).unwrap_or(path);
            let comments = unread.given.or_else(|| default.clone()).map(absolute);
            app.set_local_comments(if unread.review {
                default.map(absolute)
            } else {
                comments.clone()
            });
            if let Some(path) = comments {
                // HEAD is read here, after the first frame, once.
                app.set_branch(self.files.as_ref().and_then(crate::review::current_branch));
                app.set_head(self.files.as_ref().and_then(crate::review::head_commit));
                app.set_head_tree(self.files.as_ref().and_then(|repo| repo.head_tree().ok()));
                let files = app.comment_files(path.clone());
                app.set_comments(path);
                self.watch_kept(files);
                self.point_session(app);
            }
        }
        if let Some(Action::Review { id, request }) = self.detect.take() {
            self.request(id, &request);
        }
        Ok(())
    }

    /// Watches the files `comments` from now on, and those that walkthroughs
    /// and what's read are kept in, in place of those watched before.
    fn watch_kept(&mut self, comments: Vec<PathBuf>) {
        let walks = (self.files.as_ref().filter(|_| self.compared.is_empty())).map_or_else(
            Vec::new,
            |repo| {
                let walks = crate::review::groups::walkthrough::Of::files(repo);
                walks
                    .into_iter()
                    .chain(Subject::checked_file(repo))
                    .collect()
            },
        );
        self.watching = watch_kept(comments, walks, self.events.clone());
    }

    /// What the app left for the loop once a frame is out: work for the
    /// pool, settings to remember, whether you're idle, for the review
    /// plugin, the diff to read for an agent to sort, and asks for the agent
    /// plugin.
    fn hand_off(&mut self, app: &mut App) {
        if let Some(handoff) = app.take_handoff() {
            self.hand_to_agent(app, &handoff);
        }
        for work in app.take_run_work() {
            self.run_work(app, work);
        }
        for errand in app.take_errands() {
            self.errand(app, errand);
        }
        let (asks, stops) = app.take_agent_work();
        for id in stops {
            if let Some(run) = self.asks.remove(&id) {
                run.cancel();
            }
        }
        for (id, request, cwd) in asks {
            let place = app.take_place(id).unwrap_or_else(|| cwd.into());
            self.ask(id, &request, place);
        }
        if let Some(files) = app.take_count_pass() {
            self.pool.count(files);
        }
        if let Some(files) = app.take_outline_pass() {
            self.pool.read(files, app.overview_sides());
        }
        let languages = app.take_languages();
        if !languages.is_empty() {
            self.pool.prepare(languages);
        }
        let mut remembered = std::mem::take(&mut self.unwritten);
        remembered.extend(app.take_remembered(false));
        if !remembered.is_empty() {
            state::write(&remembered);
        }
        state::stage(app.pending_remembered());
        if let (Some(idle), Some(plugin)) = (app.take_idle(), &self.plugin) {
            plugin.idle(idle);
        }
        if let Some(plugin) = &self.plugin {
            plugin.watch_checks(app.watched_checks());
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the loop: an arm per event or action the viewer hands it"
    )]
    fn run(&mut self, app: &mut App, rx: &mpsc::Receiver<Event>) -> io::Result<()> {
        loop {
            // Before the frame, which then says where it went.
            if let Some(text) = app.take_orphaned() {
                keep_text(app, &text);
            }
            self.paint(app)?;
            if self.unread.is_some()
                || self.describe
                || self.detect.is_some()
                || self.register.is_some()
            {
                self.start_deferred(app)?;
                // The threads they placed and the jobs they want go out
                // before the loop waits.
                continue;
            }
            if !app.listing()
                && let Some(command) = self.at.take()
            {
                let events = self.events.clone();
                let reply = Reply::own(move |result| {
                    if let Err(fault) = result {
                        events.send(Event::OpeningFailed(fault.message)).ok();
                    }
                });
                (self.events)
                    .send(Event::Control(Inbound::Command(command, reply)))
                    .ok();
            }
            self.hand_off(app);
            let first = match app.deadline() {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(event) => event,
                    Err(mpsc::RecvTimeoutError::Timeout) => Event::Tick,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                },
                None => match rx.recv() {
                    Ok(event) => event,
                    Err(_) => return Ok(()),
                },
            };
            let started = Instant::now();
            let mut next = Some(first);
            while let Some(event) = next {
                if let Event::Diffed(done) = &event {
                    self.pool.finish(done);
                }
                if let Event::Agent {
                    id,
                    said: agent::Said::Answered(_) | agent::Said::NotInstalled,
                } = &event
                {
                    self.asks.remove(id);
                }
                match event {
                    Event::Resize => {
                        let (width, height) = self.tty.size();
                        app.resize(width, height);
                    }
                    Event::Interrupt => {
                        stop(app, self.review_run.as_ref(), rx);
                        return Ok(());
                    }
                    Event::Described(Some(described)) => {
                        app.set_naming(Some(described.naming));
                        if std::mem::take(&mut self.detect_described) {
                            self.detect = Some(app.detect_review(described.program.name));
                        }
                    }
                    Event::Handoff {
                        seed,
                        dir,
                        to,
                        open,
                        roots,
                    } => self.start_agent(app, (&seed, open, roots), &dir, to)?,
                    // The files opened outside the diff are looked up again
                    // at the sides the new list was taken from.
                    Event::Refreshed(update) => {
                        app.set_snapshots(update.snapshots);
                        let found = self.look_up(app.wanted_lookups(update.rescanned()));
                        app.event(Event::Refreshed(update));
                        app.relooked(found);
                    }
                    event => match app.event(event) {
                        Some(Action::Quit) => return self.quit(app, rx),
                        Some(Action::Edit { path, line }) => self.edit(app, &path, line)?,
                        Some(Action::OpenOther { path, at, side }) => {
                            let found = self.look_up(vec![(path, side, at)]);
                            for (path, side, found) in found {
                                app.other_found(path.as_ref(), side, found);
                            }
                        }
                        Some(Action::Compose(text)) => self.compose(app, &text)?,
                        Some(Action::EditAsked(text)) => self.edit_asked(app, &text)?,
                        Some(Action::Browse(url)) => browse(app, &url),
                        Some(Action::OpenTerminal) => self.open_terminal(app),
                        Some(Action::TakeCheckpoint) => self.take_checkpoint(),
                        Some(Action::Review { id, request }) => self.request(id, &request),
                        Some(Action::Retarget {
                            revisions,
                            comments,
                            moved,
                        }) => self.retarget(app, revisions, comments, moved),
                        Some(Action::Watch(on)) => self.set_watch(app, on),
                        Some(Action::Mouse(on)) => {
                            self.tty
                                .write(if on { term::MOUSE_ON } else { term::MOUSE_OFF })?;
                        }
                        Some(Action::Rediff {
                            highlight,
                            whitespace,
                        }) => self.pool.set(highlight, whitespace),
                        Some(Action::Copy { text, note }) => self.copy(app, &text, note)?,
                        Some(Action::CopyFullPath(path)) => self.copy_full_path(app, &path)?,
                        Some(Action::EditLines { diff, picked, edit }) => {
                            let path = diff.change.path.clone();
                            let run = move |repo: &Repo| repo.apply_lines(&diff, &picked, edit);
                            self.edit_lines(path, edit, run);
                        }
                        Some(Action::TakeBack { path, edit }) => {
                            let of = path.clone();
                            let run = move |repo: &Repo| repo.take_back(of.as_bstr());
                            self.edit_lines(path, edit, run);
                        }
                        Some(Action::Discard(plan)) => {
                            let path = plan.path().to_owned();
                            let run = move |repo: &Repo| repo.write_plan(&plan);
                            self.edit_lines(path, Edit::Discard, run);
                        }
                        Some(Action::PlanDiscard { diff, picked }) => {
                            self.plan_discard(diff, picked);
                        }
                        Some(Action::WriteResolution { path, choices }) => {
                            self.write_resolution(path, choices);
                        }
                        Some(Action::GitAdd(path)) => self.git_add(path),
                        Some(Action::ApplySuggestion(suggestion)) => {
                            self.apply_suggestion(*suggestion);
                        }
                        None => {}
                    },
                }
                next = if started.elapsed() < BATCH_TIME {
                    rx.try_recv().ok()
                } else {
                    None
                };
            }
        }
    }

    /// A frame when something changed, with the program status if that
    /// did, and the work the new frame wants.
    fn paint(&mut self, app: &mut App) -> io::Result<()> {
        // Before the frame: a diff in flight places what changed.
        if let Some(annotations) = app.take_annotations() {
            self.pool.annotate(annotations);
        }
        let Some(frame) = app.draw() else {
            return Ok(());
        };
        self.tty.write(frame)?;
        if let Some(report) = app.status_report() {
            self.tty.write(&report)?;
        }
        self.pool.replace(app.jobs());
        if let Some(gate) = &self.gate {
            gate.want(app.wanted());
        }
        Ok(())
    }

    fn copy(&self, app: &mut App, text: &[u8], mut note: String) -> io::Result<()> {
        self.tty.write(&term::clipboard(text))?;
        let tmux = self.tmux_clipboard.get_or_init(term::tmux_clipboard);
        if tmux.as_ref().is_some_and(|value| value != "on") {
            note.push_str("; tmux needs set-clipboard on");
        }
        app.message(note);
        Ok(())
    }

    /// Puts where the repository-relative `path` is on disk on the
    /// clipboard.
    fn copy_full_path(&self, app: &mut App, path: &BString) -> io::Result<()> {
        let Some(full) = self.files.as_ref().and_then(|f| f.on_disk(path.as_bstr())) else {
            app.message(if self.files.is_some() {
                "this file isn't on disk"
            } else {
                "there's no working tree for this file to be in"
            });
            return Ok(());
        };
        // The working tree is as dffy was pointed at it, maybe relative.
        let full = std::path::absolute(&full).unwrap_or(full);
        let bytes = full.as_os_str().as_bytes();
        self.copy(app, bytes, format!("copied {}", escape(bytes)))
    }

    /// Stages, unstages or discards lines of the file at `path`, as `run`
    /// does, on a thread of its own, as `git apply` takes a process start;
    /// then the list is read again, index and all, which watch mode may not
    /// be on to do.
    fn edit_lines(
        &self,
        path: BString,
        edit: Edit,
        run: impl FnOnce(&Repo) -> dffy_core::git::Result<Applied> + Send + 'static,
    ) {
        let Some(repo) = self.files.as_ref().map(Repo::without_object_cache) else {
            self.events
                .send(Event::Edited(Err(NO_WORKTREE.to_owned())))
                .ok();
            return;
        };
        let (events, requests) = (self.events.clone(), self.requests.clone());
        let started = std::thread::Builder::new()
            .name("dffy-stage".into())
            .spawn(move || {
                let did = run(&repo);
                if did.is_ok() {
                    requests.send(Request::Rescan).ok();
                }
                let note = |done: Applied| {
                    if done.deleted {
                        return format!("deleted {}", escape(&path));
                    }
                    let s = if done.lines == 1 { "" } else { "s" };
                    format!("{} {} line{s}", edit.done(), done.lines)
                };
                let event = match did {
                    Ok(done) if done.likely => Event::Likely {
                        note: note(done),
                        path,
                        edit,
                    },
                    did => Event::Edited(did.map(note).map_err(|e| e.to_string())),
                };
                events.send(event).ok();
            });
        if let Err(e) = started {
            self.events
                .send(Event::Edited(Err(format!("couldn't {}: {e}", edit.verb()))))
                .ok();
        }
    }

    /// Works out what discarding `picked` lines of `diff` takes, on a
    /// thread of its own, as it reads the index and the file.
    fn plan_discard(&self, diff: Arc<FileDiff>, picked: Picked) {
        let Some(repo) = self.files.as_ref().map(Repo::without_object_cache) else {
            self.events
                .send(Event::Edited(Err(NO_WORKTREE.to_owned())))
                .ok();
            return;
        };
        let events = self.events.clone();
        let started = std::thread::Builder::new()
            .name("dffy-stage".into())
            .spawn(move || {
                let plan = repo.plan_lines(&diff, &picked, Edit::Discard);
                let plan = plan.map(Box::new).map_err(|e| e.to_string());
                events.send(Event::Planned(plan)).ok();
            });
        if let Err(e) = started {
            self.events
                .send(Event::Edited(Err(format!("couldn't discard: {e}"))))
                .ok();
        }
    }

    /// Writes what `choices` resolve the conflicted file `path` to, on a
    /// thread of its own; then the list is read again, as for
    /// [`Self::edit_lines`].
    fn write_resolution(&self, path: BString, choices: Arc<Choices>) {
        let Some(repo) = self.files.as_ref().map(Repo::without_object_cache) else {
            self.events
                .send(Event::Edited(Err(NO_WORKTREE.to_owned())))
                .ok();
            return;
        };
        let (events, requests) = (self.events.clone(), self.requests.clone());
        let thread = std::thread::Builder::new()
            .name("dffy-resolve".into())
            .spawn(move || {
                let result = repo
                    .write_resolution(path.as_bstr(), &choices)
                    .map_err(|e| e.to_string());
                if result.is_ok() {
                    requests.send(Request::Rescan).ok();
                }
                events.send(Event::Resolved { path, result }).ok();
            });
        if let Err(e) = thread {
            self.events
                .send(Event::Edited(Err(format!("couldn't write the file: {e}"))))
                .ok();
        }
    }

    /// `git add`s `path`, marking its conflict resolved, on a thread of its
    /// own; then the list is read again.
    fn git_add(&self, path: BString) {
        let Some(root) = self
            .files
            .as_ref()
            .and_then(|r| r.workdir())
            .map(Path::to_owned)
        else {
            self.events
                .send(Event::Edited(Err(NO_WORKTREE.to_owned())))
                .ok();
            return;
        };
        let (events, requests) = (self.events.clone(), self.requests.clone());
        let thread = std::thread::Builder::new()
            .name("dffy-add".into())
            .spawn(move || {
                let shown = escape(&path);
                let out = Command::new("git")
                    .current_dir(&root)
                    .args(["--literal-pathspecs", "add", "--"])
                    .arg(std::ffi::OsStr::from_bytes(&path))
                    .stdin(std::process::Stdio::null())
                    .output();
                let said = match out {
                    Ok(out) if out.status.success() => {
                        requests.send(Request::Rescan).ok();
                        Ok(format!("added {shown}: its conflict is resolved"))
                    }
                    Ok(out) => {
                        let said = String::from_utf8_lossy(&out.stderr);
                        let first = said.lines().next().unwrap_or("it failed").to_owned();
                        Err(format!("git add {shown}: {first}"))
                    }
                    Err(e) => Err(format!("couldn't run git: {e}")),
                };
                events.send(Event::Edited(said)).ok();
            });
        if let Err(e) = thread {
            self.events
                .send(Event::Edited(Err(format!("couldn't run git: {e}"))))
                .ok();
        }
    }

    /// Opens a tab in the user's terminal at the working tree's root, on a
    /// thread of its own: a script driving the terminal can wait on macOS's
    /// prompt to let it. What came of it arrives as [`Event::Terminal`].
    fn open_terminal(&self, app: &mut App) {
        let Some(root) = self.files.as_ref().and_then(Repo::workdir) else {
            app.message("there's no working tree to open a terminal in");
            return;
        };
        let dir = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
        let macos = cfg!(target_os = "macos");
        let opener = match crate::terminal::opener(|name| std::env::var_os(name), macos, &dir, &[])
        {
            Ok(opener) => opener,
            Err(why) => {
                let outcome = Event::Terminal {
                    dir,
                    opened: Err(why),
                };
                self.events.send(outcome).ok();
                return;
            }
        };
        let events = self.events.clone();
        let thread = std::thread::Builder::new()
            .name("dffy-terminal".into())
            .spawn(move || {
                let program = Path::new(&opener.program)
                    .file_name()
                    .unwrap_or(&opener.program)
                    .to_string_lossy()
                    .into_owned();
                // A process group of its own, with no stdio, so nothing it
                // does reaches dffy's terminal or its signals.
                let status = Command::new(&opener.program)
                    .args(&opener.args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .process_group(0)
                    .status();
                let outcome = match status {
                    Ok(status) if status.success() => Ok(format!("opened {}", opener.opens)),
                    Ok(status) => Err(format!("{program} failed ({status})")),
                    Err(e) => Err(format!("couldn't run {program}: {e}")),
                };
                events
                    .send(Event::Terminal {
                        dir,
                        opened: outcome,
                    })
                    .ok();
            });
        if let Err(e) = thread {
            app.message(format!("couldn't open a terminal: {e}"));
        }
    }

    /// Where each of `paths` is at its snapshot, for the files opened
    /// outside the diff; on this thread, as a tree's lookup reads a few
    /// objects and a file's a stat. The working tree's files are those the
    /// index tracks, by their exact path, as the picker lists them: not an
    /// ignored file, nor a tracked one named in another case, which a
    /// case-insensitive filesystem would find.
    // The index is parsed per path looked up in the index or the working
    // tree, and the control API's clients, agents among them, may ask often:
    // take a loaded index if this becomes per file.
    fn look_up(
        &self,
        paths: Vec<(BString, dffy_core::document::Side, Snapshot)>,
    ) -> Vec<(BString, dffy_core::document::Side, app::Found)> {
        paths
            .into_iter()
            .map(|(path, side, at)| {
                let Some(repo) = &self.files else {
                    return (
                        path,
                        side,
                        Err("there's no repository to open it from".into()),
                    );
                };
                let tracked = || {
                    let mut seen = false;
                    let only = std::slice::from_ref(&path);
                    repo.list_paths(Snapshot::Worktree, only, |listed, _| {
                        seen = listed == path;
                        if seen {
                            std::ops::ControlFlow::Break(())
                        } else {
                            std::ops::ControlFlow::Continue(())
                        }
                    })
                    .map(|()| seen)
                };
                let found = match at {
                    Snapshot::Worktree => tracked().and_then(|tracked| {
                        if tracked {
                            repo.side_at(at, path.as_bstr())
                        } else {
                            Ok(None)
                        }
                    }),
                    _ => repo.side_at(at, path.as_bstr()),
                };
                (path, side, found.map_err(|e| e.to_string()))
            })
            .collect()
    }

    /// Hands the terminal to the editor and takes it back. Once it exits
    /// cleanly having changed the file, the file is read again where the
    /// view shows it from the working tree, as watch mode may not be on to
    /// do; one left as it was isn't, which would drop what's on it.
    fn edit(&self, app: &mut App, path: &BString, line: usize) -> io::Result<()> {
        let (Some(full), Some(reader)) = (
            self.files.as_ref().and_then(|f| f.on_disk(path.as_bstr())),
            &self.reader,
        ) else {
            // Stdin, a bare repository, or a path behind a symbolic link to
            // a directory, which leads out of the working tree.
            app.message(if self.files.is_some() {
                "this file isn't on disk to open"
            } else {
                "there's no working tree to open files in"
            });
            return Ok(());
        };
        let stamp = || {
            let meta = std::fs::metadata(&full).ok()?;
            Some((meta.modified().ok(), meta.len()))
        };
        let before = stamp();
        if self.in_editor(app, reader, &full, line)? && app.edited(path, stamp() != before) {
            self.requests
                .send(Request::Refresh(vec![path.clone()]))
                .ok();
        }
        Ok(())
    }

    /// Hands the terminal to `run`, given it, and takes it back once `run`
    /// returns what it did.
    fn suspended<T>(
        &self,
        app: &mut App,
        reader: &Reader,
        run: impl FnOnce(std::fs::File) -> io::Result<T>,
    ) -> io::Result<io::Result<T>> {
        reader.pause();
        self.suspended.store(true, Ordering::Relaxed);
        term::restore();
        let done = self.tty.try_clone().and_then(run);
        self.tty.enter()?;
        if !app.mouse() {
            self.tty.write(term::MOUSE_OFF)?;
        }
        self.suspended.store(false, Ordering::Relaxed);
        reader.resume();
        let (width, height) = self.tty.size();
        app.resize(width, height);
        app.invalidate();
        Ok(done)
    }

    /// Puts a thread's suggestion in place of its lines on a thread of its
    /// own, once HEAD is the review's head when it must be; then the list
    /// is read again, as watch mode may not be on to do.
    fn apply_suggestion(&self, suggestion: Suggestion) {
        let Some(repo) = self.files.as_ref().map(Repo::without_object_cache) else {
            self.events
                .send(Event::Applied(Err(NO_WORKTREE.to_owned())))
                .ok();
            return;
        };
        let (events, requests) = (self.events.clone(), self.requests.clone());
        let started = std::thread::Builder::new()
            .name("dffy-suggestion".into())
            .spawn(move || {
                let result = apply(&repo, &suggestion);
                if result.is_ok() {
                    requests.send(Request::Rescan).ok();
                }
                events.send(Event::Applied(result)).ok();
            });
        if let Err(e) = started {
            self.events
                .send(Event::Applied(Err(format!("couldn't apply it: {e}"))))
                .ok();
        }
    }

    /// Takes a checkpoint on a thread of its own; it comes back as
    /// [`Event::Checkpointed`].
    fn take_checkpoint(&self) {
        let repo = self.files.as_ref().map(Repo::without_object_cache);
        let events = self.events.clone();
        let started = std::thread::Builder::new()
            .name("dffy-checkpoint".into())
            .spawn(move || events.send(checkpoint(repo.as_ref(), false)).ok());
        if let Err(e) = started {
            let taken = Err(format!("couldn't take a checkpoint: {e}"));
            let event = Event::Checkpointed {
                taken,
                handoff: false,
            };
            self.events.send(event).ok();
        }
    }

    /// Hands `handoff`'s threads to the session that listens for them, if
    /// one does, else to the user's coding agent, which the agent plugin
    /// names and says how to start: once it has, the loop starts it from
    /// [`Event::Handoff`].
    fn hand_to_agent(&mut self, app: &mut App, handoff: &Handoff) {
        // Through the channel: the frame is out, and the loop waits next.
        let open = match &handoff.what {
            Handed::Thread(_) | Handed::Threads(_) | Handed::Check(_) => None,
            Handed::Open { roots, left } => Some((roots.len(), *left)),
        };
        let refuse = |events: &mpsc::Sender<Event>, why: String| {
            let started = Err(why);
            let left = open.map(|(_, left)| left);
            let unmarked = None;
            events
                .send(Event::HandedOff {
                    started,
                    left,
                    unmarked,
                    reached: None,
                })
                .ok();
        };
        let Some((repo, root)) = (self.files.as_ref()).and_then(|r| Some((r, r.workdir()?))) else {
            return refuse(
                &self.events,
                "there's no working tree for an agent to change".to_owned(),
            );
        };
        if let Err(why) = checked_out(repo, handoff.checkout.as_ref()) {
            return refuse(&self.events, why);
        }
        let local = crate::review::local_file(repo).ok().flatten();
        let local = local.map(|l| std::path::absolute(&l).unwrap_or(l));
        // Absolute: a session that listens may be in another directory.
        let file = std::path::absolute(&handoff.file).unwrap_or_else(|_| handoff.file.clone());
        let kept = if local.as_deref() == Some(&*file) {
            prompt::Kept::Local
        } else {
            prompt::Kept::File(&file)
        };
        let seed = match &handoff.what {
            Handed::Thread(root) => prompt::handoff(root, kept),
            // On one line, which is what a session that listens takes.
            Handed::Threads(roots) => {
                let each = roots.iter().map(|root| prompt::handoff(root, kept));
                each.collect::<Vec<_>>().join(" ")
            }
            Handed::Open { .. } => prompt::open_handoff(kept),
            Handed::Check(words) => words.clone(),
        };
        let checks = matches!(handoff.what, Handed::Check(_));
        match app.hand_over(handoff) {
            HandTo::Agent => {}
            HandTo::Session(reply, session) => {
                let repo = repo.without_object_cache();
                return self.hand_to_session((reply, session), repo, (handoff.clone(), seed));
            }
            HandTo::Later => {
                // Wakes the loop to draw what the app shows meanwhile.
                self.events.send(Event::Tick).ok();
                return;
            }
        }
        let dir = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
        let (config, events) = (self.agent_config.agent.clone(), self.events.clone());
        let roots = handoff.what.roots();
        match self.agent() {
            Ok(plugin) => {
                // Before the handoff can come, so it can't be said after.
                if !plugin.ready() {
                    events.send(Event::AgentStarting).ok();
                }
                plugin.on_handoff(config, move |to| {
                    let handoff = Event::Handoff {
                        seed,
                        dir,
                        to,
                        open,
                        roots,
                    };
                    events.send(handoff).ok();
                });
            }
            Err(agent::Said::Answered(Err(why))) => refuse(&events, why),
            Err(_) => refuse(
                &events,
                format!(
                    "{}, so no agent can take {} (see docs/plugins.md)",
                    agent::missing(),
                    if open.is_some() {
                        "the threads"
                    } else if checks {
                        "the check"
                    } else {
                        "the thread"
                    }
                ),
            ),
        }
    }

    /// Hands `handoff`, whose prompt is `seed`, to `session`, on a thread of
    /// its own.
    fn hand_to_session(
        &self,
        (reply, session): (Reply, Listening),
        repo: Repo,
        (handoff, seed): (Handoff, String),
    ) {
        let (events, name) = (self.events.clone(), session.name.clone());
        let left = left_of(&handoff);
        let started = std::thread::Builder::new()
            .name("dffy-hand-over".into())
            .spawn(move || deliver((reply, &session), &repo, (handoff, seed), &events));
        if let Err(e) = started {
            let handed = Event::HandedOff {
                started: Err(format!("couldn't send to {name}: {e}")),
                left,
                unmarked: None,
                reached: None,
            };
            self.events.send(handed).ok();
        }
    }

    /// Starts the agent `to` says on `seed`, the threads' prompt, as the
    /// user would run it, with none of dffy's flags: in a new tab of their
    /// terminal at `dir`, the working tree, or where it can't open one
    /// running a program, here, the viewer suspended until the agent exits,
    /// as for the editor. `open`, when `seed` points to your open threads,
    /// is how many, and how many stay in the other comments file; else
    /// `roots` are the threads it points to.
    fn start_agent(
        &self,
        app: &mut App,
        (seed, open, roots): (&str, Option<(usize, usize)>, Vec<String>),
        dir: &Path,
        to: Result<agent::Handoff, String>,
    ) -> io::Result<()> {
        let handoff = match to {
            Ok(handoff) => handoff,
            Err(why) => {
                app.handed_off(Err(why), open.map(|(_, left)| left), None, None);
                return Ok(());
            }
        };
        let custom = if (self.agent_config.agent.as_deref()).is_some_and(|c| c != handoff.name) {
            " · the agent setting is a command of yours, which takes no thread"
        } else {
            ""
        };
        let command = handoff.command(seed);
        let paste = if handoff.clipboard {
            self.copy(app, seed.as_bytes(), String::new())?;
            " · its first message is on the clipboard to paste"
        } else {
            ""
        };
        let note = format!("{paste}{custom}");
        let name = handoff.name;
        let macos = cfg!(target_os = "macos");
        let opener = crate::terminal::opener(|var| std::env::var_os(var), macos, dir, &command);
        // Taken before the agent starts, so its first edits are after it.
        let repo = self.files.as_ref().map(Repo::without_object_cache);
        let opener = match opener {
            Ok(opener) => opener,
            Err(why) => {
                // The viewer gives the agent the terminal next, and draws
                // nothing until it exits.
                self.events.send(checkpoint(repo.as_ref(), true)).ok();
                let reached = Reached { to: name, roots };
                return self.agent_here(app, (reached, &command), dir, (&why, &note));
            }
        };
        let events = self.events.clone();
        let started = std::thread::Builder::new()
            .name("dffy-terminal".into())
            .spawn({
                let name = name.clone();
                move || {
                    let reached = Reached {
                        to: name.clone(),
                        roots,
                    };
                    events.send(checkpoint(repo.as_ref(), true)).ok();
                    let program = Path::new(&opener.program)
                        .file_name()
                        .unwrap_or(&opener.program)
                        .to_string_lossy()
                        .into_owned();
                    let status = Command::new(&opener.program)
                        .args(&opener.args)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .process_group(0)
                        .status();
                    let started = match (status, open) {
                        (Ok(status), Some((count, _))) if status.success() => {
                            let s = if count == 1 { "" } else { "s" };
                            Ok(format!("sent {count} thread{s} to {name}{note}"))
                        }
                        (Ok(status), None) if status.success() => {
                            Ok(format!("started {name} in {}{note}", opener.opens))
                        }
                        (Ok(status), _) => Err(format!("{program} failed ({status})")),
                        (Err(e), _) => Err(format!("couldn't run {program}: {e}")),
                    };
                    let handed = Event::HandedOff {
                        reached: started.is_ok().then_some(reached),
                        started,
                        left: open.map(|(_, left)| left),
                        unmarked: None,
                    };
                    events.send(handed).ok();
                }
            });
        if let Err(e) = started {
            let left = open.map(|(_, left)| left);
            app.handed_off(Err(format!("couldn't start {name}: {e}")), left, None, None);
        }
        Ok(())
    }

    /// Runs the agent `command` names in `dir` on this terminal, as the
    /// editor runs, `why` no tab could, and says `note` after; then the
    /// list is read again. Once it ran, the threads it's started on count
    /// as having `reached` it.
    fn agent_here(
        &self,
        app: &mut App,
        (reached, command): (Reached, &[OsString]),
        dir: &Path,
        (why, note): (&str, &str),
    ) -> io::Result<()> {
        let name = reached.to.as_str();
        let Some(reader) = &self.reader else {
            let why = format!("{why}, and there's no terminal to run {name} on here");
            let started = Err(why);
            let handed = Event::HandedOff {
                started,
                left: None,
                unmarked: None,
                reached: None,
            };
            self.events.send(handed).ok();
            return Ok(());
        };
        // All three on the terminal: dffy's stdout may be piped.
        let status = self.suspended(app, reader, |tty| {
            Command::new(&command[0])
                .args(&command[1..])
                .current_dir(dir)
                .stdout(tty.try_clone()?)
                .stderr(tty.try_clone()?)
                .stdin(tty)
                .status()
        })?;
        self.requests.send(Request::Rescan).ok();
        match status {
            Ok(status) if status.success() => {
                app.message(format!("{name} exited; it ran here, as {why}{note}"));
                app.fixes_reached(&reached);
            }
            Ok(status) => app.message(format!("{name} exited with {status}")),
            Err(e) => app.message(format!("couldn't start {name}: {e}")),
        }
        // Wakes the loop to draw the viewer again.
        self.events.send(Event::Resize).ok();
        Ok(())
    }

    /// Returns whether the editor exited cleanly; why not goes in the
    /// status bar.
    fn in_editor(
        &self,
        app: &mut App,
        reader: &Reader,
        path: &Path,
        line: usize,
    ) -> io::Result<bool> {
        let status = self.suspended(app, reader, |tty| editor::open(path, line, tty))?;
        Ok(match status {
            Ok(status) if status.success() => true,
            Ok(status) => {
                app.message(format!("the editor exited with {status}"));
                false
            }
            Err(e) => {
                app.message(format!("couldn't start the editor: {e}"));
                false
            }
        })
    }

    /// The review plugin's process, started in the working tree's root on
    /// first use, or why there's none. Its naming, once it has initialized,
    /// comes back as [`Event::Described`].
    fn plugin(&mut self) -> Result<&review::Plugin, String> {
        if self.plugin.is_none() {
            let name = self.review_name.clone().ok_or("no review plugin set")?;
            let full = format!("{}{name}", crate::plugin::REVIEW_PREFIX);
            let root = (self.files.as_ref().and_then(Repo::workdir))
                .ok_or("there's no working tree to run the review plugin in")?;
            let program = crate::plugin::find(crate::plugin::REVIEW_PREFIX, &name)
                .ok_or_else(|| format!("{full} isn't installed (see docs/plugins.md)"))?;
            let reviews =
                (self.files.as_ref()).and_then(|repo| crate::review::reviews_dir(repo, &name));
            let plugin = review::Plugin::start(&program, (Some(root), reviews), self.cache.clone())
                .map_err(|e| format!("couldn't start {full}: {e}"))?;
            let events = self.events.clone();
            plugin.on_ready(move |naming| {
                let described = naming
                    .ok()
                    .map(|naming| review::Described { program, naming });
                events.send(Event::Described(described)).ok();
            });
            let events = self.events.clone();
            plugin.on_push(move |push| events.send(Event::ReviewPush(push)).is_ok());
            self.plugin = Some(plugin);
        }
        self.plugin.as_ref().ok_or_else(String::new)
    }

    /// The agent plugin's process, started in the working tree's root on
    /// first use, or what an ask says when there's none. The agents it
    /// lists, once it has initialized, come back as [`Event::Agents`].
    fn agent(&mut self) -> Result<&agent::Plugin, agent::Said> {
        if self.agent.is_none() {
            let program = agent::find().ok_or(agent::Said::NotInstalled)?;
            let failed = |why: String| agent::Said::Answered(Err(why));
            let root = (self.files.as_ref().and_then(Repo::workdir))
                .ok_or_else(|| failed("there's no working tree for an agent to read".to_owned()))?;
            let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
            let plugin = agent::Plugin::start(&program, Some(&root), self.agent_config.clone())
                .map_err(|e| failed(format!("couldn't start {}: {e}", agent::PROGRAM)))?;
            plugin.close_on_panic();
            let events = self.events.clone();
            plugin.on_ready(move |agents| {
                events.send(Event::Agents(agents)).ok();
            });
            self.agent = Some(plugin);
        }
        self.agent.as_ref().ok_or(agent::Said::NotInstalled)
    }

    /// Does `work` on a thread of its own: it reads what's kept in files
    /// that may be large, or the whole diff, or keeps an answer.
    fn run_work(&mut self, app: &mut App, work: RunWork) {
        let Some(repo) = &self.files else {
            return;
        };
        let events = self.events.clone();
        let spawn = |read: Box<dyn FnOnce() -> Event + Send>| {
            std::thread::Builder::new()
                .name("dffy-run".into())
                .spawn(move || events.send(read()).ok())
        };
        let (started, id) = match work {
            RunWork::Kept(then) => {
                let Some(subject) = app.subject(repo, &self.paths) else {
                    return;
                };
                if then == Then::Listed && app.shows_kept(&subject) {
                    return;
                }
                let (diff, overview) = (app.diffs(), app.overview_open());
                let read = move || Event::Kept {
                    diff,
                    kept: Kept::read(&subject, overview),
                    subject,
                    then,
                };
                (spawn(Box::new(read)), None)
            }
            RunWork::Read { id, reading, diff } => {
                let repo = repo.without_object_cache();
                let read = move || Event::RunPrepared {
                    id,
                    prepared: reading.prepare(&repo, *diff).map(Box::new),
                };
                (spawn(Box::new(read)), Some(id))
            }
            RunWork::Check(wanted) => {
                if let Some(subject) = app.subject(repo, &self.paths) {
                    app.start_check(subject, *wanted);
                }
                // What that asks for is taken with the next frame.
                self.events.send(Event::Tick).ok();
                return;
            }
            RunWork::Checked => {
                let Some(subject) = app.subject(repo, &self.paths) else {
                    return;
                };
                let read = move || Event::Checked {
                    kept: subject.kept_checked(),
                    subject,
                };
                (spawn(Box::new(read)), None)
            }
            RunWork::TurnDown { subject, why } => {
                let keep = move || Event::CheckTurnedDown(subject.turn_down_check(why));
                (spawn(Box::new(keep)), None)
            }
            RunWork::TakeCheck { id, taking } => {
                let take = move || Event::CheckTaken {
                    id,
                    taken: taking.take(),
                };
                match spawn(Box::new(take)) {
                    Ok(thread) => self.checking = Some(thread),
                    Err(e) => {
                        let taken = Err(format!("couldn't keep the answer: {e}"));
                        self.events.send(Event::CheckTaken { id, taken }).ok();
                    }
                }
                return;
            }
            RunWork::Take { id, taking } => {
                let take = move || Event::RunTaken {
                    id,
                    taken: taking.take().map(Box::new),
                };
                match spawn(Box::new(take)) {
                    Ok(thread) => self.taking = Some(thread),
                    Err(e) => {
                        let taken = Err(format!("couldn't keep the answer: {e}"));
                        self.events.send(Event::RunTaken { id, taken }).ok();
                    }
                }
                return;
            }
        };
        if let (Err(e), Some(id)) = (started, id) {
            let prepared = Err(format!("couldn't read the changes: {e}"));
            self.events.send(Event::RunPrepared { id, prepared }).ok();
        }
    }

    /// Has [`Event::Agents`] come, which something waits for, with why there
    /// are none where the plugin can't say.
    fn list_agents(&mut self) {
        let events = self.events.clone();
        let why = match self.agent() {
            Ok(plugin) => {
                return plugin.on_listed(move |agents| {
                    events.send(Event::Agents(agents)).ok();
                });
            }
            Err(agent::Said::Answered(Err(why))) => why,
            Err(_) => agent::missing(),
        };
        events.send(Event::Agents(Err(why))).ok();
    }

    /// Does `errand` for the overview's page, what reads or writes files on
    /// a thread of its own.
    fn errand(&mut self, app: &mut App, errand: Errand) {
        if matches!(errand, Errand::ListAgents) {
            return self.list_agents();
        }
        let keeps = keeps(&errand);
        let Some(repo) = &self.files else {
            return;
        };
        let spawn = |work: Box<dyn FnOnce() -> Option<Event> + Send>| {
            let events = self.events.clone();
            std::thread::Builder::new()
                .name("dffy-overview".into())
                .spawn(move || {
                    if let Some(event) = work() {
                        events.send(event).ok();
                    }
                })
                .map(Some)
        };
        let started = match errand {
            Errand::Relate(of) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || {
                    let relation = app::relation(&repo, &of);
                    Some(Event::Related { of, relation })
                }))
            }
            Errand::Count(of) => {
                let root = repo.workdir().map(Path::to_owned);
                spawn(Box::new(move || {
                    let count = root.and_then(|root| app::new_commits(&root, &of));
                    Some(Event::NewerCounted { of, count })
                }))
            }
            errand @ (Errand::Since { .. } | Errand::Rounds { .. }) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || stands(&repo, errand)))
            }
            Errand::Asked { diff, wrote } => {
                let (repo, prompts) = (repo.without_object_cache(), self.keep_prompts);
                spawn(Box::new(move || {
                    Some(Event::Asked {
                        diff: diff.diff,
                        found: diff.read(&repo, wrote.as_ref(), prompts),
                        wrote: wrote.is_some(),
                    })
                }))
            }
            Errand::Walk(walking) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || {
                    let (kept, read) = walking.read(&repo);
                    Some(Event::Walkthrough {
                        diff: walking.diff,
                        kept: kept.map(|kept| kept.map(Box::new)),
                        read,
                    })
                }))
            }
            Errand::ListAgents => Ok(None),
            Errand::FindAgent(find) => spawn(Box::new(move || Some(Event::AgentLookedFor(find())))),
            Errand::Mark(marking) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || {
                    Some(Event::Marked(marking.keep(&repo).map(Box::new)))
                }))
            }
            Errand::Changes(files) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || {
                    let read = files.iter().filter_map(|file| file.read(&repo).ok());
                    Some(Event::ChangesRead(read.collect()))
                }))
            }
            Errand::Decide(deciding, diff) => {
                let repo = repo.without_object_cache();
                spawn(Box::new(move || {
                    Some(Event::Decided(deciding.keep(&repo, &diff)))
                }))
            }
            Errand::Told => {
                let dir = repo.common_dir().map(Path::to_owned);
                spawn(Box::new(move || {
                    if let Some(dir) = dir {
                        state::tell_prompts(&dir);
                    }
                    None
                }))
            }
        };
        match started {
            Ok(thread) => {
                self.keeping.retain(|thread| !thread.is_finished());
                self.keeping.extend(thread.filter(|_| keeps));
            }
            Err(e) => app.message(format!("couldn't start a thread: {e}")),
        }
    }

    /// Ends what keeps the user's marks and words, as the viewer ends, for
    /// as long as that takes: what's under way, and what was still to start.
    fn keep_all(&mut self, app: &mut App, rx: &mpsc::Receiver<Event>) {
        for thread in self.keeping.drain(..) {
            thread.join().ok();
        }
        let events = rx.try_iter();
        let unkept = keep_left(app, events, self.files.as_ref(), self.keep_prompts);
        self.unkept.extend(unkept);
    }

    /// Asks the agent plugin `request` as ask `id`, its agent running in
    /// `place`, what it says coming back as [`Event::Agent`], and what it
    /// says on the way as [`Event::AgentHeard`]. An ask that can't be made
    /// says why as its end.
    fn ask(&mut self, id: u64, request: &agent::Request, place: agent::Place) {
        let sink = self.events.clone();
        let hears = self.events.clone();
        match self.agent() {
            Ok(plugin) => {
                if !plugin.ready() {
                    sink.send(Event::AgentStarting).ok();
                }
                let hear = move |heard| {
                    hears.send(Event::AgentHeard { id, heard }).ok();
                };
                let run = plugin.ask_in(place, request, hear, move |said| {
                    sink.send(Event::Agent { id, said }).ok();
                });
                self.asks.insert(id, run);
            }
            Err(said) => {
                sink.send(Event::Agent { id, said }).ok();
            }
        }
    }

    /// Asks the review plugin `request` as request `id`, what it says
    /// coming back as [`Event::Review`]. A `prepare`, `pull` or `post`
    /// cancels the one before it. A request that can't be made says why as
    /// its end.
    fn request(&mut self, id: u64, request: &review::Request) {
        if request.exclusive()
            && let Some(old) = self.review_run.take()
        {
            old.cancel();
        }
        let sink = self.events.clone();
        let run = match self.plugin() {
            Ok(plugin) => plugin.request(request, move |said| {
                sink.send(Event::Review { id, said }).is_ok()
            }),
            Err(why) => {
                sink.send(Event::Review {
                    id,
                    said: Said::Done(Err(why)),
                })
                .ok();
                return;
            }
        };
        if request.exclusive() {
            self.review_run = Some(run);
        }
    }

    /// The quit. One that stops a post running asks the plugin to stop it
    /// and waits for its end, as killing it mid-request could leave what it
    /// posted without its refs, posted again next time; what's being
    /// written is saved after.
    fn quit(&mut self, app: &mut App, rx: &mpsc::Receiver<Event>) -> io::Result<()> {
        if !app.posting_now() {
            return Ok(());
        }
        if let Some(run) = &self.review_run {
            run.cancel();
        }
        app.message("stopping the post…");
        self.paint(app)?;
        finish_post(app, rx);
        app.interrupted();
        Ok(())
    }

    /// Tells the review plugin which review the viewer shows, for it to
    /// watch.
    fn watch_review(&self, app: &App) {
        if let Some(plugin) = &self.plugin {
            plugin.watch(app.session_pointer().map(|(_, id, _)| id).as_deref());
        }
    }

    /// Lists `revisions` from now on, when given, with the comments in
    /// `comments` when that's another file. `moved` is a review's head before
    /// and after an update, whose commits are counted for the note.
    fn retarget(
        &mut self,
        app: &mut App,
        revisions: Option<Revisions>,
        comments: Option<PathBuf>,
        moved: Option<(String, String)>,
    ) {
        if let Some(mut revisions) = revisions {
            // Checked first: once the list has a range that doesn't
            // resolve, every refresh after fails too.
            let from = (app.reviewed_from()).map(|(last, head)| (last.to_owned(), head.to_owned()));
            if let (Some((last, head)), Some(repo)) = (from, &self.files) {
                if !repo.is_revision(&last) {
                    if let Some(whole) = app.reviewed_head_missing() {
                        revisions = whole;
                    }
                } else if let Some(root) = repo.workdir() {
                    let (root, events) = (root.to_owned(), self.events.clone());
                    // A git process, which the loop spends drawing instead.
                    std::thread::Builder::new()
                        .name("dffy-review-rebased".into())
                        .spawn(move || {
                            if rewritten(&root, &last, &head) {
                                events.send(Event::ReviewRebased { last, head }).ok();
                            }
                        })
                        .ok();
                }
            }
            self.requests.send(Request::Retarget(revisions)).ok();
        }
        let repointed = comments.is_some() || moved.is_some();
        if let Some(path) = comments {
            let files = app.comment_files(path.clone());
            app.set_comments(path);
            self.watch_kept(files);
        }
        if repointed {
            self.point_session(app);
        }
        if let (Some((old, new)), Some(root)) = (moved, self.files.as_ref().and_then(Repo::workdir))
        {
            let (root, events) = (root.to_owned(), self.events.clone());
            // A git process takes milliseconds to start, which the loop
            // spends drawing instead.
            std::thread::Builder::new()
                .name("dffy-review-count".into())
                .spawn(move || {
                    let count = app::new_commits(&root, &[old, new]);
                    events.send(Event::ReviewMoved(count)).ok();
                })
                .ok();
        }
    }

    /// Writes a comment in the editor, from `text`, on a temporary file
    /// removed after; what's written goes to [`App::composed`]. Text that
    /// couldn't be saved, nor go back in the box, stays in a file of its
    /// own, which the status bar names; so does what an editor that failed
    /// wrote, as the box only gets back what it handed over.
    fn compose(&self, app: &mut App, text: &str) -> io::Result<()> {
        let Some(reader) = &self.reader else {
            app.composed(None);
            return Ok(());
        };
        let path = std::env::temp_dir().join(format!("dffy-comment-{}.md", std::process::id()));
        if let Err(e) = write_private(&path, text) {
            app.message(format!("couldn't write {}: {e}", path.display()));
            app.composed(None);
            return Ok(());
        }
        let clean = self.in_editor(app, reader, &path, 1)?;
        let written = std::fs::read_to_string(&path).ok();
        if !clean {
            app.composed(None);
            if written.is_some_and(|w| w != text) {
                let kept = keep(&path);
                app.message(format!(
                    "the editor failed; what it wrote is in {}",
                    kept.display()
                ));
                return Ok(());
            }
        } else if app.composed(written).is_some() {
            let kept = keep(&path);
            app.message(format!("not saved; the text is in {}", kept.display()));
            return Ok(());
        }
        std::fs::remove_file(&path).ok();
        Ok(())
    }

    /// Has the user edit `text`, what they asked for, in the editor, on a
    /// temporary file that's removed once what they wrote is kept.
    fn edit_asked(&self, app: &mut App, text: &str) -> io::Result<()> {
        let Some(reader) = &self.reader else {
            return Ok(());
        };
        let path = std::env::temp_dir().join(format!("dffy-asked-{}.md", std::process::id()));
        if let Err(e) = write_private(&path, text) {
            app.message(format!("couldn't write {}: {e}", path.display()));
            return Ok(());
        }
        let clean = self.in_editor(app, reader, &path, 1)?;
        match std::fs::read_to_string(&path) {
            Ok(written) if written.trim() == text.trim() => {
                if clean {
                    app.message("nothing changed");
                }
                std::fs::remove_file(&path).ok();
            }
            Ok(written) if clean => app.asked_edited(Wrote {
                text: written,
                file: keep(&path),
            }),
            Ok(_) => {
                let kept = keep(&path);
                app.message(format!(
                    "the editor failed; what it wrote is in {}",
                    kept.display()
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => app.message("nothing changed"),
            Err(e) => {
                let kept = keep(&path);
                let kept = kept.display();
                app.message(format!("what you wrote can't be read: {e}; it's in {kept}"));
            }
        }
        Ok(())
    }

    /// Points the session pointer at the review session shown, for `dffy
    /// comments --session` and agents, and the review plugin at it, for it
    /// to watch. The pointer stays when the viewer exits; the next session
    /// replaces it.
    fn point_session(&self, app: &mut App) {
        self.watch_review(app);
        let (Some(repo), Some((comments, review, head))) = (&self.files, app.session_pointer())
        else {
            return;
        };
        let pointer = crate::review::Pointer {
            comments,
            review,
            branch: crate::review::current_branch(repo),
            head,
        };
        if let Err(e) = crate::review::write_session(repo, &pointer) {
            app.message(format!("the session pointer isn't written: {e}"));
        }
    }
}

/// What `errand` counts for where a review stands.
fn stands(repo: &Repo, errand: Errand) -> Option<Event> {
    match errand {
        Errand::Since { of, wanted } => {
            let since = app::since(repo, &of, &wanted).transpose()?;
            Some(Event::SinceCounted { of, since })
        }
        Errand::Rounds {
            comments,
            submitted,
        } => {
            let open = app::rounds(repo, &comments, submitted);
            Some(Event::RoundsRead { comments, open })
        }
        _ => None,
    }
}

/// Keeps what's left to of the user's marks and words as the viewer ends,
/// `events` being those that came since it did. What isn't kept, and why.
fn keep_left(
    app: &mut App,
    events: impl IntoIterator<Item = Event>,
    repo: Option<&Repo>,
    prompts: bool,
) -> Vec<String> {
    let mut unkept = Vec::new();
    for event in events {
        match event {
            Event::Asked {
                found: Err(why),
                wrote: true,
                ..
            } => unkept.push(why),
            Event::CheckTaken { taken, .. } => {
                let failures = taken.map(CheckTaken::failures);
                unkept.extend(failures.unwrap_or_else(|why| vec![why]));
            }
            // What's kept isn't again: a thread would be another one.
            Event::Decided(done) => {
                let why = done.as_ref().err();
                unkept.extend(why.map(|why| format!("a decision isn't kept: {why}")));
                app.event(Event::Decided(done));
            }
            _ => {}
        }
    }
    for errand in app.take_errands() {
        match (errand, repo) {
            (Errand::Asked { diff, wrote }, Some(repo)) if wrote.is_some() => {
                unkept.extend(diff.read(repo, wrote.as_ref(), prompts).err());
            }
            (
                Errand::Rounds {
                    comments,
                    submitted: true,
                },
                Some(repo),
            ) => unkept.extend(app::rounds(repo, &comments, true).err()),
            _ => {}
        }
    }
    if let Some(repo) = repo {
        for mark in app.unkept_marks() {
            if let Err(why) = mark.keep(repo) {
                unkept.push(format!("the mark isn't kept: {why}"));
            }
        }
        let (decided, diff) = app.unkept_decisions();
        for deciding in decided {
            if let Err(why) = deciding.keep(repo, &diff) {
                unkept.push(format!("a decision isn't kept: {why}"));
            }
        }
    }
    unkept
}

/// Whether `errand` keeps something of the user's.
fn keeps(errand: &Errand) -> bool {
    matches!(
        errand,
        Errand::Mark(_)
            | Errand::Decide(..)
            | Errand::Asked { wrote: Some(_), .. }
            | Errand::Rounds {
                submitted: true,
                ..
            }
    )
}

/// Keeps `text`, a box's whose thread is gone, in a file of its own that
/// the status bar names.
fn keep_text(app: &mut App, text: &str) {
    let path = std::env::temp_dir().join(format!("dffy-comment-{}.md", std::process::id()));
    match write_private(&path, text) {
        Ok(()) => {
            let kept = keep(&path);
            app.message(format!(
                "the thread you were writing in is gone; your text is in {}",
                kept.display()
            ));
        }
        Err(e) => app.message(format!(
            "the thread you were writing in is gone, and its text couldn't be kept: {e}"
        )),
    }
}

/// Keeps the file at `path` that the user wrote in under a name of its own,
/// which the next one's doesn't take; where it is now.
fn keep(path: &Path) -> PathBuf {
    let kept = path.with_file_name(format!(
        "{}-{}.md",
        path.file_stem().unwrap_or_default().display(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    ));
    match std::fs::rename(path, &kept) {
        Ok(()) => kept,
        Err(_) => path.to_owned(),
    }
}

/// Whether git in `root` says `last` isn't an ancestor of `head`, as after
/// a rebase; a git that can't tell says nothing.
fn rewritten(root: &Path, last: &str, head: &str) -> bool {
    Command::new("git")
        .args(["merge-base", "--is-ancestor", last, head])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.code() == Some(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone else's review is the working tree's to change only while
    /// HEAD is its head.
    #[test]
    fn the_working_tree_is_a_reviews_only_on_its_head() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        let head = git(&["rev-parse", "HEAD"]);
        let repo = Repo::discover(dir.path()).expect("repo");
        let review = |head: &str| Checkout {
            label: "PR #7".to_owned(),
            head: head.to_owned(),
            command: None,
        };
        assert_eq!(checked_out(&repo, None), Ok(()));
        assert_eq!(checked_out(&repo, Some(&review(&head))), Ok(()));
        assert_eq!(
            checked_out(&repo, Some(&review(&"0".repeat(40)))),
            Err("check out PR #7 first: HEAD isn't its head".to_owned())
        );
        // The plugin's command, when it gives one, says how.
        let elsewhere = Checkout {
            command: Some("gh pr checkout 7".to_owned()),
            ..review(&"0".repeat(40))
        };
        assert_eq!(
            checked_out(&repo, Some(&elsewhere)),
            Err("check out PR #7 first: gh pr checkout 7".to_owned())
        );
    }

    /// `handoff` of your open threads, 2 of them with 3 more in the other
    /// file, delivered to claude in a new repository, or outside one: the
    /// answer and the events.
    fn delivered(
        in_repo: bool,
        checkpointed: bool,
        meanwhile: impl FnOnce(&Reply),
    ) -> (Option<String>, Vec<Event>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(args)
                .output();
            assert!(out.expect("git runs").status.success(), "git {args:?}");
        };
        if in_repo {
            git(&["init", "-q"]);
            std::fs::write(dir.path().join("a"), "a\n").expect("write");
        } else {
            git(&["init", "-q", "--bare"]);
        }
        let repo = Repo::discover(dir.path()).expect("repo");
        let (reply, answer) = Reply::channel();
        meanwhile(&reply);
        let claude = Listening {
            number: 4,
            name: "claude".to_owned(),
            told_apart: " · edited 3h ago".to_owned(),
        };
        let handoff = Handoff {
            what: Handed::Open {
                roots: vec!["a".to_owned(), "b".to_owned()],
                left: 3,
            },
            file: PathBuf::new(),
            checkout: None,
            to: To::Anyone,
            checkpointed,
        };
        let (tx, rx) = mpsc::channel();
        deliver((reply, &claude), &repo, (handoff, "Go".to_owned()), &tx);
        drop(tx);
        (answer.recv().ok(), rx.into_iter().collect())
    }

    /// A session gets the prompt after the checkpoint, and what's said counts
    /// the threads left in the other file.
    #[test]
    fn a_session_gets_the_threads_after_the_checkpoint() {
        let (answer, events) = delivered(true, false, |_| {});
        assert_eq!(
            answer.as_deref(),
            Some("{\"id\":1,\"result\":{\"prompt\":\"Go\"}}\n")
        );
        assert!(
            matches!(
                &events[..],
                [
                    Event::Checkpointed {
                        taken: Ok(_),
                        handoff: true
                    },
                    Event::HandedOff {
                        started: Ok(note),
                        left: Some(3),
                        unmarked: None,
                        reached: Some(Reached { to, roots }),
                    }
                ] if note == "sent 2 threads to claude · edited 3h ago"
                    && to == "claude"
                    && *roots == ["a", "b"]
            ),
            "{} events",
            events.len()
        );
    }

    /// Called away as the checkpoint is taken, the hand-over comes back to
    /// wait for that session, its checkpoint taken once.
    #[test]
    fn a_session_called_away_during_the_checkpoint_hands_back() {
        let call_off = |reply: &Reply| {
            let flag = reply.watch().upgrade().expect("held");
            flag.store(true, Ordering::Relaxed);
        };
        let (answer, events) = delivered(true, false, call_off);
        assert_eq!(answer, None);
        let [
            Event::Checkpointed { taken: Ok(_), .. },
            Event::HandedBack(back),
        ] = &events[..]
        else {
            panic!("{} events", events.len());
        };
        assert!(back.checkpointed);
        assert!(matches!(&back.to, To::Session { number: 4, name } if name == "claude"));
        let (_, events) = delivered(true, true, |_| {});
        assert!(
            matches!(events[..], [Event::HandedOff { .. }]),
            "no second one"
        );
    }

    /// Without its checkpoint, the threads still go, and what's said doesn't
    /// offer to show the turn since it.
    #[test]
    fn a_hand_over_without_its_checkpoint_says_so() {
        let (answer, events) = delivered(false, false, |_| {});
        assert!(answer.is_some());
        let [
            Event::Checkpointed {
                taken: Err(why), ..
            },
            Event::HandedOff {
                started: Ok(_),
                unmarked: Some(unmarked),
                ..
            },
        ] = &events[..]
        else {
            panic!("{} events", events.len());
        };
        assert_eq!(why, unmarked);
    }

    /// A review shows its head's tree, not the working tree; once its head
    /// is checked out, a suggestion applies to the file on disk, and on
    /// another HEAD it's refused, writing nothing.
    #[test]
    fn a_suggestion_on_a_review_applies_once_its_head_is_checked_out() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let file = dir.path().join("f.txt");
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(&file, "a\nb\nc\n").expect("write");
        git(&["add", "f.txt"]);
        git(&["commit", "-q", "-m", "base"]);
        std::fs::write(&file, "a\nB\nc\n").expect("write");
        git(&["commit", "-q", "-am", "head"]);
        let head = git(&["rev-parse", "HEAD"]);
        let repo = Repo::discover(dir.path()).expect("repo");
        let revisions = Revisions {
            revs: vec!["HEAD~1...HEAD".to_owned()],
            ..Default::default()
        };
        let spec = repo.resolve_revisions(&revisions).expect("resolves");
        let mut found = None;
        repo.for_each_change(&spec, &[], |c| {
            found = Some(c);
            std::ops::ControlFlow::Break(())
        })
        .expect("lists");
        let diff = (repo.file_diff(found.expect("listed"), &Options::default())).expect("diffs");
        let diff = Arc::new(diff);
        let suggestion = |head: &str| Suggestion {
            anchor: dffy_core::annotation::Anchor::new(&diff.new, 1..2),
            diff: Arc::clone(&diff),
            at: 1,
            lines: vec!["bee".to_owned()],
            checkout: Some(Checkout {
                label: "PR #7".to_owned(),
                head: head.to_owned(),
                command: None,
            }),
            thread: "t".to_owned(),
            comment: "t".to_owned(),
        };

        git(&["checkout", "-q", "HEAD~1"]);
        assert_eq!(
            apply(&repo, &suggestion(&head)),
            Err("check out PR #7 first: HEAD isn't its head".to_owned())
        );
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "a\nb\nc\n");

        git(&["checkout", "-q", &head]);
        assert_eq!(
            apply(&repo, &suggestion(&head)),
            Ok(dffy_core::annotation::Applied {
                replaced: 1..2,
                lines: 1..2,
                anchor: None,
            }),
            "the review's diff shows its head, which keeps the old lines"
        );
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "a\nbee\nc\n");
    }

    /// A range ending at HEAD, as `main..HEAD`, shows the commit the working
    /// tree was made from: a suggestion there applies to the file on disk,
    /// unless its lines changed there. A range ending elsewhere is refused.
    #[test]
    fn a_suggestion_on_a_range_applies_when_its_new_side_is_heads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
        };
        let file = dir.path().join("f.txt");
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(&file, "a\nb\nc\n").expect("write");
        git(&["add", "f.txt"]);
        git(&["commit", "-q", "-m", "base"]);
        git(&["checkout", "-q", "-b", "topic"]);
        std::fs::write(&file, "a\nB\nc\n").expect("write");
        git(&["commit", "-q", "-am", "one"]);
        std::fs::write(&file, "a\nB\nC\n").expect("write");
        git(&["commit", "-q", "-am", "two"]);
        let repo = Repo::discover(dir.path()).expect("repo");
        let suggestion = |range: &str| {
            let revisions = Revisions {
                revs: vec![range.to_owned()],
                ..Default::default()
            };
            let spec = repo.resolve_revisions(&revisions).expect("resolves");
            let mut found = None;
            repo.for_each_change(&spec, &[], |c| {
                found = Some(c);
                std::ops::ControlFlow::Break(())
            })
            .expect("lists");
            let diff =
                (repo.file_diff(found.expect("listed"), &Options::default())).expect("diffs");
            Suggestion {
                anchor: dffy_core::annotation::Anchor::new(&diff.new, 1..2),
                diff: Arc::new(diff),
                at: 1,
                lines: vec!["bee".to_owned()],
                checkout: None,
                thread: "t".to_owned(),
                comment: "t".to_owned(),
            }
        };

        assert_eq!(
            apply(&repo, &suggestion("main..HEAD~1")),
            Err(
                "can't apply a suggestion: it works on the working tree or HEAD, \
                 and this file's new side is neither"
                    .to_owned()
            )
        );
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "a\nB\nC\n");

        let on_head = suggestion("main..HEAD");
        std::fs::write(&file, "a\nX\nC\n").expect("write");
        assert_eq!(
            apply(&repo, &on_head),
            Err("can't apply the suggestion: its lines changed since it was written".to_owned())
        );
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "a\nX\nC\n");

        std::fs::write(&file, "a\nB\nC\nd\n").expect("write");
        assert_eq!(
            apply(&repo, &on_head).map(|a| (a.replaced, a.anchor)),
            Ok((1..2, None)),
            "the diff shows HEAD's version, which keeps the old lines"
        );
        assert_eq!(
            std::fs::read_to_string(&file).expect("read"),
            "a\nbee\nC\nd\n"
        );
    }

    /// How many events a write makes is the backend's; the app's reload
    /// skips those that changed nothing.
    #[test]
    fn a_change_to_a_kept_file_sends_an_event() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("dffy").join("comments.json");
        let local = dir.path().join("local.json");
        let walks = dir.path().join("dffy").join("walkthrough.json");
        let (tx, rx) = mpsc::channel();
        let comments = vec![path.clone(), local.clone()];
        let watching = watch_kept(comments, vec![walks.clone()], tx).expect("spawned");
        let wait = Duration::from_secs(10);
        assert!(
            matches!(rx.recv_timeout(wait), Ok(Event::Comments)),
            "in place"
        );
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::WalkthroughFile)));
        std::fs::write(&walks, "{}").expect("write");
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::WalkthroughFile)));
        let empty = "{\"version\":1,\"comments\":[]}";
        std::fs::write(&path, empty).expect("write");
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::Comments)));
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, "{\"version\":1,\"notice\":\"x\",\"comments\":[]}").expect("write");
        std::fs::rename(&tmp, &path).expect("rename");
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::Comments)));
        std::fs::write(&local, empty).expect("write");
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::Comments)));
        drop(watching);
        loop {
            match rx.recv_timeout(wait) {
                Ok(Event::Comments | Event::WalkthroughFile) => {}
                Ok(_) => panic!("not a kept file's event"),
                Err(e) => {
                    assert_eq!(e, mpsc::RecvTimeoutError::Disconnected, "the watches end");
                    break;
                }
            }
        }
    }
}
