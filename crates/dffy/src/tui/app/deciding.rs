//! What the overview's page has one decide, what it has one decide that by,
//! and the keys for it: the decisions, the user's checks, what they asked
//! for and the places they looked at. What takes a file or a process is the
//! loop's to do ([`Errand`]).
//!
//! Nothing but the key that runs the checks runs one, and the first time
//! only with `enter` to the question that lists them: they run the change's
//! own code.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dffy_core::git::{Repo, Revisions, Snapshot};

use super::overview::FirstAsked;
use super::{Action, App, Confirmed, Handed, Reached};
use crate::asked::Asked;
use crate::checks::{self, Ask, Checks, Go, Look, Outcome, Reading, Ready, Setup};
use crate::keys::{Action as Act, Chord};
use crate::plugin::agent;
use crate::render::{escape, thousands};
use crate::review::groups::State;
use crate::review::groups::decisions::{
    self, Agreement, Around, By, Came, Check, Deciding, Decision, Headline, Needs, Next, Sent,
    Sheet, State as Decided,
};
use crate::review::groups::looked::{Looked, Marking};
use crate::review::groups::pieces::{self, Strong};
use crate::review::groups::request::Diff;
use crate::review::groups::summary::MAX_ASKED;
use crate::review::groups::took::{Cost, Takes, Took};
use crate::review::model::{Comments, text};
use crate::review::session::{Standing, plural};
use crate::review::{Op, Target};
use crate::state;
use crate::term::{Input, Key, Mods};
use crate::theme::Role;
use crate::tui::overview::output::{self, Output};
use crate::tui::overview::page::board::{self as said, Listed, Made, Ran, Said, Step, Writing};
use crate::tui::overview::proof::Place;
use crate::tui::overview::{self, Summed};

/// Said when a question whether to run the checks gets another answer.
const NOTHING_RUN: &str = "nothing run";

/// What the list of a change's pieces is made of: it's made again only once
/// that's other.
#[derive(PartialEq)]
pub(super) struct PiecesOf {
    /// Which of the pieces the overview was given, by when.
    made: u64,
    /// Of each piece, whether an agent reads it.
    reading: Vec<bool>,
    checks: Vec<Check>,
    held: Vec<String>,
    comments: Option<u64>,
    uncommitted: bool,
}

/// The list of a change's pieces, and of each whether it's ready and
/// whether it changed since it was read.
pub(super) struct PiecesSaid {
    of: PiecesOf,
    pub(super) listed: Listed,
    ready: Vec<bool>,
    changed: Vec<bool>,
}

/// What the pieces' states come to, for the list's headline.
#[derive(Default)]
struct Sum {
    /// Some piece isn't read, or as it is now.
    unread: bool,
    changed: usize,
    failing: usize,
    /// Decisions left, and the pieces they're in.
    held: usize,
    holding: usize,
}

/// How often, while a check or an agent runs, how long it has been shows.
const WHILE_RUNNING: Duration = Duration::from_secs(1);

/// An agent not heard of for this long is said not to be.
const QUIET: Duration = Duration::from_secs(30);

/// The most prompts shown.
const PROMPTS: usize = 3;

/// What the loop does for the page once a frame is out.
pub(crate) enum Errand {
    /// Read the checks and what they came to, on another thread, for
    /// [`App::checks_read`].
    Read,
    /// Run these, what happens going to [`App::checks_said`].
    Run(Go),
    /// Read what `diff` was asked for, on another thread, for
    /// [`App::asked_read`], once what the user `wrote` of it is kept.
    Asked { diff: Asking, wrote: Option<Wrote> },
    /// Keep a mark, on another thread, for [`App::marked`].
    Mark(Marking),
    /// Keep what the user did about a decision on the diff, on another
    /// thread, for [`App::decided`].
    Decide(Deciding, Box<Diff>),
    /// The user saw that their prompts are kept: remember that.
    Told,
    /// Look for the agent plugin so, on another thread, for
    /// [`App::agent_looked_for`].
    FindAgent(fn() -> bool),
    /// Start the agent plugin, which lists the agents there are and runs
    /// none: the page names the one that would read the change.
    ListAgents,
}

/// What the user wrote in the editor that they asked for.
#[derive(Debug)]
pub(crate) struct Wrote {
    pub text: String,
    /// What has it until it's kept.
    pub file: PathBuf,
}

/// What [`Errand::Asked`] found.
pub(crate) struct Found {
    pub asked: Asked,
    /// The user was told, here, that what they ask for is kept.
    pub told: bool,
}

/// The diff to say what was asked for, as [`crate::asked::Diff`] has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asking {
    /// [`App::diffs`].
    pub diff: u64,
    pub revisions: Revisions,
    pub review: Option<String>,
}

impl Asking {
    /// Its work, for [`Errand::Asked`].
    pub(crate) fn read(
        &self,
        repo: &Repo,
        wrote: Option<&Wrote>,
        prompts: bool,
    ) -> Result<Found, String> {
        let diff = crate::asked::Diff {
            revisions: &self.revisions,
            review: self.review.as_deref(),
        };
        if let Some(Wrote { text, file }) = wrote {
            Asked::write(repo, diff, text).map_err(|why| {
                let file = file.display();
                format!("what you wrote isn't kept: {why}; it's in {file}")
            })?;
            std::fs::remove_file(file).ok();
        }
        Ok(Found {
            asked: Asked::read(repo, diff, prompts)?,
            told: repo.common_dir().is_none_or(state::prompts_told),
        })
    }
}

impl App {
    /// Where dffy keeps what it remembers, of which nothing is known
    /// without.
    pub(crate) fn set_state(&mut self, dir: Option<PathBuf>) {
        self.state = dir;
    }

    /// The diff may be another now, or its code: with the overview open,
    /// what's read of it is read again, once its page shows.
    pub(super) fn decide_again(&mut self) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        if !overview.shown {
            overview.decide_later = true;
        }
        let state = self.state.as_deref();
        (self.checks).get_or_insert_with(|| Checks::new(Setup::new(state)));
        self.check_again();
        if self.overview_shown()
            && let Some(diff) = self.asking_of()
        {
            self.errands.push(Errand::Asked { diff, wrote: None });
        }
    }

    /// The code the diff shows may be other code now.
    pub(super) fn check_again(&mut self) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        if let Some(checks) = &mut self.checks {
            checks.unsettle();
        }
        if overview.shown {
            self.errands.push(Errand::Read);
        } else {
            overview.decide_later = true;
        }
    }

    fn asking_of(&self) -> Option<Asking> {
        // Paths compared outside git have no repository to keep it in.
        let (revisions, _) = (self.selected.as_ref()).filter(|_| self.versions.is_none())?;
        Some(Asking {
            diff: self.diffs(),
            revisions: revisions.clone(),
            review: self.reviewing.reviewed(),
        })
    }

    /// The work for the page, for the loop.
    pub(crate) fn take_errands(&mut self) -> Vec<Errand> {
        std::mem::take(&mut self.errands)
    }

    /// What to read of the checks in `repo`, for [`Errand::Read`].
    pub(crate) fn checks_reading(&mut self, repo: &Repo) -> Option<Reading> {
        let sides = self.snapshots;
        self.checks.as_mut()?.reading(repo, sides)
    }

    /// Runs the checks of `go` in `repo`, for [`Errand::Run`].
    pub(crate) fn start_checks(
        &mut self,
        go: Go,
        repo: &Repo,
        tell: impl Fn(checks::Said) + Send + Sync + 'static,
    ) {
        let Some(checks) = &mut self.checks else {
            return;
        };
        if let Err(why) = checks.start(go, repo, tell) {
            self.message(why);
        }
        self.dirty |= self.overview_shown();
    }

    /// Takes what was read of the checks.
    pub(super) fn checks_read(&mut self, look: Look) {
        let Some(checks) = &mut self.checks else {
            return;
        };
        let (failures, again) = checks.show(look);
        if let Some(why) = failures.into_iter().next() {
            self.message(why);
        }
        if again {
            self.check_again();
        }
        self.dirty |= self.overview_shown();
    }

    /// Takes what happened as the checks ran.
    pub(super) fn checks_said(&mut self, said: checks::Said) {
        let Some(checks) = &mut self.checks else {
            return;
        };
        let over = matches!(said, checks::Said::Over(_));
        if let Some(words) = checks.said(said) {
            self.message(words);
        }
        if over {
            self.check_again();
        }
        self.dirty |= self.overview_shown();
    }

    /// When the page says again how long what runs has been running.
    pub(super) fn ticking_deadline(&self) -> Option<Instant> {
        let overview = self.overview.as_ref().filter(|_| self.ticking())?;
        Some(overview.drawn() + WHILE_RUNNING)
    }

    /// Whether the page says how long something has been running.
    pub(super) fn ticking(&self) -> bool {
        self.checking() || (self.overview_shown() && self.summing_up())
    }

    /// Whether the checks run, with the page shown to say so.
    pub(super) fn checking(&self) -> bool {
        self.overview_shown() && self.checks.as_ref().is_some_and(Checks::busy)
    }

    /// `r` on the page: runs the checks, once the user agreed to these.
    pub(super) fn run_checks(&mut self) {
        let ready = match &self.checks {
            Some(checks) if self.overview_shown() => checks.ready(),
            _ => Err("the checks are on the overview".to_owned()),
        };
        match ready {
            Err(why) => self.message(why),
            Ok(Ready::Go(go)) => self.errands.push(Errand::Run(go)),
            Ok(Ready::Ask(ask)) => {
                let checks = match ask.checks().len() {
                    1 => "this check".to_owned(),
                    n => format!("these {n} checks"),
                };
                let prompt = format!("run {checks}? enter runs · esc doesn't");
                self.message = None;
                // The details list them.
                if let Some(overview) = &mut self.overview {
                    overview.page().turn(false);
                }
                let asked = Confirmed::Checks {
                    ask,
                    frame: self.frame,
                };
                self.confirm = Some((prompt, asked, NOTHING_RUN));
            }
        }
        self.dirty = true;
    }

    /// Input while it's asked whether to run the checks, which the page may
    /// have more of than fit: what scrolls it leaves the question open, and
    /// `enter` is its answer only once the last of them was on screen.
    /// False for what answers.
    pub(super) fn question_input(&mut self, input: &Input) -> bool {
        let asking = matches!(self.confirm, Some((_, Confirmed::Checks { .. }, _)));
        if !asking || !self.overview_shown() {
            return false;
        }
        let seen = self.checks_seen();
        let Some(overview) = &mut self.overview else {
            return false;
        };
        let page = overview.page();
        let rows = match *input {
            Input::Scroll { delta, .. } => isize::from(delta) * super::WHEEL_ROWS,
            Input::Key(Key::Enter, Mods::NONE) if !seen => {
                if let Some((prompt, ..)) = &mut self.confirm {
                    "scroll to the last of them, then enter runs them · esc doesn't"
                        .clone_into(prompt);
                }
                return true;
            }
            Input::Key(key, mods) => {
                let screen = page.height().cast_signed();
                let act = match key {
                    Key::Esc | Key::Enter => return false,
                    Key::Down => Some(Act::ScrollDown),
                    Key::Up => Some(Act::ScrollUp),
                    _ => (self.keys.overview_action(key, mods))
                        .or_else(|| self.keys.action(false, key, mods)),
                };
                match act {
                    Some(Act::ScrollDown) => 1,
                    Some(Act::ScrollUp) => -1,
                    Some(Act::PageDown) => screen,
                    Some(Act::PageUp) => -screen,
                    Some(Act::HalfPageDown) => screen / 2,
                    Some(Act::HalfPageUp) => -screen / 2,
                    Some(Act::Bottom) => isize::MAX,
                    Some(Act::Top) => isize::MIN,
                    _ => return false,
                }
            }
            _ => return false,
        };
        page.scroll_by(rows);
        true
    }

    /// Whether every check that's asked about was on screen.
    pub(super) fn checks_seen(&self) -> bool {
        let overview = self.overview.as_ref().filter(|o| o.shown);
        overview.is_some_and(|overview| overview.question_seen())
    }

    /// `enter` to the question whether to run the checks.
    pub(super) fn checks_agreed(&mut self, ask: Ask) {
        self.errands.push(Errand::Run(ask.yes()));
        self.dirty = true;
    }

    /// `esc` on the page while the checks run: stops them. False when none
    /// do.
    pub(super) fn stop_checks(&mut self) -> bool {
        let checks = self.checks.as_mut().filter(|checks| checks.busy());
        let Some(checks) = checks else {
            return false;
        };
        checks.stop();
        self.message("stopping the checks…");
        true
    }

    /// `v` on the page: the place selected is looked at, or not any more.
    pub(super) fn mark_place(&mut self) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        let Some(spot) = overview.page().place().cloned() else {
            self.message("only a place to look at can be marked");
            return;
        };
        if spot.digest.is_none() {
            self.message("not all of its code could be read, so it can't be marked");
            return;
        }
        let looked = !self.grouping.looked().at(&spot);
        let keep = self.grouping.mark(&spot, looked);
        let marks = self.grouping.looked().clone();
        if looked {
            overview.page().set_marked(marks);
        } else {
            overview.page().set_looked(marks);
        }
        self.errands.extend(keep.map(Errand::Mark));
        self.dirty = true;
    }

    /// A mark was kept, or couldn't be.
    pub(super) fn marked(&mut self, kept: Result<Option<Looked>, String>) {
        let kept = kept.unwrap_or_else(|why| {
            self.failed(format!("the mark isn't kept: {why}"));
            None
        });
        let next = self.grouping.marked(kept);
        self.errands.extend(next.map(Errand::Mark));
        self.dirty |= self.overview_shown();
    }

    /// The marks that may not be kept yet, for a viewer that ends.
    pub(crate) fn unkept_marks(&mut self) -> Vec<Marking> {
        self.grouping.take_marking()
    }

    /// Takes what `diff` was asked for, read once what the user wrote of it
    /// was kept, if they `wrote`.
    pub(super) fn asked_read(&mut self, diff: u64, found: Result<Found, String>, wrote: bool) {
        let current = diff == self.diffs();
        match (found, &mut self.overview) {
            (Err(why), _) if wrote => self.failed(why),
            (Ok(found), Some(overview)) if current => {
                // Their first time, until the page is closed.
                let first = !found.told && found.asked.no_prompts.is_none();
                if first && overview.first_asked == FirstAsked::No {
                    overview.first_asked = FirstAsked::Yes;
                }
                overview.asked = Some(found.asked);
                self.dirty |= overview.shown;
            }
            (Err(why), Some(_)) if current => self.message(why),
            _ => {}
        }
    }

    /// `E` on the page: what was asked for, for the user to edit.
    pub(super) fn asked_to_edit(&mut self) -> Option<String> {
        if self.asking_of().is_none() {
            self.message("there's no repository to keep what you asked for in");
            return None;
        }
        let asked = self.overview.as_ref()?.asked.as_ref();
        Some(asked.map_or_else(String::new, Asked::to_edit))
    }

    /// The editor closed with what the user `wrote` that they asked for.
    pub(crate) fn asked_edited(&mut self, wrote: Wrote) {
        match self.asking_of() {
            Some(diff) => {
                let wrote = Some(wrote);
                self.errands.push(Errand::Asked { diff, wrote });
            }
            None => self.message(format!(
                "there's nowhere to keep what you wrote; it's in {}",
                wrote.file.display()
            )),
        }
    }

    /// The agent plugin is on PATH, or isn't.
    pub(super) fn agent_looked_for(&mut self, found: bool) {
        self.agent_found |= found;
        if let Some(overview) = &mut self.overview {
            overview.agent_looked_for = true;
        }
        self.list_agents();
        self.dirty |= self.overview_shown();
    }

    /// Has the plugin list the agents, once, for the page to name the one
    /// that would read the change.
    pub(super) fn list_agents(&mut self) {
        let unknown = self.agent_found && self.asking.default_agent().is_none();
        if unknown && self.overview_shown() {
            self.errands.push(Errand::ListAgents);
        }
    }

    /// What an agent that judges the change is given: what the checks say,
    /// and what was asked for.
    pub(super) fn evidence(&self) -> (Vec<Check>, Option<String>) {
        let overview = self.overview.as_ref();
        let asked = overview.and_then(|overview| overview.asked.as_ref());
        let asked = asked.and_then(|asked| asked.for_agent(MAX_ASKED));
        (self.all_checks(), asked)
    }

    /// What the page says was asked for.
    pub(super) fn page_asked(&self) -> Option<overview::Asked> {
        let overview = self.overview.as_ref()?;
        let asked = overview.asked.as_ref()?;
        let short = asked.short(PROMPTS);
        if !short.requests.is_empty() {
            let lines = short.requests.iter().map(|request| request.line());
            return Some(overview::Asked::For {
                lines: lines.collect(),
                more: short.more,
                first: overview.first_asked != FirstAsked::No,
            });
        }
        // What the user can do about it is write it down, of work that's
        // theirs.
        let why = asked
            .no_prompts
            .filter(|_| self.uncommitted_shown().is_some())?;
        let key = self.key_for(false, Act::CommentInEditor)?;
        let why = why.words();
        Some(overview::Asked::Nothing(format!(
            "{why}: {key} writes down what you asked for"
        )))
    }

    /// What the page says of the checks, `None` until they're read.
    pub(super) fn page_checks(&self) -> Option<overview::Checks> {
        let checks = self.checks.as_ref().filter(|checks| checks.read())?;
        let line = |text: &str| output::clean(text.split('\n').next().unwrap_or_default());
        // The question is of the ones there were as it was asked.
        let asking = match &self.confirm {
            Some((_, Confirmed::Checks { ask, .. }, _)) => Some(ask),
            _ => None,
        };
        let listed = asking.map_or_else(|| checks.listed(), Ask::checks);
        let listed = listed.iter().map(|check| {
            let (sign, role, says) = match checks.state(check) {
                checks::State::NotRun => ("·", Role::Dim, "not run".to_owned()),
                checks::State::Waiting => ("·", Role::Dim, "waiting".to_owned()),
                checks::State::Old(_) => {
                    let says = "not run since the code changed";
                    ("·", Role::Warn, says.to_owned())
                }
                checks::State::Unsure(_) => {
                    ("·", Role::Dim, "checking that it still holds".to_owned())
                }
                checks::State::Running(since, last) => {
                    let mut says = format!("running {}", text_of(since.elapsed()));
                    if !last.is_empty() {
                        says = format!("{says}: {}", line(&last));
                    }
                    ("…", Role::Hint, says)
                }
                checks::State::Ran(ran) => match &ran.outcome {
                    Outcome::Passed => ("✓", Role::Ok, "passed".to_owned()),
                    Outcome::Stopped => ("·", Role::Dim, "stopped".to_owned()),
                    outcome => {
                        let mut lines = ran.output.text.lines().rev().map(line);
                        let last = lines.find(|line| !line.trim().is_empty());
                        let says = match (outcome, last) {
                            (Outcome::Failed(_), Some(last)) => format!("failed: {}", last.trim()),
                            (outcome, _) => line(&outcome.words()),
                        };
                        ("✗", Role::Error, says)
                    }
                },
            };
            overview::Check {
                name: escape(check.name.as_bytes()),
                command: escape(check.command.as_bytes()),
                sign,
                role,
                says,
            }
        });
        let asking = asking.map(|ask| escape(ask.root().as_os_str().as_encoded_bytes()));
        let key = (self.keys.overview_chords(Act::RunChecks).next()).map(Chord::name);
        let note = match (checks.ready(), key) {
            _ if checks.busy() => "esc stops them".to_owned(),
            (Ok(_), Some(key)) => {
                let them = if checks.listed().len() == 1 {
                    "it"
                } else {
                    "them"
                };
                format!("{key} runs {them}")
            }
            (Ok(_), None) => String::new(),
            (Err(why), _) => escape(why.as_bytes()),
        };
        Some(overview::Checks {
            listed: listed.collect(),
            note,
            asking,
        })
    }

    /// What the check `command` printed, to show whole; why not, if it
    /// hasn't.
    pub(super) fn check_output(&self, command: &str) -> Result<Output, String> {
        let checks = self.checks.as_ref().ok_or("the checks aren't read yet")?;
        let mut listed = checks.listed().iter();
        let check = listed
            .find(|check| escape(check.command.as_bytes()) == command)
            .ok_or("that check isn't there any more")?;
        let (ran, old) = match checks.state(check) {
            checks::State::Ran(ran) => (ran, ""),
            checks::State::Old(ran) => (ran, ", before the code changed"),
            checks::State::Unsure(ran) => (ran, ", maybe before the code changed"),
            checks::State::Running(..) => {
                return Err("what it prints shows once it's done".to_owned());
            }
            checks::State::NotRun | checks::State::Waiting => {
                return Err("it hasn't run, so it printed nothing".to_owned());
            }
        };
        let name = escape(check.name.as_bytes());
        let how = escape(ran.outcome.words().as_bytes());
        let took = text_of(ran.took);
        let title = format!("{name} {how} after {took}{old}");
        Ok(Output::new(title, &ran.output.text, ran.output.cut))
    }

    /// What the page says of an agent: what it says the change is for, and
    /// whose words that is.
    pub(super) fn page_summed(&self, sheet: &Sheet) -> Summed {
        let summary = self.grouping.summary();
        Summed {
            text: summary.map(|summary| escape(summary.text.as_bytes())),
            notes: (sheet.by.as_ref()).map_or_else(Vec::new, |by| summed_by(by, &sheet.notes)),
        }
    }

    /// Puts the decisions of `sheet` in the order the page has them: while
    /// an agent reads, in the one they came in, so that nothing moves.
    fn in_order(&mut self, sheet: &mut Sheet) {
        let running = self.summing_up();
        let Some(overview) = &mut self.overview else {
            return;
        };
        if !running {
            overview.came.clear();
            return;
        }
        for decision in &sheet.decisions {
            if !overview.came.contains(&decision.id) {
                overview.came.push(decision.id.clone());
            }
        }
        let came = &overview.came;
        (sheet.decisions).sort_by_key(|of| came.iter().position(|id| *id == of.id));
    }

    /// What there's to decide, and what the page says of it.
    pub(super) fn page_says(&mut self) -> (Sheet, Said) {
        let overview = self.overview.as_ref();
        let checks = self.all_checks();
        let uncommitted = self.uncommitted_shown().is_some();
        let mut sheet = self.grouping.sheet(&Around {
            settled: overview.and_then(|overview| overview.settled.as_ref()),
            checks: &checks,
            held: &self.reviewing.held_back(),
            comments: self.comments.as_ref(),
            uncommitted,
        });
        // What's being kept is decided already.
        let deciding = overview.map_or_else(Vec::new, |overview| overview.deciding.clone());
        for (id, made) in &deciding {
            let mut open = sheet.decisions.iter_mut();
            let is = |of: &&mut Decision| of.id == *id && of.state == Decided::Open;
            if let Some(decision) = open.find(is) {
                decision.state = match made {
                    Made::Fix => Decided::Fixing(String::new(), None),
                    Made::Ask => Decided::Asked(String::new()),
                };
                sheet.left -= 1;
            }
        }
        if !deciding.is_empty() {
            (sheet.decisions).sort_by_key(|decision| decision.state != Decided::Open);
            if let Headline::Hold(_) = sheet.headline {
                sheet.headline = match sheet.left {
                    0 => Headline::YourCall("what you decided isn't kept yet".to_owned()),
                    left => Headline::Hold(left),
                };
            }
        }
        self.in_order(&mut sheet);
        let nothing_left = sheet.left == 0 && deciding.is_empty();
        let done = nothing_left && is_read(&sheet) && !self.summing_up();
        let headline = self.headline(&sheet, &checks);
        // `enter` on the change itself does that.
        let next = done || headline.key.is_some();
        let said = Said {
            headline,
            sentence: (sheet.sentence.as_ref()).map(|text| escape(text.as_bytes())),
            name: if uncommitted {
                "Uncommitted changes".to_owned()
            } else {
                escape(self.description.as_bytes())
            },
            failed: self.run_failed(&sheet),
            read: is_read(&sheet) && !self.summing_up(),
            reading: self.several_read(),
            // As they read, what's from before says nothing of it.
            unread: sheet
                .read
                .filter(|_| !self.summing_up() || self.several_read() && sheet.partial)
                .map(|_| Arc::clone(&sheet.unread)),
            checks: self.checks_ran(&checks),
            works: self.how_to_know_it_works(),
            decisions: sheet.decisions.iter().map(|of| self.decision(of)).collect(),
            why: match &sheet.headline {
                Headline::YourCall(why) if done => {
                    let why = escape(why.as_bytes());
                    Some(format!("dffy can't say that it's ready: {why}."))
                }
                _ => None,
            },
            next: if done || sheet.left > 0 {
                let unrun = self.run_key().filter(|_| done);
                let unrun = unrun.map(|key| Step {
                    key,
                    says: "run your checks".to_owned(),
                });
                self.next_says(&sheet).into_iter().chain(unrun).collect()
            } else {
                Vec::new()
            },
            done,
            deeper: (self.keys.overview_chords(Act::Open))
                .min_by_key(|chord| (chord.key == Key::Enter) == next)
                .map(Chord::name),
        };
        (sheet, said)
    }

    /// Has [`Overview::pieces_said`] be what the pieces are now, made again
    /// only once what it's made of is other: drawing a frame doesn't.
    /// Whether it was.
    pub(super) fn sync_pieces(&mut self) -> bool {
        let Some(overview) = self.overview.as_ref() else {
            return false;
        };
        let Some(made) = overview.pieces.as_deref().filter(|made| !made.is_empty()) else {
            let had = overview.pieces_said.is_some();
            if let Some(overview) = &mut self.overview {
                overview.pieces_said = None;
            }
            return had;
        };
        let of = PiecesOf {
            made: overview.pieces_made,
            reading: (made.iter())
                .map(|made| self.grouping.reads(&made.subject))
                .collect(),
            checks: self.all_checks(),
            held: self.reviewing.held_back(),
            comments: self.comments.as_ref().map(Comments::generation),
            uncommitted: self.uncommitted_shown().is_some(),
        };
        if overview
            .pieces_said
            .as_ref()
            .is_some_and(|said| said.of == of)
        {
            return false;
        }
        let said = self.make_pieces(made, of);
        if let Some(overview) = &mut self.overview {
            overview.pieces_said = Some(said);
        }
        true
    }

    /// The pieces `made` of a change too large to read at once, for the page
    /// to list: each with whether it's ready, and the change is once every
    /// piece is.
    fn make_pieces(&self, made: &[pieces::Made], of: PiecesOf) -> PiecesSaid {
        let around = Around {
            settled: None,
            checks: &of.checks,
            held: &of.held,
            comments: self.comments.as_ref(),
            uncommitted: of.uncommitted,
        };
        let mut sum = Sum::default();
        let (mut ready, mut changed) = (Vec::new(), Vec::new());
        let pieces = made.iter().zip(&of.reading).map(|(made, &reading)| {
            let sheet = made.sheet(&around, reading);
            let since = made.changed_since(&sheet);
            changed.push(since);
            let unread = reading || made.failed.is_some() || since || made.summary.is_none();
            sum.unread |= unread;
            sum.changed += usize::from(since && !reading);
            ready.push(!unread && sheet.headline == Headline::Ready);
            let (word, role, more) = match &sheet.headline {
                _ if reading => ("reading…", Role::Hint, String::new()),
                _ if let Some(why) = &made.failed => {
                    let why = escape(why.as_bytes());
                    ("NOT KNOWN", Role::Warn, format!("what's kept of it: {why}"))
                }
                _ if since => ("changed since read", Role::Warn, String::new()),
                _ if made.summary.is_none() => ("not read yet", Role::Dim, String::new()),
                Headline::Ready => ("READY", Role::Ok, String::new()),
                Headline::Hold(left) => {
                    sum.held += left;
                    sum.holding += 1;
                    ("HOLD", Role::Warn, plural(*left, "decision"))
                }
                Headline::Failing(why) => {
                    sum.failing += 1;
                    ("FAILING", Role::Error, escape(why.as_bytes()))
                }
                Headline::YourCall(_) | Headline::NotRead => {
                    ("YOUR CALL", Role::Hint, String::new())
                }
            };
            said::Listing {
                name: escape(made.piece.name.as_bytes()),
                lines: made.piece.code,
                state: (word.to_owned(), role),
                more,
                under: piece_under(made),
            }
        });
        let pieces: Vec<said::Listing> = pieces.collect();
        let size = self.overview.as_ref().map(|o| o.size).unwrap_or_default();
        let lines = |of: &dffy_core::overview::Lines| of.added + of.removed;
        let all = lines(&size.code) + lines(&size.tests) + lines(&size.docs) + lines(&size.other);
        let n = pieces.len();
        let all_ready = ready.iter().all(|&ready| ready);
        let headline = self.pieces_headline(&sum, all_ready, (n, all), &of.checks);
        let rest: Vec<String> = [
            ("tests", &size.tests),
            ("docs", &size.docs),
            ("other files", &size.other),
        ]
        .into_iter()
        .filter(|(_, of)| lines(of) > 0)
        .map(|(what, of)| format!("{what} {}", thousands(lines(of))))
        .collect();
        let step = |action: Act, says: &str| {
            let key = self.keys.overview_chords(action).next()?;
            Some(Step {
                key: key.name(),
                says: says.to_owned(),
            })
        };
        let read = step(Act::ReadChange, "reads the next one not read");
        let next = [
            step(Act::Open, "opens its decisions"),
            read.filter(|_| sum.unread),
        ];
        let listed = Listed {
            headline,
            pieces,
            rest: (!rest.is_empty())
                .then(|| format!("{} — each read with the code it's by", rest.join(" · "))),
            next: next.into_iter().flatten().collect(),
        };
        PiecesSaid {
            of,
            listed,
            ready,
            changed,
        }
    }

    /// What the list of `n` pieces of a change of `lines` says at its top, as
    /// `sum` has them: of what stops it going in, the worst first.
    fn pieces_headline(
        &self,
        sum: &Sum,
        all_ready: bool,
        (n, lines): (usize, usize),
        checks: &[Check],
    ) -> said::Headline {
        let headline = |word: &str, role: Role, says: String| said::Headline {
            word: word.to_owned(),
            loud: Some(role),
            says,
            notes: self.checks_note(checks).into_iter().collect(),
            key: None,
        };
        if sum.failing > 0 {
            let says = format!("{} of {n} pieces fail", sum.failing);
            headline("FAILING", Role::Error, says)
        } else if sum.held > 0 {
            let in_pieces = plural(sum.holding, "piece");
            let decisions = plural(sum.held, "decision");
            let says = format!("{decisions} before this can go in, in {in_pieces}");
            headline("HOLD", Role::Warn, says)
        } else if sum.unread {
            let how = match sum.changed {
                0 => "in order, the first first".to_owned(),
                changed => format!("{changed} of {n} pieces changed since read"),
            };
            let says = format!(
                "{} lines, too big to review as one · {how}",
                thousands(lines)
            );
            headline(&format!("{n} PIECES"), Role::Hint, says)
        } else if all_ready {
            headline("READY", Role::Ok, format!("all {n} pieces are ready"))
        } else {
            let says = format!("all {n} pieces are read, and some are your call");
            headline("YOUR CALL", Role::Hint, says)
        }
    }

    /// What's wrong with the runs that read the change: why the last one
    /// failed, that the plugin is an old one, and what of an agent's answer
    /// doesn't show.
    fn run_failed(&self, sheet: &Sheet) -> Vec<(String, Role)> {
        let mut out = Vec::new();
        if let State::Failed(why) = self.grouping.summary_state() {
            out.push((escape(why.as_bytes()), Role::Warn));
            let again = self.read_key();
            out.extend(again.map(|key| (format!("{key} asks again"), Role::Dim)));
        }
        let outdated = self.asking.outdated();
        out.extend(outdated.map(|words| (escape(words.as_bytes()), Role::Warn)));
        if !self.summing_up() {
            let notes = sheet.notes.iter();
            out.extend(notes.map(|note| (escape(note.as_bytes()), Role::Warn)));
        }
        out
    }

    fn headline(&self, sheet: &Sheet, checks: &[Check]) -> said::Headline {
        let none_left = || {
            let next = self.next_says(sheet).into_iter().next();
            let next = next.map_or(String::new(), |step| format!(": {}", step.says));
            format!("Nothing left to decide{next}")
        };
        let (mut key, mut notes) = (None, self.headline_notes(sheet, checks));
        let (word, loud, says) = match &sheet.headline {
            _ if self.summing_up() => ("READING", Some(Role::Hint), self.reading_says(sheet)),
            _ if !is_read(sheet) => {
                notes.clear();
                // It's known only once what's kept was read.
                let kept = self.overview.as_ref().is_some_and(|o| o.kept);
                match self.invite().filter(|_| kept) {
                    Some((with, says)) => {
                        key = with;
                        ("NOT READ YET", Some(Role::Warn), says)
                    }
                    None => ("", None, String::new()),
                }
            }
            Headline::Failing(words) => {
                let words = escape(words.as_bytes());
                let left = match sheet.left {
                    0 => String::new(),
                    left => format!(" · {} left", plural(left, "decision")),
                };
                ("FAILING", Some(Role::Error), format!("{words}{left}"))
            }
            Headline::Hold(left) => {
                let decisions = plural(*left, "decision");
                let says = format!("{decisions} before this can go in");
                ("HOLD", Some(Role::Warn), says)
            }
            Headline::Ready => ("READY", Some(Role::Ok), none_left()),
            Headline::YourCall(_) | Headline::NotRead => {
                ("YOUR CALL", Some(Role::Hint), none_left())
            }
        };
        let fixes = match sheet.to_send.len() {
            0 => None,
            1 => Some("1 fix".to_owned()),
            n => Some(format!("{n} fixes")),
        };
        if let Some(fixes) = fixes {
            let key = self.keys.overview_chords(Act::SendFixes).next();
            let sends = key.map_or(String::new(), |key| format!(" · {} sends now", key.name()));
            notes.insert(0, (format!("{fixes} to send{sends}"), Role::Hint));
        }
        said::Headline {
            word: word.to_owned(),
            loud,
            key,
            says,
            notes,
        }
    }

    /// How far the agent that reads the change is: for how long it has
    /// been, and what it found.
    fn reading_says(&self, sheet: &Sheet) -> String {
        let agent = escape(self.agent_name().as_bytes());
        let does = match sheet.decisions.len() {
            0 => format!("{agent} is reading the change"),
            n => format!("{} so far", plural(n, "decision")),
        };
        let mut out = vec![does];
        out.extend((self.read_for).map(|clock| text_of(clock.started.elapsed())));
        // Of one agent that's known only at the end.
        let several = self.several_read() && sheet.partial;
        let read = sheet.read.filter(|_| several);
        out.extend(read.map(decisions::Read::so_far));
        out.join(" · ")
    }

    /// What the agent that reads the change last said it does, or for how
    /// long it has said nothing.
    fn reading_notes(&self, words: &str) -> Vec<(String, Role)> {
        let Some(quiet) = self.quiet() else {
            // What follows is in the headline.
            let words = words.split(" · ").next().unwrap_or(words);
            return vec![(escape(words.as_bytes()), Role::Hint)];
        };
        vec![(quiet, Role::Warn), ("esc stops it".to_owned(), Role::Hint)]
    }

    /// That the agent of the run that goes hasn't been heard of for long,
    /// and for how long.
    pub(super) fn quiet(&self) -> Option<String> {
        let clock = self.read_for.filter(|_| self.grouping.busy())?;
        let quiet = clock.heard.elapsed().as_secs();
        (quiet >= QUIET.as_secs()).then(|| match quiet {
            s if s < 60 => format!("nothing heard for {s}s"),
            s => format!("nothing heard for {}m", s / 60),
        })
    }

    /// When that's to be said, or said otherwise.
    pub(super) fn quiet_deadline(&self) -> Option<Instant> {
        let clock = self.read_for.filter(|_| self.grouping.busy())?;
        let minute = Duration::from_secs(60);
        let minutes = u32::try_from(clock.heard.elapsed().as_secs() / 60).unwrap_or(u32::MAX);
        Some(match clock.heard.elapsed() {
            quiet if quiet < QUIET => clock.heard + QUIET,
            _ => clock.heard + minute * (minutes + 1),
        })
    }

    /// Whether several agents read the change now.
    fn several_read(&self) -> bool {
        self.summing_up() && self.overview_reads().is_some_and(|reads| reads.readers > 1)
    }

    /// The agent that reads a change, by name if dffy knows it.
    fn agent_name(&self) -> &str {
        self.asking.default_agent().unwrap_or("an agent")
    }

    /// What's said beside the headline: whose words it all is, what the
    /// checks say, and how much was read.
    fn headline_notes(&self, sheet: &Sheet, checks: &[Check]) -> Vec<(String, Role)> {
        let mut out = Vec::new();
        let overview = self.overview.as_ref();
        if let State::Asking(words) = self.grouping.summary_state() {
            return self.reading_notes(&words);
        }
        if let Some(by) = sheet.by.as_ref().filter(|_| sheet.partial) {
            let agent = escape(by.agent.as_bytes());
            out.push((format!("{agent} didn't finish"), Role::Warn));
            if let Some((Some(key), says)) = self.invite() {
                out.push((format!("{key} {says}"), Role::Hint));
            }
        }
        if sheet.headline == Headline::Ready && self.reviewing.waits_for_review() {
            out.push(("waits for your approval".to_owned(), Role::Hint));
        }
        let whole = if self.shows_piece() {
            " · of the whole change"
        } else {
            ""
        };
        out.extend(
            (self.checks_note(checks)).map(|(words, role)| (format!("{words}{whole}"), role)),
        );
        if overview.is_some_and(|overview| !overview.is_settled()) {
            out.push(("checking what changed…".to_owned(), Role::Dim));
        } else if let Some(files) = sheet.since.filter(|&files| files > 0) {
            let words = format!("{} changed since", plural(files, "file"));
            out.push((words, Role::Warn));
        }
        // What it was given is counted apart from what it opened: neither
        // says that it read it.
        if let Some(read) = sheet.read.filter(|_| sheet.by.is_some()) {
            let role = if read.opened < read.of {
                Role::Warn
            } else {
                Role::Dim
            };
            out.push((read.words(), role));
            if !sheet.left_out.is_empty() {
                let left = format!("{} left out", sheet.left_out.join(", "));
                out.push((left, Role::Dim));
            }
        }
        out
    }

    /// What the checks say, the code host's first.
    fn checks_note(&self, checks: &[Check]) -> Option<(String, Role)> {
        let host = (self.reviewing.host_says()).filter(|host| host.standing != Standing::None);
        if let Some(host) = host {
            let words = escape(host.words.as_bytes());
            let (sign, role) = match host.standing {
                Standing::Passed => ("✓ ", Role::Ok),
                Standing::Failed => ("✗ ", Role::Error),
                Standing::Running | Standing::Asking => ("", Role::Dim),
                _ => ("", Role::Warn),
            };
            return Some((format!("CI {sign}{words}"), role));
        }
        let failed = checks.iter().filter(|check| check.failing()).count();
        match checks.len() {
            0 => None,
            all if failed > 0 => {
                let words = format!("checks ✗ {failed} of {all} failed");
                Some((words, Role::Error))
            }
            _ if checks.iter().all(Check::passes) => Some(("checks ✓ passed".to_owned(), Role::Ok)),
            _ if checks.iter().any(Check::runs) => Some(("checks running…".to_owned(), Role::Hint)),
            _ => Some(("checks not run".to_owned(), Role::Dim)),
        }
    }

    /// What the checks say, a fact each: the code host's, and the user's.
    /// On a piece's page they say that they're of the whole change.
    fn checks_ran(&self, checks: &[Check]) -> Vec<Ran> {
        let mut out = self.all_ran(checks);
        if self.shows_piece() {
            for ran in &mut out {
                ran.says.push_str(" · of the whole change");
            }
        }
        out
    }

    fn all_ran(&self, checks: &[Check]) -> Vec<Ran> {
        let mut out = Vec::new();
        let host = (self.reviewing.host_says()).filter(|host| host.standing != Standing::None);
        if host.is_some()
            && let Some((says, role)) = self.checks_note(checks)
        {
            out.push(Ran {
                what: "CI",
                says: says.trim_start_matches("CI ").to_owned(),
                role,
                command: None,
            });
        }
        let Some(of) = self.checks.as_ref().filter(|of| of.read()) else {
            return out;
        };
        let own = Check::all(of);
        let mut all = own.iter().zip(of.listed());
        let failing = all.find(|(check, _)| check.failing());
        let (says, role) = match failing {
            Some((check, _)) => {
                let name = escape(check.name.as_bytes());
                (format!("✗ {name} failed"), Role::Error)
            }
            None if own.is_empty() => ("none set up".to_owned(), Role::Dim),
            None if own.iter().any(Check::runs) => ("running…".to_owned(), Role::Hint),
            None if own.iter().all(Check::passes) => ("✓ passed".to_owned(), Role::Ok),
            None => {
                let key = self.keys.overview_chords(Act::RunChecks).next();
                let runs = key.map_or(String::new(), |key| format!(" · {} runs them", key.name()));
                (format!("not run{runs}"), Role::Plain)
            }
        };
        if out.is_empty() || !own.is_empty() {
            out.push(Ran {
                what: "Checks",
                says,
                role,
                command: failing.map(|(_, check)| escape(check.command.as_bytes())),
            });
        }
        out
    }

    /// What would tell whether the change works, while nothing does: with
    /// no check set up and no CI on a host, where to read how to set one
    /// up, and with checks that haven't run, the key that runs them.
    fn how_to_know_it_works(&self) -> Option<String> {
        let checks = self.checks.as_ref().filter(|checks| checks.read())?;
        let host = (self.reviewing.host_says()).filter(|host| host.standing != Standing::None);
        if Check::all(checks).is_empty() {
            return host
                .is_none()
                .then(|| "no checks set up · see docs/checks.md".to_owned());
        }
        self.run_key().map(|key| format!("{key} runs your checks"))
    }

    /// The key that runs the user's checks, when one of them hasn't.
    fn run_key(&self) -> Option<String> {
        let checks = self.checks.as_ref().filter(|checks| checks.read())?;
        let unrun = |check: &Check| check.came == Came::NotRun || check.other_code;
        Check::all(checks).iter().any(unrun).then_some(())?;
        let key = self.keys.overview_chords(Act::RunChecks).next();
        key.map(Chord::name)
    }

    fn read_key(&self) -> Option<String> {
        let key = self.keys.overview_chords(Act::ReadChange).next();
        key.map(Chord::name)
    }

    /// The key that has an agent read the change, and what that does; `None`
    /// with no change, or no way to.
    fn invite(&self) -> Option<(Option<String>, String)> {
        let mut files = self.doc.document.files().iter();
        let any = files.any(|e| matches!(e.source(), dffy_core::document::Source::Repo));
        // Paths compared outside git have no agent to read them.
        if !any || self.versions.is_some() {
            return None;
        }
        if !self.agent_found {
            let looked = self.overview.as_ref().is_some_and(|o| o.agent_looked_for);
            let why = format!("no agent can: {} isn't on PATH", agent::PROGRAM);
            return Some((None, if looked { why } else { String::new() }));
        }
        let key = self.read_key()?;
        let agent = escape(self.agent_name().as_bytes());
        Some((Some(key), format!("has {agent} read it")))
    }

    /// `decision` as the page has it.
    fn decision(&self, decision: &Decision) -> said::Decision {
        let text = |text: &str| {
            let words: Vec<&str> = text.split_whitespace().collect();
            escape(words.join(" ").as_bytes())
        };
        let mut stake = text(&decision.stake);
        if let Some(first) = stake.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        let made = match &decision.state {
            Decided::Open => None,
            Decided::Accepted => Some(("✓", Role::Ok, "accepted".to_owned())),
            Decided::Fixing(_, None) => Some(("●", Role::Hint, "to be fixed".to_owned())),
            Decided::Fixing(_, Some(Sent { to, at })) => {
                let to = escape(to.as_bytes());
                // The hour and minute of RFC 3339's time.
                let at = at.get(11..16).unwrap_or_default();
                Some(("●", Role::Hint, format!("sent to {to} · {at}")))
            }
            Decided::Asked(_) => Some(("?", Role::Hint, "asked".to_owned())),
        };
        let after = match &decision.state {
            Decided::Fixing(_, None) => {
                let key = self.keys.overview_chords(Act::SendFixes).next();
                let goes = format!("goes to {} once you're done here", self.whom());
                let sends = key.map(|key| format!("{} sends it now", key.name()));
                std::iter::once(goes).chain(sends).collect()
            }
            _ => Vec::new(),
        };
        let note = (decision.proof.first()).and_then(|proof| proof.note.as_deref());
        let who = escape(decision.agent.as_bytes());
        let before = decision.before.as_deref().map(text);
        let doubts = [
            (decision.changed).then(|| format!("Its code changed since {who} read it.")),
            (decision.unsaid).then(|| format!("{who} read it again, and didn't raise this.")),
            before.map(|was| format!("You decided it when it said something else: {was}")),
        ];
        let doubts: Vec<String> = doubts.into_iter().flatten().collect();
        let asks = self.ask_key().filter(|_| decision.state == Decided::Open);
        said::Decision {
            id: decision.id.clone(),
            stake,
            says: text(&decision.says),
            note: note.map(text),
            wrong: match (decision.wrong.as_deref().map(text), decision.undo) {
                (Some(wrong), Some(false)) => {
                    let wrong = wrong.trim_end_matches('.');
                    Some(format!("{wrong}. It can't be undone."))
                }
                (None, Some(false)) => Some("it can't be undone.".to_owned()),
                (wrong, _) => wrong,
            },
            doubt: (!doubts.is_empty()).then(|| doubts.join(" ")),
            reads: match &decision.reads {
                Agreement::Unknown => Vec::new(),
                Agreement::Both => vec![("raised by both reads".to_owned(), Role::Dim)],
                Agreement::One => vec![("raised by one read".to_owned(), Role::Warn)],
                Agreement::Disagree(other) => vec![
                    ("the reads disagree".to_owned(), Role::Warn),
                    (format!("one says: {}", text(&decision.says)), Role::Plain),
                    (format!("the other: {}", text(other)), Role::Plain),
                ],
            },
            asks: asks.map(|key| format!("{key} asks: {}", text(&decision.asks()))),
            keys: self.decision_keys(decision),
            made,
            after,
            places: (decision.proof.iter())
                .map(|proof| Place {
                    path: proof.path.clone(),
                    side: proof.side,
                    lines: Some(proof.lines.clone()),
                })
                .collect(),
        }
    }

    /// The keys for `decision`, what it needs most first, and what each
    /// does.
    fn decision_keys(&self, decision: &Decision) -> Vec<(String, String)> {
        let key = |action: Act, does: &str| {
            let key = self.keys.overview_chords(action).next()?.name();
            Some((key, does.to_owned()))
        };
        match decision.state {
            Decided::Open => {}
            // Whoever has it may be fixing it.
            Decided::Fixing(_, Some(_)) => return Vec::new(),
            _ => return key(Act::UndoDecision, "undo").into_iter().collect(),
        }
        let fix = |does| key(Act::FixWithAgent, does).filter(|_| self.cant_fix().is_none());
        let accept = key(Act::AcceptDecision, "accept");
        let ask = (self.ask_key()).map(|key| (key, "ask the author".to_owned()));
        let keys = match decision.needs {
            Needs::Fix => [fix("fix it"), accept, ask],
            Needs::You => [accept, fix("say what to change"), ask],
        };
        keys.into_iter().flatten().collect()
    }

    /// The key that asks the author, if they can be.
    fn ask_key(&self) -> Option<String> {
        self.cant_ask().is_none().then_some(())?;
        let key = self.keys.overview_chords(Act::AskAuthor).next();
        key.map(Chord::name)
    }

    /// Why nothing can be handed to an agent to fix, if it can't.
    fn cant_fix(&self) -> Option<String> {
        if self.comments.is_none() {
            return Some("there's no comments file to say what to fix in".to_owned());
        }
        if !self.agent_found && !self.listeners.any {
            return Some(format!(
                "{} isn't on PATH, so no agent can fix it (see docs/plugins.md)",
                agent::PROGRAM
            ));
        }
        let Some(checkout) = self.checkout() else {
            let words = "this isn't checked out, so an agent can't fix it: check it out first";
            return (!self.is_checked_out()).then(|| words.to_owned());
        };
        (self.head.as_ref() != Some(&checkout.head)).then(|| {
            let how = (checkout.command.as_ref()).map(|command| format!(": {command}"));
            let how = how.unwrap_or_default();
            format!(
                "an agent fixes what's checked out: check out {} first{how}",
                checkout.label
            )
        })
    }

    /// Whether the working tree was made of the code after the change shown.
    fn is_checked_out(&self) -> bool {
        let after = self
            .snapshots
            .map(|sides| sides[usize::from(!self.reverse)]);
        match after {
            Some(Snapshot::Tree(tree)) => self.head_tree == Some(tree),
            Some(Snapshot::Index | Snapshot::Worktree) | None => true,
        }
    }

    /// Why the author can't be asked, if they can't.
    fn cant_ask(&self) -> Option<String> {
        let review = self.reviewing.on_review() && !self.reviewing.shows_plain();
        if !review {
            return Some("these are your own changes: there's no author to ask".to_owned());
        }
        let none = self.comments.is_none();
        none.then(|| "there's no comments file to ask in".to_owned())
    }

    /// The piece that `R` on the list reads: the first that changed since it
    /// was read, else the first that wasn't.
    pub(super) fn next_piece(&self) -> Option<usize> {
        let overview = self.overview.as_ref()?;
        let (made, said) = (overview.pieces.as_deref()?, overview.pieces_said.as_ref()?);
        let first = said.changed.iter().position(|&changed| changed);
        first.or_else(|| made.iter().position(|made| made.summary.is_none()))
    }

    /// How many of the change's pieces but the one shown aren't ready;
    /// `None` without a piece shown.
    fn pieces_left(&self) -> Option<usize> {
        let overview = self.overview.as_ref()?;
        let (shown, made) = (overview.piece.as_ref()?, overview.pieces.as_deref()?);
        let said = overview.pieces_said.as_ref()?;
        let others = made.iter().zip(&said.ready);
        let others = others.filter(|(made, _)| made.piece.files != shown.files);
        Some(others.filter(|(_, ready)| !**ready).count())
    }

    /// What to do, for the change itself: what's next once nothing's left to
    /// decide, else how to start. Of a piece, while others aren't ready,
    /// that's the list of them: the change can't go in yet.
    fn next_says(&self, sheet: &Sheet) -> Vec<Step> {
        let step = |key: &str, says: String| Step {
            key: key.to_owned(),
            says,
        };
        let left = self.pieces_left().filter(|&left| left > 0);
        if let Some(left) = left.filter(|_| sheet.next != Next::Decide) {
            let says = format!("back to the pieces, {} not ready", plural(left, "other"));
            return vec![step("enter", says)];
        }
        let says = match &sheet.next {
            Next::Decide => {
                let down = self.key_for(false, Act::ScrollDown);
                let things = match sheet.left {
                    1 => "the one thing to decide".to_owned(),
                    n => format!("the {n} things to decide, one key on each"),
                };
                return (down.map(|key| step(&key, things))).into_iter().collect();
            }
            Next::SendFixes(roots) if roots.len() == 1 => {
                format!("send the fix to {}", self.whom())
            }
            Next::SendFixes(roots) => {
                format!("send the {} fixes to {}", roots.len(), self.whom())
            }
            Next::PostReview => {
                let asked = |of: &&Decision| matches!(of.state, Decided::Asked(_));
                match sheet.decisions.iter().filter(asked).count() {
                    0 if sheet.headline == Headline::Ready => "approve the review".to_owned(),
                    0 => "post your review".to_owned(),
                    n => format!("post your {}", plural(n, "question")),
                }
            }
            Next::Commit => "open a terminal here to commit it".to_owned(),
            Next::Nothing => return Vec::new(),
        };
        vec![step("enter", says)]
    }

    /// Who a fix goes to.
    fn whom(&self) -> String {
        let session = self.hands_to();
        session.unwrap_or_else(|| "your agent".to_owned())
    }

    /// `enter` once nothing's left to decide: does what's next.
    pub(super) fn next_step(&mut self) -> Option<Action> {
        let sheet = self.overview.as_ref()?.sheet.as_ref()?;
        let next = sheet.next.clone();
        if next != Next::Decide && self.pieces_left().is_some_and(|left| left > 0) {
            self.back_to_pieces();
            return None;
        }
        match next {
            Next::Decide | Next::Nothing => None,
            Next::SendFixes(roots) => {
                self.send_fixes(roots);
                None
            }
            Next::PostReview => {
                let approves = sheet.headline == Headline::Ready;
                let action = self.open_post();
                if let Some(dialog) = self.posting.as_mut().filter(|_| approves) {
                    dialog.approve();
                }
                action
            }
            Next::Commit => Some(Action::OpenTerminal),
        }
    }

    /// Hands the threads of fixes with these first comments over, once a
    /// frame is out: to the session that listens, else the user's agent.
    fn send_fixes(&mut self, roots: Vec<String>) {
        if let Some(why) = self.cant_fix() {
            self.message(why);
            return;
        }
        if let Some(root) = roots.first() {
            self.fix(root);
        }
        if let Some(handoff) = self.handoff.as_mut().filter(|_| roots.len() > 1) {
            handoff.what = Handed::Threads(roots);
        }
    }

    /// `S` on the page: hands every fix that waits over now, as `enter`
    /// does once nothing is left to decide.
    pub(super) fn send_fixes_now(&mut self) {
        self.dirty = true;
        let Some(overview) = self.overview.as_ref().filter(|o| o.shown) else {
            self.message("that's on the overview");
            return;
        };
        if overview.lists_pieces() {
            self.message("that's on a piece's page: enter opens the one selected");
            return;
        }
        let roots = (overview.sheet.as_ref()).map_or_else(Vec::new, |sheet| sheet.to_send.clone());
        if roots.is_empty() {
            self.message("no fix waits to be sent");
            return;
        }
        self.send_fixes(roots);
    }

    /// The threads of `reached` reached whom it says: the decisions they fix
    /// say so, and that's kept, whether the page shows or not.
    pub(crate) fn fixes_reached(&mut self, reached: &Reached) {
        let Some(comments) = &self.comments else {
            return;
        };
        // What's kept names a thread by the id its first comment had then.
        let names = |root: &str| {
            (comments.now_at(root)).is_some_and(|now| reached.roots.iter().any(|of| of == now))
        };
        let sent = Sent {
            to: reached.to.clone(),
            at: dffy_core::git::local_now(),
        };
        let keep = self.grouping.sent(names, &sent);
        self.keep_decision(keep);
        if self.overview.is_some() {
            self.sync_deciding();
        }
    }

    /// A key that's the page's own.
    pub(super) fn decide(&mut self, action: Act) {
        self.dirty = true;
        let Some(overview) = self.overview.as_mut().filter(|o| o.shown) else {
            self.message("that's on the overview");
            return;
        };
        let listing = overview.lists_pieces();
        let page = overview.page();
        match action {
            Act::ShowDetails => return page.turn(!page.decides()),
            Act::ScrollProofDown => return page.scroll_proof(SCROLL),
            Act::ScrollProofUp => return page.scroll_proof(-SCROLL),
            _ => {}
        }
        if listing && page.decides() {
            self.message("that's on a piece's page: enter opens the one selected");
            return;
        }
        if page.decides() && page.decision().is_some() && !page.is_as_drawn() {
            self.message("that changed just now: look at it again");
            return;
        }
        let id = page.decision().filter(|_| page.decides());
        let id = id.map(|decision| decision.id.clone());
        let sheet = overview.sheet.as_ref();
        let decision = sheet.zip(id).and_then(|(sheet, id)| {
            let mut decisions = sheet.decisions.iter();
            decisions.find(|of| of.id == id).cloned()
        });
        let Some(decision) = decision else {
            let back = self.key_for(false, Act::ScrollDown);
            let details = !self.overview.as_mut().is_some_and(|o| o.page().decides());
            let tab = (self.keys.overview_chords(Act::ShowDetails).next()).map(Chord::name);
            let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
            let none = match sheet {
                Some(sheet) if sheet.left > 0 => None,
                Some(sheet) if is_read(sheet) => Some("nothing is left to decide"),
                _ => Some("there's nothing to decide before an agent reads it"),
            };
            return match (details, tab, back) {
                (true, Some(key), _) => {
                    self.message(format!("{key} goes back to what there's to decide"));
                }
                (false, ..) if none.is_some() => self.message(none.unwrap_or_default()),
                (false, _, Some(key)) => {
                    self.message(format!("{key} goes to the first thing to decide"));
                }
                _ => {}
            };
        };
        match (action, &decision.state) {
            (Act::UndoDecision, Decided::Open) => self.message("it isn't decided yet"),
            (Act::AcceptDecision | Act::UndoDecision, Decided::Accepted) => {
                self.accept(&decision);
            }
            (Act::FixWithAgent | Act::UndoDecision, Decided::Fixing(_, Some(sent))) => {
                let to = escape(sent.to.as_bytes());
                self.message(format!("it was sent to {to} already"));
            }
            (Act::FixWithAgent | Act::UndoDecision, Decided::Fixing(root, None))
            | (Act::AskAuthor | Act::UndoDecision, Decided::Asked(root)) => {
                let root = root.clone();
                self.take_back(&root);
            }
            (Act::AcceptDecision, _) => {
                self.accept(&decision);
                self.next_open();
            }
            (Act::FixWithAgent, _) => match self.cant_fix() {
                Some(why) => self.message(why),
                // The agent says no more of what to do than the decision does.
                None => self.write_decision(Made::Fix, ""),
            },
            (Act::AskAuthor, _) => match self.cant_ask() {
                Some(why) => self.message(why),
                None => self.write_decision(Made::Ask, &decision.asks()),
            },
            _ => {}
        }
        // For the next key, which may come before a frame does.
        self.sync_deciding();
    }

    /// Opens the box under the decision selected, holding `text`.
    fn write_decision(&mut self, made: Made, text: &str) {
        if let Some(overview) = &mut self.overview {
            overview.page().write(made, text);
        }
        self.message = None;
    }

    /// Whether the box of a decision has the keys.
    pub(super) fn writes_decision(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| o.writes())
    }

    /// Input while the box of a decision is open: every key edits it but
    /// `enter`, which makes the thread, `esc`, which decides nothing, and
    /// `ctrl+c`, which quits without it.
    pub(super) fn decision_input(&mut self, input: Input) -> Option<Action> {
        let page = self.overview.as_mut()?.page();
        match input {
            Input::Key(Key::Enter, Mods::NONE) => self.decision_written(),
            Input::Key(Key::Esc, _) => {
                page.stop_writing();
                self.message("nothing decided");
            }
            Input::Key(Key::Char('c'), mods) if mods.contains(Mods::CTRL) => {
                page.stop_writing();
                return Some(Action::Quit);
            }
            Input::Key(key, mods) => {
                (page.writing()?.text).key(key, mods);
                self.message = None;
            }
            Input::Paste(text) => {
                page.writing()?.text.paste(&text);
                self.message = None;
            }
            _ => {}
        }
        None
    }

    /// `enter` in the box: the decision becomes a thread, the user's words
    /// first. Empty, one that only the user can say what to do of stays
    /// open, and so does a question.
    fn decision_written(&mut self) {
        let made = self
            .overview
            .as_mut()
            .and_then(|o| Some(o.page().writing()?.made));
        // What's checked out may have changed as the user wrote.
        let cant = match made {
            Some(Made::Fix) => self.cant_fix(),
            Some(Made::Ask) => self.cant_ask(),
            None => return,
        };
        if let Some(why) = cant {
            self.message(why);
            return;
        }
        let Some(overview) = &mut self.overview else {
            return;
        };
        if !overview.page().is_as_drawn() {
            self.message("that changed just now: look at it again");
            return;
        }
        let Some(Writing { id, made, text }) = overview.page().stop_writing() else {
            return;
        };
        let sheet = overview.sheet.as_ref();
        let decision = sheet.and_then(|sheet| sheet.decisions.iter().find(|of| of.id == id));
        let Some(decision) = decision.cloned() else {
            self.message("it isn't there to decide any more; nothing decided");
            return;
        };
        let empty = match made {
            _ if !text.text().trim().is_empty() => None,
            Made::Fix if decision.needs == Needs::You => {
                Some("only you can say what to do of this one: write it, or esc to leave it")
            }
            Made::Fix => None,
            Made::Ask => Some("nothing to ask: write the question, or esc to leave it"),
        };
        if let Some(why) = empty {
            overview.page().write(made, text.text());
            self.message(why);
            return;
        }
        self.raise(&decision, made, text.text());
        // For the next key, which may come before a frame does.
        self.sync_deciding();
    }

    fn next_open(&mut self) {
        // The page has what's decided as it was: what follows that's open.
        if let Some(overview) = &mut self.overview {
            overview.page().next_open();
        }
    }

    fn accept(&mut self, decision: &Decision) {
        let keep = self.grouping.accept(decision);
        self.keep_decision(keep);
    }

    /// Has a thread started for `decision`, to fix it or to ask about it,
    /// with what the user wrote.
    fn raise(&mut self, decision: &Decision, made: Made, wrote: &str) {
        let comments = self.comments.as_ref();
        let keep = match made {
            Made::Fix => self.grouping.fix(decision, wrote, comments),
            Made::Ask => self.grouping.ask_author(decision, wrote, comments),
        };
        match keep {
            Ok(keep) => {
                if let Some(overview) = &mut self.overview {
                    overview.deciding.push((decision.id.clone(), made));
                }
                self.next_open();
                self.keep_decision(keep);
            }
            Err(why) => self.message(why),
        }
    }

    /// Takes back the thread that a decision became, unless it's posted or
    /// someone answered in it.
    fn take_back(&mut self, root: &str) {
        let Some(comments) = &self.comments else {
            return;
        };
        let thread = comments.thread(root);
        match thread.len() {
            0 => self.message("it's being started"),
            1 if thread[0].reference.is_none() => {
                let op = Op::Rm(Target::Id(root.to_owned()));
                self.write_comments(vec![op], "taken back").ok();
            }
            1 => self.message("it's posted already: answer it in its thread"),
            _ => self.message("it was answered: resolve it in its thread"),
        }
    }

    fn keep_decision(&mut self, keep: Option<Deciding>) {
        if let Some(keep) = keep {
            let diff = Box::new(self.diff_shown());
            self.errands.push(Errand::Decide(keep, diff));
        }
        self.dirty = true;
    }

    /// What the user did about a decision was kept, or couldn't be.
    pub(super) fn decided(&mut self, done: Result<decisions::Done, String>) {
        let then = self.grouping.decided(done, self.comments.as_mut());
        // Kept in order, the one that's done first.
        if let Some(overview) = &mut self.overview
            && then.next.is_none()
        {
            overview.deciding.clear();
        }
        self.review_effects(then.effects);
        self.keep_decision(then.next);
    }

    /// What the user decided that may not be kept yet, for a viewer that
    /// ends, and the diff it's of.
    pub(crate) fn unkept_decisions(&mut self) -> (Vec<Deciding>, Diff) {
        (self.grouping.take_deciding(), self.diff_shown())
    }

    /// The review whose checks on its host the page shows, if any.
    pub(crate) fn watched_checks(&mut self) -> Option<&str> {
        let shown = self.overview_shown();
        self.reviewing.watch_checks(shown);
        self.reviewing.checks_watched()
    }

    /// What every check says: the user's own, and a code host's.
    fn all_checks(&self) -> Vec<Check> {
        let mut out = (self.checks.as_ref()).map_or_else(Vec::new, Check::all);
        if let Some(host) = self.reviewing.host_says() {
            out.extend(Check::of_host(&host));
        }
        out
    }
}

/// How many rows a key scrolls a decision's code by.
const SCROLL: isize = 3;

/// Whether an agent read the change and said what there's to decide.
fn is_read(sheet: &Sheet) -> bool {
    // Checks that fail are the headline either way.
    sheet.headline != Headline::NotRead && sheet.by.is_some()
}

/// Whose words they are, how old, and what of them doesn't show.
fn summed_by(by: &By, hidden: &[String]) -> Vec<(String, Role)> {
    let mut who = escape(by.agent.as_bytes());
    if let Some(mark) = &by.mark {
        who = format!("{who}, {}", escape(mark.as_bytes()));
    }
    let mut out = vec![who, escape(text::age(&by.at, text::now()).as_bytes())];
    out.extend(by.took.as_ref().map(took_words));
    if !hidden.is_empty() {
        let hidden = escape(hidden.join(", ").as_bytes());
        out.push(format!("not shown: {hidden}"));
    }
    out.into_iter().map(|words| (words, Role::Dim)).collect()
}

/// What's said under a piece in the list: `2 new powers · 41 untested ·
/// a read: about 1m · $2`.
fn piece_under(made: &pieces::Made) -> String {
    let some = |n: usize, one: &str, many: &str| {
        let what = if n == 1 { one } else { many };
        format!("{} {what}", thousands(n))
    };
    let mut out: Vec<String> = (made.strongest.iter())
        .map(|&(strong, n)| match strong {
            Strong::Powers => some(n, "new power", "new powers"),
            Strong::TestsRemoved => some(n, "test removed", "tests removed"),
            Strong::Contract => format!("contract {}", thousands(n)),
            Strong::Untested => format!("{} untested", thousands(n)),
            Strong::Dropped => some(n, "table dropped", "tables dropped"),
        })
        .collect();
    out.extend(
        made.takes
            .as_ref()
            .map(|takes| format!("a read: {}", about(takes))),
    );
    out.join(" · ")
}

/// `about 1m · $2`.
pub(super) fn about(takes: &Takes) -> String {
    let minutes = (takes.time.as_secs() + 30) / 60;
    let time = match minutes {
        0 => "under 1m".to_owned(),
        m if m < 60 => format!("{m}m"),
        m => format!("{}h {}m", m / 60, m % 60),
    };
    let cost = takes.cost.as_ref().map(|cost| match cost.millionths {
        m if m >= 1_000_000 => {
            let least = if cost.whole { "" } else { "at least " };
            format!("{least}${}", (m + 500_000) / 1_000_000)
        }
        _ => dollars(cost),
    });
    match cost {
        Some(cost) => format!("about {time} · {cost}"),
        None => format!("about {time}"),
    }
}

/// `took 2m 10s · 3 agents · 61 turns · $0.84 · first decision after 38s`,
/// with the tokens where the cost isn't known.
fn took_words(took: &Took) -> String {
    let mut out = vec![
        format!("took {}", text_of(took.time)),
        plural(took.agents, "agent"),
    ];
    out.extend(took.turns.map(|turns| plural(turns, "turn")));
    let tokens = (took.tokens).map(|tokens| format!("{} tokens", thousands(tokens)));
    out.extend(took.cost.as_ref().map(dollars).or(tokens));
    let first = took.first.map(text_of);
    out.extend(first.map(|first| format!("first decision after {first}")));
    out.join(" · ")
}

/// `last time: 2m 10s, $0.84`.
pub(super) fn last_time(took: &Took) -> String {
    let cost = took.cost.as_ref().map(dollars);
    let cost = cost.map_or(String::new(), |cost| format!(", {cost}"));
    format!("last time: {}{cost}", text_of(took.time))
}

/// `$0.84`, or `at least $0.84`.
pub(super) fn dollars(cost: &Cost) -> String {
    let least = if cost.whole { "" } else { "at least " };
    match (cost.millionths + 5_000) / 10_000 {
        0 if cost.millionths > 0 => format!("{least}under $0.01"),
        cents => format!("{least}${}.{:02}", cents / 100, cents % 100),
    }
}

/// `took` in a word: `4s`, `2m 5s`.
fn text_of(took: Duration) -> String {
    match took.as_secs() {
        s if s < 60 => format!("{s}s"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}
