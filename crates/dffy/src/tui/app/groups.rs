//! What agents make of the diff in the viewer: the keys that have one sort
//! the outline's changes, or on the overview's page read them, the run they
//! start over [`crate::review::groups`], and the groups the outline shows.
//! Only those keys, and `enter` on the groups' first row or on a headline
//! that says the change isn't read, ask for a run, and only `enter` to the
//! question that follows starts it: each costs money.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use dffy_core::bstr::BString;
use dffy_core::diff::Options;
use dffy_core::document::{Counts, Source};
use dffy_core::git::{Repo, Revisions, Snapshot};

use super::deciding::{Errand, last_time};
use super::listeners::NOTHING_SENT;
use super::{Action, App, Confirmed, Pane};
use crate::columns::Columns as _;
use crate::keys::Action as Act;
use crate::plugin::agent::{Heard, Place, Said};
use crate::render::escape;
use crate::review::groups::decisions::{Marks, Reads};
use crate::review::groups::looked::Looked;
use crate::review::groups::pieces::Dropping;
use crate::review::groups::request::{Diff, Prepared, Reading};
use crate::review::groups::summary::Summary;
use crate::review::groups::{Ask, Groups, Job, Listing, Sorted, State, Subject, Taken, Taking};
use crate::review::session::{Effect, plural};

/// How wide a question in the status bar of 80 columns is at most.
const MOST_ASKED: usize = 76;

/// What the loop does for the groups and the summary once a frame is out.
pub(crate) enum Sorting {
    /// Read what's kept of the diff shown, on another thread, for
    /// [`App::groups_kept`].
    Kept(Then),
    /// Read the diff for run `id`, on another thread, for
    /// [`App::sort_prepared`].
    Read {
        id: u64,
        reading: Reading,
        diff: Box<Diff>,
    },
    /// Take run `id`'s answer, on another thread, for
    /// [`App::groups_taken`].
    Take { id: u64, taking: Box<Taking> },
}

/// What a read of what's kept was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Then {
    /// The outline opened, or the overview.
    Opened,
    /// The list was read again: it may be of another diff now.
    Listed,
    /// The key was pressed: a run is asked about if there are no groups.
    Sort,
    /// A run is asked about whatever there is.
    SortAgain,
    /// The key was pressed on the overview's page: a run that sums the
    /// change up is asked about, unless the read found a summary that
    /// didn't show.
    SumUp,
}

impl Then {
    /// What the run asked about makes.
    fn job(self) -> Option<Job> {
        match self {
            Self::Opened | Self::Listed => None,
            Self::Sort | Self::SortAgain => Some(Job::Groups),
            Self::SumUp => Some(Job::Summary),
        }
    }
}

/// What a run that makes `job` does, for `still sorting`.
fn doing(job: Job) -> &'static str {
    match job {
        Job::Groups => "sorting",
        Job::Summary => "reading",
    }
}

/// [`doing`], for `the changes to sort`.
fn to_do(job: Job) -> &'static str {
    match job {
        Job::Groups => "sort",
        Job::Summary => "read",
    }
}

/// What's kept of what agents made of a diff.
pub(crate) struct Kept {
    groups: Result<Option<Box<Groups>>, String>,
    /// Not read without the overview, which is what shows it, and nor is
    /// what the user looked at.
    summary: Option<Result<Option<Box<Summary>>, String>>,
    looked: Option<Result<Looked, String>>,
    /// What the user decided of it.
    marks: Option<Result<Marks, String>>,
    /// What a run of it would let go of what's kept of other changes.
    dropping: Option<Dropping>,
}

impl Kept {
    /// Reads what's kept of `subject`, what the `overview` shows too when
    /// that's open: work for another thread than one that draws.
    pub(crate) fn read(subject: &Subject, overview: bool) -> Self {
        Self {
            groups: subject.kept().map(|kept| kept.map(Box::new)),
            summary: overview.then(|| subject.kept_summary().map(|kept| kept.map(Box::new))),
            looked: overview.then(|| subject.kept_looked()),
            marks: overview.then(|| subject.kept_marks()),
            // One that can't be read is said so as the summary isn't.
            dropping: overview
                .then(|| subject.dropping().ok().flatten())
                .flatten(),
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
}

/// The question before a run, as it was asked.
pub(super) struct Asked {
    subject: Subject,
    then: Then,
    /// [`App::diffs`].
    diff: u64,
    prompt: String,
}

impl App {
    /// `R` on the overview's page: asks to have an agent read the change,
    /// for what there's to decide.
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
            self.want_run(Then::SumUp, Job::Summary);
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

    /// `` ` ``: asks to have an agent sort the outline's changes into
    /// groups, showing the outline first; with the changes sorted, shows
    /// the groups or the files. On the overview's page, has one read the
    /// change.
    pub(super) fn sort_outline(&mut self) {
        if self.overview_shown() {
            self.read_change();
            return;
        }
        let on = self.tree.outlined();
        let opened = self.show_outline();
        if self.piped {
            return;
        }
        if self.shows_piece() {
            // What's kept and asked would be of the piece, not of the outline.
            self.message(
                "the outline is sorted as a whole: go back to the overview's pieces first",
            );
            return;
        }
        if self.grouping.busy() {
            self.still_running();
        } else if on && self.grouping.groups().is_some() {
            self.by_group = opened || !self.by_group;
            self.show_groups();
            let (now, other) = if self.by_group {
                ("groups", "the files")
            } else {
                ("the files", "the groups")
            };
            self.message(match self.key_for(true, Act::SortOutline) {
                Some(key) => format!("{now} · {key} shows {other}"),
                None => now.to_owned(),
            });
        } else {
            self.want_run(Then::Sort, Job::Groups);
        }
    }

    /// `enter` on the row saying who sorted the changes.
    pub(super) fn sort_again(&mut self) {
        if self.grouping.busy() {
            self.still_running();
        } else {
            self.want_run(Then::SortAgain, Job::Groups);
        }
    }

    /// A run that makes `job` is asked for, as `then` says: what's kept of
    /// the diff is read before the question, once the list is the diff's.
    fn want_run(&mut self, then: Then, job: Job) {
        self.dirty = true;
        if self.unlisted && !self.listing_diff() {
            self.message(format!(
                "the changes couldn't be listed, so there's nothing to {}",
                to_do(job)
            ));
            return;
        }
        self.sort_wanted = Some((then, self.inputs));
        self.sort_once_listed();
    }

    /// Goes on with the run asked for once the list is the diff's, unless
    /// that failed or another input came since.
    pub(super) fn sort_once_listed(&mut self) {
        let wanted = self.sort_wanted.take();
        let wanted = wanted.filter(|(_, inputs)| *inputs == self.inputs && !self.unlisted);
        self.sort_wanted = wanted;
        if let Some((then, _)) = wanted
            && !self.listing_diff()
            && !self.counting_for(then)
        {
            self.sorting.push(Sorting::Kept(then));
        }
    }

    /// The list of the diff to show is still on its way.
    fn listing_diff(&self) -> bool {
        self.enumerating || self.relisting > 0
    }

    /// How much the run asked for sends isn't known yet, on the page that
    /// says so once it is.
    fn counting_for(&self, then: Then) -> bool {
        then == Then::SumUp && self.overview_shown() && self.overview_reads().is_none()
    }

    /// What the status bar says while a run asked for waits for the list.
    pub(super) fn sort_waits(&self) -> Option<String> {
        let (then, _) = self
            .sort_wanted
            .filter(|(_, inputs)| *inputs == self.inputs)?;
        let does = if self.listing_diff() {
            "listing"
        } else if self.counting_for(then) {
            "counting"
        } else {
            return None;
        };
        let to_do = to_do(then.job()?);
        Some(format!(
            "still {does} the changes to {to_do} · any other key drops it"
        ))
    }

    /// The list came, or `whole` unset, couldn't be read.
    pub(super) fn list_came(&mut self, whole: bool) {
        self.unlisted = !whole;
        self.check_groups();
        self.sort_once_listed();
    }

    /// The last `asked` lists of other revisions asked for are dealt with,
    /// the last one `listed` or not.
    pub(super) fn retargeted(&mut self, asked: usize, listed: bool) {
        self.relisting = self.relisting.saturating_sub(asked);
        self.list_came(listed);
        self.dirty = true;
    }

    /// What the run that goes makes, and what it's doing: `asking claude…
    /// thinking…`.
    fn running(&self) -> Option<(Job, String)> {
        let job = self.grouping.job()?;
        let words = match job {
            Job::Groups => match self.grouping.state() {
                State::Asking(words) => words,
                _ => return None,
            },
            Job::Summary => match self.grouping.summary_state() {
                State::Asking(words) => words,
                _ => return None,
            },
        };
        Some((job, escape(words.as_bytes())))
    }

    fn still_running(&mut self) {
        if let Some((job, words)) = self.running() {
            let stops = (self.stops_it()).map_or_else(String::new, |stops| format!(" · {stops}"));
            self.message(format!("still {}: {words}{stops}", doing(job)));
        }
    }

    /// Whether a run that sums the change up goes.
    pub(super) fn summing_up(&self) -> bool {
        self.grouping.job() == Some(Job::Summary)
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
    /// else the run, else every ask. The page's key is for its run.
    pub(super) fn stop_agent(&mut self) -> Option<Action> {
        let thread = self.target_thread().filter(|_| !self.overview_shown());
        let effects = match thread {
            Some(thread) if self.asking.asking(&thread.root) => {
                self.asking.stop(Some(&thread.root))
            }
            _ if self.grouping.busy() => self.stop_run(),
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
        let (said, effects) = self.grouping.stop();
        if let Some((id, taking)) = said {
            let taking = Box::new(taking);
            self.sorting.push(Sorting::Take { id, taking });
        }
        effects
    }

    /// The viewer ends: so does the run, what its agent said of a change
    /// until then being [`App::take_sorting`]'s to keep.
    pub(crate) fn leave_run(&mut self) {
        self.stop_run();
    }

    /// What's said to a quit while a run's agent is at it.
    pub(super) fn say_still_asking(&mut self) {
        let Some(job) = self.grouping.job() else {
            return;
        };
        let (doing, key) = (doing(job), self.key_for(false, Act::Quit));
        let again = key.map_or_else(
            || "again quits".to_owned(),
            |key| format!("{key} again quits"),
        );
        // Of groups there's nothing to keep before the whole answer.
        let what = match job {
            Job::Groups => ", and asks no more",
            Job::Summary => ", and keeps what it said so far",
        };
        self.message(format!("still {doing}: {again}{what}"));
    }

    /// The work for the groups, for the loop.
    pub(crate) fn take_sorting(&mut self) -> Vec<Sorting> {
        std::mem::take(&mut self.sorting)
    }

    /// The diff shown, of `paths` of `repo`, as its groups are kept by;
    /// `None` without one, as for a piped diff, and while the list isn't
    /// the diff's.
    pub(crate) fn groups_subject(&self, repo: &Repo, paths: &[BString]) -> Option<Subject> {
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
    /// with other groups.
    pub(super) fn check_groups(&mut self) {
        self.diffs += 1;
        self.decide_again();
        if self.tree.outlined() {
            self.sorting.push(Sorting::Kept(Then::Listed));
        }
    }

    /// Which of the diffs shown one after another this one is, for
    /// [`App::groups_kept`] to tell them apart.
    pub(crate) fn diffs(&self) -> u64 {
        self.diffs
    }

    /// Takes what's kept of `subject`, the diff shown as [`App::diffs`] was
    /// `diff`, and starts what it was read for: no run whose groups, paid
    /// for, couldn't be kept.
    pub(super) fn groups_kept(&mut self, (diff, subject): (u64, Subject), kept: Kept, then: Then) {
        let job = then.job();
        if diff != self.diffs || self.listing_diff() {
            // Another diff's: this one's is read too.
            if job.is_some() {
                self.sort_once_listed();
            }
            return;
        }
        let wanted = job.and_then(|_| self.sort_wanted.take());
        let (groups, unsorted) = parted(kept.groups);
        self.grouping.show(subject.clone(), groups);
        if let Some(overview) = self.overview.as_mut().filter(|o| o.piece.is_none()) {
            overview.is_of(&subject);
        }
        if let Some(overview) = self.overview.as_mut() {
            overview.dropping = kept.dropping;
        }
        let sorted = self.grouping.groups().is_some();
        let had = self.grouping.summary().is_some();
        let unlooked = match kept.looked {
            Some(Ok(looked)) => {
                self.grouping.show_looked(subject.clone(), looked);
                None
            }
            Some(Err(why)) => Some(why),
            None => None,
        };
        let undecided = match kept.marks {
            Some(Ok(marks)) => {
                self.grouping.show_marks(subject.clone(), marks);
                None
            }
            Some(Err(why)) => Some(why),
            None => None,
        };
        if let Some(overview) = self.overview.as_mut().filter(|_| kept.summary.is_some()) {
            overview.kept = true;
        }
        let unsummed = kept.summary.and_then(|kept| {
            let (summary, unread) = parted(kept);
            self.grouping.show_summary(subject.clone(), summary);
            unread
        });
        let found = !had && self.grouping.summary().is_some();
        let unread = match job {
            Some(Job::Groups) => unsorted,
            Some(Job::Summary) => unsummed,
            None => unsorted.or(unsummed).or(undecided).or(unlooked),
        };
        match (unread, then, job) {
            (Some(why), ..) => self.failed(why),
            (None, Then::Sort, _) if sorted => self.by_group = true,
            (None, Then::SumUp, _) if found => {}
            (None, _, Some(job)) => match wanted {
                Some((_, inputs)) if inputs == self.inputs => self.ask_to_run(subject, then, job),
                // An `enter` meant for something opened since would answer
                // the question.
                Some(_) => self.message(match job {
                    Job::Groups => "not sorted: other input came before the question",
                    Job::Summary => "not asked: other input came before the question",
                }),
                None => {}
            },
            (None, _, None) => {}
        }
        self.show_groups();
        self.dirty |= self.overview_shown();
    }

    /// Asks before a run that makes `job` of `subject`, the diff shown: it
    /// sends code away, and costs.
    fn ask_to_run(&mut self, subject: Subject, then: Then, job: Job) {
        if !self.agent_on_path() {
            return;
        }
        let Some(prompt) = self.question(job) else {
            self.message(format!("no changes to {}", to_do(job)));
            return;
        };
        self.message = None;
        self.dirty = true;
        if self.asking.default_agent().is_none() {
            self.errands.push(Errand::ListAgents);
        }
        let asked = Asked {
            subject,
            then,
            diff: self.diffs,
            prompt: prompt.clone(),
        };
        let frame = self.frame;
        self.confirm = Some((prompt, Confirmed::Sort { asked, frame }, NOTHING_SENT));
    }

    /// The agents are listed: the question before a run names the one it's
    /// for.
    pub(super) fn ask_anew(&mut self) {
        let Some((_, Confirmed::Sort { asked, .. }, _)) = &self.confirm else {
            return;
        };
        let now = asked.then.job().and_then(|job| self.question(job));
        let frame = self.frame;
        if let (Some(now), Some((prompt, Confirmed::Sort { asked, frame: at }, _))) =
            (now, &mut self.confirm)
            && *prompt != now
        {
            (asked.prompt, *at) = (now.clone(), frame);
            *prompt = now;
            self.dirty = true;
        }
    }

    /// What's asked before a run that makes `job`, `None` with no changes:
    /// how much of how many files goes to whom, once their lines are
    /// counted. A narrow status bar cuts the end, so the key comes first.
    fn question(&self, job: Job) -> Option<String> {
        let files = self.doc.document.files().iter();
        let files: Vec<_> = files
            .filter(|e| matches!(e.source(), Source::Repo))
            .collect();
        let agent = |unknown: &str| {
            let agent = self.asking.default_agent().unwrap_or(unknown);
            let with = self.asking.default_with();
            let with = with.map_or(String::new(), |with| format!(" · {with}"));
            escape(format!("{agent}{with}").as_bytes())
        };
        let of = |files: usize| match files {
            1 => "1 file's".to_owned(),
            n => format!("{n} files'"),
        };
        if files.is_empty() {
            return None;
        }
        Some(match job {
            Job::Groups => {
                let of = of(files.len());
                let counts: Option<Vec<Counts>> =
                    files.iter().map(|entry| entry.counts()).collect();
                let lines = counts.map_or(String::new(), |counts| {
                    let added: usize = counts.iter().map(|c| c.added).sum();
                    let removed: usize = counts.iter().map(|c| c.removed).sum();
                    format!(" (+{added} -{removed})")
                });
                let agent = agent("your agent");
                format!("sort? enter sends {of} code to {agent}{lines} · esc keeps")
            }
            Job::Summary => {
                let reads = self.overview_reads()?;
                // What goes besides the code.
                let (_, asked) = self.evidence();
                let more = asked.is_some().then_some("your prompts");
                let more = |lead: &str| more.map_or(String::new(), |more| format!("{lead}{more}"));
                let agent = agent("an agent");
                let before = self.grouping.summary();
                let last = before
                    .and_then(|before| before.took.as_ref())
                    .map(last_time);
                // Of what isn't the working tree's, which may be a
                // stranger's, and which the agent reads a copy of.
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
                let words = reads.words(&agent, piece.as_deref(), theirs);
                let time = last.as_deref().unwrap_or("in a few minutes");
                let words = format!("{words}, {time}{}{still}", more(", with "));
                let agents = format!(" · up to {} agents", reads.agents());
                let time = match &last {
                    Some(last) => format!(" · {last}"),
                    None => " · a few minutes".to_owned(),
                };
                // What leaves the machine is said however short it gets.
                let files = plural(reads.files, "file");
                let apart = reads.apart(theirs);
                let short = match &piece {
                    Some(piece) => {
                        format!("enter: sends {piece}, {files}, twice to {agent}{apart}")
                    }
                    None => format!("enter: sends {files} twice to {agent}{apart}"),
                };
                // What's kept of older changes isn't let go unsaid.
                let dropping = self.overview.as_ref().and_then(|o| o.dropping);
                let drops = dropping.map_or(String::new(), |of| {
                    let changes = plural(of.changes, "older change");
                    format!(" · drops kept results of {changes}")
                });
                let fits = [
                    format!("enter: {words}{drops} · esc: no"),
                    format!("enter: {words}{drops}"),
                    format!("{short}{drops}{}{still}{agents}{time}", more(", ")),
                ];
                // To be read whole in 80 columns, or else what's sent.
                let fits = fits.into_iter().find(|of| of.width() <= MOST_ASKED);
                fits.unwrap_or_else(|| format!("{short}{drops}{still}{}{time}{agents}", more(", ")))
            }
        })
    }

    /// `enter` to the question before a run: starts it, or asks again when
    /// what it said isn't so now.
    pub(super) fn sort_asked(&mut self, asked: Asked) {
        let Some(job) = asked.then.job() else {
            return;
        };
        let same = asked.diff == self.diffs
            && !self.listing_diff()
            && self.grouping.shows(&asked.subject)
            && self.question(job).as_ref() == Some(&asked.prompt);
        if same {
            self.start_run(asked.subject, job);
        } else {
            self.want_run(asked.then, job);
        }
    }

    /// The diff shown, to read it as it's shown.
    pub(super) fn diff_shown(&self) -> Diff {
        let piece = self.overview.as_ref().and_then(|o| o.piece.as_ref());
        let files: Option<HashSet<&BString>> = piece.map(|piece| piece.files.iter().collect());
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
            options: Options {
                context: self.context_lines,
                whitespace: self.whitespace,
            },
            revisions: (self.selected.as_ref())
                .map_or_else(Revisions::default, |selected| selected.0.clone()),
            reverse: self.reverse,
        }
    }

    fn start_run(&mut self, subject: Subject, job: Job) {
        let id = self.asking.next_id();
        let comments = self.comments.as_ref();
        let started = match job {
            Job::Groups => self.grouping.start(id, subject, comments),
            Job::Summary => {
                let (checks, asked) = self.evidence();
                let started = self.grouping.summarize(id, subject, comments);
                started.map(|reading| reading.with(checks, asked))
            }
        };
        match started {
            Ok(reading) => {
                let started = Instant::now();
                self.read_for = Some(Clock {
                    started,
                    heard: started,
                });
                self.sort_unseen = None;
                self.dirty = true;
                let diff = Box::new(self.diff_shown());
                self.sorting.push(Sorting::Read { id, reading, diff });
            }
            Err(effects) => drop(self.review_effects(effects)),
        }
    }

    /// Run `id` read the diff, or couldn't: the agent's asked next.
    pub(super) fn sort_prepared(&mut self, id: u64, prepared: Result<Prepared, String>) {
        let (ask, effects) = self.grouping.ask(id, prepared);
        self.ask_agents(ask);
        self.sort_effects(effects);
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
        if self.grouping.runs(id) {
            self.heard_now();
        }
        match heard {
            Heard::Said(words) => {
                let effects = self.grouping.heard(id, &words);
                self.sort_effects(effects);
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
            self.sorting.push(Sorting::Take { id, taking });
        }
        self.sort_effects(effects);
    }

    /// Run `id`'s answer was taken, or couldn't be: its groups show, or
    /// its summary.
    pub(super) fn groups_taken(&mut self, id: u64, taken: Result<Taken, String>) {
        let sorted = self.grouping.shared().cloned();
        let summed = self.grouping.summary().cloned();
        let effects = self.grouping.taken(id, taken, self.comments.as_mut());
        // What's kept of a piece changed, which the list may show.
        if let Some(overview) = &mut self.overview {
            overview.find_again();
        }
        let found = effects.iter().any(|e| matches!(e, Effect::NewThreads(_)));
        let failed = effects.iter().any(|e| matches!(e, Effect::Fail(_)));
        self.sort_effects(effects);
        let sorted = is_new(sorted.as_ref(), self.grouping.shared());
        let summed = is_new(summed.as_ref(), self.grouping.summary());
        if !sorted && !summed {
            return;
        }
        if sorted {
            self.by_group = true;
            self.show_groups();
        }
        // Where to find them.
        let goes = [
            (found, Act::NextThread, "goes to them"),
            (
                sorted && !self.outline_shown(),
                Act::SortOutline,
                "shows the groups",
            ),
            // From the outline the key goes on to the files.
            (
                summed && !self.tree.outlined(),
                Act::CycleOverview,
                "shows it",
            ),
        ];
        for (_, action, does) in goes.into_iter().filter(|(is, ..)| *is && !failed) {
            if let (Some(key), Some((message, _))) =
                (self.key_for(false, action), &mut self.message)
            {
                *message = format!("{message} · {key} {does}");
            }
        }
    }

    /// Carries out a run's effects, a failure staying in the status bar
    /// until a key or a click.
    fn sort_effects(&mut self, effects: Vec<Effect>) {
        let why = effects.iter().find_map(|effect| match effect {
            Effect::Fail(why) => Some(why.clone()),
            _ => None,
        });
        self.review_effects(effects);
        self.sort_unseen = why.filter(|why| {
            let groups = matches!(self.grouping.state(), State::Failed(of) if of == why);
            groups || matches!(self.grouping.summary_state(), State::Failed(of) if of == why)
        });
    }

    /// The outline shows the groups there are, or its files, as was chosen.
    pub(super) fn show_groups(&mut self) {
        let groups = self.grouping.shared();
        if self.tree.set_groups(groups, self.by_group) {
            // With groups every file has its place, whatever it is.
            self.read_uses();
            self.dirty = true;
        }
    }

    /// Takes a worker's answer of where the outline's changes are in the
    /// groups.
    pub(super) fn groups_sorted(&mut self, id: u64, sorted: Sorted) {
        let here = self.doc.document.pos.file;
        let placed = self.tree.sorted(id, sorted, here);
        let browsing = self.pane == Pane::Tree && self.doc.writing().is_none();
        if placed && browsing && self.outline_shown() {
            match self.tree.item() {
                // The file shown has some of it: its own top says what it is.
                Some(_) if self.tree.group_on(here).is_some() => self.show_group(here, None),
                Some(item) => self.show_row(item),
                None => {}
            }
        }
        self.dirty |= self.tree_shown;
    }

    /// Puts the block of the group selected at the top of the file shown,
    /// while a change of it is there and the groups are too, and takes it
    /// away after.
    pub(super) fn sync_group(&mut self) {
        let file = self.doc.document.pos.file;
        if self.pane == Pane::Diff && self.tree.grouped() {
            self.tree.follow(file, false);
        }
        // On a narrow screen the diff shows only once the panel closes.
        let group = (self.panel.is_none() && (self.tree_shown || !self.side_tree()))
            .then(|| self.tree.group_on(file))
            .flatten();
        if self.doc.set_group(group) {
            self.dirty = true;
            self.kept = false;
        }
    }

    /// Shows a group's first change: the top of its `file`, where the block
    /// saying what the group is comes, with `line` marked.
    pub(super) fn show_group(&mut self, file: usize, line: Option<(super::Side, usize)>) {
        self.forget_land();
        self.browse(file);
        self.sync_threads();
        self.sync_group();
        self.doc.document.top();
        // Of an older outline, the line may be another's now.
        if let Some((side, line)) = line
            && !(self.tree).wants_outline(file, &self.doc.document.files()[file])
        {
            self.doc.mark_landed(side, line);
        }
    }

    /// The diff of `file` came the first time: a group selected that has it
    /// shows from its top, as [`App::show_group`] does.
    pub(super) fn group_diffed(&mut self, file: usize) {
        if self.tree.on_group() && file == self.doc.document.pos.file && self.pane == Pane::Tree {
            self.doc.document.top();
        }
    }

    /// For the benchmarks: shows the changes the outline read in `n`
    /// groups.
    pub(crate) fn deal_groups(&mut self, n: usize) {
        self.tree.deal(n);
        self.read_uses();
    }

    /// What the status bar says of a run that goes: `sorting: asking
    /// claude… thinking…`. The overview's page says it of its own.
    pub(super) fn sorting_status(&self) -> Option<String> {
        let (job, words) = self.running()?;
        let said = self.overview_shown() && job == Job::Summary;
        let words = self.quiet().unwrap_or(words);
        (!said).then(|| format!("{}: {words}", doing(job)))
    }

    /// [`App::sorting_status`] in a word or two.
    pub(super) fn sorting_brief(&self) -> Option<&'static str> {
        self.grouping.job().map(doing)
    }

    /// Why the last run failed, until it's been seen.
    pub(super) fn sorting_failed(&self) -> Option<String> {
        (self.sort_unseen.as_ref()).map(|why| escape(why.as_bytes()))
    }

    /// Whether the outline is on screen.
    fn outline_shown(&self) -> bool {
        self.tree.outlined() && self.tree_shown && self.panel.is_none() && !self.overview_shown()
    }
}
