//! What the overview's page has one decide, what it has one decide that by,
//! and the keys for it: the decisions, what the review's CI says, what the
//! user asked for and the places they looked at. What takes a file or a
//! process is the loop's to do ([`Errand`]).

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::document::Side;
use dffy_core::git::{Repo, Revisions, Snapshot};

use super::listeners::NOTHING_SENT;
use super::marks::{Marking, ToRead};
use super::overview::FirstAsked;
use super::walk::Walking;
use super::{Action, App, Confirmed, Handed, Reached};
use crate::asked::Asked;
use crate::copy::ChangeCopy;
use crate::keys::{Action as Act, Chord};
use crate::plugin::agent;
use crate::render::{escape, thousands};
use crate::review::finding::{Answer, Check as Checked, Harm, Known, Outcome};
use crate::review::groups::State;
use crate::review::groups::decisions::{
    self, Agreement, Around, By, Check, Deciding, Decision, Found as FoundBy, Headline, Kind,
    LeftOf, Needs, Next, Sent, Sheet, State as Decided, Wrote as Written, Yours,
};
use crate::review::groups::findings::Others;
use crate::review::groups::findings::checks::From;
use crate::review::groups::pieces::{self, Strong};
use crate::review::groups::request::Diff;
use crate::review::groups::rounds::unresolved;
use crate::review::groups::summary::MAX_ASKED;
use crate::review::groups::took::{Cost, Takes, Took};
use crate::review::model::{Comments, text};
use crate::review::session::{Effect, Standing, plural};
use crate::review::{Change, Comment, Op, Purpose, Target};
use crate::state;
use crate::term::{Input, Key, Mods};
use crate::theme::Role;
use crate::tui::overview::page::board::{
    self as said, Chip, ENTER, Edits, Listed, Made, Ran, Said, Step, Writing,
};
use crate::tui::overview::proof::Place;
use crate::tui::overview::{self, Paragraph, Summed};
use crate::tui::tree::{LensOf, Progress};

/// The sign of what's decided and still to be sent, or posted: one that was
/// has a full one.
const WAITS: &str = "○";

/// The most characters of an agent's answer that a decision's pane has.
const ANSWER: usize = 280;

/// What the list of a change's pieces is made of: it's made again only once
/// that's other.
#[derive(PartialEq)]
pub(super) struct PiecesOf {
    /// Which of the pieces the overview was given, by when.
    made: u64,
    /// Of each piece, whether an agent reads it.
    reading: Vec<bool>,
    /// Of each piece, who checks it and for how long.
    checking: Vec<Option<(String, String)>>,
    checks: Vec<Check>,
    held: Vec<String>,
    comments: Option<u64>,
    uncommitted: bool,
    /// What the headline says of code the review has newer commits than.
    out_of_date: Option<String>,
    /// Which files the user read, by how often that changed.
    viewed: u64,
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
    /// What's left that holds it, and the pieces that's in.
    held: LeftOf,
    holding: usize,
    /// The user's comments that aren't resolved and are in no piece.
    open: usize,
}

/// The decisions that the user had fixed all at once, by id, and the threads
/// of fixes that waited then.
pub(super) struct FixingAll {
    ids: Vec<String>,
    waiting: Vec<String>,
    /// Their threads are all started, and went to be handed over.
    sent: bool,
}

/// Lines of a side of the file at a path.
type Lines = (BString, Side, Range<usize>);

/// Which parts of the walkthrough the decisions are in, by the code of each,
/// as [`crate::tui::tree::Tree::pages_found`] was then.
pub(super) struct InParts {
    found: Option<u64>,
    of: Vec<Vec<Lines>>,
    parts: Vec<Vec<LensOf>>,
}

/// How often, while a check or an agent runs, how long it has been shows.
const WHILE_RUNNING: Duration = Duration::from_secs(1);

/// An agent not heard of for this long is said not to be.
const QUIET: Duration = Duration::from_secs(30);

/// The most prompts shown.
const PROMPTS: usize = 3;

/// The headline's word until an agent said what there's to decide, and that
/// with a walkthrough, whose author read the change.
const NOT_READ: &str = "NOT READ YET";
const NOT_REVIEWED: &str = "NOT REVIEWED YET";

/// What the loop does for the page once a frame is out.
pub(crate) enum Errand {
    /// Work out where HEAD's commit is from the review's head, these two,
    /// on another thread, for [`App::related`]: [`relation`].
    Relate([String; 2]),
    /// Count the commits after the review's head shown to its newer head on
    /// its host, these two, on another thread, for [`App::newer_counted`]:
    /// [`new_commits`].
    Count([String; 2]),
    /// Count what came to the review since the user last reviewed it, `of` the
    /// head of that, its head and its base, on another thread, for
    /// [`App::since_counted`]: [`super::rounds::since`].
    Since { of: [String; 3], wanted: Weak<()> },
    /// Read how many of the user's comments were open after each review they
    /// posted, whose comments are in this file, and keep how many are now
    /// when one was `submitted`, on another thread, for
    /// [`App::rounds_read`].
    Rounds { comments: PathBuf, submitted: bool },
    /// Read what `diff` was asked for, on another thread, for
    /// [`App::asked_read`], once what the user `wrote` of it is kept.
    Asked { diff: Asking, wrote: Option<Wrote> },
    /// Read the walkthrough kept of this change, and what's read of it, on
    /// another thread, for [`App::walkthrough_read`] and
    /// [`App::marks_kept`].
    Walk(Walking),
    /// Keep a mark, on another thread, for [`App::marked`].
    Mark(Box<Marking>),
    /// Read what changes in these files, on another thread, for
    /// [`App::changes_read`].
    Changes(Vec<ToRead>),
    /// Keep what the user did about a decision on the diff, on another
    /// thread, for [`App::decided`].
    Decide(Deciding, Arc<Diff>),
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
    /// Another, in the thread of the one before.
    AddComment,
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
        Does::Comment | Does::AddComment => ("comment", "comment"),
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
    count_commits(root, &[new, &format!("^{old}")])
}

/// How many commits git lists for `revs`.
pub(super) fn count_commits(root: &Path, revs: &[&str]) -> Option<usize> {
    let out = std::process::Command::new("git")
        .args(["rev-list", "--count"])
        .args(revs)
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
        let waits = self.is_reading() || self.awaits_walkthrough() || self.is_checking();
        self.overview_shown() && waits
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
            notes: (sheet.by.as_ref()).map_or_else(Vec::new, |by| {
                let withdrawn = sheet.withdrawn_words().map(|words| {
                    let titles = sheet.withdrawn.iter();
                    let titles: Vec<String> = titles.map(|(a, b)| title(a, b)).collect();
                    format!("{}: {}", escape(words.as_bytes()), titles.join("; "))
                });
                let apart = sheet.merged_words().into_iter().chain(withdrawn);
                let apart = apart.map(|words| (words, Role::Dim));
                summed_by(by, &sheet.notes)
                    .into_iter()
                    .chain(apart)
                    .collect()
            }),
        }
    }

    /// Puts the decisions of `sheet` in the order the page has them: while
    /// an agent reads, in the one they came in, so that nothing moves.
    fn in_order(&mut self, sheet: &mut Sheet) {
        let running = self.is_reading();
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
        // What was found is listed apart, in an order of its own.
        let came = &overview.came;
        let decisions = sheet.decisions.iter();
        let decisions = decisions.take_while(|of| of.kind == Kind::Decision).count();
        (sheet.decisions[..decisions]).sort_by_key(|of| came.iter().position(|id| *id == of.id));
    }

    /// Has the overview hold what reviewers found in what it shows.
    fn sync_others(&mut self) {
        let checked = self.checked().cloned();
        let Some(overview) = &mut self.overview else {
            return;
        };
        let comments = self.comments.as_ref();
        let others = comments.map_or_else(Others::default, |comments| {
            Others::of(comments, checked.as_ref())
        });
        let others = match &overview.piece {
            Some(piece) => others.only(&piece.files),
            None => others,
        };
        if *overview.others != others {
            overview.others = Arc::new(others);
        }
    }

    /// What there's to decide, and what the page says of it.
    pub(super) fn page_says(&mut self) -> (Sheet, Said) {
        self.sync_others();
        let overview = self.overview.as_ref();
        let checks = self.all_checks();
        let uncommitted = self.uncommitted_shown().is_some();
        let open = self.open_of_yours(self.piece_files().as_ref());
        let mut held = self.reviewing.held_back();
        held.extend(self.open_elsewhere(&open));
        let mut sheet = self.grouping.sheet(&Around {
            settled: overview.and_then(|overview| overview.settled.as_ref()),
            checks: &checks,
            held: &held,
            comments: self.comments.as_ref(),
            others: overview.map(|overview| &*overview.others),
            open: &open,
            uncommitted,
        });
        let listed = decisions::threads(&sheet.decisions, self.comments.as_ref());
        let deciding = overview.map_or_else(Vec::new, |overview| overview.deciding.clone());
        decide_in(&mut sheet, &deciding);
        self.in_order(&mut sheet);
        let nothing_left = sheet.left == 0 && deciding.is_empty();
        let done = nothing_left && is_read(&sheet) && !self.is_reading();
        let what = self.says_what(&sheet, uncommitted);
        let progress = what.walk.as_ref().and_then(|walk| walk.progress);
        let all_read = progress.is_some_and(Progress::is_all);
        // `enter` on the change itself does that.
        let next = done || what.headline.key.is_some();
        let mut decisions = self.decisions_in_parts(&sheet);
        let more = fold_found(&sheet.decisions, &mut decisions);
        let said = Said {
            more,
            found: found_by(&sheet),
            asked: self.asked_heading(),
            check: self.check_row(),
            stands: self.stands(&listed),
            failed: self.run_failed(&sheet),
            read: is_read(&sheet) && !self.is_reading(),
            reading: self.several_read(),
            // As they read, what's from before says nothing of it.
            unread: sheet
                .read
                .filter(|_| !self.is_reading() || self.several_read() && sheet.partial)
                .map(|_| Arc::clone(&sheet.unread)),
            raised_none: if self.raised_nothing(&sheet) {
                raised_none(&sheet)
            } else {
                Vec::new()
            },
            checks: self.checks_ran(),
            works: self.how_to_know_it_works(),
            decisions,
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
                // Nothing more to do here is said too.
                _ if all_read && !next && !self.is_reading() && !is_read(&sheet) => {
                    Some("You read all of it. There's nothing more to do here.".to_owned())
                }
                _ => None,
            },
            next: if done || sheet.left > 0 {
                self.next_says(&sheet)
            } else if all_read && what.headline.key.is_some() {
                // What its key does, after all of it was read.
                vec![Step {
                    key: ENTER.to_owned(),
                    says: what.headline.says.replacen("has ", "have ", 1),
                    down: false,
                }]
            } else {
                Vec::new()
            },
            done,
            deeper: (self.keys.overview_chords(Act::Open))
                .min_by_key(|chord| (chord.key == Key::Enter) == next)
                .map(Chord::name),
            into_part: (self.keys.overview_chords(Act::Open))
                .find(|chord| chord.key != Key::Enter)
                .map(Chord::name),
            marks: self.page_key(Act::MarkViewed),
            whole: self.page_key(Act::ShowMap),
            moves: (self.page_key(Act::NextProof), self.page_key(Act::PrevProof)),
            scrolls: (self.page_key(Act::ScrollProofDown))
                .zip(self.page_key(Act::ScrollProofUp))
                .map(|(down, up)| format!("{down} and {up}")),
            // The page's own, which no key table rebinds.
            back: Some("esc".to_owned()),
            ..what
        };
        (sheet, said)
    }

    /// What's over what was asked for, and whose words say that it was:
    /// `YOU ASKED FOR`, `claude, of your prompts`.
    fn asked_heading(&self) -> (String, String) {
        let Some(asked) = self.checked().and_then(|checked| checked.asked.as_ref()) else {
            return Default::default();
        };
        let walk = self.grouping.walkthrough();
        let (heading, from) = match asked.from {
            From::Prompts => ("YOU ASKED FOR", "your prompts".to_owned()),
            From::Walkthrough => {
                let agent = walk.map_or("its author", |walk| walk.agent.as_str());
                ("YOU ASKED FOR", format!("{agent}'s words"))
            }
            From::Description => ("IT SET OUT TO", "its description".to_owned()),
            From::Commits => ("IT SET OUT TO", "its commits".to_owned()),
            From::Reviewer => {
                let says = format!("as {} says", asked.by);
                return ("YOU ASKED FOR".to_owned(), escape(says.as_bytes()));
            }
        };
        let note = format!("{}, of {from}", asked.by);
        (heading.to_owned(), escape(note.as_bytes()))
    }

    /// Those of `sheet` as the page has them, each with the parts of the
    /// walkthrough it's in.
    pub(super) fn decisions_in_parts(&mut self, sheet: &Sheet) -> Vec<said::Decision> {
        let parts = self.in_parts(sheet);
        (sheet.decisions.iter().zip(parts))
            .map(|(of, parts)| said::Decision {
                parts,
                ..self.decision(of)
            })
            .collect()
    }

    /// The headline, and what the change is: all [`Said`] has over the list.
    fn says_what(&self, sheet: &Sheet, uncommitted: bool) -> Said {
        let mut headline = self.headline(sheet);
        // One of all of the change is of more than a piece.
        let of_piece = self.grouping.shows_pages_of_piece();
        let walk = (self.walk.clone()).filter(|_| of_piece || !self.shows_piece());
        let asks = self.asks_for_walk();
        // How far that is, is said where its pages will be.
        if asks.going.is_some() && self.is_reading() {
            headline.says = self.reading_step().unwrap_or_default();
        }
        let reads = asks.does.as_ref().map(|(key, _)| key);
        if headline.word == NOT_READ && headline.key.is_some() {
            if headline.key.as_ref() == reads {
                // The row under it has the key.
                headline.key = None;
                headline.says = String::new();
            } else {
                let agent = escape(self.agent_name().as_bytes());
                headline.says = format!("has {agent} list what there's to decide");
            }
        }
        // Whoever wrote the walkthrough did read it.
        if walk.is_some() && headline.word == NOT_READ {
            NOT_REVIEWED.clone_into(&mut headline.word);
        }
        Said {
            headline,
            reading_files: match &walk {
                Some(walk) if walk.left.is_none() => self.walk_reading(),
                _ => String::new(),
            },
            walk,
            asks,
            by: (sheet.by.as_ref()).map_or_else(String::new, |by| {
                format!("by {}", escape(by.agent.as_bytes()))
            }),
            sentence: (sheet.sentence.as_ref()).map(|text| escape(text.as_bytes())),
            name: if uncommitted {
                "Nobody has described these changes yet.".to_owned()
            } else {
                escape(self.description.as_bytes())
            },
            ..Said::default()
        }
    }

    /// The fixes on the overview's decisions that wait to be handed over,
    /// for the status bar of the diff, where the key that sends them does
    /// something else: `2 fixes to send on the overview`; `None` with none.
    pub(super) fn fixes_waiting(&self) -> Option<String> {
        let sheet = self.overview.as_ref()?.sheet.as_ref()?;
        let waiting = sheet.to_send.len();
        (waiting > 0).then(|| format!("{} to send on the overview", fixes_words(waiting)))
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
            checking: (made.iter())
                .map(|made| self.checks_of(&made.subject))
                .collect(),
            checks: self.all_checks(),
            held: self.reviewing.held_back(),
            comments: self.comments.as_ref().map(Comments::generation),
            uncommitted: self.uncommitted_shown().is_some(),
            out_of_date: self.out_of_date(),
            viewed: self.marks.viewed,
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
            others: self.overview.as_ref().map(|overview| &*overview.others),
            open: &[],
            uncommitted: of.uncommitted,
        };
        let files = self.doc.document.files().iter();
        let viewed: HashSet<&BStr> = (files.filter(|entry| entry.viewed()))
            .map(|entry| entry.change().path.as_ref())
            .collect();
        let mut sum = Sum::default();
        let mut outside = self.open_of_yours(None);
        let (mut ready, mut changed) = (Vec::new(), Vec::new());
        let run = of.reading.iter().zip(&of.checking);
        let pieces = made.iter().zip(run).map(|(made, (&reading, checking))| {
            let files = made.piece.files.iter().cloned().collect();
            let here = self.open_of_yours(Some(&files));
            outside.retain(|root| !here.contains(root));
            let around = Around {
                open: &here,
                ..around
            };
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
                Headline::Hold(_) => {
                    sum.held.add(sheet.left_by_kind());
                    sum.holding += 1;
                    ("HOLD", Role::Warn, sheet.left_words())
                }
                Headline::Failing(why) => {
                    sum.failing += 1;
                    ("FAILING", Role::Error, escape(why.as_bytes()))
                }
                Headline::YourCall(_) | Headline::NotRead => {
                    ("YOUR CALL", Role::Hint, String::new())
                }
            };
            let (word, role, more) = match checking {
                Some((who, time)) if !reading => (&**who, Role::Hint, time.clone()),
                _ => (word, role, more),
            };
            said::Listing {
                name: escape(made.piece.name.as_bytes()),
                lines: made.piece.code,
                state: (word.to_owned(), role),
                more,
                under: piece_under(made, &viewed),
            }
        });
        let pieces: Vec<said::Listing> = pieces.collect();
        // Counted now that each piece took out its own.
        sum.open = outside.len();
        let size = self.overview.as_ref().map(|o| o.size).unwrap_or_default();
        let beside = [
            ("tests", &size.tests),
            ("docs", &size.docs),
            ("other files", &size.other),
        ];
        let beside = beside.map(|(what, of)| (what, of.added + of.removed));
        let all = size.code.added + size.code.removed + beside.iter().map(|of| of.1).sum::<usize>();
        let all_ready = ready.iter().all(|&ready| ready);
        let headline = self.pieces_headline(&sum, all_ready, (pieces.len(), all));
        let step = |action: Act, says: &str| {
            let key = self.keys.overview_chords(action).next()?;
            Some(Step {
                key: key.name(),
                says: says.to_owned(),
                down: false,
            })
        };
        let read = step(Act::ReadChange, "reads the next one not read");
        let next = [step(Act::Open, "opens it"), read.filter(|_| sum.unread)];
        let listed = Listed {
            headline,
            pieces,
            rest: read_beside(&beside),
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
            all: None,
        };
        if let Some(says) = self.out_of_date() {
            headline("OUT OF DATE", Role::Warn, says)
        } else if sum.failing > 0 {
            let says = format!("{} of {n} pieces fail", sum.failing);
            headline("FAILING", Role::Error, says)
        } else if sum.holding > 0 {
            let in_pieces = plural(sum.holding, "piece");
            let things = sum.held.words();
            let says = format!("{things} before this can go in, in {in_pieces}");
            headline("HOLD", Role::Warn, says)
        } else if sum.unread {
            let how = match sum.changed {
                0 => "read them from the first on".to_owned(),
                changed => format!("{changed} of {n} pieces changed since read"),
            };
            let says = format!(
                "{} lines, too big to review as one · {how}",
                thousands(lines)
            );
            headline(&format!("{n} PIECES"), Role::Hint, says)
        } else if all_ready && sum.open > 0 {
            let why = unresolved(sum.open, "of yours outside them");
            let says = format!("all {n} pieces are ready, but {why}");
            headline("YOUR CALL", Role::Hint, says)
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
        if let State::Failed(why) = self.grouping.summary_state()
            && !self.says_why_unexplained()
        {
            out.push((escape(why.as_bytes()), Role::Warn));
            let again = self.read_key();
            out.extend(again.map(|key| (format!("{key} asks again"), Role::Dim)));
        }
        let outdated = self.asking.outdated();
        out.extend(outdated.map(|words| (escape(words.as_bytes()), Role::Warn)));
        if !self.is_reading() {
            let notes = sheet.notes.iter();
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
        // What an agent made of it is known only once what's kept was read.
        let kept = self.overview.as_ref().is_some_and(|o| o.kept);
        let holds = matches!(sheet.headline, Headline::Hold(_));
        let (word, loud, says) = match &sheet.headline {
            _ if self.is_reading() => ("READING", Some(Role::Hint), self.reading_says(sheet)),
            _ if let Some(says) = self.out_of_date() => ("OUT OF DATE", Some(Role::Warn), says),
            // What was found holds it, whether anyone read it or not.
            _ if !is_read(sheet) && !holds => {
                notes.clear();
                if kept && self.all_resolved() {
                    let says = "every posted comment is resolved";
                    notes.push((says.to_owned(), Role::Hint));
                }
                match self.invite().filter(|_| kept) {
                    Some((with, says)) => {
                        key = with;
                        (NOT_READ, Some(Role::Warn), says)
                    }
                    None => ("", None, String::new()),
                }
            }
            Headline::Failing(words) => {
                let words = escape(words.as_bytes());
                let left = match sheet.left {
                    0 => String::new(),
                    _ => format!(" · {} left", sheet.left_words()),
                };
                ("FAILING", Some(Role::Error), format!("{words}{left}"))
            }
            Headline::Hold(_) => {
                let says = format!("{} before this can go in", sheet.left_words());
                ("HOLD", Some(Role::Warn), says)
            }
            Headline::Ready => ("READY", Some(Role::Ok), none_left()),
            Headline::YourCall(_) | Headline::NotRead => {
                ("YOUR CALL", Some(Role::Hint), none_left())
            }
        };
        if !sheet.to_send.is_empty() {
            let key = self.keys.overview_chords(Act::SendFixes).next();
            let sends = key.map_or(String::new(), |key| format!(" · {} sends now", key.name()));
            let fixes = fixes_words(sheet.to_send.len());
            notes.insert(0, (format!("{fixes} to send{sends}"), Role::Hint));
        }
        let stops = holds || matches!(sheet.headline, Headline::Failing(_));
        let all = (stops && !self.is_reading())
            .then(|| self.fixes_all(sheet))
            .flatten();
        said::Headline {
            word: word.to_owned(),
            loud,
            key,
            says,
            all: all.map(|(key, them)| Chip {
                key,
                does: format!("has {} fix {them}", self.whom()),
                short: match untouched(sheet).count() {
                    1 if sheet.open() == 1 => "fixes it".to_owned(),
                    n if n == sheet.open() => "fixes all".to_owned(),
                    n => format!("fixes {n} of them"),
                },
                works: true,
            }),
            notes,
        }
    }

    /// The key that has all of those of `sheet` fixed that nothing was done
    /// about, and what they are: `them all`. `None` with none, or where
    /// nothing can be fixed.
    fn fixes_all(&self, sheet: &Sheet) -> Option<(String, String)> {
        let them = match untouched(sheet).count() {
            0 => return None,
            1 if sheet.open() == 1 => "it".to_owned(),
            n if n == sheet.open() => "them all".to_owned(),
            n => nothing_said_of(n),
        };
        self.cant_fix().is_none().then_some(())?;
        Some((self.page_key(Act::FixWithAgent)?, them))
    }

    /// `f` with no decision selected: asks whether to have all of those left
    /// fixed that nothing was done about, or says why not.
    fn ask_to_fix_all(&mut self) {
        let Some(sheet) = self.overview.as_ref().and_then(|o| o.sheet.as_ref()) else {
            return;
        };
        let asked: Vec<(String, String)> = untouched(sheet)
            .map(|of| (of.id.clone(), of.says.clone()))
            .collect();
        let (left, waiting) = (sheet.open(), sheet.to_send.len());
        if left == 0 || asked.is_empty() {
            let sends = (self.page_key(Act::SendFixes)).filter(|_| waiting > 0);
            let sends = sends.map_or_else(String::new, |key| {
                format!(" · {key} sends the {}", fixes_words(waiting))
            });
            return self.message(if left == 0 {
                format!("nothing is left to decide{sends}")
            } else {
                format!(
                    "you asked about or commented on all that's left: go to one to fix it{sends}"
                )
            });
        }
        if let Some(why) = self.cant_fix() {
            let suggests = self.cant_suggest().is_none();
            let key = (self.page_key(Act::SuggestFix)).filter(|_| suggests);
            let key = key.map_or_else(String::new, |key| {
                format!(" · {key} on one suggests a fix to its author")
            });
            return self.message(format!("{why}{key}"));
        }
        let what = match asked.len() {
            1 if left == 1 => "the one left".to_owned(),
            n if n == left => format!("all {n}"),
            n => nothing_said_of(n),
        };
        let too = match waiting {
            0 => String::new(),
            1 => ", with the fix that waits".to_owned(),
            n => format!(", with the {n} fixes that wait"),
        };
        let question = format!(
            "have {} fix {what}{too}? enter sends · esc: no",
            self.whom()
        );
        self.ask_user(question, Confirmed::FixAll(asked), NOTHING_SENT);
    }

    /// Has the decisions that `asked` was about fixed, each as it says, and
    /// once all their threads are started hands them over at once. Where
    /// what's left is other by now, it's asked about again.
    pub(super) fn fix_all(&mut self, asked: &[(String, String)]) {
        let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
        let Some(sheet) = sheet else {
            return;
        };
        let now: Vec<Decision> = untouched(sheet).cloned().collect();
        let waiting = sheet.to_send.clone();
        let same = now.len() == asked.len()
            && (now.iter().zip(asked)).all(|(now, (id, says))| (&now.id, &now.says) == (id, says));
        if !same || self.cant_fix().is_some() {
            return self.ask_to_fix_all();
        }
        let (mut first, mut ids) = (None, Vec::new());
        for decision in &now {
            match self.grouping.fix(decision, "", self.comments.as_ref()) {
                Ok(keep) => first = first.or(keep),
                // The others are fixed all the same.
                Err(why) => {
                    self.message(format!("{}: {why}", text(&decision.says)));
                    continue;
                }
            }
            if let Some(overview) = &mut self.overview {
                overview.deciding.push((decision.id.clone(), Made::Fix));
            }
            ids.push(decision.id.clone());
        }
        if ids.is_empty() {
            return;
        }
        self.fixing_all = Some(FixingAll {
            ids,
            waiting,
            sent: false,
        });
        self.keep_decision(first);
        self.sync_deciding();
    }

    /// Hands all of them over once the last of their threads is started, with
    /// the fixes that waited before.
    fn send_all(&mut self) {
        let (Some(all), Some(comments)) = (&mut self.fixing_all, &self.comments) else {
            return;
        };
        if std::mem::replace(&mut all.sent, true) {
            return;
        }
        let mut roots = all.waiting.clone();
        roots.extend(self.grouping.unsent_fixes(&all.ids, comments));
        if !roots.is_empty() {
            self.send_fixes(roots);
        }
    }

    /// `u` with no decision selected, right after [`App::fix_all`]: takes
    /// back those of them that weren't handed over yet. False when that's not
    /// what was done last.
    fn take_all_back(&mut self) -> bool {
        let (Some(all), Some(comments)) = (self.fixing_all.take(), &self.comments) else {
            return false;
        };
        if !all.sent {
            self.message("their threads are being started");
            self.fixing_all = Some(all);
            return true;
        }
        let mut roots = self.grouping.unsent_fixes(&all.ids, comments);
        roots.retain(|root| self.taking_back(root).is_ok());
        if roots.is_empty() {
            self.message("they were sent already");
            return true;
        }
        self.call_back(&roots);
        let note = format!("{} taken back", fixes_words(roots.len()));
        let gone = roots.iter().flat_map(|root| self.without(root));
        let gone = gone.collect();
        self.write_comments(gone, &note).ok();
        true
    }

    /// What takes the thread with first comment `root` back. Of a fix, what
    /// else the user wrote there stays, as their note again; a finding's
    /// first comment, which isn't theirs, always does.
    fn without(&self, root: &str) -> Vec<Op> {
        let comments = self.comments.as_ref();
        let thread = comments.map_or_else(Vec::new, |comments| comments.thread(root));
        let rm = |id: &str| Op::Rm(Target::Id(id.to_owned()));
        let Some((first, replies)) = thread.split_first() else {
            return vec![rm(root)];
        };
        let yours = (replies.iter().copied()).filter(|of| of.author.is_empty());
        let fixes = first.purpose == Some(Purpose::Fix);
        let (gone, notes): (Vec<&Comment>, Vec<_>) =
            yours.partition(|of| !fixes || of.purpose == Some(Purpose::Fix));
        if notes.is_empty() && first.finding.is_none() {
            return vec![rm(root)];
        }
        let open = Op::Set {
            target: Target::Id(root.to_owned()),
            change: Box::new(Change {
                purpose: Some((!notes.is_empty()).then_some(Purpose::Note)),
                ..Change::default()
            }),
        };
        gone.iter().map(|of| rm(&of.id)).chain([open]).collect()
    }

    /// How far the agent that reads the change is: for how long it has
    /// been, and what it found.
    fn reading_says(&self, sheet: &Sheet) -> String {
        let agent = escape(self.agent_name().as_bytes());
        // Until it said some, they're of the read before.
        let does = match sheet.decisions.len() {
            n if n > 0 && sheet.partial => format!("{} so far", plural(n, "decision")),
            _ => format!("{agent} is reading the change"),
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
        self.is_reading() && self.overview_reads().is_some_and(|reads| reads.readers > 1)
    }

    /// The agent that reads a change, by name if dffy knows it.
    pub(super) fn agent_name(&self) -> &str {
        let reads = self.grouping.reader();
        (reads.or_else(|| self.asking.default_agent())).unwrap_or("an agent")
    }

    /// What's said beside the headline: whose words it all is, what the CI
    /// says, and how much was read.
    fn headline_notes(&self, sheet: &Sheet) -> Vec<(String, Role)> {
        let mut out = Vec::new();
        let overview = self.overview.as_ref();
        if let State::Asking(words) = self.grouping.summary_state() {
            if self.reading_to_explain().is_some() {
                return out;
            }
            return self.reading_notes(&words);
        }
        if let Some(by) = sheet.by.as_ref().filter(|_| sheet.partial) {
            let agent = escape(by.agent.as_bytes());
            out.push((format!("{agent} didn't finish"), Role::Warn));
            // Where the parts would be says the key then.
            let invite = self.invite().filter(|_| !self.lacks_parts());
            if let Some((Some(key), says)) = invite {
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
        sheet.said
            && !self.is_reading()
            && sheet.decisions.is_empty()
            && sheet.gone.is_empty()
            && sheet.lost == 0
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

    /// Whether an agent can read the change shown, as far as dffy knows.
    pub(super) fn can_read(&self) -> bool {
        self.agent_found && matches!(self.invite(), Some((Some(_), _)))
    }

    /// Whether the run that goes reads what's shown.
    pub(super) fn reads_shown(&self) -> bool {
        self.grouping.is_reading()
    }

    /// How many files were read so far, when that's known of readers that
    /// go on.
    pub(super) fn read_so_far(&self) -> Option<String> {
        let sheet = self.overview.as_ref()?.sheet.as_ref()?;
        let several = self.several_read() && sheet.partial;
        Some(sheet.read.filter(|_| several)?.so_far())
    }

    pub(super) fn read_key(&self) -> Option<String> {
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
    fn yours_said(&self, decision: &Decision) -> Vec<(String, Vec<Paragraph>)> {
        let agent = (self.asking.default_agent()).map(|agent| escape(agent.as_bytes()));
        let all = decision.yours.iter().chain(&decision.to_agent);
        let said = |words: &String| vec![Paragraph::plain(text(words))];
        let earlier = decision.yours.iter().flat_map(|yours| &yours.earlier);
        let earlier = earlier.map(|words| ("your comment".to_owned(), said(words)));
        let all = all
            .filter(|yours| !yours.text.trim().is_empty())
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
                (label, said(&yours.text))
            });
        let answer = decision.to_agent.as_ref().and_then(|of| self.answer_to(of));
        earlier.chain(all).chain(answer).collect()
    }

    /// What the user's agent last said to `asked`, a question of theirs, under
    /// its name: a long one cut, with the key that opens its thread.
    fn answer_to(&self, asked: &Yours) -> Option<(String, Vec<Paragraph>)> {
        let thread = self.comments.as_ref()?.thread(&asked.root);
        let from = thread
            .iter()
            .position(|of| Some(&of.id) == asked.id.as_ref())?;
        let answer = thread[from + 1..]
            .iter()
            .rfind(|of| !of.author.is_empty())?;
        let label = escape(crate::review::who(&answer.author).as_bytes());
        let says = answer.text.trim();
        let Some((end, _)) = says.char_indices().nth(ANSWER) else {
            return Some((label, Paragraph::markdown(says)));
        };
        let cut = says[..end].rsplit_once(char::is_whitespace);
        let mut says = Paragraph::markdown(cut.map_or("", |(cut, _)| cut));
        says.push(Paragraph::plain("… (enter opens its thread)"));
        Some((label, says))
    }

    /// `decision` as the page has it.
    fn decision(&self, decision: &Decision) -> said::Decision {
        let stake = stake_of(&decision.stake);
        let yours = decision.yours.as_ref();
        let suggested = yours.is_some_and(|yours| yours.kind == Written::Suggest);
        let posted = yours.is_some_and(|yours| yours.posted);
        let waits = yours.is_some_and(|yours| !yours.waiting.is_empty());
        let made = made_of(decision);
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
        let who = escape(decision.agent.as_bytes());
        let before = decision.before.as_deref().map(text);
        // A fix changes its code, as it was to. Each place whose lines are
        // gone says so.
        let changed = decision.changed
            && !matches!(decision.state, Decided::Fixing(..))
            && !decision.proof.iter().all(|proof| proof.gone);
        let doubts = [
            changed.then(|| format!("Its code changed since {who} read it.")),
            (decision.unsaid).then(|| format!("{who} read it again, and didn't raise this.")),
            before.map(|was| format!("You decided it when it said something else: {was}")),
            (decision.again).then(|| format!("{who} raised it again after its fix.")),
        ];
        let doubts: Vec<String> = doubts.into_iter().flatten().collect();
        let asks = self.ask_key().filter(|_| decision.state == Decided::Open);
        let found = decision.kind.found();
        let reads = match &decision.reads {
            _ if let Some(found) = found => known_by(found, &who),
            Agreement::Unknown => Vec::new(),
            Agreement::Both => vec![("found in both readings".to_owned(), Role::Dim)],
            Agreement::One => vec![("found in one of two readings".to_owned(), Role::Warn)],
            Agreement::Disagree(other) => vec![
                ("the two readings disagree".to_owned(), Role::Warn),
                (format!("one says: {}", text(&decision.says)), Role::Plain),
                (format!("the other: {}", text(other)), Role::Plain),
            ],
        };
        said::Decision {
            group: match &decision.kind {
                Kind::Decision => said::Group::Decides,
                Kind::Asked(_) => said::Group::Asked,
                Kind::Found(_) => said::Group::Found,
            },
            folded: false,
            leads: match &decision.kind {
                Kind::Asked(Answer::Extra) => "",
                Kind::Asked(_) => "What's missing: ",
                _ if decision.undo == Some(false) => "If it goes in as is, with no way back: ",
                Kind::Decision | Kind::Found(_) => "If it goes in as is: ",
            },
            id: decision.id.clone(),
            stake,
            says: text(&decision.says),
            yours: self.yours_said(decision),
            lasts: decision.undo == Some(false),
            wrong: (decision.wrong.as_deref().map(text)).or_else(|| {
                let lasts = decision.undo == Some(false);
                lasts.then(|| format!("{who} doesn't say what happens."))
            }),
            doubt: (!doubts.is_empty()).then(|| doubts.join(" ")),
            reads,
            short: match &decision.state {
                Decided::Fixing(_, None) if waits => "follow-up to send".to_owned(),
                Decided::Fixing(..) if let Some(came) = decision.came => came.words().to_owned(),
                Decided::Fixing(_, Some(Sent { at, .. })) => {
                    format!("sent {}", at.get(11..16).unwrap_or_default())
                }
                Decided::Asked(_) if suggested => "fix suggested".to_owned(),
                Decided::Accepted | Decided::Done => String::new(),
                Decided::Open if yours.is_some() => "commented".to_owned(),
                Decided::Open if let Some(found) = found => known_in_short(found),
                _ => made.as_ref().map_or_else(String::new, |of| of.2.clone()),
            },
            asks: asks.map(|key| format!("{key} asks: {}", text(&decision.asks()))),
            keys: self.decision_keys(decision),
            unsettled: decision.is_answered_in_vain(),
            made,
            after,
            places: (decision.proof.iter())
                .map(|proof| Place {
                    path: proof.path.clone(),
                    side: proof.side,
                    lines: (!proof.gone).then(|| proof.lines.clone()),
                    note: proof.note.as_deref().map(text),
                    was: Some(proof.code.clone()),
                    gone: proof.gone.then(|| proof.lines.clone()),
                })
                .collect(),
            merged: (decision.merged.iter())
                .map(|(stake, says)| title(stake, says))
                .collect(),
            parts: Vec::new(),
        }
    }

    /// Which parts of the walkthrough each of `sheet`'s decisions is in: those
    /// whose changes its code is in, none for code that's gone. Found again
    /// only once that or the parts are elsewhere.
    pub(super) fn in_parts(&mut self, sheet: &Sheet) -> Vec<Vec<LensOf>> {
        let of: Vec<Vec<Lines>> = (sheet.decisions.iter())
            .map(|of| {
                let proof = of.proof.iter();
                (proof.filter(|at| !at.gone))
                    .map(|at| (at.path.clone(), at.side, at.lines.clone()))
                    .collect()
            })
            .collect();
        let found = self.tree.pages_found();
        let known = (self.overview.as_ref()).and_then(|overview| overview.in_parts.as_ref());
        if let Some(known) = known.filter(|known| known.found == found && known.of == of) {
            return known.parts.clone();
        }
        let parts: Vec<Vec<LensOf>> = of.iter().map(|of| self.tree.pages_with(of)).collect();
        if let Some(overview) = &mut self.overview {
            overview.in_parts = Some(InParts {
                found,
                of,
                parts: parts.clone(),
            });
        }
        parts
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
                Act::AcceptDecision,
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
            Decided::Done => Err("it's done: there's nothing to settle".to_owned()),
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
                Act::CommentDecision => {
                    let does = if wrote(Written::Comment) {
                        Does::AddComment
                    } else {
                        Does::Comment
                    };
                    self.cant_note().map_or(Ok(does), Err)
                }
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
                // The agent that had it changed nothing, or doesn't say what
                // came of it, which it may never.
                Act::AcceptDecision
                    if decision.came.is_none() || decision.is_answered_in_vain() =>
                {
                    Ok(Does::Accept)
                }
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
            Decided::Open | Decided::Accepted | Decided::Done => None,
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
                Decided::Open | Decided::Done => {}
            },
            Does::RemoveComment => {
                if let Some(yours) = yours {
                    self.remove_comment(yours);
                }
            }
            Does::RemoveFollowUp => {
                let waiting = yours.map_or_else(Vec::new, |yours| yours.waiting);
                self.remove_follow_up(decision, &waiting);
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
            Does::AddComment => {
                let does = "enter adds it to your comment · esc cancels";
                let edits = root.map(Edits::Reply);
                self.write_decision(Made::Note, ("", edits), does.to_owned());
            }
            Does::Question => self.write_new(Made::Question, ""),
        }
    }

    /// Removes the last of the user's comments on a decision, and with the
    /// only one its thread.
    fn remove_comment(&mut self, yours: Yours) {
        let (ops, note) = match yours.id.filter(|_| !yours.earlier.is_empty()) {
            Some(last) => (vec![Op::Rm(Target::Id(last))], "your last comment removed"),
            None => (self.without(&yours.root), "your comment removed"),
        };
        self.write_comments(ops, note).ok();
    }

    /// Removes the last of the follow-ups `waiting` in the fix of `decision`.
    fn remove_follow_up(&mut self, decision: &Decision, waiting: &[String]) {
        let Some(last) = waiting.last() else {
            return;
        };
        let op = Op::Rm(Target::Id(last.clone()));
        let removed = self.write_comments(vec![op], "your follow-up removed");
        // None waits any more: it's as it was handed over.
        if removed.is_ok() && waiting.len() == 1 {
            let keep = self.grouping.follow_up(decision, None);
            self.keep_decision(keep);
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
    pub(super) fn cant_fix(&self) -> Option<String> {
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
            down: false,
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
                let down = down.map(|key| Step {
                    down: true,
                    ..step(&key, things)
                });
                let all = self.fixes_all(sheet);
                let all =
                    all.map(|(key, them)| step(&key, format!("have {} fix {them}", self.whom())));
                return down.into_iter().chain(all).collect();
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

    /// On to the `next` place of what's selected, or part, or back.
    fn step(&mut self, next: bool) {
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        let page = overview.page();
        let by = if next { 1 } else { -1 };
        let went = if !page.decides() {
            return;
        } else if page.decision().is_some() {
            page.step_proof(by)
        } else if page.on_places() {
            page.step_place(by)
        } else {
            if page.on_part() && !page.step_part(by) {
                let end = if next { "last" } else { "first" };
                self.message(format!("that's the {end} part"));
            }
            return;
        };
        self.say_stepped(went, next);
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
            Act::NextProof | Act::PrevProof => return self.step(action == Act::NextProof),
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
        if page.decides() && page.on_check() && action == Act::AcceptDecision {
            if !self.turn_down_check() {
                self.message("that's for something to decide: select one first");
            }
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
            let page = self.overview.as_mut().map(|overview| overview.page());
            let (details, next) = page.map_or((true, false), |page| {
                (!page.decides(), page.below_decides())
            });
            let down = self.key_for(false, Act::ScrollDown).filter(|_| next);
            let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
            if !details && sheet.is_some_and(|sheet| is_read(sheet) || !sheet.decisions.is_empty())
            {
                match action {
                    Act::FixWithAgent => return self.ask_to_fix_all(),
                    Act::UndoDecision if self.take_all_back() => return,
                    _ => {}
                }
            }
            let tab = (self.keys.overview_chords(Act::ShowDetails).next()).map(Chord::name);
            let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
            let none = match sheet {
                Some(sheet) if sheet.left > 0 => None,
                Some(sheet) if is_read(sheet) => Some("nothing is left to decide"),
                _ => Some("there's nothing to decide before an agent reads it"),
            };
            return match (details, tab, down) {
                (true, Some(key), _) => {
                    self.message(format!("{key} goes back to what there's to decide"));
                }
                (false, ..) if none.is_some() => self.message(none.unwrap_or_default()),
                (false, _, Some(key)) => {
                    self.message(format!("{key} goes to the first thing to decide"));
                }
                (false, _, None) => {
                    self.message("that's for something to decide: select one first");
                }
                (true, None, _) => {}
            };
        };
        self.fixing_all.take_if(|all| all.sent);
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
    /// decision's code. An empty one keeps nothing, but for a fix: what the
    /// decision says is what to do.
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
        if text.text().trim().is_empty() && made != Made::Fix {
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
                self.write_comments(self.without(root), note).ok();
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
            // Its thread was there before the user wrote in it.
            replies => first.finding.is_some() && replies.iter().all(|of| of.author.is_empty()),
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
                // Neither's thread is ever posted.
                let local = matches!(made, Made::Fix | Made::Note);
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
                    _ if made == Made::Note => "comment kept".to_owned(),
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

    /// Has `keep` kept, with the change that each thing waiting to be was
    /// decided of: another, or another piece, may show by its turn.
    fn keep_decision(&mut self, keep: Option<Deciding>) {
        let waiting = self.grouping.deciding();
        if self.decided_of.len() < waiting {
            let diff = Arc::new(self.diff_shown());
            self.decided_of.resize(waiting, diff);
        }
        self.keep_next(keep);
    }

    fn keep_next(&mut self, keep: Option<Deciding>) {
        if let Some((keep, was)) = keep.zip(self.decided_of.front()) {
            let shown = self.grouping.shows(keep.subject()) && self.knows_kept();
            let diff = if shown {
                Arc::new(self.diff_shown())
            } else {
                Arc::clone(was)
            };
            self.errands.push(Errand::Decide(keep, diff));
        }
        self.dirty = true;
    }

    /// What the user did about a decision was kept, or couldn't be.
    pub(super) fn decided(&mut self, done: Result<decisions::Done, String>) {
        let then = self.grouping.decided(done, self.comments.as_mut());
        self.decided_of.pop_front();
        // Kept in order, the one that's done first.
        if let Some(overview) = &mut self.overview
            && then.next.is_none()
        {
            overview.deciding.clear();
        }
        self.review_effects(then.effects);
        if then.next.is_none() {
            self.send_all();
        }
        if let Some((root, replaces)) = then.suggest {
            self.write_suggestion(&root, replaces);
        }
        if let Some((root, copy)) = then.ask {
            self.ask_about_decision(&root, copy);
        }
        self.keep_next(then.next);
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

/// Has `sheet` say what the decisions being kept are to be: `deciding`,
/// each by its id and what it's made, is decided already.
fn decide_in(sheet: &mut Sheet, deciding: &[(String, Made)]) {
    for (id, made) in deciding {
        let state = match made {
            Made::Fix => Decided::Fixing(String::new(), None),
            Made::Ask | Made::Suggest => Decided::Asked(String::new()),
            // Neither decides it.
            Made::Note | Made::Question => continue,
        };
        let mut open = sheet.decisions.iter_mut();
        let is = |of: &&mut Decision| of.id == *id && of.state == Decided::Open;
        if let Some(decision) = open.find(is) {
            sheet.left -= usize::from(decision.is_left());
            decision.state = state;
        }
    }
    if deciding.is_empty() {
        return;
    }
    sheet.sort();
    if let Headline::Hold(_) = sheet.headline {
        sheet.headline = match sheet.left {
            0 => Headline::YourCall("what you decided isn't kept yet".to_owned()),
            left => Headline::Hold(left),
        };
    }
}

/// The same in a word or two, or how many found it.
fn known_in_short(found: &FoundBy) -> String {
    let says = match found.finding.known {
        _ if !found.finding.also.is_empty() => {
            return format!("found by {}", found.finding.also.len() + 1);
        }
        Known::Ran => "ran it",
        Known::Traced => "traced it",
        Known::Suspects => "suspected",
    };
    says.to_owned()
}

/// What was decided of `decision`: its sign, in its color, and in words.
fn made_of(decision: &Decision) -> Option<(&'static str, Role, String)> {
    let yours = decision.yours.as_ref();
    let waits = yours.is_some_and(|yours| !yours.waiting.is_empty());
    let (sign, role, says) = match &decision.state {
        Decided::Open => return None,
        Decided::Accepted => ("✓", Role::Ok, "accepted"),
        Decided::Done => ("✓", Role::Ok, "done"),
        Decided::Fixing(..) if let Some(came) = decision.came => {
            let (sign, role) = match came {
                _ if decision.is_answered_in_vain() => ("?", Role::Warn),
                Outcome::NotSo => ("✓", Role::Hint),
                _ => ("✓", Role::Ok),
            };
            (sign, role, came.words())
        }
        Decided::Fixing(_, None) if waits => (WAITS, Role::Hint, "sent · a follow-up to send"),
        Decided::Fixing(_, None) => (WAITS, Role::Hint, "to be fixed"),
        Decided::Fixing(_, Some(Sent { to, at })) => {
            let to = escape(to.as_bytes());
            // The hour and minute of RFC 3339's time.
            let at = at.get(11..16).unwrap_or_default();
            return Some(("●", Role::Hint, format!("sent to {to} · {at}")));
        }
        Decided::Asked(_) => {
            let posted = yours.is_some_and(|yours| yours.posted);
            let says = if yours.is_some_and(|yours| yours.kind == Written::Suggest) {
                "suggested a fix to the author"
            } else {
                "asked the author"
            };
            (if posted { "●" } else { WAITS }, Role::Hint, says)
        }
    };
    Some((sign, role, says.to_owned()))
}

/// How whoever `found` it, `who`, knows that it's so, how bad it is, and
/// when they found it.
fn known_by(found: &FoundBy, who: &str) -> Vec<(String, Role)> {
    let finding = &found.finding;
    let (known, role) = match finding.known {
        Known::Ran => ("ran the code and saw it", Role::Dim),
        Known::Traced => ("followed the code to it", Role::Dim),
        Known::Suspects => ("suspected it, and didn't check", Role::Warn),
    };
    let when = escape(text::age(&found.at, text::now()).as_bytes());
    let harm = match finding.harm {
        Harm::Loses => Some(("It loses work, or crashes.".to_owned(), Role::Warn)),
        Harm::Wrong => None,
        Harm::Minor => Some(("It's minor.".to_owned(), Role::Dim)),
    };
    let known = (format!("{who} {known} · {when}"), role);
    std::iter::once(known).chain(harm).collect()
}

/// Who found what `sheet` has of that, and when the last of it was: `by
/// claude and codex, 5m ago`.
fn found_by(sheet: &Sheet) -> String {
    let found = || sheet.decisions.iter().filter_map(|of| of.kind.found());
    let mut names: Vec<&str> = Vec::new();
    for name in found().flat_map(|found| &found.by) {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let Some(last) = found().map(|found| found.at.as_str()).max() else {
        return String::new();
    };
    let when = text::age(last, text::now());
    escape(format!("by {}, {when}", decisions::listed(&names)).as_bytes())
}

/// The most of what was found that's listed; the rest is in a fold.
const MOST_FOUND: usize = 10;

/// Folds what's to make simpler of `said`, and of the rest that was found
/// what's past the first [`MOST_FOUND`], the open ones first. Gives what the
/// fold says: `3 to make simpler · 2 more`.
fn fold_found(decisions: &[Decision], said: &mut [said::Decision]) -> String {
    let check = |at: &usize| decisions[*at].kind.found().map(|of| &of.finding.check);
    let simpler = |at: &usize| check(at) == Some(&Checked::Simpler);
    let found = || (0..decisions.len()).filter(|at| check(at).is_some());
    let mut rest: Vec<usize> = found().filter(|at| !simpler(at)).collect();
    rest.sort_by_key(|&at| said[at].made.is_some());
    let rest = rest.get(MOST_FOUND..).unwrap_or_default().to_vec();
    let simple: Vec<usize> = found().filter(simpler).collect();
    for &at in rest.iter().chain(&simple) {
        said[at].folded = true;
    }
    let mut out = Vec::new();
    if !simple.is_empty() {
        out.push(format!("{} to make simpler", simple.len()));
    }
    if !rest.is_empty() {
        out.push(format!("{} more", rest.len()));
    }
    out.join(" · ")
}

/// Those of `sheet` that are left and that the user did nothing about: a
/// comment of theirs, or a question, is something.
fn untouched(sheet: &Sheet) -> impl Iterator<Item = &Decision> {
    (sheet.decisions.iter())
        .filter(|of| of.state == Decided::Open && of.yours.is_none() && of.to_agent.is_none())
}

/// Those [`untouched`], where others are left too.
fn nothing_said_of(n: usize) -> String {
    match n {
        1 => "the one you said nothing of".to_owned(),
        n => format!("the {n} you said nothing of"),
    }
}

/// `1 fix`, `3 fixes`.
fn fixes_words(n: usize) -> String {
    match n {
        1 => "1 fix".to_owned(),
        n => format!("{n} fixes"),
    }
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

/// What's said under the pieces of what's `beside` their code, by what it is
/// and how many lines: `tests 120 · docs 8 — each read with the code it's by`.
fn read_beside(beside: &[(&str, usize)]) -> Option<String> {
    let some = beside.iter().filter(|(_, lines)| *lines > 0);
    let some: Vec<String> = some
        .map(|(what, lines)| format!("{what} {}", thousands(*lines)))
        .collect();
    (!some.is_empty()).then(|| format!("{} — each read with the code it's by", some.join(" · ")))
}

/// What's said under a piece in the list: `you read 3 of 12 files · 2 new
/// powers · 41 untested · a read: about 1m`.
fn piece_under(made: &pieces::Made, viewed: &HashSet<&BStr>) -> String {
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
    let files = made.piece.files.iter();
    let read = files.filter(|path| viewed.contains(path.as_bstr())).count();
    if read > 0 {
        let files = plural(made.piece.files.len(), "file");
        out.insert(0, format!("you read {} of {files}", thousands(read)));
    }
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
        m => format!("about {}", in_minutes(m)),
    }
}

/// `7m`, or `1h 5m`.
pub(super) fn in_minutes(minutes: u64) -> String {
    match minutes {
        m if m < 60 => format!("{m}m"),
        m => format!("{}h {}m", m / 60, m % 60),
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
pub(super) fn text_of(took: Duration) -> String {
    match took.as_secs() {
        s if s < 60 => format!("{s}s"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}
