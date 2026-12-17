//! What the page opens on: what there's to decide before the change can go
//! in, as a list, and beside it the proof of the one selected, its code and
//! what goes wrong if it's wrong. Under the decisions, or alone before an
//! agent read the change, is what dffy is sure of ([`facts`]), folded into a
//! line where the list has no room for it. With no decision selected the map
//! is where the proof would be. The page's other sections are the details,
//! which this turns to and back.

pub(super) mod facts;
mod pieces;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dffy_core::bstr::ByteSlice as _;
use dffy_core::document::Side;
use dffy_core::view::Attributes;
use dffy_graph::Drawing;

use self::facts::Fact;
pub(in crate::tui) use self::facts::Ran;
pub(in crate::tui) use self::pieces::{Listed, Listing};
use super::{Block, Goes, Laid, Page, Piece, Purpose, Row, Way, bold, piece, row, strong};
use crate::columns::Columns as _;
use crate::render::{Layout, escape};
use crate::review::session::plural;
use crate::term::Grid;
use crate::theme::{Role, Style, Theme};
use crate::tui::overview::Part;
use crate::tui::overview::proof::{MARK, Place, Proof};
use crate::tui::textbox::TextBox;
use crate::tui::tree::{fit_left, fit_right};

/// A page this wide has the proof beside the list, so wide at least, as a
/// rule and at most, and this much between the two.
const BESIDE: usize = 100;
const LEAST_LIST: usize = 40;
const LIST: usize = 45;
const WIDE_LIST: usize = 68;
const BETWEEN: usize = 3;

/// A page this high has room to spare: one that isn't wide has the proof
/// under the list.
const HIGH: usize = 36;

/// The columns left of a decision, for the mark of the one selected, and
/// the most that what's at stake takes in a column of its own.
const MARKED: usize = 2;
const STAKE: usize = 16;

/// The most rows a decision takes in the list, and the sentence.
const SAYS: usize = 2;

/// The most rows of what its author would be asked, which is all of it on a
/// page that isn't narrow.
const ASKS: usize = 8;

/// The most rows of the box the user writes in that show, and how far its
/// text is in from what it asks.
const WRITES: usize = ASKS;
const BOXED: usize = 2;

/// A list this narrow has what's at stake on the same line as what happens.
const NARROW_LIST: usize = 60;

/// The rows a list keeps, whatever is said under it.
const LEFT: usize = 5;

/// The most columns of words that are read and not looked over.
const READ: usize = 90;

/// All the page says of the decisions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Said {
    pub headline: Headline,
    /// What an agent says the change is, escaped; `None` for what its
    /// authors say it is, or else for `name`.
    pub sentence: Option<String>,
    pub name: String,
    /// Why an agent that was to read it couldn't.
    pub failed: Vec<(String, Role)>,
    /// What its agent raised and took back, by title, escaped: listed with
    /// what was raised again in other words.
    pub withdrawn: Vec<String>,
    /// An agent read it, to the end or not.
    pub read: bool,
    /// Several read it now, side by side.
    pub reading: bool,
    /// The files that none read, as far as that's known.
    pub unread: Option<Arc<Vec<String>>>,
    /// Of a read that raised nothing, a row each, escaped, over the facts:
    /// that it was read and how often, and how much it had and opened.
    pub raised_none: Vec<(String, Role)>,
    /// What the review's CI says.
    pub checks: Vec<Ran>,
    /// Why nothing says whether it works: that no CI ran on it.
    pub works: Option<String>,
    /// Those still open first.
    pub decisions: Vec<Decision>,
    /// Those that no longer apply, as their code changed: in a fold at the
    /// foot, with no keys.
    pub gone: Vec<Decision>,
    /// Why dffy can't say that it can go in, though nothing's left.
    pub why: Option<String>,
    /// What to do, shown for the change itself.
    pub next: Vec<Step>,
    /// Nothing's left to decide, and `enter` does what's next.
    pub done: bool,
    /// The key that goes into what's selected.
    pub deeper: Option<String>,
    /// The key that draws the map across the page.
    pub whole: Option<String>,
    /// The keys that open the next place of a decision's code, and the one
    /// before.
    pub moves: (Option<String>, Option<String>),
    /// The keys that scroll its code, in words: `J and K`.
    pub scrolls: Option<String>,
    /// The key that selects the change itself again, which has the map.
    pub back: Option<String>,
}

/// Whether the change can go in, in a word.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Headline {
    /// `HOLD`.
    pub word: String,
    /// `None` says it quietly.
    pub loud: Option<Role>,
    /// The key to press.
    pub key: Option<String>,
    /// `5 decisions before this can go in`, or what the key does.
    pub says: String,
    /// Said at the right: the checks, and how much was read.
    pub notes: Vec<(String, Role)>,
}

/// Something to decide, its words escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Decision {
    /// Which it is, however often they're said again.
    pub id: String,
    /// `Customer data`.
    pub stake: String,
    pub says: String,
    /// What the user wrote on it, under what it says, each whose words to
    /// whom, `your comment`, and the words: all of them where there's room
    /// for them and its keys.
    pub yours: Vec<(String, String)>,
    /// More on it, under its code.
    pub note: Option<String>,
    pub wrong: Option<String>,
    /// What its author would be asked in the user's name, and the key for
    /// that.
    pub asks: Option<String>,
    /// What was decided: `✓`, in its color, and `accepted`, which the pane
    /// says dimmed, apart from the keys.
    pub made: Option<(&'static str, Role, String)>,
    /// Said after that in the pane, the last kept where there's no room for
    /// all: where it stands, what comes of it.
    pub after: Vec<String>,
    /// What there's to say of its code as it is now.
    pub doubt: Option<String>,
    /// Which of its run's two reads raised it: `raised by both reads`, or
    /// what each said where they disagree.
    pub reads: Vec<(String, Role)>,
    /// Its keys, and what each does.
    pub keys: Vec<Chip>,
    pub places: Vec<Place>,
    /// What else was raised in other words that shows as it, by its claim.
    pub merged: Vec<String>,
}

/// A key of a decision's, and what it does, in full and in a word or two
/// for a pane too narrow for all of them in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Chip {
    pub key: String,
    pub does: String,
    pub short: String,
    /// It acts. One that doesn't says why it can't, as words and not as a
    /// key: `f needs PR #8's head checked out`.
    pub works: bool,
}

/// What a decision is made a thread for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Made {
    Fix,
    /// A question to the author of a review.
    Ask,
    /// A draft of the user's that an agent writes the change for.
    Suggest,
    /// A note of the user's, which leaves it open.
    Note,
    /// A question to the user's agent, which leaves it open.
    Question,
}

/// What the user writes of the decision selected before it becomes a
/// thread, in its pane in place of its keys.
#[derive(Debug)]
pub(in crate::tui) struct Writing {
    /// [`Decision::id`].
    pub id: String,
    pub made: Made,
    pub text: TextBox,
    /// What `enter` and `esc` do with it, and what else there is to know of
    /// that.
    pub does: String,
    /// What's in it edits or adds to; `None` for a thread to start.
    pub edits: Option<Edits>,
}

/// What of the user's a decision's box changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum Edits {
    /// Their comment with this id, which said `was`: its text becomes the
    /// box's.
    Comment { id: String, was: String },
    /// The thread with this first comment: the box's text is a reply of
    /// theirs in it.
    Reply(String),
}

/// A thing to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Step {
    pub key: String,
    pub says: String,
}

/// What's in the list, by its place among others of the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    /// The line under what the change is that says what of the answer
    /// isn't used, while some decisions show as one with others.
    Merged,
    Fact(usize),
    Decision(usize),
    /// The fold over [`Said::gone`], and one of them, listed while it's
    /// open.
    Fold,
    Gone(usize),
    /// The line the facts under the decisions are folded into.
    Sure,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
pub(super) struct Board {
    said: Said,
    facts: Vec<Fact>,
    /// How many files couldn't be read for them.
    unread: usize,
    /// The facts under the decisions are folded into a line, as the list
    /// hasn't room for them all, and that fold is open.
    folds: bool,
    sure_open: bool,
    /// The headline drawn says what the review's CI says, which the facts
    /// then leave out.
    ran_above: bool,
    /// It's what the page shows, and not the details.
    shown: bool,
    /// What's selected of the list, by [`Board::id`], and where it was in
    /// it; `None` for the change itself.
    selected: Option<(String, usize)>,
    /// The decision selected as it was on screen, or as the user went to
    /// it: by its id, what it says.
    drawn: Option<(String, String)>,
    /// Of the fact selected, which place's code shows, and whether the keys
    /// go through its places.
    place: usize,
    inside: bool,
    /// On a page with room for one of them, the proof shows.
    over: bool,
    /// The map's box selected, when the keys are the map's.
    boxed: Option<usize>,
    /// The map is drawn across the page, over all else, and what was
    /// selected of the list under it.
    whole: bool,
    covered: Option<(String, usize)>,
    /// The code's first row that shows, once the user scrolled it.
    scroll: Option<usize>,
    /// Of the decision selected, which place of its code is open; of one
    /// that no longer applies, which place `enter` opens.
    open: usize,
    /// The fold over those that no longer apply is open.
    unfolded: bool,
    /// The line of the decision's code last clicked, by path, side and
    /// number from 1, which `enter` opens.
    line: Option<(String, Side, usize)>,
    words: Option<Worded>,
    /// The code that was read, by [`Board::code`].
    proofs: HashMap<String, Proved>,
    map: Option<MapPane>,
    /// Whether the map can be drawn in so many columns and rows.
    draws: HashMap<(usize, usize), bool>,
    /// The list's rows of the facts, by [`Board::fact_rows`], made again
    /// only once what's said or the facts are other.
    fact_rows: HashMap<FactsOf, Rc<FactRows>>,
    /// How many times they were made.
    #[cfg(test)]
    made_facts: usize,
    /// How the viewer's diff is drawn.
    layout: Option<Layout>,
    at: Areas,
    writing: Option<Writing>,
    /// The pieces of a change too large to read at once, while the page
    /// lists them, and the one selected.
    pieces: Option<Listed>,
    piece: usize,
}

/// What the list's rows of the facts are made for: so many columns, the
/// headline saying what the review's CI says, the fold over the facts open,
/// and that over those that no longer apply.
type FactsOf = (usize, bool, bool, bool);

/// The list's rows of the facts, and how many the decisions over them take.
#[derive(Debug)]
struct FactRows {
    /// With every decision open and a row after each, so that deciding one
    /// moves nothing under it.
    decisions: usize,
    /// Each with which fact it is.
    facts: Vec<(Option<usize>, Vec<Row>)>,
    /// All the rows of [`FactRows::facts`].
    rows: usize,
    /// The line they fold into, and what's bad news under it.
    fold: Vec<Row>,
}

/// What's said of the decision selected above its code, in so many columns
/// and at most so many rows, with the key back to the map or not, as it was
/// when that was made.
type Worded = (Decision, (usize, usize, bool), Vec<Row>);

#[derive(Debug)]
struct Proved {
    places: Vec<Place>,
    proof: Proof,
    /// It may be other code now.
    stale: bool,
}

/// The map, laid out for a pane, or across the page.
#[derive(Debug)]
struct MapPane {
    of: (usize, usize, bool),
    laid: Laid,
}

#[derive(Debug, Clone, Default)]
struct Area {
    columns: Range<usize>,
    rows: Range<usize>,
}

impl Area {
    fn has(&self, x: usize, y: usize) -> bool {
        self.columns.contains(&x) && self.rows.contains(&y)
    }
}

/// Where things are, in the page's columns and rows.
#[derive(Debug, Default)]
struct Areas {
    /// The list and the pane both show.
    both: bool,
    /// The change itself.
    top: Range<usize>,
    rows: Vec<(Range<usize>, Item)>,
    list: Area,
    pane: Area,
    /// The places of the fact selected, the first that shows with its row.
    places: (Range<usize>, usize),
    /// The column and row of the first of [`Board::words`].
    words: (usize, usize),
    /// The rows of the places of the decision's code that are a line each,
    /// and which place each is.
    folded: Vec<(usize, usize)>,
    /// The rows of the code that shows.
    code: Range<usize>,
    /// The rows of the places of the one selected that no longer applies.
    gone: Range<usize>,
    /// The row of what of the answer isn't used, and of what shows as one
    /// with another the rows of each with the decision it shows as.
    notes: Option<usize>,
    merged: Vec<(Range<usize>, usize)>,
    /// The column and row of what's under a list that has the page, and
    /// the width [`Page::foot`] had.
    foot: Option<(usize, usize, usize)>,
    /// The map's first row.
    map_top: usize,
    /// The list hasn't all the words of the decision selected.
    cut: bool,
    /// How many rows of code show, and from which on.
    height: usize,
    scroll: usize,
}

impl Page {
    /// Says what there's to decide.
    pub(in crate::tui) fn say(&mut self, said: Said) {
        if self.board.said != said {
            let was = &self.board.said;
            let map =
                (was.reading, &was.unread, &was.whole) == (said.reading, &said.unread, &said.whole);
            let decision = self.board.decision().is_some();
            self.board.said = said;
            if map {
                self.find_facts();
            } else {
                self.remake();
            }
            // A key for it is for no other.
            if decision && self.board.item().is_none() {
                self.board.selected = None;
            }
        }
        self.board.keep();
    }

    /// What's said of them.
    pub(in crate::tui) fn said(&self) -> &Said {
        &self.board.said
    }

    /// Turns to the decisions, or to the details.
    pub(in crate::tui) fn turn(&mut self, decisions: bool) {
        self.board.shown = decisions;
        self.board.close_map();
        self.board.boxed = None;
    }

    /// Draws the map across the page, over the decisions or the details,
    /// with the keys on its boxes as on those of its pane, and none on what
    /// it covers. False with no map, as while the page lists a change's
    /// pieces.
    pub(in crate::tui) fn show_map(&mut self) -> bool {
        if self.board.pieces.is_some() || !self.maps() {
            return false;
        }
        let board = &mut self.board;
        if !board.whole {
            (board.whole, board.covered) = (true, board.selected.take());
        }
        true
    }

    /// Whether the map is drawn across the page.
    pub(in crate::tui) fn shows_map(&self) -> bool {
        self.board.whole
    }

    /// Whether the keys are the decisions' page's, or of the map over the
    /// page.
    pub(super) fn on_board(&self) -> bool {
        self.board.shown || self.board.whole
    }

    /// Whether it shows the decisions, and not the details.
    pub(in crate::tui) fn decides(&self) -> bool {
        self.board.shown
    }

    /// The decision selected, if one is.
    pub(in crate::tui) fn decision(&self) -> Option<&Decision> {
        // The list of pieces has none, and the map across the page hides
        // the list.
        if self.board.pieces.is_some() || self.board.whole {
            return None;
        }
        let at = self.board.decision()?;
        self.board.said.decisions.get(at)
    }

    /// Whether one that no longer applies is selected, or their fold.
    pub(in crate::tui) fn on_gone(&self) -> bool {
        let item = self.board.item();
        self.board.pieces.is_none() && matches!(item, Some(Item::Gone(_) | Item::Fold))
    }

    /// Opens a box under the decision selected, holding `text`, for what
    /// it's `made` a thread for or what of the user's it `edits`, saying
    /// what `enter` `does`.
    pub(in crate::tui) fn write(
        &mut self,
        made: Made,
        (text, edits): (&str, Option<Edits>),
        does: String,
    ) {
        let id = self.decision().map(|of| of.id.clone());
        self.board.writing = id.map(|id| Writing {
            id,
            made,
            text: TextBox::new(text),
            does,
            edits,
        });
    }

    /// The box of the decision selected, while it's open.
    pub(in crate::tui) fn writing(&mut self) -> Option<&mut Writing> {
        self.board.writing.as_mut()
    }

    /// Whether the box is open.
    pub(in crate::tui) fn writes(&self) -> bool {
        self.board.writing.is_some()
    }

    /// Closes the box, giving what it held.
    pub(in crate::tui) fn stop_writing(&mut self) -> Option<Writing> {
        self.board.writing.take()
    }

    /// Closes the box of a decision that's no longer the one selected, as
    /// when an agent took it back. Returns whether it did.
    pub(in crate::tui) fn lost_writing(&mut self) -> bool {
        let selected = self.decision().map(|of| of.id.as_str());
        let writing = self.board.writing.as_ref();
        let lost = writing.is_some_and(|of| Some(of.id.as_str()) != selected);
        if lost {
            self.board.writing = None;
        }
        lost
    }

    /// Whether the decision selected is the one that was on screen, saying
    /// the same, or that the user went to since.
    pub(in crate::tui) fn is_as_drawn(&self) -> bool {
        self.board.drawn == self.board.to_draw()
    }

    /// How the viewer's diff is drawn, which the proofs are drawn as.
    pub(in crate::tui) fn set_layout(&mut self, layout: Layout) {
        self.board.layout = Some(layout);
    }

    /// What code is yet to be read, and where it is: the nearest to what's
    /// selected first.
    pub(in crate::tui) fn unproved(&self) -> Option<(String, Vec<Place>)> {
        let board = &self.board;
        let mut items: Vec<Item> = board.items().collect();
        let selected = board.item();
        let from = items.iter().position(|item| Some(*item) == selected);
        let from = from.unwrap_or(0);
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|at| at.abs_diff(from));
        items = order.into_iter().map(|at| items[at]).collect();
        let unproved = |(id, places): &(String, &[Place])| {
            let proved = board.proofs.get(id);
            !places.is_empty()
                && proved.is_none_or(|proved| proved.stale || proved.places != *places)
        };
        let mut code = items.into_iter().flat_map(|item| {
            match item {
                // The place after the one that shows, and the one before.
                Item::Fact(_) if Some(item) == selected => {
                    let at = board.place;
                    vec![at, at + 1, at.saturating_sub(1)]
                }
                _ => vec![0],
            }
            .into_iter()
            .filter_map(move |place| board.code(item, place))
        });
        code.find(unproved)
            .map(|(id, places)| (id, places.to_vec()))
    }

    /// Takes the code called `id`, which is at `places`.
    pub(in crate::tui) fn prove(&mut self, id: String, places: Vec<Place>, proof: Proof) {
        let proved = Proved {
            places,
            proof,
            stale: false,
        };
        self.board.proofs.insert(id, proved);
    }

    /// Any of it may be other code now: what's read of it shows until it's
    /// read again.
    pub(in crate::tui) fn prove_again(&mut self) {
        for proved in self.board.proofs.values_mut() {
            proved.stale = true;
        }
    }

    /// Whether the change itself is selected.
    pub(in crate::tui) fn on_change(&self) -> bool {
        self.board.selected.is_none() && self.board.boxed.is_none()
    }

    /// Once the selected decision is decided: selects the next one that's
    /// open, else the one before, else the change itself.
    pub(in crate::tui) fn next_open(&mut self) {
        let board = &mut self.board;
        let Some(at) = board.decision() else { return };
        let decisions = &board.said.decisions;
        let open = |range: Range<usize>| range.filter(|&i| decisions[i].made.is_none());
        let next = open(at + 1..decisions.len()).next();
        let next = next.or_else(|| open(0..at).next_back());
        board.select(next.map(Item::Decision));
    }

    /// Goes `way` on the decisions' page, as an arrow does.
    pub(super) fn decisions_go(&mut self, way: Way) {
        if self.board.pieces.is_some() {
            match way {
                Way::Up => self.pieces_step(-1),
                Way::Down => self.pieces_step(1),
                Way::Left | Way::Right => {}
            }
            return;
        }
        match (self.board.boxed, way) {
            (Some(_), _) => self.box_go(way),
            (None, Way::Up) => self.board.step(-1),
            (None, Way::Down) => self.board.step(1),
            (None, Way::Right) => {
                self.deeper();
            }
            (None, Way::Left) => {
                if !self.shallower() {
                    self.close_fold();
                }
            }
        }
    }

    /// Closes the fold over those that no longer apply, or over the facts,
    /// from it or from what's in it, which selects it. False when neither is
    /// open with that selected.
    pub(in crate::tui) fn close_fold(&mut self) -> bool {
        let board = &mut self.board;
        if !(board.shown && board.pieces.is_none()) {
            return false;
        }
        let fold = match board.item() {
            Some(Item::Fold | Item::Gone(_)) if board.unfolded => {
                board.unfolded = false;
                Item::Fold
            }
            Some(Item::Sure | Item::Fact(_)) if board.folds && board.sure_open => {
                board.sure_open = false;
                Item::Sure
            }
            _ => return false,
        };
        board.select(Some(fold));
        true
    }

    /// Whether `esc` has the map beside the list in place of what's there:
    /// it selects the change itself, as nothing's open that it closes
    /// first, and the change has a map.
    pub(in crate::tui) fn esc_shows_map(&self) -> bool {
        let board = &self.board;
        let open = board.whole || board.boxed.is_some() || board.over || board.inside;
        let listed = board.shown && board.pieces.is_none() && board.selected.is_some();
        listed && !open && board.at.both && !board.maps() && self.maps()
    }

    /// Selects the change itself, whose pane has the map, from what's
    /// selected of the list. False when that's selected already.
    pub(in crate::tui) fn select_change(&mut self) -> bool {
        let board = &mut self.board;
        let listed = board.shown && board.pieces.is_none() && !board.whole;
        if !listed || board.selected.is_none() {
            return false;
        }
        board.select(None);
        true
    }

    /// Selects what's `by` further in the list, the change itself before
    /// the first; with the map's keys, the box.
    pub(super) fn decisions_step(&mut self, by: isize) {
        if self.board.pieces.is_some() {
            return self.pieces_step(by);
        }
        match self.board.boxed {
            Some(at) => {
                let last = self.boxes().saturating_sub(1);
                self.select_box(at.saturating_add_signed(by).min(last));
            }
            None => self.board.step(by),
        }
    }

    /// Goes into what's selected: its proof, where that has no room beside
    /// it, its places, or the map; the fold over those that no longer apply
    /// it opens, or closes. False when there's nothing more in it here.
    pub(in crate::tui) fn deeper(&mut self) -> bool {
        if self.board.pieces.is_none() && self.board.toggle() {
            return true;
        }
        let (covers, enters) = self.board.deeper();
        if covers {
            (self.board.over, self.board.scroll) = (true, None);
        }
        self.board.inside |= enters;
        if covers || enters {
            return true;
        }
        if self.board.item() == Some(Item::Merged) {
            // Those withdrawn are into nothing.
            let into = self.board.merged().get(self.board.place).map(|&(_, at)| at);
            if let Some(into) = into {
                self.board.select(Some(Item::Decision(into)));
            }
            return into.is_some();
        }
        let map = self.on_change() && self.boxes() > 0;
        if map {
            self.select_box(0);
        }
        map
    }

    /// Whether [`Page::deeper`] shows more of what's selected here.
    pub(in crate::tui) fn has_deeper(&self) -> bool {
        let (covers, enters) = self.board.deeper();
        self.decides() && (covers || enters)
    }

    /// Goes back out. False when it isn't in anything.
    pub(in crate::tui) fn shallower(&mut self) -> bool {
        let board = &mut self.board;
        if board.whole {
            board.close_map();
            return true;
        }
        if board.boxed.take().is_some() {
            board.light(None);
            return true;
        }
        let inside = std::mem::take(&mut board.inside);
        std::mem::take(&mut board.over) || inside
    }

    /// Scrolls the proof.
    pub(in crate::tui) fn scroll_proof(&mut self, rows: isize) {
        let from = self.board.at.scroll;
        self.board.scroll = Some(from.saturating_add_signed(rows));
        self.board.at.scroll = from.saturating_add_signed(rows);
    }

    /// How many rows of the proof show.
    pub(in crate::tui) fn proof_height(&self) -> usize {
        self.board.at.height.max(2)
    }

    /// Where `enter` goes from the decisions' page.
    pub(super) fn decision_goes(&self) -> Option<Goes> {
        let board = &self.board;
        if board.pieces.is_some() {
            return None;
        }
        if let Some(at) = board.boxed {
            let map = board.map.as_ref()?;
            return Some(map.laid.entries.get(at)?.goes.clone());
        }
        let line = |(path, side, line): (String, Side, usize)| Goes::Line { path, side, line };
        let place = match (board.item()?, board.places()) {
            (Item::Fact(at), None) => return board.facts[at].goes.clone(),
            (Item::Fact(_), Some(places)) => places.get(board.place)?,
            (Item::Decision(at), _) => {
                let decision = &board.said.decisions[at];
                if let Some(clicked) = &board.line {
                    return Some(line(clicked.clone()));
                }
                // Where the place open is.
                let proof = board.proofs.get(&decision.id).map(|of| &of.proof);
                let open = proof.and_then(|of| of.start_of(board.open % of.excerpts().max(1)));
                if let Some(open) = open {
                    return Some(line(open));
                }
                decision.places.first()?
            }
            (Item::Gone(at), _) => board.said.gone[at].places.get(board.open)?,
            (Item::Fold | Item::Sure | Item::Merged, _) => return None,
        };
        let path = place.path.clone();
        Some(match &place.lines {
            Some(lines) => Goes::Line {
                path: path.to_string(),
                side: place.side,
                line: lines.start + 1,
            },
            None => Goes::File(path),
        })
    }

    /// Selects what's at column `x` of the page's row `y`. Returns whether
    /// it was selected already, as a place of one that no longer applies
    /// always is. The fold over those opens or closes at once.
    pub(super) fn click_decisions(&mut self, x: usize, y: usize) -> bool {
        if self.board.pieces.is_some() {
            return self.click_pieces(y);
        }
        self.board.line = None;
        let at = &self.board.at;
        if at.notes == Some(y) && self.board.items().any(|of| of == Item::Merged) {
            let again = self.board.item() == Some(Item::Merged);
            self.board.select(Some(Item::Merged));
            return again;
        }
        if at.top.contains(&y) {
            let again = self.on_change();
            self.board.select(None);
            return again;
        }
        if at.list.has(x, y) {
            let row = at.rows.iter().find(|(rows, _)| rows.contains(&y));
            let Some(&(_, item)) = row else { return false };
            if !self.board.items().any(|of| of == item) {
                return false;
            }
            let again = self.board.item() == Some(item);
            self.board.select(Some(item));
            if self.board.toggle() {
                return false;
            }
            return again;
        }
        if !at.pane.has(x, y) {
            return false;
        }
        if at.gone.contains(&y) {
            self.board.open = y - at.gone.start;
            return true;
        }
        let merged = at.merged.iter().find(|(rows, _)| rows.contains(&y));
        if let Some(&(_, into)) = merged {
            self.board.select(Some(Item::Decision(into)));
            return false;
        }
        if let Some(&(_, place)) = at.folded.iter().find(|(row, _)| *row == y) {
            (self.board.open, self.board.scroll) = (place, None);
            return false;
        }
        let at = &self.board.at;
        if at.code.contains(&y) {
            let id = (self.board.decision()).map(|i| &self.board.said.decisions[i].id);
            let proved = id.and_then(|id| self.board.proofs.get(id));
            let line = proved.and_then(|of| of.proof.line_at(at.scroll, y - at.code.start));
            self.board.line = line.map(|(path, side, line)| (path.to_owned(), side, line));
            return self.board.line.is_some();
        }
        if at.places.0.contains(&y) {
            let place = at.places.1 + y - at.places.0.start;
            let again = self.board.inside && self.board.place == place;
            (self.board.inside, self.board.place, self.board.scroll) = (true, place, None);
            return again;
        }
        if y < at.map_top {
            return false;
        }
        let (x, y) = (x - at.pane.columns.start, y - at.map_top);
        let map = self.board.map.as_ref().filter(|_| self.board.maps());
        let hit = map.and_then(|map| {
            let mut entries = map.laid.entries.iter();
            entries.position(|e| e.rows.contains(&y) && e.columns.contains(&x))
        });
        let Some(hit) = hit else { return false };
        let again = self.board.boxed == Some(hit);
        self.select_box(hit);
        again
    }

    /// The name of the key of the decision selected whose cap, or what it
    /// says it does, is at column `x` of the page's row `y`: in its pane, or
    /// under a list that has the page.
    pub(in crate::tui) fn key_at(&self, x: usize, y: usize) -> Option<String> {
        let board = &self.board;
        let decision = self.decision()?;
        if let Some((left, top, width)) = board.at.foot {
            let rows = self.foot(width);
            let row = rows.get(y.checked_sub(top)?)?;
            return key_at(row, x.checked_sub(left)?).map(str::to_owned);
        }
        let (was, _, rows) = board.words.as_ref()?;
        if was.id != decision.id || !board.at.pane.has(x, y) {
            return None;
        }
        let (left, top) = board.at.words;
        let row = rows.get(y.checked_sub(top)?)?;
        key_at(row, x.checked_sub(left)?).map(str::to_owned)
    }

    /// Turns the wheel by `rows` at column `x` of the page's row `y`: over
    /// the proof it scrolls that, and elsewhere goes through the list.
    pub(super) fn wheel_decisions(&mut self, rows: isize, (x, y): (usize, usize)) {
        if self.board.at.pane.has(x, y) && !self.board.maps() {
            self.scroll_proof(rows);
        } else {
            self.decisions_step(rows.signum());
        }
    }

    /// The map changed, or what's said on it.
    pub(super) fn forget_map(&mut self) {
        self.board.map = None;
        self.board.draws.clear();
        self.find_facts();
    }

    /// How many boxes or rows of parts the map has.
    fn boxes(&self) -> usize {
        let map = self.board.map.as_ref();
        map.map_or(0, |map| map.laid.entries.len())
    }

    fn box_go(&mut self, way: Way) {
        let (Some(at), Some(map)) = (self.board.boxed, &self.board.map) else {
            return;
        };
        let entries = &map.laid.entries;
        if let Some(to) = super::toward(entries, at, way) {
            self.select_box(to);
        } else if !entries.get(at).is_some_and(|entry| entry.boxed) {
            match way {
                Way::Up if at > 0 => self.select_box(at - 1),
                Way::Down if at + 1 < entries.len() => self.select_box(at + 1),
                Way::Left => drop(self.shallower()),
                _ => {}
            }
        } else if way == Way::Left {
            self.shallower();
        }
    }

    fn select_box(&mut self, at: usize) {
        if at >= self.boxes() {
            return;
        }
        self.board.boxed = Some(at);
        self.board.selected = None;
        let lit = self.board.map.as_ref().and_then(|pane| {
            let (entry, map) = (pane.laid.entries.get(at)?, pane.laid.map.as_ref()?);
            let mut parts = self.model.parts.iter();
            let spot = |path: &dffy_core::bstr::BString| super::Spot::Part(path.clone());
            let part = parts.position(|part| entry.spot == spot(&part.path))?;
            Some((part, self.lit(part, map)))
        });
        self.board.light(lit);
    }

    /// Draws the decisions' page on `grid` from column `x` of row `y` on, so
    /// wide and so high.
    pub(super) fn draw_decisions(
        &mut self,
        grid: &mut Grid,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        theme: &Theme,
    ) {
        if self.board.pieces.is_some() {
            return self.draw_pieces(grid, (x, y), (width, height), theme);
        }
        let end = x + width;
        let high = height >= HIGH;
        let bottom = y + height;
        self.board.drawn = self.board.to_draw();
        self.board.at = Areas::default();
        let at = self.draw_headline(grid, (x, y, end), high, theme);
        let at = self.draw_sentence(grid, (x, at, end), high, bottom, theme) + 1;
        if at >= bottom {
            return;
        }
        let all = Area {
            columns: x..end,
            rows: at..bottom,
        };
        let (mut list, mut pane) = (all.clone(), all);
        let line = theme.style(Role::Dim);
        let beside = self.list_beside(width, bottom - at);
        let both = beside.is_some() || high;
        self.board.at.both = both;
        if let Some(wide) = beside {
            list.columns.end = x + wide;
            pane.columns.start = list.columns.end + BETWEEN;
            for y in at..bottom {
                grid.put_str(list.columns.end + 1, y, end, "│", line);
            }
            self.fold_facts(wide, bottom - at);
        } else if both {
            let half = (bottom - at) / 2;
            self.fold_facts(width, half);
            list.rows.end = at + self.list_rows(width).min(half);
            pane.rows.start = (list.rows.end + 2).min(bottom);
            grid.put_str(x, list.rows.end, end, &"─".repeat(width), line);
        } else if self.board.over || self.board.writing.is_some() {
            list = Area::default();
        } else {
            pane = Area::default();
            let foot = self.foot(width);
            if !foot.is_empty() && at + foot.len() + LEFT <= bottom {
                list.rows.end -= foot.len() + 1;
                for (y, line) in (list.rows.end + 1..).zip(&foot) {
                    put(grid, (x + MARKED, y, end), line, theme);
                }
                self.board.at.foot = Some((x + MARKED, list.rows.end + 1, width));
            }
            self.fold_facts(width, list.rows.len());
        }
        if !list.columns.is_empty() {
            let at = (list.columns.start, list.rows.start, list.columns.end);
            self.draw_list(grid, at, list.rows.end, high, theme);
        }
        if !pane.columns.is_empty() {
            let at = (pane.columns.start, pane.rows.start, pane.columns.end);
            match self.board.item().filter(|_| !self.board.maps()) {
                Some(Item::Decision(i)) => {
                    self.draw_proof(grid, at, pane.rows.end, i, theme);
                }
                Some(Item::Fact(i)) => self.draw_places(grid, at, pane.rows.end, i, theme),
                Some(Item::Gone(i)) => self.draw_gone(grid, at, pane.rows.end, i, theme),
                Some(Item::Merged) => self.draw_merged(grid, at, pane.rows.end, theme),
                Some(Item::Fold | Item::Sure) | None => {
                    self.draw_whole(grid, at, pane.rows.end, theme);
                }
            }
        }
        let on_page = |area: Area| Area {
            columns: area.columns.start.saturating_sub(x)..area.columns.end.saturating_sub(x),
            rows: area.rows.start.saturating_sub(y)..area.rows.end.saturating_sub(y),
        };
        let areas = &mut self.board.at;
        (areas.both, areas.list, areas.pane) = (both, on_page(list), on_page(pane));
        areas.map_top = areas.map_top.saturating_sub(y);
        let places = &mut areas.places.0;
        *places = places.start.saturating_sub(y)..places.end.saturating_sub(y);
        let merged = areas.merged.iter_mut().map(|(rows, _)| rows);
        for rows in [&mut areas.code, &mut areas.gone].into_iter().chain(merged) {
            *rows = rows.start.saturating_sub(y)..rows.end.saturating_sub(y);
        }
        for (row, _) in &mut areas.folded {
            *row = row.saturating_sub(y);
        }
        areas.notes = areas.notes.map(|row| row - y);
        let words = &mut areas.words;
        *words = (words.0.saturating_sub(x), words.1.saturating_sub(y));
        if let Some(foot) = &mut areas.foot {
            (foot.0, foot.1) = (foot.0 - x, foot.1 - y);
        }
        areas.top = areas.top.start - y..areas.top.end - y;
        for (rows, _) in &mut areas.rows {
            *rows = rows.start - y..rows.end - y;
        }
    }

    /// How wide the list is that a page of `width` columns, and `height`
    /// rows under the sentence, has beside the rest: as wide as leaves the
    /// map room to be drawn. `None` for one that has it above.
    fn list_beside(&mut self, width: usize, height: usize) -> Option<usize> {
        if width < BESIDE {
            return None;
        }
        let list = (width * 36 / 100).clamp(LIST, WIDE_LIST);
        let lists = [list, LIST.min(list), LEAST_LIST];
        let drawn = lists
            .into_iter()
            .find(|list| self.draws(width - list - BETWEEN, height));
        // Facts are few, so that there's room under them.
        let under = height.saturating_sub(self.list_rows(width) + 2);
        if drawn.is_none() && self.board.said.decisions.is_empty() && self.draws(width, under) {
            return None;
        }
        Some(drawn.unwrap_or(list))
    }

    /// Whether the map can be drawn in so many columns and rows.
    fn draws(&mut self, width: usize, height: usize) -> bool {
        if let Some(draws) = self.board.draws.get(&(width, height)) {
            return *draws;
        }
        let drawing = self.drawing(width);
        let draws = drawing.is_some_and(|drawing| self.fits(&drawing, width, height));
        self.board.draws.insert((width, height), draws);
        draws
    }

    /// Whether the map fits in `width` columns and `height` rows as this,
    /// with its heading and the words under it.
    fn fits(&self, drawing: &Drawing, width: usize, height: usize) -> bool {
        1 + drawing.lines.len() + self.most_under(width) <= height
    }

    /// What's said under a list that has the page: the keys for what's
    /// selected, in `width` columns.
    fn foot(&self, width: usize) -> Vec<Row> {
        let said = &self.board.said;
        let room = width.saturating_sub(MARKED);
        let more = |does: &str| {
            let key = said.deeper.as_ref()?;
            Some((key.clone(), does.to_owned()))
        };
        if let Some(at) = self.board.decision() {
            let decision = &said.decisions[at];
            let code = more("its code").map(|(key, does)| Chip {
                key,
                short: "code".to_owned(),
                does,
                works: true,
            });
            let all = decision.keys.iter().cloned().chain(code);
            return keys(decision, &all.collect::<Vec<_>>(), room);
        }
        let more = match (self.board.item(), self.board.places()) {
            (Some(Item::Gone(_)), _) => more("what it said"),
            (Some(Item::Fold), _) if self.board.unfolded => more("closes them"),
            (Some(Item::Sure), _) if self.board.sure_open => more("closes them"),
            (Some(Item::Fold | Item::Sure), _) => more("opens them"),
            (Some(Item::Merged), _) => more("lists them"),
            (Some(_), Some(_)) => more("its code"),
            (Some(_), None) => more("opens it"),
            (None, _) => more("the map").filter(|_| self.maps()),
        };
        let mut rows = self.steps(room);
        rows.extend(
            more.map(|(key, does)| row(0, vec![cap(&key), piece(format!(" {does}"), Role::Plain)])),
        );
        rows
    }

    /// What there's to do next, in `room` columns.
    fn steps(&self, room: usize) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        if let Some(why) = &self.board.said.why {
            let lines = cut(why, room.min(READ), 4).into_iter();
            rows.extend(lines.map(|line| row(0, vec![piece(line, Role::Plain)])));
            rows.push(Row::new());
        }
        let next = &self.board.said.next;
        let keys = next.iter().map(|step| step.key.width()).max().unwrap_or(0);
        rows.extend(next.iter().map(|step| {
            let pieces = vec![
                cap(&step.key),
                piece(" ".repeat(1 + keys - step.key.width()), Role::Plain),
                bold(fit_right(&step.says, room.saturating_sub(keys + 3))),
            ];
            row(0, pieces)
        }));
        rows
    }

    /// Draws the headline, and has the facts leave out what the review's CI
    /// says where it does. Returns the row after it.
    fn draw_headline(
        &mut self,
        grid: &mut Grid,
        at: (usize, usize, usize),
        high: bool,
        theme: &Theme,
    ) -> usize {
        let said = &self.board.said;
        let (after, drawn) = Self::headline(grid, &said.headline, at, high, theme);
        let notes = &said.headline.notes[..drawn];
        let says = |ran: &Ran, note: &str| {
            let rest = note
                .strip_prefix(ran.what)
                .and_then(|rest| rest.strip_prefix(' '));
            rest == Some(ran.says.as_str())
        };
        let above = |ran: &Ran| notes.iter().any(|(note, _)| says(ran, note));
        self.board.ran_above = said.checks.iter().any(above);
        after
    }

    /// Draws `headline`. Returns the row after it, and how many of its
    /// notes there was room for.
    fn headline(
        grid: &mut Grid,
        headline: &Headline,
        (x, y, end): (usize, usize, usize),
        high: bool,
        theme: &Theme,
    ) -> (usize, usize) {
        let mut at = x;
        // As high whatever it says, so what's under it stays put.
        let line = if high { y + 1 } else { y };
        if let Some(role) = headline.loud {
            let color = theme.style(role);
            let plate = Style {
                attributes: color.attributes | Attributes::REVERSE | Attributes::BOLD,
                ..color
            };
            let word = format!("  {}  ", headline.word);
            let wide = word.width();
            if high {
                grid.put_str(at, line - 1, end, &"▄".repeat(wide), color);
                grid.put_str(at, line + 1, end, &"▀".repeat(wide), color);
            }
            at = grid.put_str(at, line, end, &word, plate) + 2;
        }
        if let Some(key) = &headline.key {
            let cap = cap(key);
            let wide = cap.text.width();
            put(grid, (at, line, end), &row(0, vec![cap]), theme);
            at += wide + 1;
        }
        let says = Style {
            attributes: Attributes::BOLD,
            ..Style::PLAIN
        };
        let after = grid.put_str(at, line, end, &headline.says, says);
        // The last of the notes goes first where there's no room for all.
        let notes = (0..=headline.notes.len()).rev().find_map(|n| {
            let notes = &headline.notes[..n];
            let wide: usize = notes.iter().map(|(text, _)| text.width()).sum();
            let wide = wide + 3 * n.saturating_sub(1);
            (after + 2 + wide <= end).then_some((notes, wide))
        });
        if let Some((notes, wide)) = notes {
            dotted(grid, (end - wide, line, end), notes, theme);
        }
        let drawn = notes.map_or(0, |(notes, _)| notes.len());
        (line + if high { 2 } else { 1 }, drawn)
    }

    /// What the change is, in a line.
    fn sentence(&self) -> String {
        let said = &self.board.said;
        (said.sentence.clone()).unwrap_or_else(|| match &self.purpose {
            Purpose::Said { title, .. } => title.clone(),
            Purpose::Commits(subjects) => {
                let commits = plural(subjects.len(), "commit");
                let last = subjects.last().map_or("", String::as_str);
                format!("{commits}, the last one: {last}")
            }
            Purpose::Nothing => said.name.clone(),
            Purpose::Unread => String::new(),
        })
    }

    /// Draws what the change is, why a run failed and what's bad news in a
    /// change that was read. Returns the row after that.
    fn draw_sentence(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        high: bool,
        bottom: usize,
        theme: &Theme,
    ) -> usize {
        let mut y = y + 1;
        let room = (end - x).saturating_sub(MARKED);
        let sentence = self.sentence();
        let lines = cut(&sentence, room.min(READ + 20), if high { 3 } else { SAYS });
        let top = y;
        for line in &lines {
            if y < bottom {
                grid.put_str(x + MARKED, y, end, line, Style::PLAIN);
                y += 1;
            }
        }
        let sentence = top..y;
        // What an agent says it is may take another row.
        y = y.max(top + if high { SAYS } else { 1 });
        let board = &self.board;
        let notes = &board.said.failed;
        if !notes.is_empty() && y < bottom {
            dotted(grid, (x + MARKED, y, end), notes, theme);
            if board.item() == Some(Item::Merged) {
                mark(grid, (x, y, end), y + 1, theme);
            }
            self.board.at.notes = Some(y);
            y += 1;
        }
        if self.on_change() {
            let end = end.min(x + MARKED + READ + 21);
            let bottom = sentence.end.max(top + 1).min(bottom);
            mark(grid, (x, top, end), bottom, theme);
        }
        self.board.at.top = top..y;
        y
    }

    /// The rows of a list `width` columns wide with every decision open, so
    /// that deciding one moves nothing under it, and the facts as they're
    /// folded.
    fn list_rows(&mut self, width: usize) -> usize {
        let made = self.board.fact_rows(width);
        let facts = match (self.board.folds, self.board.sure_open) {
            (false, _) => made.rows,
            (true, false) => made.fold.len(),
            (true, true) => made.rows + made.fold.len(),
        };
        (made.decisions + facts).max(1)
    }

    /// Folds the facts under the decisions into a line where a list `width`
    /// columns wide and `height` high hasn't room for all of them. A fact
    /// selected stays so, in the fold opened.
    fn fold_facts(&mut self, width: usize, height: usize) {
        let said = &self.board.said;
        let under = !(said.decisions.is_empty() && said.gone.is_empty());
        let made = self.board.fact_rows(width);
        let folds = under && made.decisions + made.rows > height;
        let board = &mut self.board;
        if folds == board.folds {
            return;
        }
        if matches!(board.item(), Some(Item::Fact(_))) {
            board.sure_open = true;
        }
        board.folds = folds;
        board.keep();
    }

    /// Draws the decisions and the facts under them, scrolled to what's
    /// selected where they don't all fit.
    fn draw_list(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        high: bool,
        theme: &Theme,
    ) {
        let made = self.board.fact_rows(end - x);
        let board = &self.board;
        let (decisions, gone) = (&board.said.decisions, &board.said.gone);
        // While an agent reads, one that's decided stays where it is.
        let open = decisions.iter().rposition(|of| of.made.is_none());
        let open = open.map_or(0, |at| at + 1);
        let shape = Shape::of(decisions.iter().chain(gone), end - x);
        let mut blocks: Vec<(Option<Item>, Cow<[Row]>)> = (decisions.iter().enumerate())
            .map(|(i, of)| (Some(Item::Decision(i)), shape.entry(of, false).into()))
            .collect();
        if !gone.is_empty() {
            let fold = fold(gone.len(), board.unfolded, end - x);
            blocks.push((Some(Item::Fold), vec![fold].into()));
        }
        blocks.extend(
            (gone.iter().enumerate())
                .filter(|_| board.unfolded)
                .map(|(i, of)| (Some(Item::Gone(i)), shape.entry(of, true).into())),
        );
        let above = blocks.len();
        if board.folds {
            blocks.push((Some(Item::Sure), Cow::Borrowed(&made.fold)));
        }
        if !board.folds || board.sure_open {
            let facts = made.facts.iter();
            blocks
                .extend(facts.map(|(fact, rows)| (fact.map(Item::Fact), Cow::Borrowed(&rows[..]))));
        }
        let total: usize = blocks.iter().map(|(_, rows)| rows.len()).sum();
        // Apart where there's room, and those decided from the open always.
        let height = bottom.saturating_sub(y);
        let apart = high && total + above <= height;
        let gap = |at: usize| {
            if at + 1 == above {
                return above < blocks.len();
            }
            let last = at + 1 == decisions.len();
            at < decisions.len()
                && ((!last && (at + 1 == open || apart && at < open)) || (last && !gone.is_empty()))
        };
        let mut top = 0;
        let spans: Vec<Range<usize>> = (blocks.iter().enumerate())
            .map(|(at, (_, rows))| {
                let span = top..top + rows.len();
                top = span.end + usize::from(gap(at));
                span
            })
            .collect();
        let selected = board.item();
        let cut = board.decision().is_some_and(|i| {
            let of = &decisions[i];
            of.made.is_some() || shape.lines(of).len() > SAYS
        });
        let at = blocks
            .iter()
            .position(|(item, _)| selected.is_some() && *item == selected);
        let scroll = at.map_or(0, |at| spans[at].end.saturating_sub(height));
        let mut placed = Vec::new();
        for ((item, rows), span) in blocks.iter().zip(&spans) {
            let shown = span.start.max(scroll)..span.end.min(scroll + height);
            if shown.is_empty() {
                continue;
            }
            for line in shown.clone() {
                let at = y + line - scroll;
                put(grid, (x, at, end), &rows[line - span.start], theme);
            }
            let rows = y + shown.start - scroll..y + shown.end - scroll;
            let Some(item) = *item else { continue };
            match selected {
                // Its own sign is beside it, which the mark would stack on.
                Some(Item::Fold | Item::Sure) if Some(item) == selected => {
                    light(grid, (x, rows.start, end), rows.end, theme);
                }
                Some(of) if of == item => mark(grid, (x, rows.start, end), rows.end, theme),
                _ => {}
            }
            placed.push((rows, item));
        }
        (self.board.at.rows, self.board.at.cut) = (placed, cut);
    }

    /// Draws the decision at `i` beside the list: what it says and its keys,
    /// which always show, and its code in the rows left.
    fn draw_proof(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        i: usize,
        theme: &Theme,
    ) {
        let maps = self.esc_shows_map();
        let board = &mut self.board;
        let decision = &board.said.decisions[i];
        // In line with the code, which has a column of marks left of it.
        let inside = x + MARK;
        let room = (end - inside).min(READ);
        let writing = (board.writing.as_mut()).filter(|of| of.id == decision.id);
        let writes = writing.map(|writing| writes(writing, room));
        // The box takes its rows first, and the words what's left of them.
        let fits = (bottom - y).saturating_sub(writes.as_ref().map_or(0, Vec::len));
        let of = (room, fits, maps);
        let made = (board.words.as_ref()).filter(|(was, at, _)| was == decision && *at == of);
        if made.is_none() {
            let back = (board.said.back.clone()).filter(|_| maps).map(|key| Chip {
                key,
                does: "map".to_owned(),
                short: "map".to_owned(),
                works: true,
            });
            let keys: Vec<Chip> = decision.keys.iter().cloned().chain(back).collect();
            let rows = words(decision, &keys, (room, fits));
            board.words = Some((decision.clone(), of, rows));
        }
        let words = board.words.as_ref().map_or(&[][..], |(.., rows)| rows);
        board.at.words = (inside, y);
        let mut y = y;
        let all = words.iter().chain(writes.iter().flatten());
        for line in all {
            if y < bottom {
                put(grid, (inside, y, end), line, theme);
            }
            y += 1;
        }
        let code = bottom.saturating_sub(y + 1);
        if code > 0
            && let Some((id, _)) = board.code(Item::Decision(i), 0)
        {
            let open = Some(board.open);
            board.draw_code(grid, (x, y + 1, end), (code, open), &id, theme);
        }
    }

    /// The decision selected shows the place of its code `by` from the one
    /// open, in the order they're listed, after the last the first again.
    /// `None` when it has but one, else whether it went round.
    pub(in crate::tui) fn step_proof(&mut self, by: isize) -> Option<bool> {
        let i = self.board.decision()?;
        let id = &self.board.said.decisions[i].id;
        let places = (self.board.proofs.get(id)).map_or(0, |of| of.proof.excerpts());
        if places < 2 {
            return None;
        }
        let to = (self.board.open % places).cast_signed() + by;
        let round = !(0..places.cast_signed()).contains(&to);
        self.board.open = to.rem_euclid(places.cast_signed()).cast_unsigned();
        (self.board.scroll, self.board.line) = (None, None);
        Some(round)
    }

    /// Draws the places of the fact at `i`, and the code of one of them.
    fn draw_places(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        i: usize,
        theme: &Theme,
    ) {
        let board = &mut self.board;
        let Fact { places, about, .. } = &board.facts[i];
        let at = board.place;
        let mut y = y;
        let dim = theme.style(Role::Dim);
        let about = |at: usize| about.get(at).filter(|about| !about.is_empty());
        if let (Some(about), 1) = (about(0), places.len()) {
            grid.put_str(x + MARK, y, end, &fit_right(about, end - x - MARK), dim);
            y += 1;
        }
        if places.len() > 1 {
            let rows = places.len().min(bottom.saturating_sub(y) / 3).max(1);
            let first = (at + 1).saturating_sub(rows);
            let shown = first..(first + rows).min(places.len());
            for (line, i) in (y..).zip(shown.clone()) {
                let place = &places[i];
                let mut path = escape(&place.path);
                if let Some(lines) = &place.lines {
                    path = format!("{path}:{}", lines.start + 1);
                }
                let path = fit_left(&path, end - x - MARK);
                let after = grid.put_str(x + MARK, line, end, &path, Style::PLAIN) + 2;
                if let Some(about) = about(i) {
                    let about = fit_right(about, end.saturating_sub(after));
                    grid.put_str(after, line, end, &about, dim);
                }
            }
            let here = y + at - first;
            if board.inside {
                mark(grid, (x, here, end), here + 1, theme);
            } else {
                grid.put_str(x, here, end, "▸", theme.style(Role::Hint));
            }
            board.at.places = (y..y + shown.len(), first);
            y += shown.len() + 1;
        }
        if let Some((id, _)) = board.code(Item::Fact(i), at) {
            let rows = bottom.saturating_sub(y);
            board.draw_code(grid, (x, y, end), (rows, None), &id, theme);
        }
    }

    /// Draws all that the one at `i` of those that no longer apply said, and
    /// its places as a decision's folded ones, with no code: what's there is
    /// other code now.
    fn draw_gone(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        i: usize,
        theme: &Theme,
    ) {
        let of = &self.board.said.gone[i];
        let inside = x + MARK;
        let room = (end - inside).clamp(1, READ);
        let lines = |text: &str, role| {
            let lines = dffy_graph::wrap(text, room).into_iter();
            lines.map(move |line| row(0, vec![piece(line, role)]))
        };
        let mut rows: Vec<Row> = dffy_graph::wrap(&claim(of), room)
            .into_iter()
            .map(|line| row(0, vec![bold(line)]))
            .collect();
        if let Some(note) = &of.note {
            rows.push(Row::new());
            rows.extend(lines(note, Role::Plain));
        }
        rows.push(Row::new());
        rows.extend(lines(
            "It no longer applies: its code changed since it was raised.",
            Role::Dim,
        ));
        rows.push(Row::new());
        let mut y = y;
        for line in &rows {
            if y < bottom {
                put(grid, (inside, y, end), line, theme);
                y += 1;
            }
        }
        let top = y;
        for place in of.places.iter().take(bottom.saturating_sub(y)) {
            let mut at = escape(&place.path);
            if let Some(lines) = &place.lines {
                at = format!("{at}:{}", lines.start + 1);
            }
            put_folded(grid, (inside, y, end), &at, theme);
            y += 1;
        }
        self.board.at.gone = top..y;
    }

    /// Draws what was raised again in other words, each with the decision
    /// it shows as, which `enter` or a click selects.
    fn draw_merged(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        theme: &Theme,
    ) {
        let board = &self.board;
        let inside = x + MARK;
        let room = (end - inside).clamp(1, READ);
        let wrapped = |text: &str, role| {
            let lines = dffy_graph::wrap(text, room.saturating_sub(BOXED).max(1)).into_iter();
            lines.map(move |line| row(BOXED, vec![piece(line, role)]))
        };
        let mut y = y;
        let heading = |grid: &mut Grid, y: &mut usize, says: &str| {
            for line in dffy_graph::wrap(says, room) {
                if *y < bottom {
                    grid.put_str(inside, *y, end, &line, theme.style(Role::Dim));
                    *y += 1;
                }
            }
        };
        let merged = board.merged();
        if !merged.is_empty() {
            let says = "Raised again in other words, and shown as one with the decision under it:";
            heading(grid, &mut y, says);
        }
        let mut placed = Vec::new();
        for (i, (title, into)) in merged.into_iter().enumerate() {
            y += 1;
            let mut rows: Vec<Row> = wrapped(title, Role::Plain).collect();
            let shown = claim(&board.said.decisions[into]);
            rows.extend(wrapped(&format!("→ {shown}"), Role::Dim));
            let top = y.min(bottom);
            for line in &rows {
                if y < bottom {
                    put(grid, (inside, y, end), line, theme);
                    y += 1;
                }
            }
            if i == board.place && top < y {
                if board.inside {
                    mark(grid, (x, top, end), y, theme);
                } else {
                    grid.put_str(inside, top, end, "▸", theme.style(Role::Hint));
                }
            }
            placed.push((top..y, into));
        }
        if !board.said.withdrawn.is_empty() {
            if !placed.is_empty() {
                y += 1;
            }
            let says = "Raised, then withdrawn as its agent read on, so not listed:";
            heading(grid, &mut y, says);
            for title in &board.said.withdrawn {
                y += 1;
                for line in wrapped(title, Role::Plain) {
                    if y < bottom {
                        put(grid, (inside, y, end), &line, theme);
                        y += 1;
                    }
                }
            }
        }
        self.board.at.merged = placed;
    }

    /// Draws what there's to do next, and the map.
    fn draw_whole(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        theme: &Theme,
    ) {
        let width = end - x;
        let room = width.saturating_sub(MARK);
        let mut y = y;
        let mut rows = self.steps(room);
        if !rows.is_empty() {
            rows.push(Row::new());
        }
        for line in &rows {
            if y < bottom {
                put(grid, (x + MARK, y, end), line, theme);
                y += 1;
            }
        }
        let height = bottom.saturating_sub(y);
        if height == 0 {
            return;
        }
        self.lay_map((width, height), false);
        self.board.at.map_top = y;
        self.put_map(grid, (x, y, end), height, theme);
    }

    /// Draws the map across the page, from column `x` of row `y` on, so wide
    /// and so high.
    pub(super) fn draw_map_over(
        &mut self,
        grid: &mut Grid,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        theme: &Theme,
    ) {
        self.board.at = Areas {
            both: true,
            pane: Area {
                columns: 0..width,
                rows: 0..height,
            },
            ..Areas::default()
        };
        self.lay_map((width, height), true);
        if self.board.boxed.is_none() {
            self.select_box(0);
        }
        self.put_map(grid, (x, y, x + width), height, theme);
    }

    /// Draws the map as it's laid out, in `height` rows from column `x` of
    /// row `y` on, with the part selected marked.
    fn put_map(
        &self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        height: usize,
        theme: &Theme,
    ) {
        let (Some(pane), boxed) = (&self.board.map, self.board.boxed) else {
            return;
        };
        let laid = &pane.laid;
        let lit = laid.map.as_ref().zip(laid.lit.as_ref());
        for (i, line) in laid.rows.iter().enumerate().take(height) {
            let lit = lit.filter(|(map, _)| map.rows.contains(&i));
            let line = match lit {
                Some((map, (_, rows))) => rows.get(i - map.rows.start).unwrap_or(line),
                None => line,
            };
            put(grid, (x, y + i, end), line, theme);
        }
        if let Some(entry) = boxed.and_then(|at| laid.entries.get(at)) {
            super::mark(grid, (x, y), entry, &(0..height), theme);
        }
    }

    /// Lays the map out for a pane of this size, or across a page of it
    /// when it's `whole`, unless it is. The part selected stays so.
    fn lay_map(&mut self, (width, height): (usize, usize), whole: bool) {
        let of = (width, height, whole);
        if self.board.map.as_ref().is_some_and(|map| map.of == of) {
            return;
        }
        let drawing = self.drawing(width);
        let drawing = (drawing.as_ref()).filter(|d| self.fits(d, width, height));
        let key = self.board.said.whole.as_ref();
        let crowded = match (drawing, whole) {
            (Some(_), _) => None,
            (None, true) => Some("too many parts to draw, even across the page".to_owned()),
            (None, false) => Some(key.map_or_else(
                || "too many parts to draw here".to_owned(),
                |key| format!("too many parts to draw here · {key} opens the map"),
            )),
        };
        let section = self.map(width, drawing, crowded);
        let block = match (section, self.no_map()) {
            (Some(section), _) => (section.show)(height.min(section.wish)),
            // Where it would be, why it isn't.
            (None, Some(why)) => {
                let room = width.saturating_sub(MARK).min(READ);
                let lines = dffy_graph::wrap(&why, room).into_iter();
                Block::of(
                    lines
                        .map(|line| row(MARK, vec![piece(line, Role::Dim)]))
                        .collect(),
                )
            }
            (None, None) => Block::default(),
        };
        let boxed = self.board.boxed.take();
        let was = self.board.map.as_ref().zip(boxed);
        let spot = was.and_then(|(pane, at)| Some(pane.laid.entries.get(at)?.spot.clone()));
        self.board.map = Some(MapPane {
            of,
            laid: Laid {
                size: (width, height),
                stale: false,
                rows: block.rows,
                entries: block.entries,
                map: block.map,
                lit: None,
                notice: None,
            },
        });
        let mut entries = self.board.map.iter().flat_map(|pane| &pane.laid.entries);
        let at = spot.and_then(|spot| entries.position(|entry| entry.spot == spot));
        if let Some(at) = at.or(boxed) {
            self.select_box(at);
        }
    }
}

impl Board {
    /// Whether going into what's selected shows it in place of the list, and
    /// whether the keys go through its places then.
    fn deeper(&self) -> (bool, bool) {
        let places = self.inner();
        let folds = matches!(self.item(), Some(Item::Fact(_) | Item::Fold | Item::Sure));
        if places.is_none() && folds {
            return (false, false);
        }
        let covers = !self.at.both && !self.over;
        let enters = !self.inside && places.is_some_and(|places| places > 1);
        (covers, enters)
    }

    /// How many there are of what the keys go through inside what's
    /// selected: a fact's places, or what shows as one with another.
    fn inner(&self) -> Option<usize> {
        match self.item()? {
            Item::Merged => Some(self.merged().len()),
            _ => self.places().map(<[Place]>::len),
        }
    }

    /// What was raised again in other words, by its claim, with where the
    /// decision it shows as is among them.
    fn merged(&self) -> Vec<(&str, usize)> {
        let decisions = self.said.decisions.iter().enumerate();
        let each = decisions.flat_map(|(at, of)| of.merged.iter().map(move |title| (&**title, at)));
        each.collect()
    }

    /// What's plain from the change's lines, of what's listed `under` that,
    /// for the details: but what could break, which they list apart.
    pub(super) fn plain(&self, under: facts::Under) -> impl Iterator<Item = &Fact> + Clone {
        let facts = self.facts.iter();
        facts.filter(move |fact| fact.plain && fact.under == under && !fact.breaks)
    }

    /// What's said of how much of `part` agents read.
    pub(super) fn read(&self, part: &Part) -> Option<String> {
        let of = |path: &&String| part.paths.contains(path.as_bytes().as_bstr());
        let unread = self.said.unread.as_ref();
        let unread = unread.map(|unread| unread.iter().filter(of).count());
        match (self.said.reading, unread) {
            // Given or opened, which isn't to say read.
            (true, Some(0)) => Some("done".to_owned()),
            (true, unread) => {
                let left = unread.unwrap_or(part.paths.len());
                Some(format!("{} left", plural(left, "file")))
            }
            (false, None | Some(0)) => None,
            (false, Some(unread)) => Some(format!("{} not read", plural(unread, "file"))),
        }
    }

    /// What can be selected, down the list.
    fn items(&self) -> impl Iterator<Item = Item> {
        let listed = !self.folds || self.sure_open;
        let facts = (self.facts.iter().enumerate())
            .filter(move |(_, fact)| listed && (fact.goes.is_some() || !fact.places.is_empty()))
            .map(|(i, _)| Item::Fact(i));
        let decisions = (0..self.said.decisions.len()).map(Item::Decision);
        let fold = (!self.said.gone.is_empty()).then_some(Item::Fold);
        let gone = (0..self.said.gone.len()).filter(|_| self.unfolded);
        // It's on the line of what isn't used, which shows with that.
        let merged = !self.said.failed.is_empty()
            && ((self.said.decisions.iter()).any(|of| !of.merged.is_empty())
                || !self.said.withdrawn.is_empty());
        (merged.then_some(Item::Merged).into_iter())
            .chain(decisions)
            .chain(fold)
            .chain(gone.map(Item::Gone))
            .chain(self.folds.then_some(Item::Sure))
            .chain(facts)
    }

    /// Opens or closes the fold selected. False when no fold is.
    fn toggle(&mut self) -> bool {
        match self.item() {
            Some(Item::Fold) => self.unfolded = !self.unfolded,
            Some(Item::Sure) => self.sure_open = !self.sure_open,
            _ => return false,
        }
        true
    }

    /// The list's rows of the facts in `width` columns, made once for what's
    /// said and how it's folded.
    fn fact_rows(&mut self, width: usize) -> Rc<FactRows> {
        let of = (width, self.ran_above, self.sure_open, self.unfolded);
        if let Some(made) = self.fact_rows.get(&of) {
            return Rc::clone(made);
        }
        let said = &self.said;
        let shape = Shape::of(said.decisions.iter().chain(&said.gone), width);
        let gone = said.gone.iter().filter(|_| self.unfolded);
        let decisions: usize = (said.decisions.iter().chain(gone))
            .map(|of| shape.lines(of).len().clamp(1, SAYS) + 1)
            .sum();
        let facts = facts::rows(self.listed_facts(), said, width);
        let made = Rc::new(FactRows {
            // The fold's own line.
            decisions: decisions + usize::from(!said.gone.is_empty()),
            rows: facts.iter().map(|(_, rows)| rows.len()).sum(),
            facts,
            fold: self.sure_fold(width),
        });
        #[cfg(test)]
        {
            self.made_facts += 1;
        }
        self.fact_rows.insert(of, Rc::clone(&made));
        made
    }

    /// The facts as the list has them, by where each is among all of them,
    /// with what the review's CI says left out where the headline says it,
    /// and how many files couldn't be read for them.
    fn listed_facts(&self) -> (impl Iterator<Item = (usize, &Fact)> + Clone, usize) {
        let facts = self.facts.iter().enumerate();
        let listed = facts.filter(|(_, fact)| !(fact.ran && self.ran_above));
        (listed, self.unread)
    }

    /// The line the facts are folded into, in `width` columns, with how
    /// many there are, and under it, of a closed fold, what of them is bad
    /// news.
    fn sure_fold(&self, width: usize) -> Vec<Row> {
        let sign = if self.sure_open { "▾ " } else { "▸ " };
        let (facts, _) = self.listed_facts();
        let says = format!("what dffy is sure of: {}", plural(facts.count(), "fact"));
        let says = fit_right(&says, width.saturating_sub(MARKED + sign.width()));
        let pieces = vec![piece(sign, Role::Hint), piece(says, Role::Plain)];
        let mut rows = vec![row(MARKED, pieces)];
        let bad = (self.facts.iter().filter(|_| !self.sure_open)).filter_map(|fact| {
            let lead = match fact.under {
                facts::Under::Look => "worth a look: ",
                facts::Under::Sure | facts::Under::Powers => "",
            };
            Some(format!("{lead}{}", fact.bad.as_ref()?))
        });
        let bad = bad.collect::<Vec<_>>().join(" · ");
        // Under what the fold says, past its sign.
        let at = MARKED + sign.width();
        let lines = cut(&bad, width.saturating_sub(at), 2 * SAYS).into_iter();
        rows.extend(lines.map(|line| row(at, vec![piece(line, Role::Warn)])));
        rows
    }

    /// The code there is to show of `item`, its place at this index for a
    /// fact, and what it's called. One that no longer applies has none.
    fn code(&self, item: Item, place: usize) -> Option<(String, &[Place])> {
        let id = self.id(item);
        Some(match item {
            Item::Decision(at) => (id, &*self.said.decisions[at].places),
            Item::Fact(at) => {
                let place = self.facts[at].places.get(place..=place)?;
                (format!("{id} {:?}", place[0]), place)
            }
            Item::Merged | Item::Fold | Item::Gone(_) | Item::Sure => return None,
        })
    }

    /// The places of the fact selected, if it has any.
    fn places(&self) -> Option<&[Place]> {
        match self.item()? {
            Item::Fact(at) => Some(&*self.facts[at].places).filter(|of| !of.is_empty()),
            Item::Merged | Item::Decision(_) | Item::Fold | Item::Gone(_) | Item::Sure => None,
        }
    }

    /// Whether the map is what's beside the list.
    fn maps(&self) -> bool {
        let own = matches!(self.item(), Some(Item::Gone(_) | Item::Merged));
        self.decision().is_none() && self.places().is_none() && !own
    }

    /// Draws the code called `id` in `rows` rows at most. Returns the row
    /// after it.
    fn draw_code(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        (rows, open): (usize, Option<usize>),
        id: &str,
        theme: &Theme,
    ) -> usize {
        let inside = x + MARK;
        let (Some(Proved { proof, .. }), Some(layout)) = (self.proofs.get_mut(id), &self.layout)
        else {
            let style = theme.style(Role::Dim);
            grid.put_str(inside, y, end, "reading its code…", style);
            return y + 1;
        };
        let (start, places) = (y, proof.excerpts());
        let open = open.map(|open| open % places.max(1));
        let all = proof.lay(layout, end - x, open);
        // The other places are a line each, where they are among them, and
        // over them which is open and the keys that go through them.
        let folded = proof.folded();
        let (before, after) = folded.split_at(open.unwrap_or(0).min(folded.len()));
        let mut y = y;
        self.at.folded.clear();
        let said = &self.said;
        // Code goes before it where there's little room.
        let room = rows >= folded.len() + 4;
        if let (Some(open), true) = (open, places > 1 && room) {
            let mut says = format!("place {} of {places}", open + 1);
            for (key, does) in [(&said.moves.0, "next"), (&said.moves.1, "previous")] {
                if let Some(key) = key {
                    let _ = write!(says, " · {key} {does}");
                }
            }
            grid.put_str(
                inside,
                y,
                end,
                &fit_right(&says, end - inside),
                theme.style(Role::Dim),
            );
            y += 1;
        }
        for (at, place) in before.iter().enumerate() {
            put_folded(grid, (inside, y, end), place, theme);
            self.at.folded.push((y, at));
            y += 1;
        }
        let rows = rows
            .saturating_sub(y - start + after.len())
            .max(rows.min(1));
        let shown = if all > rows {
            rows.saturating_sub(1)
        } else {
            all
        };
        let top = self.scroll.unwrap_or_else(|| proof.start(shown));
        let top = top.min(all.saturating_sub(shown));
        proof.draw(grid, (x, y, end), (top, shown), theme);
        (self.at.height, self.at.scroll, self.at.code) = (shown, top, y..y + shown);
        y += shown;
        if all != shown && rows > 0 {
            let scrolls = match &said.scrolls {
                Some(keys) => format!(" · {keys} scroll"),
                None => String::new(),
            };
            let says = match all.saturating_sub(top + shown) {
                0 => format!("↑ {top} rows above{scrolls}"),
                left => format!("↓ {left} more rows{scrolls}"),
            };
            let says = fit_right(&says, end - inside);
            grid.put_str(inside, y, end, &says, theme.style(Role::Hint));
            y += 1;
        }
        let first = before.len() + usize::from(open.is_some());
        for (at, place) in (first..).zip(after) {
            put_folded(grid, (inside, y, end), place, theme);
            self.at.folded.push((y, at));
            y += 1;
        }
        y
    }

    fn id(&self, item: Item) -> String {
        match item {
            Item::Fact(at) => format!("{:?} {}", self.facts[at].under, self.facts[at].what),
            Item::Decision(at) => self.said.decisions[at].id.clone(),
            Item::Fold => "gone".to_owned(),
            Item::Gone(at) => format!("gone {}", self.said.gone[at].id),
            Item::Merged => "merged".to_owned(),
            Item::Sure => "sure".to_owned(),
        }
    }

    /// What's selected of the list.
    fn item(&self) -> Option<Item> {
        let (id, _) = self.selected.as_ref()?;
        self.items().find(|item| self.id(*item) == *id)
    }

    /// Where the decision selected is among them.
    fn decision(&self) -> Option<usize> {
        match self.item()? {
            Item::Decision(at) => Some(at),
            Item::Merged | Item::Fact(_) | Item::Fold | Item::Gone(_) | Item::Sure => None,
        }
    }

    fn select(&mut self, item: Option<Item>) {
        self.boxed = None;
        self.light(None);
        (self.scroll, self.place, self.inside, self.open) = (None, 0, false, 0);
        self.line = None;
        self.selected = item.map(|item| {
            let at = self.items().position(|of| of == item);
            (self.id(item), at.unwrap_or(0))
        });
        self.drawn = self.to_draw();
    }

    /// [`Board::drawn`] of the decision selected.
    fn to_draw(&self) -> Option<(String, String)> {
        let of = &self.said.decisions[self.decision()?];
        let wrong = of.wrong.as_deref().unwrap_or_default();
        Some((of.id.clone(), format!("{}\n{wrong}", claim(of))))
    }

    fn step(&mut self, by: isize) {
        if let Some(places) = self.inner().filter(|_| self.inside) {
            let to = self.place.saturating_add_signed(by);
            (self.place, self.scroll) = (to.min(places.saturating_sub(1)), None);
            return;
        }
        let selected = self.item();
        let items: Vec<Item> = self.items().collect();
        let at = items.iter().position(|item| Some(*item) == selected);
        let at = at.map_or(0, |at| at + 1);
        let to = at.saturating_add_signed(by).min(items.len());
        if to != at {
            self.select(to.checked_sub(1).map(|to| items[to]));
        }
    }

    /// What's in the list is something else: what's selected stays so, and
    /// for what's gone, what's where it was is.
    fn keep(&mut self) {
        self.unfolded &= !self.said.gone.is_empty();
        self.folds &= !(self.said.decisions.is_empty() && self.said.gone.is_empty());
        let places = self.inner().unwrap_or(0);
        self.place = self.place.min(places.saturating_sub(1));
        let Some((_, at)) = self.selected else { return };
        let items: Vec<Item> = self.items().collect();
        let item = self.item().or_else(|| {
            let last = items.len().checked_sub(1)?;
            Some(items[at.min(last)])
        });
        let at = items.iter().position(|of| Some(*of) == item);
        self.selected = item.map(|item| (self.id(item), at.unwrap_or(0)));
    }

    /// The map is no longer across the page: what was selected of the list
    /// is again.
    fn close_map(&mut self) {
        if std::mem::take(&mut self.whole) {
            self.boxed = None;
            self.light(None);
            self.selected = self.covered.take();
            self.keep();
        }
    }

    /// Has the map show what's of a part, or no more.
    fn light(&mut self, lit: Option<(usize, Vec<Row>)>) {
        if let Some(map) = &mut self.map {
            map.laid.lit = lit;
        }
    }
}

/// How the decisions are listed in some columns.
struct Shape {
    /// What's right of their mark.
    room: usize,
    /// The columns of what's at stake, where it has its own.
    stakes: usize,
    /// It's on the same line as what happens.
    flows: bool,
}

impl Shape {
    fn of<'a>(decisions: impl Iterator<Item = &'a Decision>, width: usize) -> Self {
        let room = width.saturating_sub(MARKED);
        let stakes = decisions.map(|of| of.stake.width()).max();
        let stakes = stakes.unwrap_or(0);
        Self {
            room,
            stakes: stakes.min(STAKE),
            flows: room < NARROW_LIST || stakes > STAKE,
        }
    }

    /// What a decision says, in as many lines as it takes.
    fn lines(&self, of: &Decision) -> Vec<String> {
        if self.flows {
            dffy_graph::wrap(&claim(of), self.room)
        } else {
            dffy_graph::wrap(&of.says, self.room.saturating_sub(self.stakes + 2))
        }
    }

    /// Its rows in the list, dimmed where it's `gone`.
    fn entry(&self, of: &Decision, gone: bool) -> Vec<Row> {
        if let Some((sign, role, made)) = &of.made {
            let at = self.stakes.max(of.stake.width()) + 2;
            let says = format!("{made} · {}", of.says);
            let says = fit_right(&says, self.room.saturating_sub(at + 2));
            return vec![vec![
                (MARKED, piece(&*of.stake, Role::Dim)),
                (MARKED + at, piece(*sign, *role)),
                (MARKED + at + 2, piece(says, Role::Dim)),
            ]];
        }
        let lines = if self.flows {
            cut(&claim(of), self.room, SAYS)
        } else {
            cut(&of.says, self.room.saturating_sub(self.stakes + 2), SAYS)
        };
        let (stake, says) = if gone {
            (strong(&*of.stake, Role::Dim), Role::Dim)
        } else {
            (bold(&*of.stake), Role::Plain)
        };
        let mut lines = lines.into_iter();
        let first = lines.next().unwrap_or_default();
        let (first, at) = if self.flows {
            let lead = of.stake.len() + 1;
            let (lead, rest) = first.split_at_checked(lead).unwrap_or((&first, ""));
            let pieces = vec![
                Piece {
                    text: lead.to_owned(),
                    ..stake
                },
                piece(rest, says),
            ];
            (row(MARKED, pieces), MARKED)
        } else {
            let at = MARKED + self.stakes + 2;
            (vec![(MARKED, stake), (at, piece(first, says))], at)
        };
        std::iter::once(first)
            .chain(lines.map(|line| row(at, vec![piece(line, says)])))
            .collect()
    }
}

/// The row of the fold over `gone` that no longer apply, in `width`
/// columns, `open` or not.
fn fold(gone: usize, open: bool, width: usize) -> Row {
    let says = match gone {
        1 => "1 no longer applies: its code changed".to_owned(),
        gone => format!("{gone} no longer apply: their code changed"),
    };
    let sign = if open { "▾ " } else { "▸ " };
    let says = fit_right(&says, width.saturating_sub(MARKED + sign.width()));
    row(
        MARKED,
        vec![piece(sign, Role::Hint), strong(says, Role::Dim)],
    )
}

/// All that a decision says, in a line.
fn claim(of: &Decision) -> String {
    format!("{}: {}", of.stake, of.says)
}

/// What's said of a decision above its code, in `room` columns and as few
/// of `fits` rows as it takes: the whole of what it says, then which reads
/// raised it and what else it was raised as, with what it means, what goes
/// wrong if it's wrong, what its
/// author would be asked and `keys`, a blank row between each two.
///
/// Where they don't all fit, the blank rows go before any words do: first
/// the one before the question, then the one before what goes wrong, the
/// one under what it says, and last the one before the keys. Then what goes
/// wrong keeps its rows before the question does, and that before what it
/// means.
fn words(of: &Decision, keys: &[Chip], (room, fits): (usize, usize)) -> Vec<Row> {
    let lines = |text: &str, most, role| {
        let lines = cut(text, room, most).into_iter();
        lines
            .map(move |line| row(0, vec![piece(line, role)]))
            .collect::<Vec<Row>>()
    };
    let mut says: Vec<Row> = dffy_graph::wrap(&claim(of), room.max(1))
        .into_iter()
        .map(|line| row(0, vec![bold(line)]))
        .collect();
    let keys = self::keys(of, keys, room);
    // All of it, but for the rows the keys need under it.
    let mut spare = fits.saturating_sub(says.len() + keys.len());
    for (label, yours) in &of.yours {
        let label = format!("{label}: ");
        let lines = cut(&format!("{label}{yours}"), room.max(1), spare.max(1));
        spare = spare.saturating_sub(lines.len());
        says.extend(lines.into_iter().enumerate().map(|(i, line)| {
            let label = if i == 0 { label.len() } else { 0 };
            let (label, rest) = line.split_at_checked(label).unwrap_or((&line, ""));
            row(0, vec![piece(label, Role::Dim), piece(rest, Role::Plain)])
        }));
    }
    let mut reads: Vec<Row> = Vec::new();
    for (text, role) in &of.reads {
        reads.extend(lines(text, SAYS, *role));
    }
    if let Some(doubt) = &of.doubt {
        reads.extend(lines(doubt, SAYS, Role::Warn));
    }
    if !of.merged.is_empty() {
        reads.push(row(0, vec![piece("also raised as:", Role::Dim)]));
        for title in &of.merged {
            reads.extend(lines(title, usize::MAX, Role::Dim));
        }
    }
    let lead = "If it goes in as is: ";
    let wrong = (of.wrong.as_ref()).map(|wrong| format!("{lead}{wrong}"));
    let wanted = |text: Option<&String>, most| text.map_or(0, |text| cut(text, room, most).len());
    let wanted = [
        wanted(wrong.as_ref(), 3),
        wanted(of.asks.as_ref(), ASKS),
        wanted(of.note.as_ref(), 4),
    ];
    let mut left = fits.saturating_sub(says.len() + reads.len() + keys.len());
    let spare = left.saturating_sub(wanted.iter().sum());
    // Of the blocks below, by index, those with a blank row before them,
    // kept longest first, in the rows no words want.
    let shown = [
        !says.is_empty(),
        !reads.is_empty() || wanted[2] > 0,
        wanted[0] > 0,
        wanted[1] > 0,
        !keys.is_empty(),
    ];
    let mut blanks: Vec<usize> = (1..shown.len())
        .filter(|&at| shown[at] && shown[..at].contains(&true))
        .collect();
    blanks.sort_by_key(|&at| (at + 1 != shown.len(), at));
    blanks.truncate(spare);
    left -= blanks.len();
    let mut take = |most: usize| {
        let rows = most.min(left);
        left -= rows;
        rows
    };
    let wrong = wrong.map_or_else(Vec::new, |wrong| {
        let rows = take(wanted[0]);
        let wrong = cut(&wrong, room, rows).into_iter();
        let wrong = wrong.enumerate().map(|(i, line)| {
            let lead = if i == 0 { lead.len() } else { 0 };
            let (lead, rest) = line.split_at_checked(lead).unwrap_or((&line, ""));
            let pieces = vec![strong(lead, Role::Warn), piece(rest, Role::Plain)];
            row(0, pieces)
        });
        wrong.collect()
    });
    let asks =
        (of.asks.as_ref()).map_or_else(Vec::new, |asks| lines(asks, take(wanted[1]), Role::Dim));
    let note =
        (of.note.as_ref()).map_or_else(Vec::new, |note| lines(note, take(wanted[2]), Role::Plain));
    let blocks = [says, [reads, note].concat(), wrong, asks, keys];
    let mut out = Vec::new();
    for (at, block) in blocks.into_iter().enumerate() {
        if blanks.contains(&at) {
            out.push(Row::new());
        }
        out.extend(block);
    }
    out
}

/// The box, in `room` columns: what to write in it, the rows of the text up
/// to the cursor's, as many as [`WRITES`] with how many more there are
/// above and below, and what the keys do.
fn writes(writing: &mut Writing, room: usize) -> Vec<Row> {
    let asks = match writing.made {
        Made::Fix | Made::Suggest => "what should change?",
        Made::Ask => "what to ask the author?",
        Made::Note => "what's your comment?",
        Made::Question => "what to ask your agent?",
    };
    let mut out = vec![row(0, vec![strong(asks, Role::Hint)])];
    // A column for the cursor.
    let rows = writing.text.rows(room.saturating_sub(BOXED + 1).max(1));
    let cursor = rows.iter().position(|(_, at)| at.is_some()).unwrap_or(0);
    let above = (cursor + 1).saturating_sub(WRITES);
    let below = rows.len().saturating_sub(above + WRITES);
    let more = |rows: usize, way: &str| {
        let words = format!("{way} {} more · {way} goes there", plural(rows, "row"));
        row(BOXED, vec![piece(words, Role::Hint)])
    };
    out.extend((above > 0).then(|| more(above, "↑")));
    out.extend(
        rows.into_iter()
            .skip(above)
            .take(WRITES)
            .map(|(line, cursor)| {
                let pieces = match cursor {
                    Some(at) => vec![
                        piece(&line[..at], Role::Plain),
                        piece("▏", Role::Hint),
                        piece(&line[at..], Role::Plain),
                    ],
                    None => vec![piece(line, Role::Plain)],
                };
                row(BOXED, pieces)
            }),
    );
    out.extend((below > 0).then(|| more(below, "↓")));
    let does = dffy_graph::wrap(&writing.does, room.max(1)).into_iter();
    out.extend(does.map(|line| row(0, vec![piece(line, Role::Dim)])));
    out
}

/// What was decided of a decision, on a row of its own and dimmed so that
/// it doesn't pass for a key, then the keys for it, in rows of `width`
/// columns: what each key does in full where all fit on a row, else in
/// short, and on more rows only where even that doesn't fit.
fn keys(of: &Decision, keys: &[Chip], width: usize) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    if let Some((sign, role, made)) = &of.made {
        let mut after = &of.after[..];
        let tail =
            |after: &[String]| -> String { after.iter().flat_map(|text| [" · ", text]).collect() };
        let mut said = format!("{made}{}", tail(after));
        while after.len() > 1 && sign.width() + 1 + said.width() > width {
            after = &after[1..];
            said = format!("{made}{}", tail(after));
        }
        out.push(row(
            0,
            vec![piece(*sign, *role), piece(format!(" {said}"), Role::Dim)],
        ));
    }
    let full = chips(keys, width, false);
    if full.len() <= 1 {
        out.extend(full);
    } else {
        out.extend(chips(keys, width, true));
    }
    out
}

/// [`keys`]' chips in full or `short`.
fn chips(keys: &[Chip], width: usize, short: bool) -> Vec<Row> {
    // Between two keys.
    const GAP: usize = 2;
    let mut pieces: Vec<Vec<Piece>> = Vec::new();
    pieces.extend(keys.iter().map(|chip| {
        let does = if short { &chip.short } else { &chip.does };
        if chip.works {
            vec![cap(&chip.key), piece(format!(" {does}"), Role::Plain)]
        } else {
            // In line with a key's name, which has a space either side.
            vec![piece(format!(" {} {does}", chip.key), Role::Dim)]
        }
    }));
    let mut out: Vec<Row> = Vec::new();
    let mut used = width;
    for group in pieces {
        let wide: usize = group.iter().map(|piece| piece.text.width()).sum();
        if let Some(last) = out.last_mut().filter(|_| used + GAP + wide <= width) {
            last.extend(row(used + GAP, group));
            used += GAP + wide;
        } else {
            out.push(row(0, group));
            used = wide;
        }
    }
    out
}

/// `text` in lines of `width` columns, at most so many: the last is cut
/// where there are more.
fn cut(text: &str, width: usize, most: usize) -> Vec<String> {
    let mut lines = dffy_graph::wrap(text, width);
    lines.retain(|line| !line.is_empty());
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            *last = fit_right(&format!("{last} …"), width);
        }
    }
    lines
}

/// A key, for [`put`] to draw as one.
fn cap(key: &str) -> Piece {
    strong(format!(" {key} "), CAP)
}

/// What tells a key from other words.
const CAP: Role = Role::StatusTag;

/// The name of the key on `row` whose cap, or what follows it, is at
/// `column`.
fn key_at(row: &Row, column: usize) -> Option<&str> {
    row.iter().enumerate().find_map(|(i, (at, cap))| {
        let does = row.get(i + 1).map_or(0, |(_, does)| does.text.width());
        let end = at + cap.text.width() + does;
        (cap.role == CAP && (*at..end).contains(&column)).then(|| cap.text.trim())
    })
}

/// Draws `row` from column `x` of row `y`, up to column `end`.
fn put(grid: &mut Grid, (x, y, end): (usize, usize, usize), row: &Row, theme: &Theme) {
    for (column, piece) in row {
        let mut style = piece.style(theme);
        if piece.role == CAP {
            style = Style {
                attributes: Attributes::REVERSE | Attributes::BOLD,
                ..theme.style(Role::Hint)
            };
        }
        grid.put_str(x + column, y, end, &piece.text, style);
    }
}

/// Draws a folded place of a decision's code, `path:line`, from column `x`
/// of row `y`.
fn put_folded(grid: &mut Grid, (x, y, end): (usize, usize, usize), place: &str, theme: &Theme) {
    let name = Style {
        attributes: Attributes::BOLD,
        ..theme.style(Role::FileHeader)
    };
    let after = grid.put_str(x, y, end, "▸ ", theme.style(Role::Hint));
    grid.put_str(after, y, end, &fit_left(place, end - after), name);
}

/// Draws `words` with dots between them.
fn dotted(
    grid: &mut Grid,
    (x, y, end): (usize, usize, usize),
    words: &[(String, Role)],
    theme: &Theme,
) {
    let mut at = x;
    for (i, (text, role)) in words.iter().enumerate() {
        if i > 0 {
            at = grid.put_str(at, y, end, " · ", theme.style(Role::Dim));
        }
        let text = fit_right(text, end.saturating_sub(at));
        at = grid.put_str(at, y, end, &text, theme.style(*role));
    }
}

/// Marks the rows from `y` to `bottom` as selected, between columns `x` and
/// `end`.
fn mark(grid: &mut Grid, (x, y, end): (usize, usize, usize), bottom: usize, theme: &Theme) {
    light(grid, (x, y, end), bottom, theme);
    grid.put_str(
        x,
        y,
        end,
        "▸",
        theme.selected(theme.style(Role::Hint), true),
    );
}

/// [`mark`] without its sign, for a row that has a sign of its own.
fn light(grid: &mut Grid, (x, y, end): (usize, usize, usize), bottom: usize, theme: &Theme) {
    for line in y..bottom {
        grid.map_styles(x, line, end, |style| theme.selected(style, true));
    }
}

#[cfg(test)]
mod tests;
