//! What agents make of the diff in the viewer: the key on the overview's
//! page that has them read the change, the run it starts over
//! [`crate::review::groups`], and the walkthrough's pages that the outline
//! shows. Only that key, and `enter` where the page says it, ask for a run,
//! and only `enter` to the question that follows starts it: each costs
//! money.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dffy_core::bstr::BString;
use dffy_core::diff::Options;
use dffy_core::document::Source;
use dffy_core::git::{Repo, Revisions, Snapshot};

use super::deciding::{Errand, in_minutes, last_time, text_of};
use super::listeners::NOTHING_SENT;
use super::{Action, App, Confirmed, Pane};
use crate::columns::Columns as _;
use crate::keys::Action as Act;
use crate::plugin::agent::{Heard, Place, Said};
use crate::render::escape;
use crate::review::groups::decisions::{Around, Marks, Reads};
use crate::review::groups::findings::Others;
use crate::review::groups::findings::checks::{Taking as TakingCheck, Wanted};
use crate::review::groups::pieces::Dropping;
use crate::review::groups::request::{Diff, Prepared, Reading};
use crate::review::groups::summary::Summary;
use crate::review::groups::took::Pace;
use crate::review::groups::walkthrough::Walkthrough;
use crate::review::groups::{Ask, Listing, Subject, Taken, Taking};
use crate::review::session::{Effect, plural};
use crate::tui::overview::page::board as said;
use crate::tui::tree::Placing;

/// How wide a question in the status bar of 80 columns is at most.
pub(super) const MOST_ASKED: usize = 76;

/// The columns that a wider status bar has besides.
const BESIDE_ASKED: usize = 30;

/// How long a run goes on before it's no longer said to take a few minutes.
const FEW_MINUTES: Duration = Duration::from_secs(600);

/// What the loop does for a run, and for what's kept of earlier ones, once a
/// frame is out.
pub(crate) enum RunWork {
    /// Read what's kept of the diff shown, on another thread, for
    /// [`App::kept_read`].
    Kept(Then),
    /// Read the diff for run `id`, on another thread, for
    /// [`App::run_prepared`].
    Read {
        id: u64,
        reading: Box<Reading>,
        diff: Box<Diff>,
    },
    /// Take run `id`'s answer, on another thread, for [`App::run_taken`].
    Take { id: u64, taking: Box<Taking> },
    /// Start a check of the diff shown: [`App::start_check`].
    Check(Box<Wanted>),
    /// Take check `id`'s answer, on another thread, for
    /// [`App::check_taken`].
    TakeCheck { id: u64, taking: Box<TakingCheck> },
    /// Read which checks were made of the diff shown, on another thread, for
    /// [`App::checked_read`].
    Checked,
    /// Keep that the user turned down the suggestion to check this diff that
    /// says `why`.
    TurnDown { subject: Subject, why: String },
}

/// What a read of what's kept was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Then {
    /// The outline opened, or the overview.
    Opened,
    /// The list was read again: it may be of another diff now.
    Listed,
    /// The key was pressed on the overview's page: a run is asked about,
    /// unless the read found a summary that didn't show.
    Ask,
}

/// What's kept of what agents made of a diff.
pub(crate) struct Kept {
    /// What a run wrote to read a piece by.
    pages: Result<Option<Box<Walkthrough>>, String>,
    summary: Result<Option<Box<Summary>>, String>,
    /// What the user decided of it.
    marks: Result<Marks, String>,
    /// What a run of it would let go of what's kept of other changes.
    dropping: Option<Dropping>,
    /// What the runs kept took, this change's or another's.
    pace: Option<Pace>,
}

impl Kept {
    /// Reads what's kept of `subject`, what the `overview` shows too when
    /// that's open: work for another thread than one that draws.
    pub(crate) fn read(subject: &Subject, overview: bool) -> Self {
        Self {
            pages: if subject.is_piece() {
                subject.kept_pages().map(|kept| kept.map(Box::new))
            } else {
                Ok(None)
            },
            // The outline says how much there's to decide in each part.
            summary: subject.kept_summary().map(|kept| kept.map(Box::new)),
            marks: subject.kept_marks(),
            // One that can't be read is said so as the summary isn't.
            dropping: overview
                .then(|| subject.dropping().ok().flatten())
                .flatten(),
            pace: overview.then(|| subject.pace()).flatten(),
        }
    }
}

/// What was kept, and why it couldn't be read.
fn parted<T>(kept: Result<Option<Box<T>>, String>) -> (Option<T>, Option<String>) {
    match kept {
        Ok(kept) => (kept.map(|kept| *kept), None),
        Err(why) => (None, Some(why)),
    }
}

/// Whether `now` is another than was there `before`.
fn is_new<T>(before: Option<&Arc<T>>, now: Option<&Arc<T>>) -> bool {
    now.is_some_and(|now| before.is_none_or(|before| !Arc::ptr_eq(before, now)))
}

/// When a run started, and when its agent was last heard of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Clock {
    pub started: Instant,
    pub heard: Instant,
    /// How long one like it took before, where there was one.
    pub like: Option<Duration>,
}

impl Clock {
    /// `48s of about 4m`: how long it has been, of how long it takes. Once
    /// that's over, how long it has been alone.
    pub(super) fn says(&self) -> String {
        let been = self.started.elapsed();
        let says = text_of(been);
        let Some(like) = self.like else {
            return if been < FEW_MINUTES {
                format!("{says} of a few minutes")
            } else {
                says
            };
        };
        let minutes = ((like.as_secs() + 30) / 60).max(1);
        if been.as_secs() < minutes * 60 {
            format!("{says} of about {}", in_minutes(minutes))
        } else {
            says
        }
    }
}

/// The question before a run, as it was asked.
pub(super) struct Asked {
    subject: Subject,
    /// [`App::diffs`].
    diff: u64,
    prompt: String,
}

impl App {
    /// `R` on the overview's page: asks to have an agent read the change,
    /// for what there's to decide and pages to read it by.
    pub(super) fn read_change(&mut self) {
        if !self.overview_shown() {
            self.message("that's on the overview");
        } else if self.grouping.busy() {
            self.still_running();
        } else if let Some(why) = self.unpieced() {
            self.message(why);
        } else {
            if self.overview.as_ref().is_some_and(|o| o.lists_pieces()) {
                let Some(next) = self.next_piece() else {
                    let words = "every piece was read: enter opens one, and R there reads it again";
                    self.message(words);
                    return;
                };
                self.open_piece(next);
            }
            self.want_run();
        }
    }

    /// Why the change can't be read yet, being too large for one run: its
    /// pieces aren't known until every file is read.
    fn unpieced(&self) -> Option<&'static str> {
        let overview = self.overview.as_ref()?;
        let large = self.overview_reads().is_some_and(Reads::is_pieced);
        (large && overview.pieces.is_none()).then_some(
            "it's too large to read at once: it's read in pieces, which show once every file is read",
        )
    }

    /// A run is asked for: what's kept of the diff is read before the
    /// question, once the list is the diff's.
    fn want_run(&mut self) {
        self.dirty = true;
        if self.unlisted && !self.listing_diff() {
            self.message("the changes couldn't be listed, so there's nothing to read");
            return;
        }
        if !self.agent_on_path() {
            return;
        }
        if self.naming() {
            self.errands.push(Errand::ListAgents);
        }
        self.run_wanted = Some(self.inputs);
        self.run_once_listed();
    }

    /// Goes on with the run asked for once the list is the diff's, unless
    /// that failed or another input came since.
    pub(super) fn run_once_listed(&mut self) {
        let wanted = self.run_wanted.take();
        self.run_wanted = wanted.filter(|inputs| *inputs == self.inputs && !self.unlisted);
        let waits = self.listing_diff() || self.counting() || self.naming();
        if self.run_wanted.is_some() && !waits {
            self.run_work.push(RunWork::Kept(Then::Ask));
        }
    }

    /// Who would read the change isn't known yet, which the question before
    /// a run names.
    fn naming(&self) -> bool {
        !self.agents_listed && self.asking.default_agent().is_none()
    }

    /// The agent plugin listed its agents, or couldn't.
    pub(super) fn agents_came(&mut self) {
        self.agents_listed = true;
        self.run_once_listed();
        self.dirty |= self.overview_shown();
    }

    /// The list of the diff to show is still on its way.
    pub(super) fn listing_diff(&self) -> bool {
        self.enumerating || self.relisting > 0
    }

    /// How much a run would send isn't known yet, on the page that says so
    /// once it is.
    fn counting(&self) -> bool {
        self.overview_shown() && self.overview_reads().is_none()
    }

    /// What the status bar says while a run asked for waits for the list.
    pub(super) fn run_waits(&self) -> Option<String> {
        self.run_wanted.filter(|inputs| *inputs == self.inputs)?;
        let does = if self.listing_diff() {
            "listing"
        } else if self.counting() {
            "counting"
        } else if self.naming() {
            return Some("getting ready to ask · any other key drops it".to_owned());
        } else {
            return None;
        };
        Some(format!(
            "still {does} the changes to read · any other key drops it"
        ))
    }

    /// The list came, or `whole` unset, couldn't be read.
    pub(super) fn list_came(&mut self, whole: bool) {
        self.unlisted = !whole;
        self.check_kept();
        self.run_once_listed();
    }

    /// The last `asked` lists of other revisions asked for are dealt with,
    /// the last one `listed` or not.
    pub(super) fn retargeted(&mut self, asked: usize, listed: bool) {
        self.relisting = self.relisting.saturating_sub(asked);
        self.list_came(listed);
        self.dirty = true;
    }

    /// What the run that goes is doing: `asking claude… thinking…`.
    fn running(&self) -> Option<String> {
        let words = self.grouping.asking()?;
        Some(escape(words.as_bytes()))
    }

    fn still_running(&mut self) {
        if let Some(words) = self.running() {
            let stops = (self.stops_it()).map_or_else(String::new, |stops| format!(" · {stops}"));
            self.message(format!("still reading: {words}{stops}"));
        }
    }

    /// Whether an agent reads a change.
    pub(super) fn is_reading(&self) -> bool {
        self.grouping.busy()
    }

    /// The key that stops the agent at work where the keys are, in words:
    /// `x stops it`. `None` where no key is bound to it.
    pub(super) fn stops_it(&self) -> Option<String> {
        let key = if self.overview_shown() {
            let own = self.keys.overview_chords(Act::StopAgent).next();
            // The page takes a key of its own before the diff's.
            let main = || {
                (self.keys.chords(false, Act::StopAgent))
                    .find(|c| self.keys.overview_action(c.key, c.mods).is_none())
            };
            own.or_else(main).map(crate::keys::Chord::name)
        } else {
            self.key_for(self.pane == Pane::Tree, Act::StopAgent)
        };
        key.map(|key| format!("{key} stops it"))
    }

    /// Stops the agent at work: the ask of the thread the keys act on,
    /// else the run, else the wait for a session's walkthrough, else every
    /// ask. The page's key is for its run.
    pub(super) fn stop_agent(&mut self) -> Option<Action> {
        let thread = self.target_thread().filter(|_| !self.overview_shown());
        let effects = match thread {
            Some(thread) if self.asking.asking(&thread.root) => {
                self.asking.stop(Some(&thread.root))
            }
            // The one started last: both may go at once.
            _ if self.is_checking() => self.stop_check(),
            _ if self.grouping.busy() => self.stop_run(),
            _ if self.awaits_walkthrough() => {
                self.stop_waiting();
                return None;
            }
            _ if self.asking.busy() => self.asking.stop(None),
            _ => {
                self.message("no agent at work");
                return None;
            }
        };
        self.review_effects(effects)
    }

    /// Stops the run. What its agent said of a change until then is kept.
    pub(super) fn stop_run(&mut self) -> Vec<Effect> {
        let shown = self.run_is_shown();
        let (said, effects) = self.grouping.stop();
        if let Some((id, taking)) = said {
            let taking = Box::new(taking);
            self.run_work.push(RunWork::Take { id, taking });
        }
        if shown {
            self.explain_stopped();
        }
        effects
    }

    /// The viewer ends: so does the run, what its agent said of a change
    /// until then being [`App::take_run_work`]'s to keep.
    pub(crate) fn leave_run(&mut self) {
        self.stop_run();
        self.stop_check();
    }

    /// What's said to a quit while a run's agent is at it.
    pub(super) fn say_still_asking(&mut self) {
        let key = self.key_for(false, Act::Quit);
        let again = key.map_or_else(
            || "again quits".to_owned(),
            |key| format!("{key} again quits"),
        );
        let agent = escape(self.agent_name().as_bytes());
        self.message(format!("{agent} is reading: {again} and loses the rest"));
    }

    /// The work for a run, for the loop.
    pub(crate) fn take_run_work(&mut self) -> Vec<RunWork> {
        std::mem::take(&mut self.run_work)
    }

    /// The diff shown, of `paths` of `repo`, as what agents make of it is
    /// kept by; `None` without one, as for a piped diff, and while the list
    /// isn't the diff's.
    pub(crate) fn subject(&self, repo: &Repo, paths: &[BString]) -> Option<Subject> {
        let (revisions, _) =
            (self.selected.as_ref()).filter(|_| !self.listing_diff() && !self.unlisted)?;
        let listing = Listing {
            revisions,
            snapshots: self.snapshots,
            paths,
        };
        let state = self.state.as_deref();
        let subject = Subject::new(repo, &listing, &self.reviewing, state);
        let piece = self.overview.as_ref().and_then(|o| o.piece.as_ref());
        Some(match piece {
            Some(piece) => subject.piece(&piece.files),
            None => subject,
        })
    }

    /// Whether what's kept of `subject` shows already, what the overview
    /// shows too when that's open.
    pub(crate) fn shows_kept(&self, subject: &Subject) -> bool {
        let overview = self.overview.as_ref().is_none_or(|of| of.kept);
        overview && self.grouping.shows(subject)
    }

    /// Has the loop look whether the list, read again, is of another diff,
    /// with something else kept of it.
    pub(super) fn check_kept(&mut self) {
        self.diffs += 1;
        self.decide_again();
        self.turn_marks();
        self.read_walkthrough();
        if self.tree.outlined() {
            self.run_work.push(RunWork::Kept(Then::Listed));
        }
    }

    /// Which of the diffs shown one after another this one is, for
    /// [`App::kept_read`] to tell them apart.
    pub(crate) fn diffs(&self) -> u64 {
        self.diffs
    }

    /// Takes what's kept of `subject`, the diff shown as [`App::diffs`] was
    /// `diff`, and starts what it was read for: no run whose answer, paid
    /// for, couldn't be kept.
    pub(super) fn kept_read(&mut self, (diff, subject): (u64, Subject), kept: Kept, then: Then) {
        if diff != self.diffs || self.listing_diff() || !self.is_of_piece(&subject) {
            // Another diff's, or piece's: this one's is read too.
            if then == Then::Ask {
                self.run_once_listed();
            }
            return;
        }
        let wanted = self.run_wanted.take_if(|_| then == Then::Ask);
        self.grouping.turn_to(subject.clone());
        let (pages, unpaged) = parted(kept.pages);
        self.grouping.show_pages(pages);
        if let Some(overview) = self.overview.as_mut().filter(|o| o.piece.is_none()) {
            overview.is_of(&subject);
        }
        if let Some(overview) = self.overview.as_mut() {
            (overview.dropping, overview.pace) = (kept.dropping, kept.pace);
        }
        let had = self.grouping.summary().is_some();
        let undecided = match kept.marks {
            Ok(marks) => {
                self.grouping.show_marks(subject.clone(), marks);
                None
            }
            Err(why) => Some(why),
        };
        if let Some(overview) = self.overview.as_mut() {
            overview.kept = true;
        }
        let (summary, unsummed) = parted(kept.summary);
        self.grouping.show_summary(subject.clone(), summary);
        self.count_to_decide();
        self.read_checked();
        let found = !had && self.grouping.summary().is_some();
        let unread = match then {
            Then::Ask => unsummed,
            // The outline does without them.
            Then::Opened | Then::Listed if self.overview.is_none() => unpaged,
            Then::Opened | Then::Listed => unsummed.or(undecided).or(unpaged),
        };
        match (unread, wanted) {
            (Some(why), _) => self.failed(why),
            (None, Some(inputs)) if !found => {
                if inputs == self.inputs {
                    self.ask_to_run(subject);
                } else {
                    // An `enter` meant for something opened since would
                    // answer the question.
                    self.message("not asked: other input came before the question");
                }
            }
            (None, _) => {}
        }
        self.show_pages();
        self.make_walk();
        self.dirty |= self.overview_shown();
    }

    /// Whether `subject`, of the diff shown, is the piece whose page shows, or
    /// the whole with none.
    fn is_of_piece(&self, subject: &Subject) -> bool {
        let piece = self.overview.as_ref().and_then(|of| of.piece.as_ref());
        match piece {
            Some(piece) => subject.is_piece_with(&piece.files),
            None => !subject.is_piece(),
        }
    }

    /// Asks before a run reads `subject`, the diff shown: it sends code
    /// away, and costs.
    fn ask_to_run(&mut self, subject: Subject) {
        let Some(prompt) = self.question() else {
            self.message("no changes to read");
            return;
        };
        let asked = Asked {
            subject,
            diff: self.diffs,
            prompt: prompt.clone(),
        };
        self.ask_user(prompt, Confirmed::Read(asked), NOTHING_SENT);
    }

    /// What's asked before a run, `None` with no changes: how much of how
    /// many files goes to whom, once their lines are counted.
    fn question(&self) -> Option<String> {
        let mut files = self.doc.document.files().iter();
        if !files.any(|entry| matches!(entry.source(), Source::Repo)) {
            return None;
        }
        let reads = self.overview_reads()?;
        // What goes besides the code.
        let (_, asked) = self.evidence();
        let more = if asked.is_some() {
            ", your prompts"
        } else {
            ""
        };
        let agent = self.asking.default_agent().unwrap_or("an agent");
        let with = self.asking.default_with();
        let with = with.map_or(String::new(), |with| format!(" · {with}"));
        let agent = escape(format!("{agent}{with}").as_bytes());
        let before = self.grouping.summary();
        let last = before
            .and_then(|before| before.took.as_ref())
            .map(last_time);
        // Of what isn't the working tree's, which may be a stranger's, and
        // which the agent reads a copy of.
        let theirs = self
            .snapshots
            .is_some_and(|of| !of.contains(&Snapshot::Worktree));
        let still = self.asking.default_still().filter(|_| theirs);
        let still = still.map_or(String::new(), |still| {
            format!(", {}", escape(still.as_bytes()))
        });
        let piece = self
            .piece_shown()
            .map(|(at, of)| format!("piece {at} of {of}"));
        let agents = format!(" · up to {} agents", reads.agents());
        let time = match &last {
            Some(last) => format!(" · {last}"),
            None => " · a few minutes".to_owned(),
        };
        // What leaves the machine is said however short it gets.
        let files = plural(reads.files, "file");
        let apart = reads.apart(theirs);
        let short = match &piece {
            Some(piece) => format!("send {piece}, {files}, twice to {agent}{apart}"),
            None => format!("send {files} twice to {agent}{apart}"),
        };
        let short = format!("{short}{more}");
        // What's kept of older changes isn't let go unsaid.
        let dropping = self.overview.as_ref().and_then(|o| o.dropping);
        let drops = dropping.map_or(String::new(), |of| {
            let changes = plural(of.changes, "older change");
            format!(" · drops kept results of {changes}")
        });
        let esc = if drops.is_empty() {
            "esc: no"
        } else {
            "esc keeps them"
        };
        let keys = format!("enter sends · {esc}");
        let fits = [
            format!("{short}{drops}{still}{time}{agents}? {keys}"),
            format!("{short}{drops}{still}{time}? {keys}"),
            format!("{short}{drops}{still}? {keys}"),
        ];
        let most = MOST_ASKED.max(self.screen.width().saturating_sub(BESIDE_ASKED));
        let some = fits.iter().find(|of| of.width() <= most);
        Some(some.unwrap_or(&fits[2]).clone())
    }

    /// `enter` to the question before a run: starts it, or asks again when
    /// what it said isn't so now.
    pub(super) fn run_asked(&mut self, asked: Asked) {
        let same = asked.diff == self.diffs
            && !self.listing_diff()
            && self.grouping.shows(&asked.subject)
            && self.question().as_ref() == Some(&asked.prompt);
        if same {
            self.start_run(asked.subject);
        } else {
            self.want_run();
        }
    }

    /// The diff shown, to read it as it's shown.
    pub(super) fn diff_shown(&self) -> Diff {
        let files = self.piece_files();
        let changes = (self.doc.document.files().iter())
            .filter(|entry| matches!(entry.source(), Source::Repo))
            .filter(|entry| {
                files
                    .as_ref()
                    .is_none_or(|of| of.contains(&entry.change().path))
            })
            .map(|entry| entry.change().clone());
        Diff {
            changes: changes.collect(),
            options: self.diff_shown_options(),
            revisions: (self.selected.as_ref())
                .map_or_else(Revisions::default, |selected| selected.0.clone()),
            reverse: self.reverse,
        }
    }

    /// How the diff shown is made.
    pub(super) fn diff_shown_options(&self) -> Options {
        Options {
            context: self.context_lines,
            whitespace: self.whitespace,
        }
    }

    /// The files of the piece shown, if one is.
    pub(super) fn piece_files(&self) -> Option<HashSet<BString>> {
        let piece = self.overview.as_ref()?.piece.as_ref()?;
        Some(piece.files.iter().cloned().collect())
    }

    fn start_run(&mut self, subject: Subject) {
        let id = self.asking.next_id();
        let (checks, asked) = self.evidence();
        let review = self.review_shown();
        let like = self.one_like_it_took();
        match self.grouping.summarize(id, subject, self.comments.as_ref()) {
            Ok(reading) => {
                let started = Instant::now();
                self.read_for = Some(Clock {
                    started,
                    heard: started,
                    like,
                });
                self.failure = None;
                self.explain_started();
                self.dirty = true;
                let reading = Box::new(reading.with(checks, asked, review));
                let diff = Box::new(self.diff_shown());
                self.run_work.push(RunWork::Read { id, reading, diff });
            }
            Err(effects) => drop(self.review_effects(effects)),
        }
    }

    /// How long a run of the change shown took: the last of it that said all
    /// it would, or others of about as much.
    fn one_like_it_took(&self) -> Option<Duration> {
        let overview = self.overview.as_ref()?;
        let whole = overview.sheet.as_ref().is_some_and(|sheet| !sheet.partial);
        let last = self.grouping.summary().filter(|_| whole);
        let last = last.and_then(|last| Some(last.took.as_ref()?.time));
        last.or_else(|| {
            let reads = self.overview_reads()?;
            overview.pace?.like((reads.lines, reads.readers))
        })
    }

    /// Run `id` read the diff, or couldn't: the agent's asked next.
    pub(super) fn run_prepared(&mut self, id: u64, prepared: Result<Prepared, String>) {
        let (ask, effects) = self.grouping.ask(id, prepared);
        self.ask_agents(ask);
        self.review_effects(effects);
    }

    /// Has the loop make `ask` and the others that the run has to make now:
    /// a large change is read by several agents.
    fn ask_agents(&mut self, ask: Option<Ask>) {
        for ask in ask.into_iter().chain(self.grouping.take_asks()) {
            self.agent_asks.push((ask.id, ask.request, ask.cwd));
            let place = (ask.copy.map(Place::from)).or_else(|| ask.beside.map(Place::Beside));
            self.agent_places.extend(place.map(|place| (ask.id, place)));
        }
    }

    /// Where the agent of ask `id` runs, when that isn't all its directory
    /// says.
    pub(crate) fn take_place(&mut self, id: u64) -> Option<Place> {
        let at = self.agent_places.iter().position(|(of, _)| *of == id)?;
        Some(self.agent_places.swap_remove(at).1)
    }

    /// What the agent of run `id` said and read on the way to its answer.
    pub(super) fn agent_heard(&mut self, id: u64, heard: Heard) {
        if self.checks_ask(id) {
            return self.checker_heard(id, &heard);
        }
        if self.grouping.runs(id) {
            self.heard_now();
        }
        match heard {
            Heard::Said(words) => {
                let effects = self.grouping.heard(id, &words);
                self.review_effects(effects);
            }
            Heard::Read(files) => {
                if let Some(files) = files {
                    self.grouping.opened(id, files);
                }
            }
            Heard::Used(used) => self.grouping.used(id, used),
            Heard::OutOfTurns => self.grouping.out_of_turns(id),
        }
    }

    fn heard_now(&mut self) {
        if let Some(clock) = &mut self.read_for {
            clock.heard = Instant::now();
        }
    }

    /// What the agent plugin said of ask `id`: a run's, or a thread's.
    pub(super) fn agent_said(&mut self, id: u64, said: Said) {
        if self.checks_ask(id) {
            return self.checker_said(id, said);
        }
        if !self.grouping.runs(id) {
            let effects = self.asking.said((id, said), self.comments.as_mut());
            self.review_effects(effects);
            return;
        }
        if matches!(said, Said::Progress(_)) {
            self.heard_now();
        }
        let (taking, effects) = self.grouping.said(id, said);
        self.ask_agents(None);
        if let Some(taking) = taking {
            let taking = Box::new(taking);
            self.run_work.push(RunWork::Take { id, taking });
        }
        self.review_effects(effects);
    }

    /// Run `id`'s answer was taken, or couldn't be: its summary shows, and
    /// the pages it wrote.
    pub(super) fn run_taken(&mut self, id: u64, taken: Result<Taken, String>) {
        let summed = self.grouping.summary().cloned();
        let walked = self.grouping.walkthrough().cloned();
        let shown = self.run_is_shown();
        let effects = self.grouping.taken(id, taken);
        // What's kept of a piece changed, which the list may show.
        if let Some(overview) = &mut self.overview {
            overview.find_again();
        }
        let failed = effects.iter().any(|e| matches!(e, Effect::Fail(_)));
        self.review_effects(effects);
        if is_new(walked.as_ref(), self.grouping.walkthrough()) {
            self.show_pages();
            self.make_walk();
        } else if shown && !failed {
            self.explained_nothing();
        }
        if !is_new(summed.as_ref(), self.grouping.summary()) {
            return;
        }
        // Where to find it: from the outline the key goes on to the files.
        if !self.overview_shown()
            && !failed
            && let Some(key) = self.shows_overview()
            && let Some((message, _)) = &mut self.message
        {
            *message = format!("{message} · {key} shows it");
        }
    }

    /// The key that shows the overview's page from where the keys are.
    pub(super) fn shows_overview(&self) -> Option<String> {
        let shows = if self.tree.outlined() {
            Act::ShowOverview
        } else {
            Act::CycleOverview
        };
        self.key_for(false, shows)
    }

    /// The outline shows the walkthrough there is, or its files, as was
    /// chosen.
    pub(super) fn show_pages(&mut self) {
        let of_piece = self.grouping.shows_pages_of_piece();
        let by = self.grouping.walkthrough().map(|walk| {
            let only = self.piece_files().filter(|_| of_piece);
            (Arc::clone(walk), only.map(Arc::new))
        });
        if self.tree.set_pages(by, self.by_page) {
            // With pages every file has its place, whatever it is.
            self.read_uses();
            self.dirty = true;
        }
    }

    /// Takes a worker's answer of where the outline's changes are on the
    /// pages.
    pub(super) fn pages_sorted(&mut self, id: u64, sorted: Result<Box<Placing>, Vec<BString>>) {
        let here = self.doc.document.pos.file;
        let sorted = match sorted {
            Ok(sorted) => sorted,
            Err(changed) => {
                self.tree.sort_dropped(id);
                let files = self.doc.document.files().iter().enumerate();
                let again = files.filter(|(_, entry)| changed.contains(&entry.change().path));
                for file in again.map(|(file, _)| file).collect::<Vec<_>>() {
                    self.read_again(file);
                }
                return;
            }
        };
        let placed = self.tree.sorted(id, *sorted, here);
        self.count_to_decide();
        self.walk_sorted();
        self.lens_sorted();
        let browsing = self.pane == Pane::Tree && self.doc.writing().is_none();
        if placed && browsing && self.outline_shown() {
            self.show_placed();
        }
        self.dirty |= self.tree_shown;
    }

    /// Has the panel say how much there's to decide in each part by what's
    /// kept of a run, while there's no overview to say it by the code as it is
    /// now.
    fn count_to_decide(&mut self) {
        if self.overview.is_some() {
            return;
        }
        let others = (self.comments.as_ref()).map(|comments| Others::of(comments, None));
        let sheet = self.grouping.sheet(&Around {
            comments: self.comments.as_ref(),
            others: others.as_ref(),
            ..Around::default()
        });
        let decisions = self.decisions_in_parts(&sheet);
        let said = said::Said {
            decisions,
            ..said::Said::default()
        };
        self.tree.set_to_decide(said.to_decide());
    }

    /// Shows the row of the pages that came selected.
    pub(super) fn show_placed(&mut self) {
        let here = self.doc.document.pos.file;
        match self.tree.item() {
            // The file shown starts it: its own top says what it is.
            Some(_) if self.tree.page_on(here).is_some() => self.show_page_at(here, None),
            Some(item) => self.show_row(item),
            None => {}
        }
    }

    /// Puts the block of the page selected at the top of the file shown,
    /// while that's the first with a change of it and the pages are there
    /// too, and takes it away after.
    pub(super) fn sync_page(&mut self) {
        let file = self.doc.document.pos.file;
        if self.pane == Pane::Diff && self.tree.paged() {
            self.follow_tree();
        }
        // On a narrow screen the diff shows only once the panel closes.
        let there = self.tree_shown || !self.side_tree() || self.lens.is_some();
        let page = (self.panel.is_none() && there)
            .then(|| self.tree.page_on(file))
            .flatten();
        if self.doc.set_page_box(page) {
            self.dirty = true;
            self.kept = false;
        }
    }

    /// Shows a page's first change: the top of its `file`, where the block
    /// saying what the page is comes, with `line` marked.
    pub(super) fn show_page_at(&mut self, file: usize, line: Option<(super::Side, usize)>) {
        self.forget_land();
        self.browse(file);
        self.sync_threads();
        self.sync_page();
        self.doc.document.top();
        // Of an older outline, the line may be another's now.
        if let Some((side, line)) = line
            && !(self.tree).wants_outline(file, &self.doc.document.files()[file])
        {
            self.doc.mark_landed(side, line);
        }
    }

    /// The diff of `file` came the first time: a page selected that has it
    /// shows from its top, as [`App::show_page_at`] does, and so does one
    /// opened there.
    pub(super) fn page_diffed(&mut self, file: usize) {
        let browsed = self.tree.on_page() && self.pane == Pane::Tree;
        if file == self.doc.document.pos.file && (browsed || self.opened_at(file)) {
            self.doc.document.top();
        }
    }

    /// For the benchmarks: shows the changes the outline read on `n` pages.
    pub(crate) fn deal_pages(&mut self, n: usize) {
        self.tree.deal(n);
        self.read_uses();
    }

    /// What the status bar says of a run that goes: `reading: asking
    /// claude… thinking…`. The overview's page says it of its own.
    pub(super) fn run_status(&self) -> Option<String> {
        let words = self.running().filter(|_| !self.overview_shown())?;
        let words = self.quiet().unwrap_or(words);
        Some(format!("reading: {words}"))
    }

    /// What's at work on the change, in a word or two.
    pub(super) fn at_work(&self) -> Option<&'static str> {
        if self.grouping.busy() {
            Some("reading")
        } else {
            self.awaits_walkthrough().then_some("being explained")
        }
    }

    /// What failed last, until it's been seen.
    pub(super) fn failed_unseen(&self) -> Option<String> {
        (self.failure.as_ref()).map(|why| escape(why.as_bytes()))
    }

    /// Whether the outline is on screen.
    pub(super) fn outline_shown(&self) -> bool {
        self.tree.outlined() && self.tree_shown && self.panel.is_none() && !self.overview_shown()
    }
}
