//! What the overview's page has one decide, what it has one decide that by,
//! and the keys for it: the decisions, what the review's CI says, what the
//! user asked for and the places they looked at. What takes a file or a
//! process is the loop's to do ([`Errand`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dffy_core::git::{Repo, Revisions, Snapshot};

use super::overview::FirstAsked;
use super::{Action, App, Handed, Reached};
use crate::asked::Asked;
use crate::copy::ChangeCopy;
use crate::keys::{Action as Act, Chord};
use crate::plugin::agent;
use crate::render::{escape, thousands};
use crate::review::groups::State;
use crate::review::groups::decisions::{
    self, Agreement, Around, By, Check, Deciding, Decision, Headline, Needs, Next, Sent, Sheet,
    State as Decided, Wrote as Written,
};
use crate::review::groups::looked::{Looked, Marking};
use crate::review::groups::pieces::{self, Strong};
use crate::review::groups::request::Diff;
use crate::review::groups::summary::MAX_ASKED;
use crate::review::groups::took::{Cost, Takes, Took};
use crate::review::model::{Comments, text};
use crate::review::session::{Effect, Standing, plural};
use crate::review::{Change, Comment, Op, Purpose, Target};
use crate::state;
use crate::term::{Input, Key, Mods};
use crate::theme::Role;
use crate::tui::overview::page::board::{
    self as said, Chip, Edits, Listed, Made, Ran, Said, Step, Writing,
};
use crate::tui::overview::proof::Place;
use crate::tui::overview::{self, Summed};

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
    /// What the headline says of code the review has newer commits than.
    out_of_date: Option<String>,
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
    /// Work out where HEAD's commit is from the review's head, these two,
    /// on another thread, for [`App::related`]: [`relation`].
    Relate([String; 2]),
    /// Count the commits after the review's head shown to its newer head on
    /// its host, these two, on another thread, for [`App::newer_counted`]:
    /// [`new_commits`].
    Count([String; 2]),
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

/// What a key of the page does to the decision selected, as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Accept,
    /// Takes back what was decided of it.
    Undo,
    /// Removes the user's comment on it.
    RemoveComment,
    /// Removes the last of the user's follow-ups to its fix that wait to
    /// be handed over.
    RemoveFollowUp,
    /// A box for what the user's agent is to fix.
    Fix,
    /// What the user wrote on it becomes its fix.
    MakeFix,
    /// The user's words in its fix, which isn't handed over yet, change.
    EditFix,
    /// More of the user's in its fix, which was handed over.
    FollowUp,
    Suggest,
    /// A box for a question to the review's author.
    Ask,
    /// The user's draft to the author, not posted yet, changes.
    EditDraft,
    /// A reply of the user's under what they posted to the author.
    Reply,
    Comment,
    EditComment,
    /// A box for a question to the user's agent.
    Question,
}

/// What `does` does to `decision`, in full and in a word or two, for its
/// key's chip.
fn chip_words(does: Does, decision: &Decision) -> (&'static str, &'static str) {
    let kind = decision.yours.as_ref().map(|yours| yours.kind);
    match does {
        Does::Accept => ("accept", "accept"),
        Does::Undo => ("undo", "undo"),
        Does::RemoveComment => ("remove your comment", "remove"),
        Does::RemoveFollowUp => ("remove your follow-up", "remove"),
        Does::Fix if decision.needs == Needs::You => ("say what to change", "change"),
        Does::Fix => ("fix it", "fix"),
        Does::MakeFix if kind == Some(Written::Ask) => {
            ("make your question the fix", "question as fix")
        }
        Does::MakeFix => ("make your comment the fix", "comment as fix"),
        Does::EditFix => ("edit your fix", "edit fix"),
        Does::FollowUp => ("add a follow-up", "follow up"),
        Does::Suggest => ("suggest a fix", "suggest"),
        Does::Ask => ("ask the author", "author"),
        Does::EditDraft if kind == Some(Written::Suggest) => ("edit your suggestion", "edit"),
        Does::EditDraft => ("edit your question", "edit"),
        Does::Reply => ("reply to the author", "reply"),
        Does::Comment => ("comment", "comment"),
        Does::EditComment => ("edit your comment", "edit"),
        Does::Question => ("ask your agent", "ask"),
    }
}

/// Where HEAD's commit is from the head of the review shown, when it isn't
/// that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relation {
    /// The review's head has HEAD's commit before it.
    Behind,
    /// HEAD's commit has the review's head before it.
    Ahead,
    /// Neither has the other.
    Elsewhere,
}

/// Where commit `head` of `repo` is from commit `review`, both full ids;
/// `None` when that can't be told. It reads history, so it's work for
/// another thread than one that draws.
pub(crate) fn relation(repo: &Repo, [head, review]: &[String; 2]) -> Option<Relation> {
    let id = |hex: &String| dffy_core::git::ObjectId::from_hex(hex.as_bytes()).ok();
    let (head, review) = (id(head)?, id(review)?);
    if repo.is_ancestor(head, review).ok()? {
        Some(Relation::Behind)
    } else if repo.is_ancestor(review, head).ok()? {
        Some(Relation::Ahead)
    } else {
        Some(Relation::Elsewhere)
    }
}

/// How many commits `new` has after `old`, in the repository at `root`;
/// `None` when git can't tell, as of a commit not fetched yet. It runs git,
/// so it's work for another thread than one that draws.
pub(crate) fn new_commits(root: &Path, [old, new]: &[String; 2]) -> Option<usize> {
    let out = std::process::Command::new("git")
        .args(["rev-list", "--count", &format!("{old}..{new}")])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    String::from_utf8(out.stdout).ok()?.trim().parse().ok()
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
        if self.overview_shown()
            && let Some(diff) = self.asking_of()
        {
            self.errands.push(Errand::Asked { diff, wrote: None });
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

    /// When the page says again how long what runs has been running.
    pub(super) fn ticking_deadline(&self) -> Option<Instant> {
        let overview = self.overview.as_ref().filter(|_| self.ticking())?;
        Some(overview.drawn() + WHILE_RUNNING)
    }

    /// Whether the page says how long something has been running.
    pub(super) fn ticking(&self) -> bool {
        self.overview_shown() && self.summing_up()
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
            let state = match made {
                Made::Fix => Decided::Fixing(String::new(), None),
                Made::Ask | Made::Suggest => Decided::Asked(String::new()),
                // Neither decides it.
                Made::Note | Made::Question => continue,
            };
            let mut open = sheet.decisions.iter_mut();
            let is = |of: &&mut Decision| of.id == *id && of.state == Decided::Open;
            if let Some(decision) = open.find(is) {
                decision.state = state;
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
        let headline = self.headline(&sheet);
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
            withdrawn: (sheet.withdrawn.iter())
                .map(|(stake, says)| title(stake, says))
                .collect(),
            read: is_read(&sheet) && !self.summing_up(),
            reading: self.several_read(),
            // As they read, what's from before says nothing of it.
            unread: sheet
                .read
                .filter(|_| !self.summing_up() || self.several_read() && sheet.partial)
                .map(|_| Arc::clone(&sheet.unread)),
            raised_none: if self.raised_nothing(&sheet) {
                raised_none(&sheet)
            } else {
                Vec::new()
            },
            checks: self.checks_ran(),
            works: self.how_to_know_it_works(),
            decisions: sheet.decisions.iter().map(|of| self.decision(of)).collect(),
            // Nothing is to be done of these.
            gone: (sheet.gone.iter())
                .map(|of| said::Decision {
                    keys: Vec::new(),
                    asks: None,
                    ..self.decision(of)
                })
                .collect(),
            why: match &sheet.headline {
                Headline::YourCall(why) if done => {
                    let why = escape(why.as_bytes());
                    Some(format!("dffy can't say that it's ready: {why}."))
                }
                _ => None,
            },
            next: if done || sheet.left > 0 {
                self.next_says(&sheet).into_iter().collect()
            } else {
                Vec::new()
            },
            done,
            deeper: (self.keys.overview_chords(Act::Open))
                .min_by_key(|chord| (chord.key == Key::Enter) == next)
                .map(Chord::name),
            whole: self.page_key(Act::ShowMap),
            moves: (self.page_key(Act::NextProof), self.page_key(Act::PrevProof)),
            scrolls: (self.page_key(Act::ScrollProofDown))
                .zip(self.page_key(Act::ScrollProofUp))
                .map(|(down, up)| format!("{down} and {up}")),
            // The page's own, which no key table rebinds.
            back: Some("esc".to_owned()),
        };
        (sheet, said)
    }

    /// The fixes on the overview's decisions that wait to be handed over,
    /// for the status bar: `2 fixes · S sends`; `None` with none.
    pub(super) fn fixes_waiting(&self) -> Option<String> {
        let sheet = self.overview.as_ref()?.sheet.as_ref()?;
        let fixes = match sheet.to_send.len() {
            0 => return None,
            1 => "1 fix".to_owned(),
            n => format!("{n} fixes"),
        };
        Some(match self.page_key(Act::SendFixes) {
            Some(key) => format!("{fixes} · {key} sends"),
            None => fixes,
        })
    }

    /// The page's first key for `action`, by name.
    fn page_key(&self, action: Act) -> Option<String> {
        self.keys.overview_chords(action).next().map(Chord::name)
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
            out_of_date: self.out_of_date(),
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
        let headline = self.pieces_headline(&sum, all_ready, (n, all));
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
    ) -> said::Headline {
        let headline = |word: &str, role: Role, says: String| said::Headline {
            word: word.to_owned(),
            loud: Some(role),
            says,
            notes: self.checks_note().into_iter().collect(),
            key: None,
        };
        if let Some(says) = self.out_of_date() {
            headline("OUT OF DATE", Role::Warn, says)
        } else if sum.failing > 0 {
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
            let notes = (sheet.merged_words().into_iter())
                .chain(sheet.withdrawn_words())
                .chain(sheet.notes.iter().cloned());
            out.extend(notes.map(|note| (escape(note.as_bytes()), Role::Warn)));
        }
        out
    }

    fn headline(&self, sheet: &Sheet) -> said::Headline {
        let none_left = || {
            let next = self.next_says(sheet).into_iter().next();
            let next = next.map_or(String::new(), |step| format!(": {}", step.says));
            format!("Nothing left to decide{next}")
        };
        let (mut key, mut notes) = (None, self.headline_notes(sheet));
        let (word, loud, says) = match &sheet.headline {
            _ if self.summing_up() => ("READING", Some(Role::Hint), self.reading_says(sheet)),
            _ if let Some(says) = self.out_of_date() => ("OUT OF DATE", Some(Role::Warn), says),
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
        let stops = self.stops_it().map(|stops| (stops, Role::Hint));
        std::iter::once((quiet, Role::Warn)).chain(stops).collect()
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

    /// What's said beside the headline: whose words it all is, what the CI
    /// says, and how much was read.
    fn headline_notes(&self, sheet: &Sheet) -> Vec<(String, Role)> {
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
        out.extend((self.checks_note()).map(|(words, role)| (format!("{words}{whole}"), role)));
        if overview.is_some_and(|overview| !overview.is_settled()) {
            out.push(("checking what changed…".to_owned(), Role::Dim));
        } else if let Some(files) = sheet.since.filter(|&files| files > 0) {
            let words = format!("{} changed since", plural(files, "file"));
            out.push((words, Role::Warn));
        }
        // Of a read that raised nothing, the list says that, under it.
        if !self.raised_nothing(sheet) {
            out.extend(read_notes(sheet));
        }
        out
    }

    /// Whether an agent read the change, to the end, and raised nothing.
    fn raised_nothing(&self, sheet: &Sheet) -> bool {
        sheet.said && !self.summing_up() && sheet.decisions.is_empty() && sheet.gone.is_empty()
    }

    /// What the review's CI says, when its host says anything.
    fn checks_note(&self) -> Option<(String, Role)> {
        let host = (self.reviewing.host_says()).filter(|host| host.standing != Standing::None)?;
        let words = escape(host.words.as_bytes());
        let (sign, role) = match host.standing {
            Standing::Passed => ("✓ ", Role::Ok),
            Standing::Failed => ("✗ ", Role::Error),
            Standing::Running | Standing::Asking => ("", Role::Dim),
            _ => ("", Role::Warn),
        };
        Some((format!("CI {sign}{words}"), role))
    }

    /// What the review's CI says, as a fact. On a piece's page it says that
    /// it's of the whole change.
    fn checks_ran(&self) -> Vec<Ran> {
        let whole = if self.shows_piece() {
            " · of the whole change"
        } else {
            ""
        };
        let ran = self.checks_note().map(|(says, role)| Ran {
            what: "CI",
            says: format!("{}{whole}", says.trim_start_matches("CI ")),
            role,
        });
        ran.into_iter().collect()
    }

    /// That nothing tells whether the change works, with no CI on a host.
    fn how_to_know_it_works(&self) -> Option<String> {
        let host = (self.reviewing.host_says()).filter(|host| host.standing != Standing::None);
        host.is_none().then(|| "no CI ran on this".to_owned())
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
            let why = format!("no agent can: {}", agent::missing());
            return Some((None, if looked { why } else { String::new() }));
        }
        let key = self.read_key()?;
        let agent = escape(self.agent_name().as_bytes());
        Some((Some(key), format!("has {agent} read it")))
    }

    /// What the user wrote on `decision`, each under whose words to whom it
    /// is: `your question to the author`.
    fn yours_said(&self, decision: &Decision) -> Vec<(String, String)> {
        let agent = (self.asking.default_agent()).map(|agent| escape(agent.as_bytes()));
        let all = decision.yours.iter().chain(&decision.to_agent);
        all.filter(|yours| !yours.text.trim().is_empty())
            .map(|yours| {
                let label = match (yours.kind, &decision.state) {
                    (Written::Comment, _) => "your comment".to_owned(),
                    (Written::Fix, Decided::Fixing(_, Some(sent))) => {
                        format!("your fix for {}", escape(sent.to.as_bytes()))
                    }
                    (Written::Fix, _) if !yours.waiting.is_empty() => {
                        format!("your follow-up for {}", self.whom())
                    }
                    (Written::Fix, _) => format!("your fix for {}", self.whom()),
                    (Written::Ask, _) => "your question to the author".to_owned(),
                    (Written::Suggest, _) => "your suggestion to the author".to_owned(),
                    (Written::Question, _) => match &agent {
                        Some(agent) => format!("your question to {agent}"),
                        None => "your question to your agent".to_owned(),
                    },
                };
                (label, text(&yours.text))
            })
            .collect()
    }

    /// `decision` as the page has it.
    fn decision(&self, decision: &Decision) -> said::Decision {
        let stake = stake_of(&decision.stake);
        let yours = decision.yours.as_ref();
        let suggested = yours.is_some_and(|yours| yours.kind == Written::Suggest);
        let posted = yours.is_some_and(|yours| yours.posted);
        let waits = yours.is_some_and(|yours| !yours.waiting.is_empty());
        let made = match &decision.state {
            Decided::Open => None,
            Decided::Accepted => Some(("✓", Role::Ok, "accepted".to_owned())),
            Decided::Fixing(_, None) if waits => {
                Some(("●", Role::Hint, "sent · a follow-up to send".to_owned()))
            }
            Decided::Fixing(_, None) => Some(("●", Role::Hint, "to be fixed".to_owned())),
            Decided::Fixing(_, Some(Sent { to, at })) => {
                let to = escape(to.as_bytes());
                // The hour and minute of RFC 3339's time.
                let at = at.get(11..16).unwrap_or_default();
                Some(("●", Role::Hint, format!("sent to {to} · {at}")))
            }
            Decided::Asked(_) if suggested => {
                Some(("●", Role::Hint, "suggested a fix to the author".to_owned()))
            }
            Decided::Asked(_) => Some(("●", Role::Hint, "asked the author".to_owned())),
        };
        let after = match &decision.state {
            Decided::Fixing(_, None) => {
                let key = self.keys.overview_chords(Act::SendFixes).next();
                let goes = format!("goes to {} once you're done here", self.whom());
                let sends = key.map(|key| format!("{} sends it now", key.name()));
                std::iter::once(goes).chain(sends).collect()
            }
            Decided::Asked(_) if posted => vec!["posted".to_owned()],
            Decided::Asked(_) => vec!["draft, not posted yet".to_owned()],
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
        let mut reads = match &decision.reads {
            Agreement::Unknown => Vec::new(),
            Agreement::Both => vec![("raised by both reads".to_owned(), Role::Dim)],
            Agreement::One => vec![("raised by one read".to_owned(), Role::Warn)],
            Agreement::Disagree(other) => vec![
                ("the reads disagree".to_owned(), Role::Warn),
                (format!("one says: {}", text(&decision.says)), Role::Plain),
                (format!("the other: {}", text(other)), Role::Plain),
            ],
        };
        if decision.undo == Some(false) {
            match reads.first_mut() {
                Some((first, _)) => first.push_str(" · can't be undone"),
                None => reads.push(("can't be undone".to_owned(), Role::Warn)),
            }
        }
        said::Decision {
            id: decision.id.clone(),
            stake,
            says: text(&decision.says),
            yours: self.yours_said(decision),
            note: note.map(text),
            wrong: decision.wrong.as_deref().map(text),
            doubt: (!doubts.is_empty()).then(|| doubts.join(" ")),
            reads,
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
            merged: (decision.merged.iter())
                .map(|(stake, says)| title(stake, says))
                .collect(),
        }
    }

    /// The keys for `decision`, what it needs most first, and what each
    /// does: each of the page's keys that acts on it as it stands, as
    /// [`App::does`] says, and none that doesn't. Where the user's own
    /// review isn't checked out, `f` says that in words instead.
    fn decision_keys(&self, decision: &Decision) -> Vec<Chip> {
        let comments =
            (decision.yours.as_ref()).is_some_and(|yours| yours.kind == Written::Comment);
        let order: &[Act] = match (&decision.state, decision.needs) {
            (Decided::Open, Needs::You) if !comments => &[
                Act::AcceptDecision,
                Act::FixWithAgent,
                Act::CommentDecision,
                Act::AskAboutDecision,
                Act::SuggestFix,
            ],
            (Decided::Open, _) => &[
                Act::FixWithAgent,
                Act::AcceptDecision,
                Act::EditDraft,
                Act::CommentDecision,
                Act::UndoDecision,
                Act::AskAboutDecision,
                Act::SuggestFix,
            ],
            _ => &[
                Act::EditDraft,
                Act::FixWithAgent,
                Act::CommentDecision,
                Act::UndoDecision,
            ],
        };
        let mut out = Vec::new();
        for &action in order {
            let Some(key) = self.page_key(action) else {
                continue;
            };
            let (does, short, works) = match self.does(decision, action) {
                Ok(does) => {
                    let (full, short) = chip_words(does, decision);
                    (full.to_owned(), short.to_owned(), true)
                }
                // Why, in full where the keys are short too: it has no
                // shorter words.
                Err(_) if action == Act::FixWithAgent => match self.fix_needs() {
                    Some(why) => (why.clone(), why, false),
                    None => continue,
                },
                Err(_) => continue,
            };
            out.push(Chip {
                key,
                does,
                short,
                works,
            });
        }
        out
    }

    /// What `action`, a key of the page, does to `decision` as it stands,
    /// or why it does nothing there, which may be nothing to say. The keys
    /// in its pane are those that act ([`App::decision_keys`]), and pressing
    /// one does this ([`App::decide`]), so the two can't disagree.
    fn does(&self, decision: &Decision, action: Act) -> Result<Does, String> {
        let yours = decision.yours.as_ref();
        let wrote = |kind: Written| yours.is_some_and(|yours| yours.kind == kind);
        let undo = self.page_key(Act::UndoDecision);
        let decided = |what: &str, root: &str| match self.taking_back(root) {
            Ok(()) => match &undo {
                Some(key) => format!("{what}: {key} takes that back"),
                None => what.to_owned(),
            },
            Err(why) => why,
        };
        let edit = self.page_key(Act::EditDraft);
        let edits = |what: &str, it: &str| match &edit {
            Some(key) => format!("{what}: {key} edits {it}"),
            None => what.to_owned(),
        };
        match &decision.state {
            // What it was made is being kept, and its thread has no id yet.
            Decided::Fixing(root, _) | Decided::Asked(root) if root.is_empty() => {
                Err("its thread is being started".to_owned())
            }
            Decided::Open => match action {
                Act::AcceptDecision => Ok(Does::Accept),
                Act::FixWithAgent => match self.cant_fix() {
                    Some(why) => Err(why),
                    None if wrote(Written::Comment) => Ok(Does::MakeFix),
                    None => Ok(Does::Fix),
                },
                Act::CommentDecision if self.cant_ask().is_none() => Ok(Does::Ask),
                Act::CommentDecision => self.cant_note().map_or(Ok(Does::Comment), Err),
                Act::EditDraft if wrote(Written::Comment) => Ok(Does::EditComment),
                Act::AskAboutDecision => self.cant_question().map_or(Ok(Does::Question), Err),
                Act::SuggestFix => self.cant_suggest().map_or(Ok(Does::Suggest), Err),
                // Kept local, it hasn't left the machine.
                Act::UndoDecision if wrote(Written::Comment) => Ok(Does::RemoveComment),
                Act::UndoDecision => Err("it isn't decided yet".to_owned()),
                _ => Err(String::new()),
            },
            Decided::Accepted => match action {
                Act::UndoDecision => Ok(Does::Undo),
                Act::EditDraft => Err(String::new()),
                _ => Err(match &undo {
                    Some(key) => format!("it's accepted: {key} takes that back"),
                    None => "it's accepted".to_owned(),
                }),
            },
            // What was handed over stays: only the follow-ups since are
            // yours to change.
            Decided::Fixing(_, None) if yours.is_some_and(|yours| !yours.waiting.is_empty()) => {
                match action {
                    Act::EditDraft | Act::FixWithAgent if self.comments.is_none() => {
                        Err("there's no comments file".to_owned())
                    }
                    Act::EditDraft => Ok(Does::EditFix),
                    Act::FixWithAgent => Ok(Does::FollowUp),
                    Act::UndoDecision => Ok(Does::RemoveFollowUp),
                    _ => Err("it was sent: what follows waits to be sent".to_owned()),
                }
            }
            Decided::Fixing(root, None) => match action {
                Act::EditDraft if self.comments.is_some() => Ok(Does::EditFix),
                Act::FixWithAgent => Err(edits("it's to be fixed", "your words in it")),
                Act::UndoDecision => self.taking_back(root).map(|()| Does::Undo),
                _ => Err(decided("it's to be fixed", root)),
            },
            Decided::Fixing(_, Some(sent)) => match action {
                Act::FixWithAgent if self.comments.is_some() => Ok(Does::FollowUp),
                Act::EditDraft => Err(String::new()),
                _ => Err(format!(
                    "it was sent to {} already",
                    escape(sent.to.as_bytes())
                )),
            },
            Decided::Asked(root) => match action {
                Act::CommentDecision if yours.is_some_and(|yours| yours.posted) => Ok(Does::Reply),
                Act::EditDraft if yours.is_some_and(|yours| !yours.posted) => Ok(Does::EditDraft),
                Act::EditDraft => Err(String::new()),
                Act::CommentDecision if yours.is_some() => {
                    Err(edits("it's your draft, not posted yet", "it"))
                }
                Act::UndoDecision => self.taking_back(root).map(|()| Does::Undo),
                // A draft to yourself, of one made before the review was
                // known to be yours.
                Act::FixWithAgent
                    if self.reviewing.yours()
                        && wrote(Written::Ask)
                        && !yours.is_some_and(|yours| yours.posted) =>
                {
                    self.cant_fix().map_or(Ok(Does::MakeFix), Err)
                }
                _ => Err(decided("its author is asked", root)),
            },
        }
    }

    /// Does `does` to `decision`, as [`App::does`] said it does.
    fn act_on(&mut self, decision: &Decision, does: Does) {
        let yours = decision.yours.clone();
        let words = yours
            .as_ref()
            .map_or(String::new(), |yours| yours.text.clone());
        let root = match &decision.state {
            Decided::Fixing(root, _) | Decided::Asked(root) => Some(root.clone()),
            Decided::Open | Decided::Accepted => None,
        };
        let root = (yours.as_ref().map(|yours| yours.root.clone())).or(root);
        let edit = || {
            let id = yours.as_ref().and_then(|yours| yours.id.clone());
            match (id, &root) {
                (Some(id), _) => Some(Edits::Comment {
                    id,
                    was: words.clone(),
                }),
                (None, Some(root)) => Some(Edits::Reply(root.clone())),
                (None, None) => None,
            }
        };
        let saves = "enter saves your edit · esc keeps it as it was".to_owned();
        let sends = (self.page_key(Act::SendFixes))
            .map_or(String::new(), |key| format!(" · {key} sends it"));
        match does {
            Does::Accept => {
                self.accept(decision);
                self.next_open();
            }
            Does::Undo => match &decision.state {
                Decided::Accepted => self.accept(decision),
                Decided::Fixing(root, _) | Decided::Asked(root) => {
                    let what = match yours.as_ref().map(|yours| yours.kind) {
                        Some(Written::Ask) => "your question removed",
                        Some(Written::Suggest) => "your suggestion removed",
                        _ => "your fix removed",
                    };
                    self.take_back(root, what);
                }
                Decided::Open => {}
            },
            Does::RemoveComment => {
                if let Some(root) = root {
                    let op = Op::Rm(Target::Id(root));
                    self.write_comments(vec![op], "your comment removed").ok();
                }
            }
            Does::RemoveFollowUp => {
                let waiting = yours.map_or_else(Vec::new, |yours| yours.waiting);
                if let Some(last) = waiting.last() {
                    let op = Op::Rm(Target::Id(last.clone()));
                    let removed = self.write_comments(vec![op], "your follow-up removed");
                    // None waits any more: it's as it was handed over.
                    if removed.is_ok() && waiting.len() == 1 {
                        let keep = self.grouping.follow_up(decision, None);
                        self.keep_decision(keep);
                    }
                }
            }
            Does::MakeFix => self.make_fix(decision),
            Does::EditFix => {
                let edits = edit();
                let does = match &edits {
                    Some(Edits::Reply(_)) => "enter adds your words to the fix · esc cancels",
                    _ => saves.as_str(),
                };
                let does = does.to_owned();
                self.write_decision(Made::Fix, (&words, edits), does);
            }
            Does::FollowUp => {
                let edits = root.map(Edits::Reply);
                let does = format!("enter adds it to the fix as a follow-up{sends} · esc cancels");
                self.write_decision(Made::Fix, ("", edits), does);
            }
            Does::EditDraft => {
                let made = if yours
                    .as_ref()
                    .is_some_and(|yours| yours.kind == Written::Suggest)
                {
                    Made::Suggest
                } else {
                    Made::Ask
                };
                self.write_decision(made, (&words, edit()), saves);
            }
            Does::Reply => {
                let does = "enter adds a reply to what you posted · it posts with your review · esc cancels";
                let edits = root.map(Edits::Reply);
                self.write_decision(Made::Ask, ("", edits), does.to_owned());
            }
            Does::EditComment => self.write_decision(Made::Note, (&words, edit()), saves),
            Does::Fix => self.write_new(Made::Fix, ""),
            Does::Suggest => self.write_new(Made::Suggest, ""),
            Does::Ask => self.write_new(Made::Ask, &decision.asks()),
            Does::Comment => self.write_new(Made::Note, ""),
            Does::Question => self.write_new(Made::Question, ""),
        }
    }

    /// Why `f` can't fix a decision on the user's own review, in a few
    /// words for its pane, where that's that its head isn't checked out.
    fn fix_needs(&self) -> Option<String> {
        self.reviewing.yours().then_some(())?;
        self.cant_fix()?;
        let checkout =
            (self.checkout()).filter(|checkout| self.head.as_ref() != Some(&checkout.head))?;
        let label = escape(checkout.label.as_bytes());
        let of = self.head.clone().map(|head| [head, checkout.head.clone()]);
        let relation = (self.relation.as_ref())
            .and_then(|(was, relation)| relation.filter(|_| Some(was) == of.as_ref()));
        Some(match relation {
            Some(Relation::Behind) => format!("needs {label}'s head: pull first"),
            Some(Relation::Ahead) => match self.key_for(false, Act::ReviewPull) {
                Some(key) => format!("needs {label}'s head: push, or {key} updates"),
                None => format!("needs {label}'s head: push first"),
            },
            Some(Relation::Elsewhere) | None => format!("needs {label}'s head checked out"),
        })
    }

    /// The key that asks the author, if they can be.
    fn ask_key(&self) -> Option<String> {
        self.cant_ask().is_none().then_some(())?;
        let key = self.keys.overview_chords(Act::CommentDecision).next();
        key.map(Chord::name)
    }

    /// Why no note can be left on a decision's code, if it can't.
    fn cant_note(&self) -> Option<String> {
        let none = self.comments.is_none();
        none.then(|| "there's no comments file to note it in".to_owned())
    }

    /// Why the user's agent can't be asked about a decision, if it can't.
    fn cant_question(&self) -> Option<String> {
        if self.comments.is_none() {
            return Some("there's no comments file to ask in".to_owned());
        }
        (!self.agent_found).then(|| {
            let program = agent::PROGRAM;
            format!("{program} isn't on PATH, so no agent can answer (see docs/plugins.md)")
        })
    }

    /// Why nothing can be handed to an agent to fix, if it can't.
    fn cant_fix(&self) -> Option<String> {
        if self.comments.is_none() {
            return Some("there's no comments file to say what to fix in".to_owned());
        }
        if !self.agent_found && !self.listeners.any {
            return Some(format!(
                "{}, so no agent can fix it (see docs/plugins.md)",
                agent::missing()
            ));
        }
        let Some(checkout) = self.checkout() else {
            let words = "this isn't checked out, so an agent can't fix it: check it out first";
            return (!self.is_checked_out()).then(|| words.to_owned());
        };
        if self.head.as_ref() == Some(&checkout.head) {
            return None;
        }
        let label = &checkout.label;
        let of = self.head.clone().map(|head| [head, checkout.head.clone()]);
        let relation = (self.relation.as_ref())
            .and_then(|(was, relation)| relation.filter(|_| Some(was) == of.as_ref()));
        Some(match relation {
            Some(Relation::Behind) => format!("the checkout is behind {label}: pull first"),
            Some(Relation::Ahead) => {
                let update = self.key_for(false, Act::ReviewPull);
                let update = update.map_or_else(
                    || "update the review".to_owned(),
                    |key| format!("{key} updates the review"),
                );
                format!("the checkout is ahead of {label}: push, or {update}")
            }
            Some(Relation::Elsewhere) | None => {
                let how = (checkout.command.as_ref()).map(|command| format!(": {command}"));
                let how = how.unwrap_or_default();
                format!("an agent fixes what's checked out: check out {label} first{how}")
            }
        })
    }

    /// Has where HEAD is from the review's head worked out, once for each
    /// two commits, when they aren't the same.
    pub(super) fn relate_checkout(&mut self) {
        let Some(checkout) = self.checkout() else {
            return;
        };
        let Some(head) = self.head.clone().filter(|head| *head != checkout.head) else {
            return;
        };
        let of = [head, checkout.head];
        if self.relation.as_ref().is_none_or(|(was, _)| *was != of) {
            self.relation = Some((of.clone(), None));
            self.errands.push(Errand::Relate(of));
        }
    }

    /// Where HEAD's commit is from the review's head, of the two in `of`.
    pub(super) fn related(&mut self, of: &[String; 2], relation: Option<Relation>) {
        if let Some((was, now)) = &mut self.relation
            && was == of
        {
            *now = relation;
            self.dirty |= self.overview_shown();
        }
    }

    /// Has how many commits the review's newer head has after the one shown
    /// counted, once for each two heads.
    pub(super) fn count_newer(&mut self) {
        let Some(of) = self.newer_heads() else {
            return;
        };
        if self.newer.as_ref().is_none_or(|(was, _)| *was != of) {
            self.newer = Some((of.clone(), None));
            self.errands.push(Errand::Count(of));
        }
    }

    /// How many commits the second of `of` has after the first.
    pub(super) fn newer_counted(&mut self, of: &[String; 2], count: Option<usize>) {
        if let Some((was, now)) = &mut self.newer
            && was == of
        {
            *now = count;
            self.dirty |= self.overview_shown();
        }
    }

    /// The review's head shown and its newer head on its host, while the
    /// diff shown is the review's.
    fn newer_heads(&self) -> Option<[String; 2]> {
        let newer = self
            .reviewing
            .newer()
            .filter(|_| !self.reviewing.shows_plain())?;
        Some([newer.shown.to_owned(), newer.head.to_owned()])
    }

    /// That the code shown is behind the review's head on its host, with how
    /// many commits where git can tell, and the key that updates it: `PR #7
    /// has 3 new commits · p updates`. `None` while it isn't, and of a diff
    /// that isn't the review's.
    fn out_of_date(&self) -> Option<String> {
        let of = self.newer_heads()?;
        let label = self.reviewing.newer()?.label;
        // None of a head that went back, or elsewhere.
        let count = (self.newer.as_ref()).and_then(|(was, count)| count.filter(|_| *was == of));
        let count = count.filter(|&n| n > 0);
        let commits = count.map_or_else(|| "new commits".to_owned(), |n| plural(n, "new commit"));
        // Of the diff's keys for it, one the page has for nothing else.
        let key = (self.keys.chords(false, Act::ReviewPull)).find(|chord| {
            let (key, mods) = (chord.key, chord.mods);
            let own = self.keys.overview_action(key, mods);
            own.is_none() && self.keys.action(false, key, mods) == Some(Act::ReviewPull)
        });
        let updates = key.map_or_else(String::new, |key| format!(" · {} updates", key.name()));
        Some(format!(
            "{} has {commits}{updates}",
            escape(label.as_bytes())
        ))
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

    /// Why no fix can be suggested on the review, if it can't: one an agent
    /// can fix in the working tree is fixed there, and one that's no review
    /// has nobody to suggest it to.
    fn cant_suggest(&self) -> Option<String> {
        if let Some(why) = self.cant_ask() {
            return Some(why);
        }
        if !self.agent_found {
            let why = "isn't on PATH, so no agent can write the change (see docs/plugins.md)";
            return Some(format!("{} {why}", agent::PROGRAM));
        }
        if self.cant_fix().is_none() {
            let key = self.keys.overview_chords(Act::FixWithAgent).next();
            let fix = key.map_or_else(
                || "fix it".to_owned(),
                |key| format!("{} fixes it", key.name()),
            );
            return Some(format!("this is checked out: {fix} in your working tree"));
        }
        None
    }

    /// Why the author can't be asked, if they can't.
    fn cant_ask(&self) -> Option<String> {
        let review = self.reviewing.on_review() && !self.reviewing.shows_plain();
        if !review {
            return Some("these are your own changes: there's no author to ask".to_owned());
        }
        if self.reviewing.yours() {
            return Some("this review is yours: there's no other author to ask".to_owned());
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

    /// Who a fix goes to: the session that listens, else the agent that
    /// starts on it. Where several listen, the one picked as it's sent.
    fn whom(&self) -> String {
        self.hands_to_one().unwrap_or_else(|| {
            (self.asking.default_agent())
                .map_or_else(|| "your agent".to_owned(), |agent| escape(agent.as_bytes()))
        })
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

    /// Says where the decision's code went to the `next` place or the one
    /// before, `went` round its ends or not, or `None` that it's in one.
    fn say_stepped(&mut self, went: Option<bool>, next: bool) {
        match went {
            None => self.message("its code is in one place"),
            Some(true) if next => self.message("back to its first place"),
            Some(true) => self.message("on to its last place"),
            Some(false) => {}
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
            Act::NextProof | Act::PrevProof => {
                let next = action == Act::NextProof;
                let went = (page.decides()).then(|| page.step_proof(if next { 1 } else { -1 }));
                return self.say_stepped(went.flatten(), next);
            }
            _ => {}
        }
        if listing && page.decides() {
            self.message("that's on a piece's page: enter opens the one selected");
            return;
        }
        if page.decides() && page.on_gone() {
            self.message("it no longer applies: its code changed");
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
        match self.does(&decision, action) {
            Ok(does) => self.act_on(&decision, does),
            Err(why) if !why.is_empty() => self.message(why),
            Err(_) => {}
        }
        // For the next key, which may come before a frame does.
        self.sync_deciding();
    }

    /// Opens the box under the decision selected, holding `text`, which
    /// starts a thread `made` for that, or changes what `edits` says, as
    /// `does` says.
    fn write_decision(&mut self, made: Made, text: (&str, Option<Edits>), does: String) {
        if let Some(overview) = &mut self.overview {
            overview.page().write(made, text, does);
        }
        self.message = None;
    }

    /// [`App::write_decision`] of a thread to start, saying what `enter`
    /// makes of it.
    fn write_new(&mut self, made: Made, text: &str) {
        let sends = (self.page_key(Act::SendFixes))
            .map_or(String::new(), |key| format!(" · {key} sends it"));
        let does = match made {
            Made::Fix => format!("enter makes it a fix for {}{sends}", self.whom()),
            Made::Ask => "enter drafts it to the author · it posts with your review".to_owned(),
            Made::Suggest => {
                "enter drafts it, and your agent writes the change · it posts with your review"
                    .to_owned()
            }
            Made::Note => match self.fixes_note() {
                Some(fixes) => format!("enter keeps it as a comment · {fixes}"),
                None => "enter keeps it as a comment".to_owned(),
            },
            Made::Question => "enter asks it, and it edits nothing".to_owned(),
        };
        self.write_decision(made, (text, None), format!("{does} · esc cancels"));
    }

    /// The key that makes the user's comment on a decision its fix, `f makes
    /// it a fix for claude`; `None` where nothing can be fixed.
    fn fixes_note(&self) -> Option<String> {
        self.cant_fix().is_none().then_some(())?;
        let key = self.page_key(Act::FixWithAgent)?;
        Some(format!("{key} makes it a fix for {}", self.whom()))
    }

    /// `f` on a decision with a comment of the user's, or on their own
    /// review a draft of theirs: it becomes its fix, their words as they
    /// are, which waits to be sent as one written in the box does.
    fn make_fix(&mut self, decision: &Decision) {
        let keep = match self.grouping.make_fix(decision, self.comments.as_ref()) {
            Ok(keep) => keep,
            Err(why) => return self.message(why),
        };
        if let Some(overview) = &mut self.overview {
            overview.deciding.push((decision.id.clone(), Made::Fix));
        }
        self.next_open();
        let sends =
            (self.page_key(Act::SendFixes)).map_or(String::new(), |key| format!(" · {key} sends"));
        let whom = self.whom();
        let what = match decision.yours.as_ref().map(|yours| yours.kind) {
            Some(Written::Ask) => "question",
            _ => "comment",
        };
        self.message(format!("your {what} goes to {whom} as the fix{sends}"));
        self.keep_decision(keep);
    }

    /// Whether the page has a decision selected with something of the
    /// user's to edit, which `edit_draft` edits there; else it's `edit`.
    pub(super) fn edits_decision(&mut self) -> bool {
        let Some(overview) = self.overview.as_mut() else {
            return false;
        };
        let page = overview.page();
        let id = (page.decision())
            .filter(|_| page.decides() && !page.on_gone())
            .map(|of| of.id.clone());
        let sheet = overview.sheet.as_ref();
        let decision = (sheet.zip(id))
            .and_then(|(sheet, id)| sheet.decisions.iter().find(|of| of.id == id).cloned());
        decision.is_some_and(|of| self.does(&of, Act::EditDraft).is_ok())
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
            Input::Key(Key::Esc, _) => match page.stop_writing() {
                Some(Writing { edits: Some(_), .. }) => self.message("kept as it was"),
                _ => self.message("nothing decided"),
            },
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

    /// `enter` in the box: the user's words become a thread on the
    /// decision's code. Empty, the box stays open but for a fix of one the
    /// agent says what to do of.
    fn decision_written(&mut self) {
        let made = (self.overview.as_mut()).and_then(|o| {
            let writing = o.page().writing()?;
            Some((writing.made, writing.edits.is_some()))
        });
        // What's checked out may have changed as the user wrote. What's
        // there to edit stays the user's to edit.
        let cant = match made {
            Some((_, true)) => None,
            Some((Made::Fix, _)) => self.cant_fix(),
            Some((Made::Ask, _)) => self.cant_ask(),
            Some((Made::Suggest, _)) => self.cant_suggest(),
            Some((Made::Note, _)) => self.cant_note(),
            Some((Made::Question, _)) => self.cant_question(),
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
        let Some(Writing {
            id,
            made,
            text,
            does,
            edits,
        }) = overview.page().stop_writing()
        else {
            return;
        };
        let sheet = overview.sheet.as_ref();
        let decision = sheet.and_then(|sheet| sheet.decisions.iter().find(|of| of.id == id));
        let Some(decision) = decision.cloned() else {
            self.message("it isn't there to decide any more; nothing decided");
            return;
        };
        if let Some(edits) = edits {
            self.decision_edited(&decision, made, (text.text().to_owned(), edits, does));
            self.sync_deciding();
            return;
        }
        // Empty, the box is nothing, but for a fix of one the agent says
        // what to do of: its words alone.
        let empty = text.text().trim().is_empty();
        if empty && !(made == Made::Fix && decision.needs == Needs::Fix) {
            self.message("nothing written; nothing kept");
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
    /// with what the user wrote. A note or a question to the user's agent
    /// leaves it as it was.
    fn raise(&mut self, decision: &Decision, made: Made, wrote: &str) {
        let comments = self.comments.as_ref();
        let keep = match made {
            Made::Fix => self.grouping.fix(decision, wrote, comments),
            Made::Ask => self.grouping.ask_author(decision, wrote, comments),
            Made::Suggest => self.grouping.suggest_fix(decision, wrote, comments),
            Made::Note => self.grouping.note(decision, wrote, comments),
            Made::Question => {
                // As for the readers: only what git stores is copied.
                let worktree = self
                    .snapshots
                    .is_some_and(|s| s.contains(&Snapshot::Worktree));
                let in_worktree = worktree || self.is_checked_out();
                self.grouping
                    .ask_agent(decision, wrote, comments, in_worktree)
            }
        };
        let keep = match keep {
            Ok(keep) => keep,
            Err(why) => return self.message(why),
        };
        match made {
            Made::Note => {
                let then = self
                    .fixes_note()
                    .map_or(String::new(), |fixes| format!(" · {fixes}"));
                self.message(format!("comment kept{then}"));
            }
            Made::Question => {}
            Made::Fix | Made::Ask | Made::Suggest => {
                if let Some(overview) = &mut self.overview {
                    overview.deciding.push((decision.id.clone(), made));
                }
                self.next_open();
            }
        }
        self.keep_decision(keep);
    }

    /// Takes back the thread that a decision became, unless it's posted or
    /// someone answered in it.
    fn take_back(&mut self, root: &str, note: &str) {
        match self.taking_back(root) {
            Ok(()) => {
                let op = Op::Rm(Target::Id(root.to_owned()));
                self.write_comments(vec![op], note).ok();
            }
            Err(why) => self.message(why),
        }
    }

    /// `Err` with why the thread with first comment `root`, that a decision
    /// became, can't be taken back: it's posted, or someone answered in it.
    fn taking_back(&self, root: &str) -> Result<(), String> {
        let comments = self.comments.as_ref().ok_or("there's no comments file")?;
        let thread = comments.thread(root);
        let first = thread.first().ok_or("it's being started")?;
        // A fix may start with the user's words as its one reply.
        let started = match &thread[1..] {
            [] => true,
            [reply] => first.purpose == Some(Purpose::Fix) && reply.author.is_empty(),
            _ => false,
        };
        let unposted = thread.iter().all(|of| of.reference.is_none());
        if started && unposted {
            Ok(())
        } else if thread.len() == 1 {
            Err("it's posted already: answer it in its thread".to_owned())
        } else {
            Err("it was answered: resolve it in its thread".to_owned())
        }
    }

    /// `enter` in a box that changes what the user wrote on `decision`, of
    /// a thread `made` for that: what `edits` says becomes `text`, through
    /// the comments file's write. A follow-up to a fix that was handed over
    /// waits to be handed over again, and opens its thread again if it was
    /// resolved. An edit left empty removes what it edits, as `u` does; a
    /// reply left empty is nothing. Where nothing could be written, the box
    /// stays open as it was.
    fn decision_edited(
        &mut self,
        decision: &Decision,
        made: Made,
        (text, edits, does): (String, Edits, String),
    ) {
        let words = text.trim().to_owned();
        let reopen = |app: &mut Self, why: Option<&str>| {
            if let Some(overview) = &mut app.overview {
                overview
                    .page()
                    .write(made, (&text, Some(edits.clone())), does.clone());
            }
            if let Some(why) = why {
                app.message(why);
            }
        };
        let yours = decision.yours.as_ref();
        let follows_up = made == Made::Fix
            && (matches!(decision.state, Decided::Fixing(_, Some(_)))
                || yours.is_some_and(|yours| !yours.waiting.is_empty()));
        let (op, note) = match &edits {
            Edits::Comment { .. } if words.is_empty() => {
                return match self.does(decision, Act::UndoDecision) {
                    Ok(does) => self.act_on(decision, does),
                    Err(why) => reopen(self, Some(&why)),
                };
            }
            Edits::Reply(_) if words.is_empty() => {
                return self.message("nothing written; nothing kept");
            }
            Edits::Comment { was, .. } if was.trim() == words => {
                return self.message("nothing changed; nothing saved");
            }
            Edits::Comment { id, .. } => {
                let change = Change {
                    text: Some(words),
                    ..Change::default()
                };
                let target = Target::Id(id.clone());
                let op = Op::Set {
                    target,
                    change: Box::new(change),
                };
                (op, "your edit is saved".to_owned())
            }
            Edits::Reply(root) => {
                // A fix's thread is the user's agent's, never posted.
                let local = made == Made::Fix;
                let reply = Comment {
                    text: words,
                    local_only: local,
                    ..Comment::default()
                };
                let op = Op::Add {
                    comment: Box::new(reply),
                    reply_to: Some(Target::Id(root.clone())),
                };
                let sends = self.page_key(Act::SendFixes);
                let note = match (local, sends) {
                    (true, Some(key)) if follows_up => {
                        format!("follow-up added · {key} sends it to {}", self.whom())
                    }
                    (true, _) => "your words are added to the fix".to_owned(),
                    (false, _) => "reply saved · it posts with your review".to_owned(),
                };
                (op, note)
            }
        };
        let mut ops = vec![op];
        // What's resolved isn't handed over: a follow-up opens it again.
        let resolved = follows_up && yours.is_some_and(|yours| yours.resolved);
        if let (true, Edits::Reply(root)) = (resolved, &edits) {
            ops.push(Op::Set {
                target: Target::Id(root.clone()),
                change: Box::new(Change {
                    resolved: Some(false),
                    ..Change::default()
                }),
            });
        }
        let note = if resolved {
            format!("{note} · its thread is open again")
        } else {
            note
        };
        let Ok(ids) = self.write_comments(ops, &note) else {
            return reopen(self, None);
        };
        let added = ids.into_iter().next().flatten();
        if let Some(added) = added.filter(|_| follows_up) {
            let keep = self.grouping.follow_up(decision, Some(&added));
            self.keep_decision(keep);
        }
        self.dirty = true;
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
        if let Some((root, replaces)) = then.suggest {
            self.write_suggestion(&root, replaces);
        }
        if let Some((root, copy)) = then.ask {
            self.ask_about_decision(&root, copy);
        }
        self.keep_decision(then.next);
    }

    /// Has the default agent answer the user's question in the thread with
    /// first comment `root`, on a decision: in `copy`, a copy of the change
    /// when the working tree isn't of its code.
    fn ask_about_decision(&mut self, root: &str, copy: Option<ChangeCopy>) {
        let made = match self.root_prompt(root, None, copy.is_some()) {
            Some(Ok(made)) => made,
            Some(Err(why)) => return self.message(why),
            None => return self.message("the question isn't there to ask"),
        };
        let contents = copy.as_ref().map(ChangeCopy::contents);
        let asking = &mut self.asking;
        let effects = asking.ask_about_decision(root.to_owned(), &made.text, contents.as_deref());
        let asked = effects.iter().find_map(|effect| match effect {
            Effect::Agent { id, .. } => Some(*id),
            _ => None,
        });
        if let Some((id, copy)) = asked.zip(copy) {
            self.agent_places.push((id, agent::Place::Copy(copy)));
        }
        self.review_effects(effects);
    }

    /// Has the default agent write the change that the draft with first
    /// comment `root` asks for, in place of the lines it's on, `replaces`.
    fn write_suggestion(&mut self, root: &str, replaces: Vec<String>) {
        let made = match self.root_prompt(root, None, false) {
            Some(Ok(made)) => made,
            Some(Err(why)) => return self.message(why),
            None => return self.message("the draft isn't there to write a change for"),
        };
        let effects = (self.asking).ask_to_suggest(root.to_owned(), &made.text, replaces);
        self.review_effects(effects);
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

    /// What every check on the review's host says.
    fn all_checks(&self) -> Vec<Check> {
        (self.reviewing.host_says()).map_or_else(Vec::new, |host| Check::of_host(&host))
    }
}

/// How many rows a key scrolls a decision's code by.
const SCROLL: isize = 3;

/// Whether an agent read the change and said what there's to decide.
fn is_read(sheet: &Sheet) -> bool {
    // Checks that fail are the headline either way.
    sheet.headline != Headline::NotRead && sheet.by.is_some()
}

/// `text` escaped, its runs of spaces and line breaks each one space.
fn text(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    escape(words.join(" ").as_bytes())
}

/// What's at `stake` as the page says it: `Customer data`.
fn stake_of(stake: &str) -> String {
    let mut stake = text(stake);
    if let Some(first) = stake.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    stake
}

/// A decision by its title: `Customer data: what it says`.
fn title(stake: &str, says: &str) -> String {
    format!("{}: {}", stake_of(stake), text(says))
}

/// How much of the change the agent of `sheet` had in its prompt or opened,
/// and what it wasn't to read: `146 files in the prompt · 31 more opened`,
/// `2 docs left out`. Neither says that it read it.
fn read_notes(sheet: &Sheet) -> Vec<(String, Role)> {
    let Some(read) = sheet.read.filter(|_| sheet.by.is_some()) else {
        return Vec::new();
    };
    let role = if read.opened < read.of {
        Role::Warn
    } else {
        Role::Dim
    };
    let mut out = vec![(read.words(), role)];
    if !sheet.left_out.is_empty() {
        let left = format!("{} left out", sheet.left_out.join(", "));
        out.push((left, Role::Dim));
    }
    out
}

/// That the agent of `sheet`, which raised nothing, read the change, how
/// many times, and how much of it it had or opened: `claude read it twice ·
/// nothing raised`, then `146 files in the prompt · 31 more opened · 2 docs
/// left out`, which the headline doesn't say then.
fn raised_none(sheet: &Sheet) -> Vec<(String, Role)> {
    let Some(by) = &sheet.by else {
        return Vec::new();
    };
    let times = match by.reads {
        // Of a read that didn't finish, the headline says so.
        None | Some(0) => String::new(),
        Some(1) => " once".to_owned(),
        Some(2) => " twice".to_owned(),
        Some(n) => format!(" {n} times"),
    };
    let agent = escape(by.agent.as_bytes());
    let mut out = vec![(
        format!("{agent} read it{times} · nothing raised"),
        Role::Plain,
    )];
    let read = read_notes(sheet);
    if let Some(&(_, role)) = read.first() {
        let words: Vec<&str> = read.iter().map(|(words, _)| words.as_str()).collect();
        out.push((words.join(" · "), role));
    }
    out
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
/// a read: about 1m`.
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

/// `about 7m`, or `under 1m`.
pub(super) fn about(takes: &Takes) -> String {
    match (takes.time.as_secs() + 30) / 60 {
        0 => "under 1m".to_owned(),
        m if m < 60 => format!("about {m}m"),
        m => format!("about {}h {}m", m / 60, m % 60),
    }
}

/// `took 2m 10s · 3 agents · 61 turns · 2.1M tokens · first decision after
/// 38s`, and what it cost where that's what an API key was charged: `$0.84
/// at API prices`.
fn took_words(took: &Took) -> String {
    let mut out = vec![
        format!("took {}", text_of(took.time)),
        plural(took.agents, "agent"),
    ];
    out.extend(took.turns.map(|turns| plural(turns, "turn")));
    out.extend(
        took.tokens
            .map(|tokens| format!("{} tokens", short(tokens))),
    );
    let paid = took.cost.as_ref().filter(|cost| cost.api_key);
    out.extend(paid.map(|cost| format!("{} at API prices", dollars(cost))));
    let first = took.first.map(text_of);
    out.extend(first.map(|first| format!("first decision after {first}")));
    out.join(" · ")
}

/// `980`, `412k`, `2.1M`.
fn short(n: usize) -> String {
    match n {
        n if n < 1_000 => n.to_string(),
        n if n < 1_000_000 => format!("{}k", (n + 500) / 1_000),
        n => {
            let tenths = (n + 50_000) / 100_000;
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    }
}

/// `last time: 2m 10s`.
pub(super) fn last_time(took: &Took) -> String {
    format!("last time: {}", text_of(took.time))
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
