//! The overview in the viewer: the page over the diff, what the workers do
//! for it, and the outline it opens into. The tree is the outline under
//! it, whose background read of every file it shares.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dffy_core::bstr::BString;
use dffy_core::document::Source;
use dffy_core::git::Revisions;
use dffy_core::overview::{At, Cause, Check, Size};

use super::deciding::{InParts, PiecesSaid};
use super::groups::{RunWork, Then};
use super::jumps::Place;
use super::{Action, App, Errand, Pane};
use crate::asked;
use crate::keys::{Action as Act, Chord};
use crate::render::{escape, thousands};
use crate::review::groups::Subject;
use crate::review::groups::decisions::{Reads, Settled, Sheet};
use crate::review::groups::findings::Others;
use crate::review::groups::pieces::{self, Dropping, Piece};
use crate::review::groups::summary::Summary;
use crate::review::groups::took::Pace;
use crate::review::session::plural;
use crate::term::{Input, Key, Mods};
use crate::tui::overview::output::Output;
use crate::tui::overview::page::board::Made;
use crate::tui::overview::page::{Goes, Page, Way};
use crate::tui::overview::proof::{Excerpt, Proof, Wanted};
use crate::tui::overview::{Facts, Gather, Model, Purpose, Sides, markdown};
use crate::tui::tree::{Here, Item, drop_later};
use crate::tui::worker::{Changed, Job, OverviewJob, Read};

/// Why a piped diff has no overview.
pub(super) const WHOLE_FILES: &str =
    "a piped diff has only its hunks; the overview needs whole files";

/// Said to a key for the diff, which the page is over.
const OVER_THE_DIFF: &str = "that's for the diff: esc goes back to it";

/// How often, while the files are read, how far that is shows.
const WHILE_READING: Duration = Duration::from_millis(100);

/// How often, while the lines are counted, the sizes so far show.
const WHILE_COUNTING: Duration = Duration::from_millis(250);

/// The next [`OverviewJob::id`], or that of a [`Job::Purpose`] or a
/// [`Job::Proof`]: an answer for an overview closed since is never the next
/// one's.
static NEXT_ASK: AtomicU64 = AtomicU64::new(0);

fn next_ask() -> u64 {
    NEXT_ASK.fetch_add(1, Ordering::Relaxed)
}

/// The overview, from `:` on until the tree is the files again.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is known or not on its own"
)]
pub(super) struct Overview {
    page: Page,
    /// What a check printed, or all that's said of the change, in place of
    /// the page.
    output: Option<Output>,
    /// The page shows; else it was left for the outline.
    pub(super) shown: bool,
    /// Where the user was.
    from: From,
    /// As the page was left: how many places there were to jump back to.
    /// Back from there is the page.
    left_at: usize,
    /// What's selected opened code of its own, not a part's, which `esc`
    /// comes back from.
    opened: bool,
    gather: Arc<Gather>,
    /// What files read now find their imports among.
    sides: Arc<Sides>,
    /// How many times `gather` was given something, and which of those was
    /// the last list.
    given: u64,
    list_given: u64,
    /// As of when a worker last put that together, with every file read, and
    /// with the code the change leaves alone read too.
    joined: u64,
    told: u64,
    placed: u64,
    /// The list as it was given: by which counts, when, and whether those
    /// were all of them.
    listed: Option<((u64, bool), Instant, bool)>,
    asking: Option<OverviewJob>,
    /// The agent's summary as a worker last put it in.
    summary: Option<Arc<Summary>>,
    /// What there's to decide, as a worker last found it, and what that made
    /// the page say.
    pub(super) settled: Option<Settled>,
    pub(super) sheet: Option<Sheet>,
    /// What else there is to settle, and what of that a worker was given to
    /// find in the code.
    pub(super) others: Arc<Others>,
    others_told: Arc<Others>,
    /// The decisions being kept, and whether each is to be fixed or asked
    /// about: it's decided already as far as the user is concerned.
    pub(super) deciding: Vec<(String, Made)>,
    pub(super) in_parts: Option<InParts>,
    /// The decisions of the run that goes, in the order they came.
    pub(super) came: Vec<String>,
    /// The files are as they were as it was found, and as the places to
    /// look at were, as far as dffy knows.
    is_settled: bool,
    places_settled: bool,
    /// The code called `String` is being read, for the page.
    proving: Option<(u64, String, Arc<Vec<Wanted>>)>,
    /// What a worker was asked for before this is of the files as they were.
    asked_after: u64,
    /// What's kept of what an agent made of the change was read.
    pub(super) kept: bool,
    /// It's known whether the agent plugin is there.
    pub(super) agent_looked_for: bool,
    /// What one decides by is to be read again once the page shows.
    pub(super) decide_later: bool,
    /// What an agent asked to would read of the list.
    reads: Option<Reads>,
    /// What's asked for what the change is for, or was answered.
    purpose: Asked,
    /// What the user asked for.
    pub(super) asked: Option<asked::Asked>,
    pub(super) first_asked: FirstAsked,
    drawn: Instant,
    /// The diff as a whole, which its pieces are kept by, once that's known.
    pub(super) subject: Option<Subject>,
    /// Its pieces, once every file is read: none of a change one run reads.
    pub(super) pieces: Option<Vec<pieces::Made>>,
    /// How many times it was given `pieces`.
    pub(super) pieces_made: u64,
    /// What the page lists of them, and which are ready, as of when what
    /// that's made of last changed.
    pub(super) pieces_said: Option<PiecesSaid>,
    /// The piece whose page shows; with none the page lists them.
    pub(super) piece: Option<Piece>,
    /// How large the change is, as the pieces were found.
    pub(super) size: Size,
    /// What a run of the diff shown would let go of what's kept of others.
    pub(super) dropping: Option<Dropping>,
    /// What the runs kept here took, of this change and others.
    pub(super) pace: Option<Pace>,
}

/// Whether the user sees for the first time that what they ask for is kept.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FirstAsked {
    No,
    Yes,
    /// And that they did is remembered now.
    Told,
}

/// Where the user was as the overview opened.
struct From {
    pane: Pane,
    tree_shown: bool,
    place: Option<Place>,
    tree: Here,
}

/// What says what the change is for.
#[derive(Default)]
struct Asked {
    of: Option<Says>,
    job: Option<(u64, Revisions)>,
}

#[derive(PartialEq, Eq)]
enum Says {
    Review(String, String),
    /// The commits, as of which list.
    Commits(Revisions, u64),
    Nothing,
}

/// What an action does on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    /// It's done there.
    Page,
    /// The page makes way for it.
    Elsewhere,
    /// It's for the diff.
    Diff,
}

fn on_page(action: Act) -> On {
    match action {
        Act::Leader
        | Act::Help
        | Act::Quit
        | Act::CycleOverview
        | Act::ShowOverview
        | Act::ShowOutline
        | Act::ExplainChange
        | Act::StopAgent
        | Act::ReadChange
        | Act::CheckChange
        | Act::AcceptDecision
        | Act::CommentDecision
        | Act::AskAboutDecision
        | Act::SuggestFix
        | Act::UndoDecision
        | Act::SendFixes
        | Act::ShowDetails
        | Act::ScrollProofDown
        | Act::ScrollProofUp
        | Act::NextProof
        | Act::PrevProof
        | Act::CopyMap
        | Act::ShowMap
        | Act::OpenPicker
        | Act::OpenTerminal
        | Act::ToggleWatch
        | Act::TakeCheckpoint
        | Act::SinceCheckpoint
        | Act::OpenReview
        | Act::ReviewPull
        | Act::ReviewPost
        | Act::SinceLastReview
        | Act::WholeReview
        | Act::ClearResolved
        | Act::SendOpenThreads
        | Act::ConfirmSendOpenThreads
        | Act::ToggleMouse
        | Act::ToggleStatusBar
        | Act::ToggleHighlight
        | Act::ToggleWhitespace
        | Act::ToggleLineNumbers
        | Act::ToggleHunkHeaders
        | Act::ToggleCopyDecorations
        | Act::ToggleSyntax
        | Act::CycleLayout
        | Act::CycleIndicators
        | Act::CycleModifiedLines
        | Act::CycleShows
        | Act::CycleTheme => On::Page,
        Act::Search
        | Act::Comments
        | Act::FilterTree
        | Act::CommentedFiles
        | Act::ToggleAllFiles
        | Act::NextThread
        | Act::PrevThread
        | Act::NextFile
        | Act::PrevFile
        | Act::NextChange
        | Act::PrevChange => On::Elsewhere,
        _ => On::Diff,
    }
}

impl Overview {
    fn new(from: From, sides: Sides) -> Self {
        let mut page = Page::default();
        page.turn(true);
        Self {
            page,
            output: None,
            shown: true,
            from,
            left_at: 0,
            opened: false,
            gather: Arc::new(Gather::default()),
            sides: Arc::new(sides),
            given: 0,
            list_given: 0,
            joined: 0,
            told: 0,
            placed: 0,
            listed: None,
            asking: None,
            summary: None,
            settled: None,
            sheet: None,
            others: Arc::default(),
            others_told: Arc::default(),
            deciding: Vec::new(),
            in_parts: None,
            came: Vec::new(),
            is_settled: true,
            places_settled: true,
            proving: None,
            asked_after: 0,
            kept: false,
            agent_looked_for: false,
            decide_later: false,
            reads: None,
            purpose: Asked::default(),
            asked: None,
            first_asked: FirstAsked::No,
            drawn: Instant::now(),
            subject: None,
            pieces: None,
            pieces_made: 0,
            pieces_said: None,
            piece: None,
            size: Size::default(),
            dropping: None,
            pace: None,
        }
    }

    /// What was found of what shows is of another piece, or of the list:
    /// it's found again.
    fn forget_said(&mut self) {
        self.told = 0;
        (self.settled, self.sheet) = (None, None);
        self.kept = false;
        self.came.clear();
    }

    /// What's kept may be other now: it's read again.
    pub(super) fn find_again(&mut self) {
        self.told = 0;
    }

    /// The diff as a whole is `subject`: its pieces are found again.
    pub(super) fn is_of(&mut self, subject: &Subject) {
        if self.subject.as_ref() != Some(subject) {
            self.subject = Some(subject.clone());
            self.told = 0;
        }
    }

    /// Whether the page lists the pieces, and not one's decisions.
    pub(super) fn lists_pieces(&self) -> bool {
        self.piece.is_none()
            && self
                .pieces
                .as_ref()
                .is_some_and(|pieces| !pieces.is_empty())
    }

    /// The piece shown, by its place among them, and how many there are.
    fn piece_at(&self) -> Option<(usize, usize)> {
        let (piece, pieces) = (self.piece.as_ref()?, self.pieces.as_ref()?);
        let at = pieces
            .iter()
            .position(|made| made.piece.files == piece.files)?;
        Some((at, pieces.len()))
    }

    /// When the page was last drawn.
    pub(super) fn drawn(&self) -> Instant {
        self.drawn
    }

    /// What a check printed, when that shows in place of the page.
    pub(super) fn output(&mut self) -> Option<&mut Output> {
        self.output.as_mut()
    }

    /// What the title says of the page: how far it is, and that there's more
    /// of it.
    pub(super) fn note(&self) -> Option<String> {
        let details = !self.page.decides();
        let piece = self.piece.as_ref().zip(self.piece_at());
        if let Some((piece, (at, of))) = piece.filter(|_| !details) {
            let name = escape(piece.name.as_bytes());
            return Some(format!("piece {} of {of} · {name}", at + 1));
        }
        match self.page.reading() {
            Some(reading) => Some(escape(reading.as_bytes())),
            None if !details => None,
            // The map across the page covers what's below.
            None if self.page.below() > 0 && !self.page.shows_map() => {
                Some("details · more below".to_owned())
            }
            None => Some("details".to_owned()),
        }
    }

    /// What there's to decide is of the files as they are.
    pub(super) fn is_settled(&self) -> bool {
        self.is_settled
    }

    pub(super) fn shows_output(&self) -> bool {
        self.output.is_some()
    }

    /// What files are read with from now on is `sides`.
    fn renew(&mut self, sides: Sides) {
        drop_later(std::mem::replace(&mut self.sides, Arc::new(sides)));
    }

    /// The lines of every file listed are counted.
    fn counted(&self) -> bool {
        self.listed.is_some_and(|(.., counted)| counted)
    }

    pub(super) fn page(&mut self) -> &mut Page {
        &mut self.page
    }

    /// The places to look at.
    pub(super) fn places(&self) -> Vec<At> {
        self.page.places().map(|spot| spot.at.clone()).collect()
    }

    /// The files of the part of the change at `path`.
    pub(super) fn part_files(&self, path: &BString) -> Option<Arc<HashSet<BString>>> {
        self.page.part_files(path)
    }

    /// Whether the row selected is the one that gets the change explained.
    pub(super) fn explains(&self) -> bool {
        matches!(self.page.goes(), Some(Goes::Explain))
    }

    /// What the change is worth checking for.
    pub(super) fn suggests(&self) -> Option<&(Check, Vec<Cause>)> {
        self.page.suggests()
    }

    /// Whether the row selected is the one that gets it checked.
    pub(super) fn checks(&self) -> bool {
        matches!(self.page.goes(), Some(Goes::Check))
    }

    /// Whether what's selected opens anything, and what it says isn't what
    /// comes first.
    pub(super) fn opens_something(&self) -> bool {
        let (covers, _) = self.page.has_deeper();
        self.page.goes().is_some() && !covers
    }

    /// What `enter` does with what's selected, after `opens`.
    pub(super) fn opens(&self) -> &'static str {
        match self.page.goes() {
            Some(Goes::Part { .. }) => " its files",
            Some(Goes::Decision(_)) => " it here",
            _ if self.page.has_deeper().1 => " its places",
            _ if self.page.decides() => " it in the diff",
            _ => "",
        }
    }

    /// The hint of `esc`: what it goes back to.
    pub(super) fn esc_goes(&self) -> String {
        format!("esc {}", self.page.esc_goes())
    }

    /// Whether the page shows what there's to decide, and not the details.
    pub(super) fn shows_decisions(&self) -> bool {
        self.page.decides()
    }

    /// Whether the page shows, with the box of a decision open.
    pub(super) fn writes(&self) -> bool {
        self.shown && self.page.writes()
    }

    /// Whether the user's told on screen, for the first time, how their
    /// prompts are kept. From then on they were.
    pub(super) fn tells(&mut self) -> bool {
        let tells = self.shown
            && self.output.is_none()
            && self.first_asked == FirstAsked::Yes
            && self.page.notice_seen();
        if tells {
            self.first_asked = FirstAsked::Told;
        }
        tells
    }
}

impl App {
    /// `:`: the overview, then the outline, then the files again. An
    /// outline that doesn't show, the tree hidden or the comments in its
    /// place, shows.
    pub(super) fn cycle_overview(&mut self) {
        let on_page = self.overview_shown();
        if self.piped {
            self.message(WHOLE_FILES);
        } else if !self.tree.outlined() {
            self.open_overview();
        } else if self.show_outline() {
            if on_page {
                // The outline alone takes less reading.
                self.end_overview();
                self.read_uses();
            }
            self.say_outline();
        } else {
            self.leave_outline();
        }
    }

    /// The overview's page, or the files again from it.
    pub(super) fn toggle_overview(&mut self) {
        if self.piped {
            return self.message(WHOLE_FILES);
        }
        if self.overview_shown() {
            return self.close_overview();
        }
        let Some(overview) = &mut self.overview else {
            return self.open_overview();
        };
        overview.shown = true;
        if std::mem::take(&mut overview.decide_later) {
            self.decide_again();
        }
        self.forget_land();
        self.message = None;
        self.dirty = true;
        self.kept = false;
    }

    /// The outline, or the files again from it.
    pub(super) fn toggle_outline(&mut self) {
        let on_page = self.overview_shown();
        if self.show_outline() {
            if on_page {
                // The outline alone takes less reading.
                self.end_overview();
                self.read_uses();
            }
            self.say_outline();
        } else if !self.piped {
            self.leave_outline();
        }
    }

    fn open_overview(&mut self) {
        let from = From {
            pane: self.pane,
            tree_shown: self.tree_shown,
            place: self.place(),
            tree: self.changed_tree().here(),
        };
        self.start_outline();
        self.overview = Some(Box::new(Overview::new(from, Sides::new(self.snapshots))));
        // For what the page says of asking one.
        if self.agent_found {
            self.list_agents();
        } else {
            self.errands.push(Errand::FindAgent(self.find_agent));
        }
        self.decide_again();
        self.message = None;
        self.dirty = true;
    }

    /// Whether there's an overview, its page shown or left for the outline.
    pub(crate) fn overview_open(&self) -> bool {
        self.overview.is_some()
    }

    /// What an agent asked to would read of the change, once its lines are
    /// counted.
    pub(super) fn overview_reads(&self) -> Option<Reads> {
        let overview = self.overview.as_ref()?;
        let piece = overview.piece.as_ref().map(|piece| piece.reads);
        piece.or(overview.reads)
    }

    /// Shows the page of the piece at `at` of the list.
    pub(super) fn open_piece(&mut self, at: usize) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        let piece = overview.pieces.as_ref().and_then(|pieces| pieces.get(at));
        let Some(piece) = piece.map(|made| made.piece.clone()) else {
            return;
        };
        overview.piece = Some(piece);
        overview.forget_said();
        self.forget_explained();
        self.run_work.push(RunWork::Kept(Then::Opened));
        self.dirty = true;
    }

    /// Back from a piece's page to the list of them.
    pub(super) fn back_to_pieces(&mut self) {
        if let Some(overview) = &mut self.overview {
            overview.piece = None;
            overview.forget_said();
            overview.page.turn(true);
        }
        self.forget_explained();
        // What shows is the change as a whole again, not the piece left.
        self.run_work.push(RunWork::Kept(Then::Opened));
        self.dirty = true;
    }

    /// The piece whose page shows, from 1, and how many there are.
    pub(super) fn piece_shown(&self) -> Option<(usize, usize)> {
        let (at, of) = self.overview.as_ref()?.piece_at()?;
        Some((at + 1, of))
    }

    /// Whether a piece's page shows.
    pub(super) fn shows_piece(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| o.piece.is_some())
    }

    /// Whether the page is on screen, under whatever is open over it.
    pub(crate) fn overview_shown(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| o.shown)
    }

    /// `esc` on the page: back to where the user was.
    fn close_overview(&mut self) {
        let Some(overview) = self.overview.take() else {
            return;
        };
        let over = self.outline_over;
        self.end_outline();
        match over {
            Some(side) => self.enter_all_files(side),
            None => self.tree.go_back(overview.from.tree),
        }
        if let Some(place) = overview.from.place {
            self.go_to_place(place);
        }
        if self.tree_shown != overview.from.tree_shown {
            self.show_tree(overview.from.tree_shown);
        }
        self.pane = overview.from.pane;
        overview.sides.stop();
        drop_later((overview.gather, overview.sides));
        self.dirty = true;
        self.kept = false;
    }

    /// The page makes way for what's under it, which can go back to it.
    pub(super) fn leave_overview(&mut self) {
        if !self.overview_shown() {
            return;
        }
        let left_at = self.jumps.len();
        if let Some(overview) = &mut self.overview {
            (overview.shown, overview.left_at) = (false, left_at);
            overview.opened = false;
            overview.output = None;
        }
        self.dirty = true;
        self.kept = false;
    }

    /// The tree is the files again: the overview goes.
    pub(super) fn end_overview(&mut self) {
        if let Some(overview) = self.overview.take() {
            overview.sides.stop();
            drop_later((overview.gather, overview.sides));
            self.tree.read_whole(false);
            if overview.piece.is_some() {
                // What shows is the change as a whole again.
                self.run_work.push(RunWork::Kept(Then::Opened));
                self.forget_explained();
            }
            self.dirty = true;
        }
    }

    /// `backspace`: back to the page, when nothing was jumped from since it
    /// was left. False elsewhere.
    pub(super) fn back_to_overview(&mut self) -> bool {
        // The tree's keys move in what the page opened.
        let tree = self.pane == Pane::Tree;
        let Some(overview) = &mut self.overview else {
            return false;
        };
        if overview.shown || !(tree || self.jumps.len() <= overview.left_at) {
            return false;
        }
        overview.shown = true;
        if std::mem::take(&mut overview.decide_later) {
            self.decide_again();
        }
        self.forget_land();
        if self.tree.limited() && !self.tree.commented() {
            self.tree.set_commented(None);
        }
        self.dirty = true;
        self.kept = false;
        true
    }

    /// Whether `esc` goes back to the overview once nothing nearer is left to
    /// back out of: it opened the code that shows, and no jump was made since.
    pub(super) fn esc_leads_back(&self) -> bool {
        let overview = self.overview.as_ref().filter(|o| !o.shown && o.opened);
        self.lens.is_none() && overview.is_some_and(|o| self.jumps.len() <= o.left_at)
    }

    /// Whether [`App::back_to_overview`] would go there.
    pub(super) fn can_go_back_to_overview(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| !o.shown)
    }

    /// What the next `backspace` goes to while there's an overview to go
    /// back to, in a word: that, or over a jump made since. `None` without
    /// one, and while the key is something else's: a question's, or text's
    /// being written.
    pub(super) fn goes_back_to(&self) -> Option<&'static str> {
        let overview = self.overview.as_ref().filter(|o| !o.shown)?;
        let writing = self.doc.writing().is_some()
            || self.tree.editing
            || self.panel.as_ref().is_some_and(|panel| panel.editing)
            || self.search.as_ref().is_some_and(|search| search.editing);
        if self.confirm.is_some() || writing {
            return None;
        }
        let there = self.pane == Pane::Tree || self.jumps.len() <= overview.left_at;
        Some(if there { "overview" } else { "back" })
    }

    /// What the pool reads files for, besides the outline.
    pub(crate) fn overview_sides(&self) -> Option<Arc<Sides>> {
        self.overview.as_ref().map(|o| Arc::clone(&o.sides))
    }

    /// The files, or the diff's settings, are others.
    pub(super) fn overview_stale(&mut self) {
        let snapshots = self.snapshots;
        if let Some(overview) = &mut self.overview {
            overview.sides.stop();
            overview.renew(Sides::new(snapshots));
            overview.listed = None;
            (overview.is_settled, overview.places_settled) = (false, false);
            overview.asked_after = next_ask();
            overview.proving = None;
            overview.page.prove_again();
        }
    }

    /// Takes what a worker read of `file` for the overview. False when it
    /// was asked for before there was one, and so is to be read again.
    pub(super) fn overview_read(&mut self, file: usize, read: &mut Result<Read, String>) -> bool {
        let Some(overview) = &mut self.overview else {
            return true;
        };
        let facts = match read {
            Ok(read) => match read.facts.take() {
                Some(facts) => *facts,
                None => return false,
            },
            // What it was before isn't so any more.
            Err(_) => Facts::unread(),
        };
        let path = self.doc.document.files()[file].change().path.clone();
        overview.gather.read(path, facts);
        overview.given += 1;
        // The one this is of is still to be taken out.
        let last = self.tree.left_of().is_some_and(|(left, _)| left <= 1);
        self.dirty |= overview.shown && (last || overview.drawn.elapsed() >= WHILE_READING);
        true
    }

    /// Before a frame of the page: hands over the list once it's another,
    /// asks for what's due and says how far the rest is.
    pub(super) fn sync_overview(&mut self) {
        if !self.overview_shown() {
            return;
        }
        self.sync_purpose();
        self.sync_deciding();
        self.sync_proofs();
        // Every file says something of the change, such as a migration, and
        // whether what there's to decide is still so.
        if self.tree.read_whole(true) {
            self.read_uses();
        }
        let files = self.doc.document.files();
        let counts = (self.doc.document.counts_version(), self.enumerating);
        let Some(overview) = &mut self.overview else {
            return;
        };
        let listed = || (files.iter()).filter(|entry| matches!(entry.source(), Source::Repo));
        if overview.listed.is_none_or(|(of, ..)| of != counts) {
            let counted = !self.enumerating && listed().all(|entry| entry.counts().is_some());
            let due = (overview.listed).is_none_or(|(_, at, _)| at.elapsed() >= WHILE_COUNTING);
            if counted || due {
                let list = listed()
                    .map(|entry| (entry.change().clone(), entry.counts().unwrap_or_default()));
                overview.gather.list(list.collect());
                overview.given += 1;
                overview.list_given = overview.given;
                overview.reads = None;
                overview.listed = Some((counts, Instant::now(), counted));
            }
        }
        let Some(links) = self.tree.links() else {
            return;
        };
        let counted = overview.counted();
        let left = (self.tree.left_of()).filter(|_| !self.outline_pass && !self.enumerating);
        // What's read is put together once it all is, and the list at once.
        let whole = counted && left.is_some_and(|(left, _)| left == 0);
        let summary = self.grouping.summary();
        // The list says nothing of the piece last shown, but a run of it may
        // have changed what's kept of it.
        let said = summary.filter(|_| !overview.lists_pieces());
        let due = if whole {
            overview.given > overview.told
                || !same(overview.summary.as_ref(), summary)
                || overview.others != overview.others_told
        } else {
            overview.list_given > overview.joined
        };
        // What takes the longest comes after the rest.
        let places = whole && !due && overview.given > overview.placed;
        if overview.asking.is_none() && (due || places) {
            overview.joined = overview.given;
            if whole {
                overview.told = overview.given;
                overview.summary = summary.cloned();
                overview.others_told = Arc::clone(&overview.others);
            }
            if places {
                overview.placed = overview.given;
            }
            let now: Vec<Changed> = if whole {
                self.tree.changes()
            } else {
                Vec::new()
            };
            overview.asking = Some(OverviewJob {
                id: next_ask(),
                gather: Arc::clone(&overview.gather),
                links: Arc::clone(links),
                whole: whole.then(|| Arc::clone(&overview.sides)),
                places,
                summary: said.cloned(),
                now: Arc::new(now),
                subject: overview.subject.clone(),
                only: (overview.piece.as_ref())
                    .map(|piece| Arc::new(piece.files.iter().cloned().collect())),
                others: Arc::clone(&overview.others),
            });
        }
        let files = listed().count();
        let reading = if self.enumerating {
            Some("listing files…".to_owned())
        } else if !counted {
            Some("counting lines…".to_owned())
        } else {
            match left {
                Some((0, _)) if overview.asking.is_some() => Some("reading…".to_owned()),
                Some((0, _)) => None,
                Some((left, of)) => Some(format!(
                    "reading {} of {} files",
                    thousands(of - left),
                    thousands(of)
                )),
                None => Some(format!("reading {} files", thousands(files))),
            }
        };
        overview.page.set_reading(reading);
        overview.drawn = Instant::now();
    }

    /// Gives the page what one decides by.
    pub(super) fn sync_deciding(&mut self) {
        self.relate_checkout();
        self.count_newer();
        self.count_since();
        let asked = self.page_asked();
        let (sheet, said) = self.page_says();
        let summed = self.page_summed(&sheet);
        let made = self.sync_pieces();
        let layout = self.doc.layout;
        let Some(overview) = &mut self.overview else {
            return;
        };
        self.tree.set_to_decide(said.to_decide());
        overview.sheet = Some(sheet);
        let listing = overview.lists_pieces();
        let page = &mut overview.page;
        page.set_unsettled(!overview.places_settled);
        page.set_summed(summed);
        page.set_asked(asked);
        page.say(said);
        if made || page.lists_pieces() != listing {
            let said = overview.pieces_said.as_ref().filter(|_| listing);
            page.set_pieces(said.map(|said| said.listed.clone()));
        }
        let lost = page.lost_writing();
        page.set_layout(layout);
        if lost {
            self.message("the decision you were writing of is gone; nothing decided");
        }
    }

    /// Asks for the next code that the page has none of yet.
    fn sync_proofs(&mut self) {
        let Some(overview) = self.overview.as_ref().filter(|o| o.proving.is_none()) else {
            return;
        };
        let Some((id, places)) = overview.page.unproved() else {
            return;
        };
        let wanted = places.into_iter().map(|place| Wanted {
            change: (self.listed_entry(place.path.as_ref()))
                .map(|file| self.doc.document.files()[file].change().clone()),
            place,
        });
        let proving = (next_ask(), id, Arc::new(wanted.collect()));
        if let Some(overview) = &mut self.overview {
            overview.proving = Some(proving);
        }
    }

    /// Takes a worker's answer of the code of a decision.
    pub(super) fn proof_read(&mut self, id: u64, excerpts: Vec<Excerpt>) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        if let Some((_, id, wanted)) = overview.proving.take_if(|(of, ..)| *of == id) {
            let places = wanted.iter().map(|wanted| wanted.place.clone());
            (overview.page).prove(id, places.collect(), Proof::new(excerpts));
            // Drawn again whether it's on screen or not: what's next is
            // asked for as that is.
            self.dirty |= overview.shown;
        }
    }

    /// Finds what says what the change is for, or asks a worker.
    fn sync_purpose(&mut self) {
        let mode = (self.reviewing.mode.as_ref()).filter(|_| !self.reviewing.shows_plain());
        let description = (self.comments.as_ref()).and_then(|c| c.description());
        let label = mode.map(|mode| mode.label.clone());
        let says = match (mode, &self.selected) {
            (Some(mode), _) => {
                let title = mode.session.title.as_deref().unwrap_or(&mode.label);
                Says::Review(title.to_owned(), description.unwrap_or_default().to_owned())
            }
            // Paths compared outside git aren't revisions.
            (None, Some((revisions, _)))
                if self.versions.is_none() && !revisions.revs.is_empty() =>
            {
                Says::Commits(revisions.clone(), self.diffs)
            }
            _ => Says::Nothing,
        };
        let Some(overview) = &mut self.overview else {
            return;
        };
        if overview.purpose.of.as_ref() == Some(&says) {
            return;
        }
        overview.purpose.job = None;
        overview.page.set_authors(None);
        match &says {
            Says::Review(title, description) => {
                let purpose = Purpose::review(title, description);
                overview.page.set_purpose(purpose);
                overview
                    .page
                    .set_authors(label.map(|of| escape(of.as_bytes())));
            }
            Says::Nothing => overview.page.set_purpose(Purpose::Nothing),
            Says::Commits(revisions, _) => {
                overview.purpose.job = Some((next_ask(), revisions.clone()));
            }
        }
        overview.purpose.of = Some(says);
    }

    /// What the page wants of the pool.
    pub(super) fn overview_jobs(&self) -> impl Iterator<Item = Job> {
        let overview = self.overview.as_ref().filter(|o| o.shown);
        let purpose = overview.and_then(|o| o.purpose.job.clone());
        let purpose = purpose.map(|(id, revisions)| Job::Purpose { id, revisions });
        let model = overview.and_then(|o| o.asking.clone());
        let proof = overview.and_then(|o| o.proving.as_ref());
        let proof = proof.map(|(id, _, wanted)| Job::Proof {
            id: *id,
            wanted: Arc::clone(wanted),
        });
        (proof.into_iter())
            .chain(purpose)
            .chain(model.map(Job::Overview))
    }

    /// Takes a worker's answer of what the page says.
    pub(super) fn overview_made(&mut self, id: u64, mut model: Model) {
        let snapshots = self.snapshots;
        let Some(overview) = &mut self.overview else {
            return;
        };
        let Some(job) = overview.asking.take_if(|job| job.id == id) else {
            return;
        };
        // Asked for before another piece, or the list, showed: it's asked
        // for again.
        let piece = overview.piece.as_ref().map(|piece| &piece.files);
        let of = |files: &Vec<BString>| {
            job.only.as_deref().is_some_and(|only| {
                only.len() == files.len() && files.iter().all(|path| only.contains(path))
            })
        };
        let other = match piece {
            Some(files) => !of(files),
            None => job.only.is_some(),
        };
        if other {
            (overview.told, overview.joined) = (0, 0);
            self.dirty |= overview.shown;
            return;
        }
        let placed = model
            .told
            .as_ref()
            .is_some_and(|told| told.places.is_some());
        if placed && overview.given == overview.placed {
            // All of it is read: what it was read with goes.
            overview.renew(Sides::new(snapshots));
        }
        let counted = overview.counted();
        if counted && overview.list_given <= overview.joined {
            overview.reads = model.reads;
        }
        // Asked for since the files last changed, with all of them read.
        let current = id > overview.asked_after && model.told.is_some();
        overview.is_settled |= current && model.settled.is_some();
        overview.settled = (model.settled.take()).or_else(|| overview.settled.take());
        overview.places_settled |= current && placed;
        if let Some(pieces) = model.pieces.take() {
            // A piece whose files are others now is another piece.
            let shown = |piece: &Piece| pieces.iter().any(|made| made.piece.files == piece.files);
            if overview.piece.as_ref().is_some_and(|piece| !shown(piece)) {
                overview.piece = None;
            }
            overview.pieces = Some(pieces);
            overview.pieces_made += 1;
            overview.size = model.size;
        }
        overview.page.set_model(model, counted);
        self.dirty |= overview.shown;
        self.sync_looked();
        // One asked for before how much it sends was known.
        self.run_once_listed();
    }

    /// Takes a worker's answer of what the change is for.
    pub(super) fn purpose_read(&mut self, id: u64, purpose: Purpose) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        if overview.purpose.job.take_if(|job| job.0 == id).is_some() {
            overview.page.set_purpose(purpose);
            self.dirty |= overview.shown;
        }
    }

    /// Input while the page shows with nothing open over it.
    pub(super) fn overview_input(&mut self, input: &Input) -> Option<Action> {
        let (x, y) = self.page_at();
        let overview = self.overview.as_mut()?;
        let page = &mut overview.page;
        match *input {
            Input::Key(key, mods) if overview.output.is_some() => {
                return self.output_key(key, mods);
            }
            Input::Key(key, mods) => return self.overview_key(key, mods),
            Input::Scroll { delta, .. } if overview.output.is_some() => {
                let rows = isize::from(delta) * super::WHEEL_ROWS;
                if let Some(output) = &mut overview.output {
                    output.scroll(rows);
                }
            }
            _ if overview.output.is_some() => {}
            Input::Click { x: cx, y: cy }
            | Input::ShiftClick { x: cx, y: cy }
            | Input::PeekClick { x: cx, y: cy }
            | Input::RightClick { x: cx, y: cy } => {
                let at = (
                    usize::from(cx).checked_sub(x),
                    usize::from(cy).checked_sub(y),
                );
                let on_page = usize::from(cy) + 1 < self.screen.height();
                // A click on a key in the decision's pane presses it.
                let key = (at.0.zip(at.1))
                    .filter(|_| on_page && matches!(input, Input::Click { .. }))
                    .and_then(|(x, y)| Chord::parse(&page.key_at(x, y)?).ok());
                if let Some(chord) = key {
                    return self.overview_key(chord.key, chord.mods);
                }
                if let (Some(x), Some(y)) = at
                    && on_page
                    && page.click(x, y)
                    && matches!(input, Input::Click { .. })
                {
                    return self.open_entry();
                }
            }
            Input::Scroll {
                delta,
                x: wx,
                y: wy,
            } => {
                let at = (
                    usize::from(wx).saturating_sub(x),
                    usize::from(wy).saturating_sub(y),
                );
                page.wheel(isize::from(delta) * super::WHEEL_ROWS, at);
            }
            Input::Drag { .. }
            | Input::Release { .. }
            | Input::Background { .. }
            | Input::Paste(_) => {}
        }
        None
    }

    fn overview_key(&mut self, key: Key, mods: Mods) -> Option<Action> {
        let page = self.overview.as_mut()?.page();
        let way = match key {
            _ if mods != Mods::NONE => None,
            Key::Up => Some(Way::Up),
            Key::Down => Some(Way::Down),
            Key::Left => Some(Way::Left),
            Key::Right => Some(Way::Right),
            _ => None,
        };
        if let Some(way) = way {
            page.go(way);
            return None;
        }
        let action = if key == Key::Esc {
            Act::Cancel
        } else {
            let own = self.keys.overview_action(key, mods);
            own.or_else(|| self.keys.action(false, key, mods))?
        };
        if action == Act::EditDraft {
            if self.edits_decision() {
                self.decide(action);
                return None;
            }
            // With nothing of the user's to edit, it's the diff's `e`.
            return self.act(Act::Edit);
        }
        let page = self.overview.as_mut()?.page();
        let screen = page.proof_height().cast_signed();
        match action {
            Act::MarkViewed => self.mark_place(),
            Act::FixWithAgent => self.decide(action),
            Act::CommentInEditor => return self.asked_to_edit().map(Action::EditAsked),
            Act::ScrollDown => page.step(1),
            Act::ScrollUp => page.step(-1),
            Act::Top => page.step(isize::MIN),
            Act::Bottom => page.step(isize::MAX),
            Act::PageDown if page.decides() => page.scroll_proof(screen),
            Act::PageUp if page.decides() => page.scroll_proof(-screen),
            Act::HalfPageDown if page.decides() => page.scroll_proof(screen / 2),
            Act::HalfPageUp if page.decides() => page.scroll_proof(-screen / 2),
            Act::PageDown | Act::HalfPageDown => page.page(true),
            Act::PageUp | Act::HalfPageUp => page.page(false),
            Act::Open => return self.open_selected(key == Key::Enter),
            Act::Collapse => drop(page.shallower() || page.close_fold()),
            // Back out of what's over the decisions or the details, to the
            // change itself, which has the map, then of the page.
            Act::Cancel | Act::JumpBack if page.shows_map() => drop(page.shallower()),
            Act::Cancel | Act::JumpBack if !page.decides() => page.turn(true),
            Act::Cancel | Act::JumpBack if page.shallower() => {}
            Act::Cancel | Act::JumpBack if page.esc_shows_map() => drop(page.select_change()),
            Act::Cancel | Act::JumpBack if self.shows_piece() => self.back_to_pieces(),
            Act::Cancel | Act::JumpBack => self.close_overview(),
            Act::Quit if !mods.contains(Mods::CTRL) => self.close_overview(),
            action => return self.act(action),
        }
        None
    }

    /// `enter`, or with `enter` unset a key that only goes deeper, on what's
    /// selected: the decision's code where that doesn't show, then its file;
    /// for the change itself what's next, or the map.
    fn open_selected(&mut self, enter: bool) -> Option<Action> {
        let overview = self.overview.as_mut()?;
        let pieces = overview.page.decides() && overview.lists_pieces();
        if let Some(at) = overview.page.piece().filter(|_| pieces) {
            self.open_piece(at);
            return None;
        }
        let page = overview.page();
        let explains = matches!(page.goes(), Some(Goes::Explain | Goes::Check));
        if page.decides() && (page.on_part() || explains) && enter {
            return self.open_entry();
        }
        // Only `enter` asks for a run.
        if page.decides() && explains {
            page.deeper();
            return None;
        }
        if page.decides() && page.on_change() {
            if enter && page.said().done {
                return self.next_step();
            }
            // As the headline says.
            if enter && page.said().headline.key.is_some() {
                self.read_change();
                return None;
            }
            page.deeper();
            return None;
        }
        if page.decides() && page.deeper() {
            return None;
        }
        self.open_entry()
    }

    /// A key while what's said of the change shows whole.
    fn output_key(&mut self, key: Key, mods: Mods) -> Option<Action> {
        let action = match key {
            Key::Esc => Act::Cancel,
            _ => (self.keys.overview_action(key, mods))
                .or_else(|| self.keys.action(false, key, mods))?,
        };
        let overview = self.overview.as_mut()?;
        let output = overview.output.as_mut()?;
        let screen = output.height().cast_signed();
        match action {
            // `enter` is bound to that too.
            Act::ScrollDown => output.scroll(1),
            Act::ScrollUp => output.scroll(-1),
            Act::PageDown => output.scroll(screen),
            Act::PageUp => output.scroll(-screen),
            Act::HalfPageDown => output.scroll(screen / 2),
            Act::HalfPageUp => output.scroll(-screen / 2),
            Act::Top => output.scroll(isize::MIN),
            Act::Bottom => output.scroll(isize::MAX),
            Act::Quit if mods.contains(Mods::CTRL) => return Some(Action::Quit),
            Act::Cancel | Act::JumpBack | Act::Open | Act::Quit => overview.output = None,
            _ => {}
        }
        None
    }

    /// Whether `action` does anything on the page, if that shows.
    pub(super) fn applies_on_page(&self, action: Act) -> bool {
        !self.overview_shown() || on_page(action) != On::Diff
    }

    /// Before `action` is done: the page makes way for it if it has to.
    /// False when it's for the diff, which the page is over.
    pub(super) fn make_way(&mut self, action: Act) -> bool {
        if self.overview_shown() {
            match on_page(action) {
                On::Page => {}
                On::Elsewhere => self.leave_overview(),
                On::Diff => {
                    self.message(OVER_THE_DIFF);
                    return false;
                }
            }
        }
        true
    }

    /// `enter` on the page: the outline, on what the selected entry is.
    fn open_entry(&mut self) -> Option<Action> {
        let listed = self
            .overview
            .as_ref()
            .filter(|o| o.page.decides() && o.lists_pieces());
        if let Some(at) = listed.and_then(|overview| overview.page.piece()) {
            self.open_piece(at);
            return None;
        }
        let goes = self.overview.as_mut()?.page().goes()?;
        if let Goes::Page(page, name) = goes {
            let named = page.map(|at| {
                let overview = self.overview.as_mut()?;
                Some(overview.page().part_named(at)?.to_owned())
            });
            let opened = match &named {
                Some(None) => false,
                Some(Some(title)) => self.open_page(Some(title), name),
                None => self.open_page(None, None),
            };
            if !opened {
                let why = format!("{} for that", self.walk_reading());
                self.message(why);
            } else if self.tree.item() == Some(Item::Beside) {
                return self.open_beside(true);
            }
            return None;
        }
        if matches!(goes, Goes::Explain) {
            self.explain_or_read();
            return None;
        }
        if matches!(goes, Goes::Check) {
            self.check_change();
            return None;
        }
        if let (Goes::Decision(id), Some(overview)) = (&goes, &mut self.overview) {
            overview.page().select_decision(id);
            return None;
        }
        if let (Goes::Words, Some(overview)) = (&goes, &mut self.overview) {
            let (title, lines) = overview.page.words();
            overview.output = Some(Output::of(title.to_owned(), lines));
            return None;
        }
        if let Goes::Thread(root) = &goes {
            self.open_told(root);
            return None;
        }
        if matches!(goes, Goes::Outline) {
            self.leave_overview();
            if let Some(overview) = &mut self.overview {
                overview.opened = false;
            }
            self.tree.set_commented(None);
            self.tree.set_filter("");
            self.show_outline();
            self.say_outline();
            return None;
        }
        self.leave_to_code();
        match goes {
            Goes::Since => {
                self.show_outline();
                return self.toggle_since_review();
            }
            Goes::Part { name, paths } => {
                let said = format!("only {name} · esc shows the rest");
                let files = self.doc.document.files();
                let first = files.iter().position(|e| paths.contains(&e.change().path));
                self.tree.set_part(name, paths);
                self.land_in_outline(first, None);
                self.message(said);
            }
            Goes::File(path) => {
                let file = self.listed_entry(path.as_ref());
                self.land_in_outline(file, None);
            }
            Goes::Line { path, side, line } => {
                let file = self.listed_entry(path.as_bytes().into());
                let line = line.saturating_sub(1);
                if self.land_in_outline(file, None) {
                    self.land_at(side, line..line + 1, None);
                }
            }
            Goes::Words
            | Goes::Page(..)
            | Goes::Decision(_)
            | Goes::Thread(_)
            | Goes::Outline
            | Goes::Explain
            | Goes::Check => {}
            Goes::Change { path, id, place } => {
                let file = self.listed_entry(path.as_ref());
                if self.land_in_outline(file, Some(&id)) {
                    self.land_at(place.side, place.lines, None);
                }
            }
        }
        None
    }

    /// The page makes way for code that something on it opens, which `esc`
    /// comes back from.
    pub(super) fn leave_to_code(&mut self) {
        self.leave_overview();
        if let Some(overview) = &mut self.overview {
            overview.opened = true;
        }
        // The entries are of files, not of a walkthrough's pages.
        self.by_page = false;
        self.show_pages();
        self.tree.set_commented(None);
        self.tree.set_filter("");
    }

    /// Shows `file` in the diff and in the outline, on its change called `id`.
    /// The outline has the keys where it's beside the diff. False when the
    /// file isn't in the diff any more.
    pub(super) fn land_in_outline(
        &mut self,
        file: Option<usize>,
        id: Option<&dffy_core::outline::Id>,
    ) -> bool {
        self.forget_land();
        let Some(file) = file else {
            self.show_outline();
            self.message("that file isn't in the diff any more");
            return false;
        };
        self.doc.selection = None;
        self.doc.goto_file(file);
        self.show_outline();
        (self.tree).show_change(file, &self.doc.document.files()[file], id);
        // It would be over the code. A part's files are there to choose from.
        if !self.side_tree() && !self.tree.limited() {
            self.leave_panel();
        }
        true
    }

    /// `y` on the page: the walkthrough as Markdown, for a pull request, or
    /// the map where there's none.
    pub(super) fn copy_map(&mut self) -> Option<Action> {
        let shown = self.walk.as_ref().filter(|_| !self.shows_piece());
        if let (Some(shown), Some(walk)) = (shown, self.grouping.walkthrough()) {
            let text = markdown::walkthrough(walk, shown.left.as_ref());
            let parts = plural(walk.pages.len(), "part");
            return Some(Action::Copy {
                text: text.into_bytes(),
                note: format!("copied the walkthrough as Markdown: {parts}"),
            });
        }
        match self.overview.as_ref()?.page.map_markdown() {
            Ok((text, note)) => Some(Action::Copy {
                text: text.into_bytes(),
                note,
            }),
            Err(why) => {
                self.message(why);
                None
            }
        }
    }

    /// `m` on the page: the map across all of it, or why there's none.
    pub(super) fn show_map(&mut self) {
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        let page = overview.page();
        if page.show_map() {
            self.dirty = true;
            return self.message("the map across the page · esc goes back");
        }
        let why = (page.no_map()).map_or_else(
            || "no map while the page lists the pieces".to_owned(),
            std::borrow::Cow::into_owned,
        );
        self.message(why);
    }

    /// Where the page's first cell is on screen.
    pub(super) fn page_at(&self) -> (usize, usize) {
        (if self.framed() { 2 } else { 1 }, 1)
    }
}

/// Whether `a` and `b` are one and the same summary, or neither is any.
fn same(a: Option<&Arc<Summary>>, b: Option<&Arc<Summary>>) -> bool {
    a.map(Arc::as_ptr) == b.map(Arc::as_ptr)
}
