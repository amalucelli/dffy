//! What the page opens on: what the change is and the parts to read it by
//! ([`walk`]), then what there's to decide before it can go in, as a list,
//! and beside it the one selected: of a decision the proof, its code and
//! what goes wrong if it's wrong. Under the decisions is where the review
//! stands ([`stands`]), then what dffy is sure of ([`facts`]), folded into a
//! line where the list has no room for it.
//! With nothing of those selected the map is where the proof would be. The
//! page's other sections are the details, which this turns to and back.

pub(super) mod facts;
mod pieces;
mod stands;
pub(in crate::tui) mod walk;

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
pub(in crate::tui) use self::stands::{Counted, Leads, Stand};
use self::walk::{Asks, Walk};
use super::decide::{cut_lines, paragraph_rows};
use super::{Block, Entry, Goes, Laid, Page, Piece, Row, Spot, Way, bold, piece, row, strong};
use crate::columns::Columns as _;
use crate::render::{Layout, escape, thousands};
use crate::review::session::plural;
use crate::term::Grid;
use crate::theme::{Role, Style, Theme};
use crate::tui::overview::proof::{MARK, Place, Proof};
use crate::tui::overview::{Paragraph, Part, Voice};
use crate::tui::textbox::TextBox;
use crate::tui::tree::{LensOf, ToSettle, fit_left, fit_right};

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

/// The fewest rows that the pane is of use in under the list of a page that
/// isn't so high.
const LEAST_PANE: usize = 9;

/// The rows that a decision's code has under such a list before the words
/// over it have blank ones between them: where it is, and a few of its lines.
const LEAST_CODE: usize = 6;

/// How far in a page with a frame around it is.
const INSET: usize = 2;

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
    /// The walkthrough, whose words say what the change is, and how far the
    /// files are read while that's still to say what it leaves out.
    pub walk: Option<Arc<Walk>>,
    pub reading_files: String,
    /// Without one, what an agent that read it says the change is, escaped,
    /// and whose words those are; `None` for what its authors say it is, or
    /// else for `name`.
    pub sentence: Option<String>,
    pub by: String,
    pub name: String,
    /// How it gets a walkthrough, under that.
    pub asks: Asks,
    /// Why an agent that was to read it couldn't.
    pub failed: Vec<(String, Role)>,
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
    /// Those still open first, then what was asked for and what was found
    /// so.
    pub decisions: Vec<Decision>,
    /// What's over what was asked for, and whose words say that it was.
    pub asked: (String, String),
    /// Who found what was found, and when.
    pub found: String,
    /// Having the change checked.
    pub check: Option<CheckRow>,
    /// Where the review stands, under all of those.
    pub stands: Vec<Stand>,
    /// What the fold of those of `decisions` that are [`Decision::folded`]
    /// says.
    pub more: String,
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
    /// The one that goes into a part, which `enter` opens.
    pub into_part: Option<String>,
    /// The one that marks a part read.
    pub marks: Option<String>,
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

impl Said {
    /// How many of the decisions are open in each part that has any.
    pub(in crate::tui) fn to_decide(&self) -> Vec<(LensOf, ToSettle)> {
        let mut out: Vec<(LensOf, ToSettle)> = Vec::new();
        for of in &self.decisions {
            for part in &of.parts {
                let at = out.iter().position(|(named, _)| named == part);
                let at = at.unwrap_or_else(|| {
                    out.push((part.clone(), ToSettle::default()));
                    out.len() - 1
                });
                of.count_in(&mut out[at].1);
            }
        }
        out
    }
}

impl Decision {
    /// Counts it in what's left to settle, while it's open.
    fn count_in(&self, left: &mut ToSettle) {
        match self.group {
            _ if !self.is_open() => {}
            Group::Found => left.problems += 1,
            Group::Decides | Group::Asked => left.decide += 1,
        }
    }

    /// Whether the user is still to settle it.
    fn is_open(&self) -> bool {
        self.made.is_none() || self.unsettled
    }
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
    /// A key that acts on all of those, on the change itself: `f`, `has
    /// claude fix them all`.
    pub all: Option<Chip>,
    /// Said at the right: the checks, and how much was read.
    pub notes: Vec<(String, Role)>,
}

impl Headline {
    /// What's still open of the change, for where it says that all of it was
    /// read: that isn't whether it can go in.
    fn still(&self) -> String {
        match self.word.as_str() {
            "NOT READ YET" | "NOT REVIEWED YET" => "not reviewed yet".to_owned(),
            "READING" => "being reviewed".to_owned(),
            "HOLD" => "on hold".to_owned(),
            "FAILING" => "a check fails".to_owned(),
            word => word.to_lowercase(),
        }
    }
}

/// What's said of having the change checked, under what there's to decide,
/// all of it escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct CheckRow {
    /// How far a check is that goes, which is all that's said then.
    pub going: Option<walk::Going>,
    /// What came of the last, and why to make one, a row each.
    pub notes: Vec<(String, Role)>,
    /// The key that opens the list of checks, and what it does.
    pub key: Option<String>,
    pub does: String,
    /// The last of `notes` suggests one: the key that has it say so no more.
    pub leaves: Option<String>,
}

impl CheckRow {
    fn rows(&self, width: usize) -> Vec<Row> {
        let room = width.saturating_sub(MARKED);
        let says = |text: &str, most: usize, role: Role| {
            let lines = cut(text, room, most).into_iter();
            lines.map(move |line| row(MARKED, vec![piece(line, role)]))
        };
        if let Some(going) = &self.going {
            return going.rows(MARKED, room);
        }
        let notes = self.notes.iter();
        let mut out: Vec<Row> = notes
            .flat_map(|(text, role)| says(text, 2, *role))
            .collect();
        if let Some(key) = &self.key {
            let role = if self.leaves.is_some() {
                Role::Plain
            } else {
                Role::Dim
            };
            let leaves = self.leaves.as_ref();
            let leaves = leaves.map(|key| [piece("   ", role), cap(key), piece(" not now", role)]);
            let wide: usize = leaves.iter().flatten().map(|of| of.text.width()).sum();
            let does = format!(" {}", self.does);
            let does = fit_right(&does, room.saturating_sub(key.width() + 2 + wide));
            let pieces = [cap(key), piece(does, role)].into_iter();
            out.push(row(
                MARKED,
                pieces.chain(leaves.into_iter().flatten()).collect(),
            ));
        }
        out
    }
}

/// Under which heading something to decide is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Group {
    /// None: it's a decision.
    Decides,
    Asked,
    Found,
}

/// Something to decide, its words escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Decision {
    pub group: Group,
    /// It's listed while the fold under the others is open.
    pub folded: bool,
    /// Which it is, however often they're said again.
    pub id: String,
    /// `Customer data`.
    pub stake: String,
    pub says: String,
    /// What the user wrote on it, under what it says, each whose words to
    /// whom, `your comment`, and the words: all of them where there's room
    /// for them and its keys.
    pub yours: Vec<(String, Vec<Paragraph>)>,
    /// It can't be undone once it's out.
    pub lasts: bool,
    /// What goes wrong, after what `leads` to that.
    pub leads: &'static str,
    pub wrong: Option<String>,
    /// What its author would be asked in the user's name, and the key for
    /// that.
    pub asks: Option<String>,
    /// What was decided: `✓`, in its color, and `accepted`, which the pane
    /// says dimmed, apart from the keys.
    pub made: Option<(&'static str, Role, String)>,
    /// That didn't settle it, so it's the user's to settle still.
    pub unsettled: bool,
    /// What its sign doesn't tell of that, after what it says in the list:
    /// `sent 09:41`; of one that's open, what the user did about it.
    pub short: String,
    /// Said after that in the pane, the last kept where there's no room for
    /// all: where it stands, what comes of it.
    pub after: Vec<String>,
    /// What there's to say of its code as it is now.
    pub doubt: Option<String>,
    /// Which of its run's two reads raised it: `found in both readings`, or
    /// what each said where they disagree.
    pub reads: Vec<(String, Role)>,
    /// Its keys, and what each does.
    pub keys: Vec<Chip>,
    pub places: Vec<Place>,
    /// What else was raised in other words that shows as it, by its claim.
    pub merged: Vec<String>,
    /// The parts of the walkthrough that its code is in the changes of, in
    /// their order.
    pub parts: Vec<LensOf>,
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

/// The key of a step that's done on the change itself.
pub(in crate::tui) const ENTER: &str = "enter";

/// A thing to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Step {
    pub key: String,
    pub says: String,
    /// The key goes down the list to what there's to decide, where others
    /// act on the change itself.
    pub down: bool,
}

/// What of the page is selected, to tell whether it still is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Whereabouts {
    decides: bool,
    whole: bool,
    selected: Option<String>,
    piece: usize,
    boxed: Option<usize>,
    spot: Option<Spot>,
}

/// What's in the list, by its place among others of the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    /// The key that gets a walkthrough, under what the change is, or while
    /// one is made, how far that is.
    Ask,
    /// A part of the walkthrough, and what none of them covers.
    Part(usize),
    Left,
    /// A piece of a change too large to read at once, under those.
    Piece(usize),
    Fact(usize),
    Decision(usize),
    /// The fold over those that are [`Decision::folded`].
    More,
    /// The key that has the change checked, or how far that is, or what was
    /// checked.
    Check,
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
    /// That's the first part, or the key that gets one, which the user
    /// didn't go to.
    by_itself: bool,
    /// A step down went past the last of the list, whose end shows.
    ended: bool,
    /// The decision selected as it was on screen, or as the user went to
    /// it: by its id, what it says.
    drawn: Option<(String, String)>,
    /// Of the fact selected, which place's code shows, and whether the keys
    /// go through its places.
    place: usize,
    inside: bool,
    /// On a page with room for one of them, the proof shows, or the part that
    /// has no room for all of it beside the list.
    over: bool,
    /// It's over a list that had room beside it.
    over_all: bool,
    /// What's selected was gone to from a part: that, and whether it showed
    /// over the list.
    from: Option<((String, usize), bool)>,
    /// The map's box selected, when the keys are the map's.
    boxed: Option<usize>,
    /// The map is drawn across the page, over all else, and what was
    /// selected of the list under it.
    whole: bool,
    covered: Option<(String, usize)>,
    /// The list's first row that showed last, where it has no room for all.
    list_from: usize,
    /// The code's first row that shows, once the user scrolled it.
    scroll: Option<usize>,
    /// Of the decision selected, which place of its code is open; of one
    /// that no longer applies, which place `enter` opens.
    open: usize,
    /// The fold over those that no longer apply is open.
    unfolded: bool,
    /// The one over the rest of what was found is.
    more_open: bool,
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
/// that over those that no longer apply, and that over the rest of what was
/// found.
type FactsOf = (usize, bool, bool, bool, bool);

/// The list's rows of the facts, and how many the decisions over them take,
/// with where the review stands under those.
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

/// The map, laid out for a pane, or across the page, or the part of the
/// walkthrough that's there in its place.
#[derive(Debug)]
struct MapPane {
    of: (usize, usize, bool),
    part: Option<Item>,
    laid: Laid,
    /// [`Block::keys`].
    keys: Range<usize>,
    /// [`Block::cut`].
    cut: bool,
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
    /// The pane has the few rows that the list left it: there's more of most
    /// of what it shows.
    under: bool,
    /// The change itself, and under it the key that gets a walkthrough, or
    /// how far that is.
    top: Range<usize>,
    ask: Range<usize>,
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
    /// The column and row of what's under a list that has the page, and
    /// the width [`Page::foot`] had.
    foot: Option<(usize, usize, usize)>,
    /// The map's first row.
    map_top: usize,
    /// The column and row of what to do next, over the map, and that.
    steps: (usize, usize, Vec<Row>),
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
            let walks = was.walk.is_none() && said.walk.is_some();
            let asked = |said: &Said| said.asks.does.is_some() && said.sentence.is_none();
            let starts = was.asks.going.is_none() && said.asks.going.is_some();
            let asks = (starts || !asked(was) && asked(&said)) && said.walk.is_none();
            // The answer comes where it's asked for, wherever the user was.
            let itself = self.board.by_itself
                || self.board.selected.is_none()
                || starts && was.asks.does.is_some();
            let first = |said: &Said| said.walk.as_ref().and_then(|walk| walk.first_unread());
            // With all of it read, what was read last stays selected.
            let goes_on =
                self.board.by_itself && first(&said).is_some() && first(was) != first(&said);
            let of_part = (self.board.map.as_ref()).is_some_and(|map| map.part.is_some());
            let decides = of_part && was.decisions != said.decisions;
            if (&was.walk, &was.reading_files) != (&said.walk, &said.reading_files) || decides {
                self.board.map = None;
            }
            let going = |said: &Said| said.check.as_ref().is_some_and(|row| row.going.is_some());
            let checks = going(&said) && !going(&self.board.said);
            self.board.said = said;
            if checks && self.board.selected.is_none() && self.board.boxed.is_none() {
                self.board.select(Some(Item::Check));
            }
            if (walks || asks || goes_on) && itself && self.board.boxed.is_none() {
                let item = if asks {
                    Some(Item::Ask)
                } else {
                    first(&self.board.said)
                };
                self.board.select(item);
                self.board.by_itself = true;
            }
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
        if self.board.pieced() || !self.maps() {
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

    /// What's selected, for a message of it to end once something else is.
    pub(in crate::tui) fn whereabouts(&self) -> Whereabouts {
        let board = &self.board;
        Whereabouts {
            decides: board.shown,
            whole: board.whole,
            selected: board.selected.as_ref().map(|(id, _)| id.clone()),
            piece: board.piece,
            boxed: board.boxed,
            spot: (self.selected.as_ref().filter(|_| !board.shown)).map(|(_, spot)| spot.clone()),
        }
    }

    /// Whether it shows the decisions, and not the details.
    pub(in crate::tui) fn decides(&self) -> bool {
        self.board.shown
    }

    /// The decision selected, if one is.
    pub(in crate::tui) fn decision(&self) -> Option<&Decision> {
        // The list of pieces has none, and the map across the page hides
        // the list.
        if self.board.pieced() || self.board.whole {
            return None;
        }
        let at = self.board.decision()?;
        self.board.said.decisions.get(at)
    }

    /// Whether the row that has the change checked is selected.
    pub(in crate::tui) fn on_check(&self) -> bool {
        !self.board.pieced() && self.board.item() == Some(Item::Check)
    }

    /// Whether one that no longer applies is selected, or their fold.
    pub(in crate::tui) fn on_gone(&self) -> bool {
        let item = self.board.item();
        !self.board.pieced() && matches!(item, Some(Item::Gone(_) | Item::Fold))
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
        let shown = |i: usize| board.more_open || !decisions[i].folded;
        let open = |range: Range<usize>| range.filter(|&i| decisions[i].is_open() && shown(i));
        let next = open(at + 1..decisions.len()).next();
        let next = next.or_else(|| open(0..at).next_back());
        board.select(next.map(Item::Decision));
    }

    /// Goes `way` on the decisions' page, as an arrow does.
    pub(super) fn decisions_go(&mut self, way: Way) {
        if self.board.pieced() {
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
        if !board.shown || board.pieced() {
            return false;
        }
        let fold = match board.item() {
            Some(Item::Fold | Item::Gone(_)) if board.unfolded => {
                board.unfolded = false;
                Item::Fold
            }
            Some(Item::More) if board.more_open => {
                board.more_open = false;
                Item::More
            }
            Some(Item::Decision(at)) if board.said.decisions[at].folded => {
                board.more_open = false;
                Item::More
            }
            Some(Item::Fact(at)) if at < board.standing() => return false,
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
        let listed = board.shown && !board.pieced() && board.selected.is_some();
        let other = !board.maps() || board.part().is_some();
        listed && !open && !board.by_itself && board.at.both && other && self.maps()
    }

    /// Selects the change itself, whose pane has the map, from what's
    /// selected of the list. False when that's selected already.
    pub(in crate::tui) fn select_change(&mut self) -> bool {
        let board = &mut self.board;
        let listed = board.shown && !board.pieced() && !board.whole;
        if !listed || board.selected.is_none() || board.by_itself {
            return false;
        }
        board.select(None);
        true
    }

    /// Selects what's `by` further in the list, the change itself before
    /// the first; with the map's keys, the box.
    pub(super) fn decisions_step(&mut self, by: isize) {
        if self.board.pieced() {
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
        if !self.board.pieced() && self.board.toggle() {
            return true;
        }
        let (covers, enters) = self.board.deeper();
        // `enter` does what its row says, so this alone goes to the map.
        let asks = matches!(self.board.item(), Some(Item::Ask | Item::Check));
        let alone = !self.board.pieced() && !self.board.at.both && !self.board.over;
        let covers = covers || asks && alone && self.maps();
        if covers {
            (self.board.over, self.board.scroll) = (true, None);
            self.board.over_all = self.board.at.both;
        }
        self.board.inside |= enters;
        if covers || enters {
            return true;
        }
        let boxed = self.board.boxed.is_some();
        let maps = self.on_change() || (self.on_part() || asks) && !boxed;
        let map = maps && self.boxes() > 0;
        if map {
            self.select_box(0);
        }
        map
    }

    /// Whether `enter` shows more of what's selected here before it opens
    /// that: more of it in place of the list, and its places to go through.
    /// A part it opens at once.
    pub(in crate::tui) fn has_deeper(&self) -> (bool, bool) {
        if !self.decides() || self.on_part() {
            return (false, false);
        }
        self.board.deeper()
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
        if std::mem::take(&mut board.over) || inside {
            return true;
        }
        let Some((from, over)) = board.from.take() else {
            return false;
        };
        board.select(None);
        board.selected = Some(from);
        board.over = over;
        board.keep();
        true
    }

    /// What `esc` does here, in a word or two.
    pub(in crate::tui) fn esc_goes(&self) -> &'static str {
        let board = &self.board;
        if board.whole {
            "closes the map"
        } else if !board.shown {
            "decisions"
        } else if board.boxed.is_some() && board.part().is_some() {
            "part"
        } else if board.boxed.is_some() || board.inside || board.over {
            "list"
        } else if board.from.is_some() {
            "part"
        } else if self.esc_shows_map() {
            "map"
        } else {
            "back"
        }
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
        if board.pieced() {
            return None;
        }
        if let Some(at) = board.boxed {
            let map = board.map.as_ref()?;
            return Some(map.laid.entries.get(at)?.goes.clone());
        }
        let line = |(path, side, line): (String, Side, usize)| Goes::Line { path, side, line };
        let place = match (board.item()?, board.places()) {
            (Item::Ask, _) => return Some(Goes::Explain),
            (Item::Check, _) => return Some(Goes::Check),
            (Item::Part(at), _) => return Some(Goes::Page(Some(at), None)),
            (Item::Left, _) => return Some(Goes::Page(None, None)),
            (Item::Fact(at), None) => return board.facts[at].goes.clone(),
            (Item::Fact(at), Some(places)) => match board.facts[at].threads.get(board.place) {
                Some(root) => return Some(Goes::Thread(root.clone())),
                None => places.get(board.place)?,
            },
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
            (Item::Fold | Item::More | Item::Sure | Item::Piece(_), _) => return None,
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
        if self.board.pieced() {
            return self.click_pieces(y);
        }
        self.board.line = None;
        let at = &self.board.at;
        if at.ask.contains(&y) {
            let again = self.board.item() == Some(Item::Ask);
            self.board.select(Some(Item::Ask));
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
        // A decision of a part is gone to at once.
        if let Some(Entry {
            goes: Goes::Decision(id),
            ..
        }) = map.and_then(|map| map.laid.entries.get(hit))
        {
            let id = id.clone();
            self.select_decision(&id);
            return false;
        }
        let again = self.board.boxed == Some(hit);
        self.select_box(hit);
        again
    }

    /// Selects the decision called `id`, while there's one.
    pub(in crate::tui) fn select_decision(&mut self, id: &str) {
        let at = (self.board.said.decisions.iter()).position(|of| of.id == id);
        let part = self.board.part().is_some();
        if let Some(at) = at {
            self.board.more_open |= self.board.said.decisions[at].folded;
            let over = std::mem::take(&mut self.board.over);
            let from = self.board.selected.take().filter(|_| part);
            self.board.select(Some(Item::Decision(at)));
            self.board.from = from.map(|from| (from, over));
        }
    }

    /// The name of the key whose cap, or what it says it does, is at column
    /// `x` of the page's row `y`: in the pane of what's selected, or under a
    /// list that has the page.
    pub(in crate::tui) fn key_at(&self, x: usize, y: usize) -> Option<String> {
        let board = &self.board;
        let on = |rows: &[Row], (left, top): (usize, usize)| {
            let row = rows.get(y.checked_sub(top)?)?;
            key_at(row, x.checked_sub(left)?).map(str::to_owned)
        };
        if let Some((left, top, width)) = board.at.foot {
            return on(&self.foot(width), (left, top));
        }
        let Some(decision) = self.decision() else {
            if board.pieced() || !board.maps() || !board.at.pane.has(x, y) {
                return None;
            }
            let (left, top, steps) = &board.at.steps;
            return on(steps, (*left, *top)).or_else(|| {
                let pane = board.map.as_ref()?;
                let at = y.checked_sub(board.at.map_top)?;
                let boxed = self.boxed_keys().filter(|_| pane.keys.contains(&at));
                let rows = boxed.as_ref().unwrap_or(&pane.laid.rows);
                let first = boxed.as_ref().map_or(0, |_| pane.keys.start);
                on(
                    rows,
                    (board.at.pane.columns.start, board.at.map_top + first),
                )
            });
        };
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
        // What's listed under a diagram comes after its last box.
        let under = || entries.iter().position(|entry| !entry.boxed);
        let under = || under().filter(|&to| way == Way::Down && to > at);
        if let Some(to) = super::toward(entries, at, way).or_else(under) {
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
        // The boxes of a part's diagram are in it.
        if !self.on_part() {
            self.board.selected = None;
        }
        let lit = self.board.map.as_ref().and_then(|pane| {
            let (entry, map) = (pane.laid.entries.get(at)?, pane.laid.map.as_ref()?);
            let mut parts = self.model.parts.iter();
            let spot = |path: &dffy_core::bstr::BString| Spot::Part(path.clone());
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
        if self.board.pieced() {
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
        let covers = self.board.over && (self.board.over_all || beside.is_none() && !high);
        self.board.over &= covers;
        let under = beside.is_none() && !covers && self.list_above((width, bottom - at), high);
        let both = !covers && (beside.is_some() || under);
        (self.board.at.both, self.board.at.under) = (both, under && !high);
        if covers {
            list = Area::default();
        } else if let Some(wide) = beside {
            list.columns.end = x + wide;
            pane.columns.start = list.columns.end + BETWEEN;
            for y in at..bottom {
                grid.put_str(list.columns.end + 1, y, end, "│", line);
            }
            self.fold_facts(wide, bottom - at);
        } else if both {
            let (most, rows) = if high {
                ((bottom - at) / 2, self.list_rows(width))
            } else {
                (bottom - at - 1 - LEAST_PANE, self.close_rows(width))
            };
            list.rows.end = at + (rows + self.more_said(width)).min(most);
            pane.rows.start = (list.rows.end + 1 + usize::from(high)).min(bottom);
            let y = list.rows.end;
            grid.put_str(x, y, end, &"─".repeat(width), line);
            // Up to the frame's borders, where there's one.
            if let Some(border) = x.checked_sub(INSET) {
                grid.put_str(border, y, x, "├─", line);
                grid.put_str(end, y, end + INSET, "─┤", line);
            }
        } else if self.board.writing.is_some() {
            list = Area::default();
        } else {
            pane = Area::default();
            self.draw_foot(grid, (x, end), &mut list.rows, theme);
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
                _ => {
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
        let steps = &mut areas.steps;
        (steps.0, steps.1) = (steps.0.saturating_sub(x), steps.1.saturating_sub(y));
        let places = &mut areas.places.0;
        *places = places.start.saturating_sub(y)..places.end.saturating_sub(y);
        for rows in [&mut areas.code, &mut areas.gone] {
            *rows = rows.start.saturating_sub(y)..rows.end.saturating_sub(y);
        }
        for (row, _) in &mut areas.folded {
            *row = row.saturating_sub(y);
        }
        areas.ask = areas.ask.start.saturating_sub(y)..areas.ask.end.saturating_sub(y);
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

    /// Draws [`Page::foot`] at the end of the `rows` that a list has in columns
    /// `x..end`, which it takes from them, if they have room for it.
    fn draw_foot(
        &mut self,
        grid: &mut Grid,
        (x, end): (usize, usize),
        rows: &mut Range<usize>,
        theme: &Theme,
    ) {
        let foot = self.foot(end - x);
        if foot.is_empty() || foot.len() + LEFT > rows.len() {
            return;
        }
        rows.end -= foot.len() + 1;
        for (y, line) in (rows.end + 1..).zip(&foot) {
            put(grid, (x + MARKED, y, end), line, theme);
        }
        self.board.at.foot = Some((x + MARKED, rows.end + 1, end - x));
    }

    /// Whether a page of `width` columns that isn't wide, and `height` rows
    /// under the sentence, has the pane under the list: one that's `high`
    /// does, and another while the list leaves it enough rows. The facts are
    /// folded for that.
    fn list_above(&mut self, (width, height): (usize, usize), high: bool) -> bool {
        if high {
            self.fold_facts(width, height / 2);
            return true;
        }
        let Some(most) = height.checked_sub(1 + LEAST_PANE) else {
            return false;
        };
        if self.board.writing.is_some() {
            return false;
        }
        self.fold_facts(width, most);
        self.close_rows(width) <= most
    }

    /// [`Page::list_rows`] of a list that isn't so high, whose decisions have
    /// no row between them.
    fn close_rows(&mut self, width: usize) -> usize {
        let between = self.board.listed().count();
        let groups = 1 + self.board.headings().count();
        (self.list_rows(width)).saturating_sub(between.saturating_sub(groups))
    }

    /// How many more rows a list `width` columns wide takes with all that
    /// each decision says.
    fn more_said(&self, width: usize) -> usize {
        let said = &self.board.said;
        let shape = Shape::of(said.decisions.iter().chain(&said.gone), width);
        let more = |of| shape.count(of, usize::MAX) - shape.count(of, SAYS);
        let listed = self.board.listed().map(|at| &said.decisions[at]);
        listed.map(more).sum()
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
        let by = |key: &Option<String>, does: &str| Some((key.clone()?, does.to_owned()));
        let more = |does: &str| by(&said.deeper, does);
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
        if let Some(part) = self.board.part() {
            let opens = match part {
                Item::Part(_) => " reads it",
                _ => " reads them",
            };
            let mut keys = vec![cap("enter"), piece(opens, Role::Plain)];
            let says = said.into_part.as_ref().filter(|_| part != Item::Left);
            keys.extend(says.into_iter().flat_map(|key| {
                let does = piece(" what it says", Role::Plain);
                [piece("   ", Role::Plain), cap(key), does]
            }));
            let marks = said.marks.as_ref().zip(self.marking(part));
            keys.extend(marks.into_iter().flat_map(|(key, does)| {
                [
                    piece("   ", Role::Plain),
                    cap(key),
                    piece(does, Role::Plain),
                ]
            }));
            return vec![row(0, keys)];
        }
        let more = match (self.board.item(), self.board.places()) {
            (Some(Item::Gone(_)), _) => more("what it said"),
            (Some(Item::Fold), _) if self.board.unfolded => more("closes them"),
            (Some(Item::Sure), _) if self.board.sure_open => more("closes them"),
            (Some(Item::More), _) if self.board.more_open => more("closes them"),
            (Some(Item::Fold | Item::More | Item::Sure), _) => more("opens them"),
            // Its own row says what `enter` does.
            (Some(Item::Ask | Item::Check), _) => {
                by(&said.into_part, "the map").filter(|_| self.maps())
            }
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
        // A key that acts on the change itself does something else on
        // anything else. The one that goes down the list comes to what
        // there's to decide only where that's next.
        let opens = self.board.item().is_some();
        let decides = matches!(self.board.below(), Some(Item::Decision(_)));
        let next = self.board.said.next.iter();
        let next = next.filter(|step| if step.down { decides } else { !opens });
        let next: Vec<&Step> = next.collect();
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
        let headline = self.board.pieces.as_ref().map(|of| &of.headline);
        let headline = headline.unwrap_or(&said.headline);
        // On a decision the key is that one's.
        let all = (headline.all.as_ref()).filter(|_| self.decision().is_none() && !self.on_gone());
        let (after, drawn) = Self::headline(grid, (headline, all), at, high, theme);
        let notes = &headline.notes[..drawn];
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

    /// Draws `headline`, with the key for `all`. Returns the row after it,
    /// and how many of its notes there was room for.
    fn headline(
        grid: &mut Grid,
        (headline, all): (&Headline, Option<&Chip>),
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
        let words = fit_right(&headline.says, end.saturating_sub(at));
        let mut after = grid.put_str(at, line, end, &words, says);
        let notes = &headline.notes[..];
        let wide = |notes: &[(String, Role)]| {
            let wide: usize = notes.iter().map(|(text, _)| text.width()).sum();
            wide + 3 * notes.len().saturating_sub(1)
        };
        // The last of the notes goes first where there's no room for all.
        let fit = |notes: &[(String, Role)], after: usize| {
            let mut some = (0..=notes.len()).rev();
            some.find(|&n| after + 2 + wide(&notes[..n]) <= end)
                .unwrap_or(0)
        };
        let chip =
            |does: &str, key: &str| row(0, vec![cap(key), piece(format!(" {does}"), Role::Plain)]);
        let chips = all.map(|all| [chip(&all.does, &all.key), chip(&all.short, &all.key)]);
        let width = |chip: &Row| -> usize { chip.iter().map(|(_, of)| of.text.width()).sum() };
        // In short where it would take the place of a note.
        let mut left = chips;
        if let Some([full, short]) = &left {
            let roomy = after + 3 + width(full) + 2 + wide(notes) <= end;
            let chip = if roomy { full } else { short };
            if after + 3 + width(chip) <= end {
                put(grid, (after + 3, line, end), chip, theme);
                after += 3 + width(chip);
                left = None;
            }
        }
        let mut drawn = fit(notes, after);
        dotted(
            grid,
            (end - wide(&notes[..drawn]).min(end), line, end),
            &notes[..drawn],
            theme,
        );
        // On a high page the row under it takes what had no room.
        if high && (left.is_some() || drawn == 0) {
            let mut at = at.min(x + headline.word.width() + 4 + 2);
            if let Some([full, short]) = &left {
                let fits = |chip: &&Row| at + width(chip) <= end;
                let order = if drawn < notes.len() {
                    [short; 2]
                } else {
                    [full, short]
                };
                if let Some(chip) = order.into_iter().find(fits) {
                    put(grid, (at, line + 1, end), chip, theme);
                    at += width(chip) + 1;
                }
            }
            let more = fit(&notes[drawn..], at);
            let mut some = notes[drawn..][..more].to_vec();
            // At least what the first is about, without its key.
            if let Some((note, role)) = notes.get(drawn).filter(|_| more == 0) {
                let about = note.split(" · ").next().unwrap_or(note);
                let fits = at + 2 + about.width() <= end;
                some.extend(fits.then(|| (about.to_owned(), *role)));
            }
            dotted(grid, (at + 2, line + 1, end), &some, theme);
            drawn += more;
        }
        (line + if high { 2 } else { 1 }, drawn)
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
        let columns = room.min(READ + 20);
        let what = self.says_what(columns, high);
        let top = y;
        let wide = (end - x).min(MARKED + READ + 20);
        let heading = walk::noted("WHAT'S THIS", &what.by, wide);
        // Over the list on a small page, what's selected needs the row.
        let taken = !high && end - x < BESIDE && (self.board.over || self.board.writing.is_some());
        let heading = (!taken).then_some((x, &heading));
        let says = what.lines.iter().map(|line| (x + MARKED, line));
        for (at, line) in heading.into_iter().chain(says) {
            if y < bottom {
                put(grid, (at, y, end), line, theme);
                y += 1;
            }
        }
        let sentence = top..y;
        y = y.max(top + 2);
        if !taken && y < bottom {
            y = self.draw_asks(grid, (x, y, end), (columns, bottom), sentence.end, theme);
        }
        let board = &self.board;
        let notes = &board.said.failed;
        if !notes.is_empty() && y < bottom {
            dotted(grid, (x + MARKED, y, end), notes, theme);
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

    /// Draws how the change gets a walkthrough, or how far that is, in
    /// `columns` columns and over row `bottom`, a row apart from the words
    /// that end over row `words`, which may be somebody else's. Returns the
    /// row after it.
    fn draw_asks(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        (columns, bottom): (usize, usize),
        words: usize,
        theme: &Theme,
    ) -> usize {
        let (says, does) = self.asks_for_walk(columns);
        if says.is_empty() && does.is_none() {
            return y;
        }
        let top = y.max(words + 1);
        // While it goes, all of it is the row; else the key alone.
        let from = if does.is_some() { says.len() } else { 0 };
        let rows: Vec<Row> = says.into_iter().chain(does).collect();
        let last = (top + rows.len()).min(bottom);
        for (y, line) in (top..last).zip(&rows) {
            put(grid, (x + MARKED, y, end), line, theme);
        }
        let row = top + from..last;
        if row.is_empty() || !self.board.items().any(|item| item == Item::Ask) {
            return last;
        }
        if self.board.item() == Some(Item::Ask) {
            let end = end.min(x + MARKED + READ + 21);
            mark(grid, (x, row.start, end), row.end, theme);
        }
        self.board.at.ask = row;
        last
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
        (self.walk_height(width) + made.decisions + facts).max(1)
    }

    /// How many rows of a list `width` columns wide the parts take.
    fn walk_height(&self, width: usize) -> usize {
        let rows = self.board.walk_rows(width);
        rows.iter().map(|(_, rows)| rows.len()).sum()
    }

    /// Folds the facts under the decisions into a line where a list `width`
    /// columns wide and `height` high hasn't room for all of them. A fact
    /// selected stays so, in the fold opened.
    fn fold_facts(&mut self, width: usize, height: usize) {
        let said = &self.board.said;
        let walks = said.walk.is_some();
        let under = walks || !(said.decisions.is_empty() && said.gone.is_empty());
        let over = self.walk_height(width);
        let made = self.board.fact_rows(width);
        let folds = under && over + made.decisions + made.rows > height;
        let board = &mut self.board;
        if folds == board.folds {
            return;
        }
        if matches!(board.item(), Some(Item::Fact(at)) if at >= board.standing()) {
            board.sure_open = true;
        }
        board.folds = folds;
        board.keep();
    }

    /// Draws the parts, the decisions and the facts under them, scrolled to
    /// what's selected where they don't all fit.
    fn draw_list(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        high: bool,
        theme: &Theme,
    ) {
        let made = self.board.fact_rows(end - x);
        let height = bottom.saturating_sub(y);
        // All of each decision is said where that has room with the rest.
        let rows = if high {
            self.list_rows(end - x)
        } else {
            self.close_rows(end - x)
        };
        let whole = rows + self.more_said(end - x) <= height;
        let board = &self.board;
        let (decisions, gone) = (&board.said.decisions, &board.said.gone);
        let shape = Shape {
            most: if whole { usize::MAX } else { SAYS },
            ..Shape::of(decisions.iter().chain(gone), end - x)
        };
        let mut blocks = board.decided_blocks(&shape, end - x);
        blocks.extend(board.stand_rows(end - x));
        let above = blocks.len();
        if board.folds {
            blocks.push((Some(Item::Sure), Cow::Borrowed(&made.fold)));
        }
        if !board.folds || board.sure_open {
            let facts = made.facts.iter();
            blocks
                .extend(facts.map(|(fact, rows)| (fact.map(Item::Fact), Cow::Borrowed(&rows[..]))));
        }
        let walk = board.walk_rows(end - x);
        let first: usize = walk.iter().map(|(_, rows)| rows.len()).sum();
        let total: usize = blocks.iter().map(|(_, rows)| rows.len()).sum();
        // Apart where there's room, and those decided from the open always.
        let apart = high && first + total + above <= height;
        let item = |at: usize| blocks.get(at).and_then(|(item, _)| *item);
        let gap = |at: usize| {
            if at + 1 == above {
                above < blocks.len()
            } else {
                board.gap((item(at), item(at + 1)), apart)
            }
        };
        let mut top = 0;
        let gaps = std::iter::repeat_n(false, walk.len()).chain((0..blocks.len()).map(gap));
        let gaps: Vec<bool> = gaps.collect();
        let walk = walk.into_iter().map(|(item, rows)| (item, rows.into()));
        let blocks: Vec<ListRows<'_>> = walk.chain(blocks).collect();
        let spans: Vec<Range<usize>> = (blocks.iter().zip(gaps))
            .map(|((_, rows), gap)| {
                let span = top..top + rows.len();
                top = span.end + usize::from(gap);
                span
            })
            .collect();
        let selected = board.item();
        let cut = board.decision().is_some_and(|i| {
            let of = &decisions[i];
            of.made.is_some() || shape.lines(of).len() > shape.most
        });
        let all = spans.last().map_or(0, |span| span.end);
        let wanted = wanted(&blocks, &spans, (selected, board.ended));
        let seen = Window::of(board.list_from, wanted, (all, height));
        seen.say(grid, (x, y, end), (&blocks, &spans), theme);
        let (y, scroll, height) = (
            y + usize::from(seen.above),
            seen.rows.start,
            seen.rows.len(),
        );
        let inside = board.boxed.is_some() || board.inside;
        let mut placed = Vec::new();
        for ((item, rows), span) in blocks.iter().zip(&spans) {
            let shown = span.start.max(scroll)..span.end.min(scroll + height);
            if shown.is_empty() {
                continue;
            }
            let part = matches!(item, Some(Item::Part(_) | Item::Left));
            let lit = part && *item == selected && !inside;
            for line in shown.clone() {
                let (at, row) = (y + line - scroll, &rows[line - span.start]);
                if lit {
                    put(grid, (x, at, end), &undimmed(row), theme);
                } else {
                    put(grid, (x, at, end), row, theme);
                }
            }
            let rows = y + shown.start - scroll..y + shown.end - scroll;
            let Some(item) = *item else { continue };
            // What it's called is in its first row.
            let titled = shown.start == span.start;
            match selected {
                // What's selected is inside its pane.
                Some(of) if of == item && inside => {
                    grid.put_str(x, rows.start, end, "▹", theme.style(Role::Hint));
                }
                // Its own sign is beside it, which the mark would stack on.
                Some(Item::Fold | Item::More | Item::Sure) if Some(item) == selected => {
                    light(grid, (x, rows.start, end), rows.end, theme);
                }
                Some(of) if of == item => mark(grid, (x, rows.start, end), rows.end, theme),
                Some(Item::Decision(of)) if titled && board.has(item, &decisions[of]) => {
                    grid.put_str(x, rows.start, end, "▹", theme.style(Role::Hint));
                }
                _ => {}
            }
            placed.push((rows, item));
        }
        (self.board.at.rows, self.board.at.cut) = (placed, cut);
        self.board.list_from = scroll;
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
        let deeper = (board.said.deeper.clone()).filter(|_| board.at.under);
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
            let code = deeper.map(|key| Chip {
                key,
                does: "its code".to_owned(),
                short: "code".to_owned(),
                works: true,
            });
            let keys = decision.keys.iter().cloned().chain(code).chain(back);
            let keys: Vec<Chip> = keys.collect();
            let code = if board.at.under { LEAST_CODE } else { 0 };
            let rows = words(decision, &keys, (room, fits, code));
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
            && !board.said.decisions[i].places.is_empty()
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

    /// Whether a fact with places is selected.
    pub(in crate::tui) fn on_places(&self) -> bool {
        !self.board.pieced() && !self.board.whole && self.board.places().is_some()
    }

    /// Whether a step down the list selects something to decide.
    pub(in crate::tui) fn below_decides(&self) -> bool {
        matches!(self.board.below(), Some(Item::Decision(_)))
    }

    /// [`Page::step_proof`] of the places of the fact selected.
    pub(in crate::tui) fn step_place(&mut self, by: isize) -> Option<bool> {
        let board = &mut self.board;
        let places = board.inner().filter(|&places| places > 1)?;
        let to = board.place.cast_signed() + by;
        let round = !(0..places.cast_signed()).contains(&to);
        board.place = to.rem_euclid(places.cast_signed()).cast_unsigned();
        board.scroll = None;
        board.over |= !board.at.both;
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
            y += shown.len();
            let more = places.len() - shown.end;
            let more = [(first, "↑", "above"), (more, "↓", "more")];
            let more = more.iter().filter(|(n, ..)| *n > 0);
            let more: Vec<String> = more
                .map(|(n, way, says)| format!("{way} {} {says}", thousands(*n)))
                .collect();
            if !more.is_empty() {
                grid.put_str(x + MARK, y, end, &more.join(" · "), dim);
                y += 1;
            }
            y += 1;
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
        let mut rows = claimed(of, room);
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
            let after = put_folded(grid, (inside, y, end), &at, theme) + 2;
            if let Some(note) = place.note.as_ref().filter(|_| after < end) {
                let note = fit_right(note, end - after);
                grid.put_str(after, y, end, &note, theme.style(Role::Dim));
            }
            y += 1;
        }
        self.board.at.gone = top..y;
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
        let top = y;
        for line in &rows {
            if y < bottom {
                put(grid, (x + MARK, y, end), line, theme);
                y += 1;
            }
        }
        self.board.at.steps = (x + MARK, top, rows);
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
        let (keys, none) = (self.boxed_keys(), Row::new());
        for (i, line) in laid.rows.iter().enumerate().take(height) {
            let lit = lit.filter(|(map, _)| map.rows.contains(&i));
            let line = match (lit, &keys) {
                (Some((map, (_, rows))), _) => rows.get(i - map.rows.start).unwrap_or(line),
                (None, Some(keys)) if pane.keys.contains(&i) => {
                    keys.get(i - pane.keys.start).unwrap_or(&none)
                }
                _ => line,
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
        let part = self.board.part().filter(|_| !whole);
        let laid = self.board.map.as_ref();
        if laid.is_some_and(|map| map.of == of && map.part == part) {
            return;
        }
        if let Some(item) = part {
            let block = self.part_block(item, (width, height));
            self.put_laid((of, part), block);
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
        let block = section.map_or_else(Block::default, |section| {
            (section.show)(height.min(section.wish))
        });
        self.put_laid((of, part), block);
    }

    /// Has the map's pane show `block`, laid out for what `of` says. The
    /// box selected stays so.
    fn put_laid(&mut self, (of, part): ((usize, usize, bool), Option<Item>), block: Block) {
        let boxed = self.board.boxed.take();
        let was = self.board.map.as_ref().zip(boxed);
        let spot = was.and_then(|(pane, at)| Some(pane.laid.entries.get(at)?.spot.clone()));
        self.board.map = Some(MapPane {
            of,
            part,
            keys: block.keys,
            cut: block.cut,
            laid: Laid {
                size: (of.0, of.1),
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
    /// Whether the pieces of the change have the page: with a walkthrough
    /// they're under its parts.
    fn pieced(&self) -> bool {
        self.pieces.is_some() && self.said.walk.is_none()
    }

    /// Whether going into what's selected shows it in place of the list, and
    /// whether the keys go through its places then.
    fn deeper(&self) -> (bool, bool) {
        let places = self.inner();
        let own = matches!(
            self.item(),
            Some(Item::Fact(_) | Item::Fold | Item::More | Item::Sure | Item::Ask | Item::Check)
        );
        if places.is_none() && own {
            return (false, false);
        }
        let cut = self.part().is_some() && self.map.as_ref().is_some_and(|pane| pane.cut);
        let covers = (!self.at.both || cut || self.at.under) && !self.over;
        let enters = !self.inside && places.is_some_and(|places| places > 1);
        (covers, enters)
    }

    /// How many places the keys go through inside the fact selected.
    fn inner(&self) -> Option<usize> {
        self.places().map(<[Place]>::len)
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
        let goes = |fact: &Fact| fact.goes.is_some() || !fact.places.is_empty();
        let all = move || (self.facts.iter().enumerate()).filter(move |(_, fact)| goes(fact));
        let standing = self.standing();
        let stands = all().take_while(move |(i, _)| *i < standing);
        let facts = all().filter(move |(i, _)| listed && *i >= standing);
        let more = self.folded().next().map(|_| Item::More);
        let folded = self.folded().filter(|_| self.more_open);
        let decisions = (self.plainly().map(Item::Decision))
            .chain(more)
            .chain(folded.map(Item::Decision))
            .chain(self.said.check.as_ref().map(|_| Item::Check));
        let fold = (!self.said.gone.is_empty()).then_some(Item::Fold);
        let gone = (0..self.said.gone.len()).filter(|_| self.unfolded);
        let walk = self.said.walk.as_ref();
        let parts = walk.map_or(0, |walk| walk.pages.len());
        let some =
            walk.is_some_and(|walk| walk.left.as_ref().is_none_or(|of| !of.files.is_empty()));
        let asks = &self.said.asks;
        let ask = walk.is_none() && (asks.does.is_some() || asks.going.is_some());
        (ask.then_some(Item::Ask).into_iter())
            .chain((0..parts).map(Item::Part))
            .chain(some.then_some(Item::Left))
            .chain((0..self.pieces.as_ref().map_or(0, |of| of.pieces.len())).map(Item::Piece))
            .chain(decisions)
            .chain(fold)
            .chain(gone.map(Item::Gone))
            .chain(stands.map(|(i, _)| Item::Fact(i)))
            .chain(self.folds.then_some(Item::Sure))
            .chain(facts.map(|(i, _)| Item::Fact(i)))
    }

    /// The decisions listed whatever is open, and those in the fold under
    /// them, by where they are among all of them.
    fn plainly(&self) -> impl Iterator<Item = usize> {
        let decisions = &self.said.decisions;
        (0..decisions.len()).filter(|&at| !decisions[at].folded)
    }

    fn folded(&self) -> impl Iterator<Item = usize> {
        let decisions = &self.said.decisions;
        (0..decisions.len()).filter(|&at| decisions[at].folded)
    }

    /// The decisions listed now.
    fn listed(&self) -> impl Iterator<Item = usize> {
        let folded = self.folded().filter(|_| self.more_open);
        self.plainly().chain(folded)
    }

    /// The first decision under each heading, with that.
    fn headings(&self) -> impl Iterator<Item = (usize, (&str, &str))> {
        let said = &self.said;
        let first = |group: Group| said.decisions.iter().position(|of| of.group == group);
        let asked = (&*said.asked.0, &*said.asked.1);
        let found = ("PROBLEMS", &*said.found);
        let all = [(Group::Asked, asked), (Group::Found, found)];
        all.into_iter()
            .filter_map(move |(group, says)| Some((first(group)?, says)))
    }

    /// Opens or closes the fold selected. False when no fold is.
    fn toggle(&mut self) -> bool {
        match self.item() {
            Some(Item::More) => self.more_open = !self.more_open,
            Some(Item::Fold) => self.unfolded = !self.unfolded,
            Some(Item::Sure) => self.sure_open = !self.sure_open,
            _ => return false,
        }
        true
    }

    /// The list's rows of the facts in `width` columns, made once for what's
    /// said and how it's folded.
    fn fact_rows(&mut self, width: usize) -> Rc<FactRows> {
        let open = (self.sure_open, self.unfolded, self.more_open);
        let of = (width, self.ran_above, open.0, open.1, open.2);
        if let Some(made) = self.fact_rows.get(&of) {
            return Rc::clone(made);
        }
        let said = &self.said;
        let shape = Shape::of(said.decisions.iter().chain(&said.gone), width);
        let gone = said.gone.iter().filter(|_| self.unfolded);
        let listed = self.listed().map(|at| &said.decisions[at]);
        let decisions: usize = (listed.chain(gone))
            .map(|of| shape.count(of, SAYS) + 1)
            .sum();
        // The folds' own lines, and the headings.
        let folds = [said.gone.is_empty(), self.folded().next().is_none()];
        let folds = folds.iter().filter(|none| !**none).count();
        let check = said
            .check
            .as_ref()
            .map_or(0, |row| row.rows(width).len() + 1);
        let facts = facts::rows(self.listed_facts(), said, width);
        let stands: usize = self.stand_rows(width).iter().map(|of| of.1.len()).sum();
        let stands = stands + usize::from(stands > 0);
        let made = Rc::new(FactRows {
            decisions: decisions + folds + self.headings().count() + check + stands,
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
        let facts = self.facts.iter().enumerate().skip(self.standing());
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
            _ => return None,
        })
    }

    /// The decisions as `shape` has them in a list `width` columns wide, and
    /// under them those that no longer apply, or their fold alone.
    fn decided_blocks(&self, shape: &Shape, width: usize) -> Vec<ListRows<'_>> {
        let (decisions, gone) = (&self.said.decisions, &self.said.gone);
        let entry = |at: usize| {
            let rows = shape.entry(&decisions[at], false);
            (Some(Item::Decision(at)), rows.into())
        };
        let mut blocks: Vec<ListRows<'_>> = Vec::new();
        let mut headings = self.headings().peekable();
        for at in self.plainly() {
            while let Some((_, (says, note))) = headings.next_if(|(first, _)| *first <= at) {
                blocks.push((None, vec![walk::noted(says, note, width)].into()));
            }
            blocks.push(entry(at));
        }
        // All of what's under it is in the fold.
        for (_, (says, note)) in headings {
            blocks.push((None, vec![walk::noted(says, note, width)].into()));
        }
        if self.folded().next().is_some() {
            let fold = fold(&self.said.more, self.more_open, width);
            blocks.push((Some(Item::More), vec![fold].into()));
        }
        blocks.extend(self.folded().filter(|_| self.more_open).map(entry));
        let check = self.said.check.as_ref();
        blocks.extend(check.map(|row| (Some(Item::Check), row.rows(width).into())));
        if !gone.is_empty() {
            let says = match gone.len() {
                1 => "1 no longer applies: its code changed".to_owned(),
                gone => format!("{gone} no longer apply: their code changed"),
            };
            let fold = fold(&says, self.unfolded, width);
            blocks.push((Some(Item::Fold), vec![fold].into()));
        }
        blocks.extend(
            (gone.iter().enumerate())
                .filter(|_| self.unfolded)
                .map(|(i, of)| (Some(Item::Gone(i)), shape.entry(of, true).into())),
        );
        blocks
    }

    /// The places of the fact selected, if it has any.
    fn places(&self) -> Option<&[Place]> {
        match self.item()? {
            Item::Fact(at) => Some(&*self.facts[at].places).filter(|of| !of.is_empty()),
            _ => None,
        }
    }

    /// Whether there's a blank row after one of the decisions, or of what's
    /// under them, before the `next`: `apart` where there's room for that.
    fn gap(&self, (of, next): (Option<Item>, Option<Item>), apart: bool) -> bool {
        match (of, next) {
            (Some(Item::Decision(of)), Some(Item::Decision(_))) => {
                let all = &self.said.decisions;
                let group = all[of].group;
                // While an agent reads, one that's decided stays where it is.
                let mut open = all.iter();
                let open = open.rposition(|of| of.group == group && of.made.is_none());
                open.is_some_and(|last| of == last || apart && of < last)
            }
            (Some(Item::Decision(_)), Some(Item::More)) => apart,
            (Some(Item::Decision(_) | Item::More | Item::Check), next) => {
                !matches!(next, Some(Item::Decision(_)))
            }
            // Where the review stands has a heading over it.
            (Some(Item::Fold | Item::Gone(_)), None) => true,
            _ => false,
        }
    }

    /// Whether the map is what's beside the list.
    fn maps(&self) -> bool {
        let own = matches!(self.item(), Some(Item::Gone(_)));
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
        let bottom = y + rows;
        let open = open.map(|open| open % places.max(1));
        let all = proof.lay(layout, end - x, open);
        // A decision's other places are a line each, where they are among
        // them, and over them what they are, which is open and the keys that
        // go through them.
        let folded = proof.folded();
        let (before, after) = folded.split_at(open.unwrap_or(0).min(folded.len()));
        let mut y = y;
        self.at.folded.clear();
        let said = &self.said;
        // Code goes before it where there's little room.
        let room = rows >= folded.len() + 4;
        if let (Some(open), true) = (open, room) {
            let mut says = String::new();
            if places > 1 {
                let _ = write!(says, "{} of {places}", open + 1);
                for (key, does) in [(&said.moves.0, "next"), (&said.moves.1, "previous")] {
                    if let Some(key) = key {
                        let _ = write!(says, " · {key} {does}");
                    }
                }
            }
            let heading = strong("WHERE IT SHOWS", Role::Dim);
            let after = inside + heading.text.width() + 3;
            put(grid, (inside, y, end), &row(0, vec![heading]), theme);
            let says = fit_right(&says, end.saturating_sub(after));
            grid.put_str(after, y, end, &says, theme.style(Role::Dim));
            y += 1;
        }
        for (at, place) in before.iter().enumerate().take(bottom.saturating_sub(y + 1)) {
            put_folded(grid, (inside, y, end), place, theme);
            self.at.folded.push((y, at));
            y += 1;
        }
        let rows = rows
            .saturating_sub(y - start + after.len())
            .max(rows.min(1));
        let shown = if all > rows {
            // What a place is goes before that there's more of it.
            rows.saturating_sub(1).max(proof.head().min(rows))
        } else {
            all
        };
        let top = self.scroll.unwrap_or_else(|| proof.start(shown));
        let top = top.min(all.saturating_sub(shown));
        proof.draw(grid, (x, y, end), (top, shown), theme);
        (self.at.height, self.at.scroll, self.at.code) = (shown, top, y..y + shown);
        y += shown;
        if all != shown && rows > shown {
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
        for (at, place) in (first..).zip(after).take(bottom.saturating_sub(y)) {
            put_folded(grid, (inside, y, end), place, theme);
            self.at.folded.push((y, at));
            y += 1;
        }
        y
    }

    fn id(&self, item: Item) -> String {
        match item {
            Item::Ask => "ask".to_owned(),
            Item::Check => "check".to_owned(),
            Item::Part(at) => {
                let part = self.said.walk.as_ref().and_then(|walk| walk.pages.get(at));
                format!("part {}", part.map_or("", |part| part.title.as_str()))
            }
            Item::Left => "left".to_owned(),
            Item::Piece(at) => format!("piece {at}"),
            Item::Fact(at) => format!("{:?} {}", self.facts[at].under, self.facts[at].what),
            Item::Decision(at) => self.said.decisions[at].id.clone(),
            Item::More => "more".to_owned(),
            Item::Fold => "gone".to_owned(),
            Item::Gone(at) => format!("gone {}", self.said.gone[at].id),
            Item::Sure => "sure".to_owned(),
        }
    }

    /// What's selected of the list.
    fn item(&self) -> Option<Item> {
        let (id, _) = self.selected.as_ref()?;
        self.items().find(|item| self.id(*item) == *id)
    }

    /// What a step down the list selects.
    fn below(&self) -> Option<Item> {
        let mut items = self.items();
        if let Some(selected) = self.item() {
            items.by_ref().find(|item| *item == selected);
        }
        items.next()
    }

    /// Where the decision selected is among them.
    fn decision(&self) -> Option<usize> {
        match self.item()? {
            Item::Decision(at) => Some(at),
            _ => None,
        }
    }

    fn select(&mut self, item: Option<Item>) {
        (self.boxed, self.from) = (None, None);
        (self.by_itself, self.ended) = (false, false);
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
        self.ended = to == at && by > 0;
    }

    /// What's in the list is something else: what's selected stays so, and
    /// for what's gone, what's where it was is.
    fn keep(&mut self) {
        if self.by_itself && self.part().is_none() && self.item() != Some(Item::Ask) {
            (self.by_itself, self.selected) = (false, None);
        }
        self.unfolded &= !self.said.gone.is_empty();
        self.more_open &= self.said.decisions.iter().any(|of| of.folded);
        let walks = self.said.walk.is_some();
        self.folds &= walks || !(self.said.decisions.is_empty() && self.said.gone.is_empty());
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

/// What a decision that can't be undone has before it in the list.
const LASTS: &str = "! ";

/// The rows of `blocks`, where each `spans`, that what's `selected` is to have
/// on screen: its own, and what a fold that's open holds, or the last there
/// are past the list's `end`.
fn wanted(
    blocks: &[ListRows<'_>],
    spans: &[Range<usize>],
    (selected, end): (Option<Item>, bool),
) -> Range<usize> {
    if let Some(last) = spans.last().filter(|_| end) {
        return last.end..last.end;
    }
    let mut items = blocks.iter().map(|(item, _)| *item);
    let Some(at) = items.position(|item| selected.is_some() && item == selected) else {
        return 0..0;
    };
    let inside = |item: &Option<Item>| match selected {
        Some(Item::Sure) => true,
        Some(Item::Fold) => matches!(item, Some(Item::Gone(_))),
        Some(Item::More) => matches!(item, Some(Item::Decision(_))),
        _ => false,
    };
    let more = items.take_while(inside).count();
    let mut after = blocks[at + more + 1..].iter();
    // Under the last that can be selected nothing else brings the rest.
    let last = if after.all(|(item, _)| item.is_none()) {
        spans.len() - 1
    } else {
        at + more
    };
    spans[at].start..spans[last].end
}

/// The rows of a list that show, where they don't all fit.
#[derive(Debug, PartialEq, Eq)]
struct Window {
    rows: Range<usize>,
    /// A row over them says how many there are above. One under them says how
    /// many more there are wherever they end before the list does.
    above: bool,
}

impl Window {
    /// The rows from `from` on if those `wanted` are among them, or else those
    /// with the ones wanted and a few beyond, or as many of them as fit from
    /// the first on, of a list with so many rows in all, on so many of the
    /// screen.
    fn of(from: usize, wanted: Range<usize>, (all, height): (usize, usize)) -> Self {
        if all <= height || height < 4 {
            let start = wanted.end.saturating_sub(height).min(wanted.start);
            return Self {
                rows: start..(start + height).min(all),
                above: false,
            };
        }
        let starting = |start: usize| {
            // Nothing is said to be above or below where a row more shows it.
            let last = all + 1 - height;
            let rows = if start <= 1 {
                0..height - 1
            } else if start >= last {
                last..all
            } else {
                start..start + height - 2
            };
            Self {
                above: rows.start > 0,
                rows,
            }
        };
        if wanted.end == 0 {
            return starting(0);
        }
        let there = starting(from);
        if there.rows.start <= wanted.start && wanted.end <= there.rows.end {
            return there;
        }
        let room = height - 2;
        let beyond = (room / 4).min(4);
        let fits = |end: usize| end.min(all).saturating_sub(room).min(wanted.start);
        starting(if wanted.start < there.rows.start {
            wanted.start.saturating_sub(beyond).max(fits(wanted.end))
        } else {
            fits(wanted.end + beyond)
        })
    }

    /// Draws how many rows of `blocks`, where each `spans`, there are over
    /// those that show and under them, from column `x` of row `y` on: with
    /// the first, the heading of what that cuts.
    fn say(
        &self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        (blocks, spans): (&[ListRows<'_>], &[Range<usize>]),
        theme: &Theme,
    ) {
        let mut put = |y: usize, says: &str| {
            let says = fit_right(says, (end - x).saturating_sub(MARKED));
            grid.put_str(x + MARKED, y, end, &says, theme.style(Role::Dim));
        };
        if self.above {
            let over = blocks.iter().zip(spans);
            let over = over.take_while(|(_, span)| span.start < self.rows.start);
            let head = over.filter_map(|((item, rows), _)| match item {
                Some(Item::Part(_) | Item::Left | Item::Fact(_)) => None,
                Some(_) => Some(None),
                None => (rows.first()?.first()).map(|(_, piece)| Some(&*piece.text)),
            });
            let head = head.last().flatten();
            let head = head.map_or_else(String::new, |head| format!("{head}  "));
            let rows = plural(self.rows.start, "row");
            put(y, &format!("{head}↑ {rows} above"));
        }
        let all = spans.last().map_or(0, |span| span.end);
        if self.rows.end < all {
            let y = y + usize::from(self.above) + self.rows.len();
            put(y, &format!("↓ {}", plural(all - self.rows.end, "more row")));
        }
    }
}

/// Rows of the list, and which item they're of, if one's.
type ListRows<'a> = (Option<Item>, Cow<'a, [Row]>);

/// How the decisions are listed in some columns.
struct Shape {
    /// The most rows that each takes.
    most: usize,
    /// The columns before each for [`LASTS`], where any has that.
    signs: usize,
    /// What's right of their mark.
    room: usize,
    /// The columns of what's at stake, where it has its own.
    stakes: usize,
    /// It's on the same line as what happens.
    flows: bool,
}

impl Shape {
    fn of<'a>(decisions: impl Iterator<Item = &'a Decision>, width: usize) -> Self {
        let (mut signs, mut stakes) = (0, 0);
        for of in decisions {
            signs = signs.max(if of.lasts { LASTS.width() } else { 0 });
            stakes = stakes.max(of.stake.width());
        }
        let room = width.saturating_sub(MARKED + signs);
        Self {
            most: SAYS,
            signs,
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
        let mut rows = self.says(of, gone);
        for (at, _) in rows.iter_mut().flatten() {
            *at += self.signs;
        }
        if let Some(first) = rows.first_mut().filter(|_| of.lasts) {
            let role = if gone || !of.is_open() {
                Role::Dim
            } else {
                Role::Warn
            };
            first.insert(0, (MARKED, strong(LASTS, role)));
        }
        rows
    }

    /// [`Shape::entry`] without its sign.
    fn says(&self, of: &Decision, gone: bool) -> Vec<Row> {
        if let Some((sign, role, _)) = &of.made {
            let at = self.stakes.max(of.stake.width()) + 2;
            let room = self.room.saturating_sub(at + 2);
            let (lines, after) = self.ended(&of.says, room, &of.short);
            let (stake, says) = if of.unsettled && !gone {
                (bold(&*of.stake), Role::Plain)
            } else {
                (piece(&*of.stake, Role::Dim), Role::Dim)
            };
            let lines = coded(&lines, &of.says, &piece("", says)).into_iter();
            let mut out: Vec<Row> = lines.map(|line| row(MARKED + at + 2, line)).collect();
            finish(&mut out, after, MARKED + at + 2);
            if let Some(first) = out.first_mut() {
                first.splice(0..0, [(MARKED, stake), (MARKED + at, piece(*sign, *role))]);
            }
            return out;
        }
        let (lines, after) = if self.flows {
            self.ended(&claim(of), self.room, &of.short)
        } else {
            let room = self.room.saturating_sub(self.stakes + 2);
            self.ended(&of.says, room, &of.short)
        };
        let (stake, says) = if gone {
            (strong(&*of.stake, Role::Dim), Role::Dim)
        } else {
            (bold(&*of.stake), Role::Plain)
        };
        let mut lines = lines;
        let mut lead = String::new();
        if self.flows {
            let end = of.stake.len() + 1;
            let (stake, rest) = lines[0].split_at_checked(end).unwrap_or((&lines[0], ""));
            (lead, lines[0]) = (stake.to_owned(), rest.to_owned());
        }
        let mut lines = coded(&lines, &of.says, &piece("", says)).into_iter();
        let first = lines.next().unwrap_or_default();
        let (first, at) = if self.flows {
            let lead = Piece {
                text: lead,
                ..stake
            };
            let pieces = std::iter::once(lead).chain(first).collect();
            (row(MARKED, pieces), MARKED)
        } else {
            let at = MARKED + self.stakes + 2;
            let mut out = vec![(MARKED, stake)];
            out.extend(row(at, first));
            (out, at)
        };
        let lines = lines.map(|line| row(at, line));
        let mut out: Vec<Row> = std::iter::once(first).chain(lines).collect();
        finish(&mut out, after, at);
        out
    }

    /// `text` in lines of `room` columns, one at least, and what ends them:
    /// ` · ` and `after` on the last, or `after` on a row of its own while
    /// there's one left, or else with the text cut for it.
    fn ended(&self, text: &str, room: usize, after: &str) -> (Vec<String>, String) {
        let mut lines = cut(text, room, self.most);
        let lines_left = lines.len() < self.most;
        let Some(last) = lines.last_mut() else {
            return (vec![String::new()], after.to_owned());
        };
        if after.is_empty() {
            return (lines, String::new());
        }
        let ends = format!(" · {after}");
        if last.width() + ends.width() <= room {
            return (lines, ends);
        }
        if lines_left {
            return (lines, after.to_owned());
        }
        let left = room.saturating_sub(ends.width());
        if left < LEAST_SAID {
            return (lines, String::new());
        }
        *last = fit_right(&format!("{} …", last.trim_end_matches(" …")), left);
        (lines, ends)
    }

    /// The most rows that it takes in the list where each has at most so
    /// many: as it stands, or open, so that deciding it moves nothing under
    /// it.
    fn count(&self, of: &Decision, most: usize) -> usize {
        let open = self.lines(of).len().clamp(1, most);
        let shape = Self { most, ..*self };
        shape.says(of, false).len().max(open)
    }
}

/// Puts `after` at the end of `rows`, or on a row of its own from column `at`
/// on where nothing parts it from them.
fn finish(rows: &mut Vec<Row>, after: String, at: usize) {
    if after.is_empty() {
        return;
    }
    let apart = !after.starts_with(' ');
    let piece = piece(after, Role::Dim);
    match rows.last_mut().filter(|_| !apart) {
        Some(last) => {
            let end = last.last().map_or(at, |(x, of)| x + of.text.width());
            last.push((end, piece));
        }
        None => rows.push(vec![(at, piece)]),
    }
}

/// The fewest columns of what a decision says that are worth giving up to
/// say what was done of it.
const LEAST_SAID: usize = 16;

/// `lines`, which are `whole` or the start of it, in pieces as `like` is,
/// with what's between backticks drawn as code, without those.
fn coded(lines: &[String], whole: &str, like: &Piece) -> Vec<Vec<Piece>> {
    // One that nothing closes is part of the words.
    let marks = whole.matches('`').count();
    let (mut code, mut seen) = (false, 0);
    let split = |line: &String| {
        let mut pieces = Vec::new();
        for (i, text) in line.split('`').enumerate() {
            let mut text = text.to_owned();
            if i > 0 {
                seen += 1;
                if seen == marks && marks % 2 == 1 {
                    text.insert(0, '`');
                } else {
                    code = !code;
                }
            }
            if !text.is_empty() {
                pieces.push(Piece {
                    text,
                    code,
                    ..like.clone()
                });
            }
        }
        pieces
    };
    lines.iter().map(split).collect()
}

/// The row of a fold over what it `says`, in `width` columns, `open` or not.
fn fold(says: &str, open: bool, width: usize) -> Row {
    let sign = if open { "▾ " } else { "▸ " };
    let says = fit_right(says, width.saturating_sub(MARKED + sign.width()));
    row(
        MARKED,
        vec![piece(sign, Role::Hint), strong(says, Role::Dim)],
    )
}

/// All that a decision says, in a line.
fn claim(of: &Decision) -> String {
    format!("{}: {}", of.stake, of.says)
}

/// [`claim`] over what else is said of it, in `room` columns.
fn claimed(of: &Decision, room: usize) -> Vec<Row> {
    let claim = claim(of);
    let lines = dffy_graph::wrap(&claim, room.max(1));
    let lines = coded(&lines, &claim, &bold("")).into_iter();
    lines.map(|line| row(0, line)).collect()
}

/// `says` in `room` columns, its first words after a dimmed `label` where
/// they're no list's or code's, which start under it.
fn labeled(label: &str, says: &[Paragraph], room: usize) -> Vec<Row> {
    let mut says = says.to_vec();
    match says.first_mut() {
        Some(Paragraph::Prose { lead, words }) if lead.is_empty() => {
            words.insert(0, (label.to_owned(), Voice::Plain));
        }
        _ => says.insert(0, Paragraph::plain(label.trim_end())),
    }
    let rows = says
        .iter()
        .flat_map(|of| paragraph_rows(of, usize::MAX, room));
    let mut rows: Vec<Row> = rows.collect();
    if let Some(first) = rows.first_mut().filter(|first| !first.is_empty()) {
        let (_, mut lead) = first.remove(0);
        let rest = lead.text.split_off(label.len().min(lead.text.len()));
        let at = lead.text.width();
        let rest = (!rest.is_empty()).then(|| (at, piece(rest, Role::Plain)));
        let lead = (0, piece(lead.text, Role::Dim));
        first.splice(0..0, std::iter::once(lead).chain(rest));
    }
    rows
}

/// What's said of a decision above its code, in `room` columns and as few
/// of `fits` rows as it takes: the whole of what it says, then the facts on
/// it, which are the readings that found it, whether its code changed and what
/// else it was raised as, what goes wrong if it's wrong and whether there's a
/// way back, what its author would be asked and `keys`, a blank row between
/// each two.
///
/// Where they don't all fit with `code` rows to spare, the blank rows go
/// before any words do: first the one before the question, then the one
/// before what goes wrong, the one under what it says, and last the one
/// before the keys. Then what goes
/// wrong keeps its rows before the question does.
fn words(of: &Decision, keys: &[Chip], (room, fits, code): (usize, usize, usize)) -> Vec<Row> {
    let lines = |text: &str, most, role| {
        let lines = cut(text, room, most).into_iter();
        lines
            .map(move |line| row(0, vec![piece(line, role)]))
            .collect::<Vec<Row>>()
    };
    let mut says = claimed(of, room);
    let keys = self::keys(of, keys, room);
    // All of it, but for the rows the keys need under it.
    let mut spare = fits.saturating_sub(says.len() + keys.len());
    for (label, yours) in &of.yours {
        let lines = labeled(&format!("{label}: "), yours, room.max(1));
        let lines = cut_lines(&lines, spare.max(1), room.max(1));
        spare = spare.saturating_sub(lines.len());
        says.extend(lines);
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
            let lines = dffy_graph::wrap(title, room.max(1));
            let lines = coded(&lines, title, &piece("", Role::Dim)).into_iter();
            reads.extend(lines.map(|line| row(0, line)));
        }
    }
    let lead = of.leads;
    let wrong = (of.wrong.as_ref()).map(|wrong| format!("{lead}{wrong}"));
    let wanted = |text: Option<&String>, most| text.map_or(0, |text| cut(text, room, most).len());
    let wanted = [wanted(wrong.as_ref(), 3), wanted(of.asks.as_ref(), ASKS)];
    let mut left = fits.saturating_sub(says.len() + reads.len() + keys.len());
    let spare = left.saturating_sub(wanted.iter().sum::<usize>() + code);
    // Of the blocks below, by index, those with a blank row before them,
    // kept longest first, in the rows no words want.
    let shown = [
        !says.is_empty(),
        !reads.is_empty(),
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
        let mut lines = cut(&wrong, room, rows);
        let Some(first) = lines.first_mut() else {
            return Vec::new();
        };
        let rest = first.split_off(lead.len().min(first.len()));
        let lead = strong(std::mem::replace(first, rest), Role::Warn);
        let mut lines = coded(&lines, &wrong, &piece("", Role::Plain)).into_iter();
        let first = std::iter::once(lead).chain(lines.next().into_iter().flatten());
        std::iter::once(row(0, first.collect()))
            .chain(lines.map(|line| row(0, line)))
            .collect()
    });
    let asks =
        (of.asks.as_ref()).map_or_else(Vec::new, |asks| lines(asks, take(wanted[1]), Role::Dim));
    let blocks = [says, reads, wrong, asks, keys];
    let mut out = Vec::new();
    for (at, block) in blocks.into_iter().enumerate() {
        if blanks.contains(&at) {
            out.push(Row::new());
        }
        out.extend(block);
    }
    out
}

/// What the box of a fix says while there's nothing in it: what `enter` does
/// is said under it.
const AS_IT_SAYS: &str = "as it says, or type what to change";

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
    let wide = room.saturating_sub(BOXED + 1).max(1);
    let empty = writing.made == Made::Fix
        && writing.edits.is_none()
        && writing.text.text().trim().is_empty();
    let rows = writing.text.rows(wide);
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
                    Some(_) if empty => vec![
                        piece("▏", Role::Hint),
                        piece(fit_right(AS_IT_SAYS, wide), Role::Dim),
                    ],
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

/// `row` with nothing of it dimmed, which is too faint on the selection of
/// some themes.
fn undimmed(row: &Row) -> Row {
    let mut row = row.clone();
    for (_, piece) in row.iter_mut().filter(|(_, of)| of.role == Role::Dim) {
        piece.role = Role::Plain;
    }
    row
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
/// of row `y`. Returns the column after it.
fn put_folded(
    grid: &mut Grid,
    (x, y, end): (usize, usize, usize),
    place: &str,
    theme: &Theme,
) -> usize {
    let name = Style {
        attributes: Attributes::BOLD,
        ..theme.style(Role::FileHeader)
    };
    let after = grid.put_str(x, y, end, "▸ ", theme.style(Role::Hint));
    grid.put_str(after, y, end, &fit_left(place, end - after), name)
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
