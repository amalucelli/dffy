//! What the page opens on: what there's to decide before the change can go
//! in, as a list, and beside it the proof of the one selected, its code and
//! what goes wrong if it's wrong. Before an agent read the change the list
//! has what dffy is sure of instead ([`facts`]). With no decision selected
//! the map is where the proof would be. The page's other sections are the
//! details, which this turns to and back.

pub(super) mod facts;
mod pieces;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use dffy_core::bstr::ByteSlice as _;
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
    /// An agent read it, to the end or not.
    pub read: bool,
    /// Several read it now, side by side.
    pub reading: bool,
    /// The files that none read, as far as that's known.
    pub unread: Option<Arc<Vec<String>>>,
    /// What the checks say.
    pub checks: Vec<Ran>,
    /// How to know whether it works, where nothing says yet: that no check
    /// is set up, or the key that runs them.
    pub works: Option<String>,
    /// Those still open first.
    pub decisions: Vec<Decision>,
    /// Why dffy can't say that it can go in, though nothing's left.
    pub why: Option<String>,
    /// What to do, shown for the change itself.
    pub next: Vec<Step>,
    /// Nothing's left to decide, and `enter` does what's next.
    pub done: bool,
    /// The key that goes into what's selected.
    pub deeper: Option<String>,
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
    /// More on it, under its code.
    pub note: Option<String>,
    pub wrong: Option<String>,
    /// What its author would be asked in the user's name, and the key for
    /// that.
    pub asks: Option<String>,
    /// What was decided: `✓`, in its color, and `accepted`.
    pub made: Option<(&'static str, Role, String)>,
    /// Said after that under its code, the last kept where there's no room
    /// for all: what comes of it.
    pub after: Vec<String>,
    /// What there's to say of its code as it is now.
    pub doubt: Option<String>,
    /// Which of its run's two reads raised it: `raised by both reads`, or
    /// what each said where they disagree.
    pub reads: Vec<(String, Role)>,
    /// Its keys, and what each does.
    pub keys: Vec<(String, String)>,
    pub places: Vec<Place>,
}

/// What a decision is made a thread for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Made {
    Fix,
    Ask,
}

/// What the user writes of the decision selected before it becomes a
/// thread, in its pane in place of its keys.
#[derive(Debug)]
pub(in crate::tui) struct Writing {
    /// [`Decision::id`].
    pub id: String,
    pub made: Made,
    pub text: TextBox,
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
    Fact(usize),
    Decision(usize),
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
    /// The list has the facts.
    sure: bool,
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
    /// The code's first row that shows, once the user scrolled it.
    scroll: Option<usize>,
    /// The code that was read, by [`Board::code`].
    proofs: HashMap<String, Proved>,
    map: Option<MapPane>,
    /// Whether the map can be drawn in so many columns and rows.
    draws: HashMap<(usize, usize), bool>,
    /// How the viewer's diff is drawn.
    layout: Option<Layout>,
    at: Areas,
    writing: Option<Writing>,
    /// The pieces of a change too large to read at once, while the page
    /// lists them, and the one selected.
    pieces: Option<Listed>,
    piece: usize,
}

#[derive(Debug)]
struct Proved {
    places: Vec<Place>,
    proof: Proof,
    /// It may be other code now.
    stale: bool,
}

/// The map, laid out for a pane.
#[derive(Debug)]
struct MapPane {
    of: (usize, usize),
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
            let map = (was.reading, &was.unread) == (said.reading, &said.unread);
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
        self.board.boxed = None;
    }

    /// Whether it shows the decisions, and not the details.
    pub(in crate::tui) fn decides(&self) -> bool {
        self.board.shown
    }

    /// The decision selected, if one is.
    pub(in crate::tui) fn decision(&self) -> Option<&Decision> {
        // The list of pieces has none.
        if self.board.pieces.is_some() {
            return None;
        }
        let at = self.board.decision()?;
        self.board.said.decisions.get(at)
    }

    /// Opens a box under the decision selected, holding `text`, for what
    /// it's `made` a thread for.
    pub(in crate::tui) fn write(&mut self, made: Made, text: &str) {
        let id = self.decision().map(|of| of.id.clone());
        self.board.writing = id.map(|id| Writing {
            id,
            made,
            text: TextBox::new(text),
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
                self.shallower();
            }
        }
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
    /// it, its places, or the map. False when there's nothing more in it
    /// here.
    pub(in crate::tui) fn deeper(&mut self) -> bool {
        let (covers, enters) = self.board.deeper();
        if covers {
            (self.board.over, self.board.scroll) = (true, None);
        }
        self.board.inside |= enters;
        if covers || enters {
            return true;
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
        let place = match (board.item()?, board.places()) {
            (Item::Fact(at), None) => return board.facts[at].goes.clone(),
            (Item::Fact(_), Some(places)) => places.get(board.place)?,
            (Item::Decision(at), _) => board.said.decisions[at].places.first()?,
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
    /// it was selected already.
    pub(super) fn click_decisions(&mut self, x: usize, y: usize) -> bool {
        if self.board.pieces.is_some() {
            return self.click_pieces(y);
        }
        let at = &self.board.at;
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
            return again;
        }
        if !at.pane.has(x, y) {
            return false;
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
        if let Some(wide) = beside {
            list.columns.end = x + wide;
            pane.columns.start = list.columns.end + BETWEEN;
            for y in at..bottom {
                grid.put_str(list.columns.end + 1, y, end, "│", line);
            }
        } else if both {
            list.rows.end = at + self.list_rows(width).min((bottom - at) / 2);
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
            }
        }
        if !list.columns.is_empty() {
            let at = (list.columns.start, list.rows.start, list.columns.end);
            self.draw_list(grid, at, list.rows.end, high, theme);
        }
        if !pane.columns.is_empty() {
            let at = (pane.columns.start, pane.rows.start, pane.columns.end);
            match self.board.item().filter(|_| !self.board.maps()) {
                Some(Item::Decision(i)) => {
                    self.draw_proof(grid, at, pane.rows.end, (i, !both), theme);
                }
                Some(Item::Fact(i)) => self.draw_places(grid, at, pane.rows.end, i, theme),
                None => self.draw_whole(grid, at, pane.rows.end, theme),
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
        let draws = drawing.is_some_and(|drawing| fits(&drawing, height));
        self.board.draws.insert((width, height), draws);
        draws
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
            let all = decision.keys.iter().cloned().chain(more("its code"));
            return keys(decision, &all.collect::<Vec<_>>(), room);
        }
        let more = match (self.board.item(), self.board.places()) {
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

    /// Draws the headline. Returns the row after it.
    fn draw_headline(
        &mut self,
        grid: &mut Grid,
        at: (usize, usize, usize),
        high: bool,
        theme: &Theme,
    ) -> usize {
        Self::headline(grid, &self.board.said.headline, at, high, theme)
    }

    /// Draws `headline`. Returns the row after it.
    fn headline(
        grid: &mut Grid,
        headline: &Headline,
        (x, y, end): (usize, usize, usize),
        high: bool,
        theme: &Theme,
    ) -> usize {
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
        line + if high { 2 } else { 1 }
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
        let mut notes = board.said.failed.clone();
        // It's in the list as long as that has the facts.
        let bad = board.facts.iter().filter(|_| board.said.read);
        notes.extend(bad.filter_map(|fact| {
            let lead = match fact.under {
                facts::Under::Look => "worth a look: ",
                facts::Under::Sure | facts::Under::Powers => "",
            };
            Some((format!("{lead}{}", fact.bad.as_ref()?), Role::Warn))
        }));
        if !notes.is_empty() && y < bottom {
            dotted(grid, (x + MARKED, y, end), &notes, theme);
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
    /// that deciding one moves nothing under it.
    fn list_rows(&self, width: usize) -> usize {
        let board = &self.board;
        let shape = Shape::of(&board.said.decisions, width);
        let decisions = board.said.decisions.iter();
        let decisions: usize = decisions
            .map(|of| shape.lines(of).len().clamp(1, SAYS) + 1)
            .sum();
        let facts = if board.sure {
            let rows = facts::rows((&board.facts, board.unread), &board.said, width);
            rows.iter().map(|(_, rows)| rows.len()).sum()
        } else {
            0
        };
        (facts + decisions).max(1)
    }

    /// Draws the facts and the decisions, scrolled to what's selected where
    /// they don't all fit.
    fn draw_list(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        high: bool,
        theme: &Theme,
    ) {
        let board = &self.board;
        let decisions = &board.said.decisions;
        // While an agent reads, one that's decided stays where it is.
        let open = decisions.iter().rposition(|of| of.made.is_none());
        let open = open.map_or(0, |at| at + 1);
        let shape = Shape::of(decisions, end - x);
        let facts = if board.sure {
            facts::rows((&board.facts, board.unread), &board.said, end - x)
        } else {
            Vec::new()
        };
        let sure = facts.len();
        let mut blocks: Vec<(Option<Item>, Vec<Row>)> = facts
            .into_iter()
            .map(|(fact, rows)| (fact.map(Item::Fact), rows))
            .collect();
        blocks.extend(
            (decisions.iter().enumerate())
                .map(|(i, of)| (Some(Item::Decision(i)), shape.entry(of))),
        );
        let total: usize = blocks.iter().map(|(_, rows)| rows.len()).sum();
        // Apart where there's room, and those decided from the open always.
        let height = bottom.saturating_sub(y);
        let apart = high && total + blocks.len() <= height;
        let gap = |at: usize| match at.checked_sub(sure) {
            None => at + 1 == sure && !decisions.is_empty(),
            Some(i) => {
                let last = i + 1 == decisions.len();
                !last && (i + 1 == open || apart && i < open)
            }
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
            if selected == Some(item) {
                mark(grid, (x, rows.start, end), rows.end, theme);
            }
            placed.push((rows, item));
        }
        (self.board.at.rows, self.board.at.cut) = (placed, cut);
    }

    /// Draws the proof of the decision at `i`, `alone` where the list has no
    /// room.
    fn draw_proof(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        bottom: usize,
        (i, alone): (usize, bool),
        theme: &Theme,
    ) {
        let board = &mut self.board;
        let decision = &board.said.decisions[i];
        // In line with the code, which has a column of marks left of it.
        let inside = x + MARK;
        let room = (end - inside).min(READ);
        let mut y = y;
        // What's decided, where the list hasn't all of it.
        if alone || board.at.cut {
            for text in cut(&claim(decision), room, 3) {
                if y < bottom {
                    put(grid, (inside, y, end), &row(0, vec![bold(text)]), theme);
                    y += 1;
                }
            }
            y += 1;
        }
        let writing = (board.writing.as_mut()).filter(|of| of.id == decision.id);
        let words = words(decision, room, writing);
        let under = words.len() + usize::from(!words.is_empty());
        // The words and the keys stay whatever there is of the code.
        let code = bottom.saturating_sub(y + under);
        if let Some((id, _)) = board.code(Item::Decision(i), 0) {
            y = board.draw_code(grid, (x, y, end), code, &id, theme);
        }
        for line in &words {
            y += 1;
            if y <= bottom {
                put(grid, (inside, y, end), line, theme);
            }
        }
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
            board.draw_code(grid, (x, y, end), rows, &id, theme);
        }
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
        self.lay_map(width, height);
        self.board.at.map_top = y;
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

    /// Lays the map out for a pane of this size, unless it is.
    fn lay_map(&mut self, width: usize, height: usize) {
        let of = (width, height);
        if self.board.map.as_ref().is_some_and(|map| map.of == of) {
            return;
        }
        let drawing = self.drawing(width);
        let drawing: Option<&Drawing> = (drawing.as_ref()).filter(|d| fits(d, height));
        let section = self.map(width, drawing);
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
        self.board.map = Some(MapPane {
            of,
            laid: Laid {
                size: of,
                stale: false,
                rows: block.rows,
                entries: block.entries,
                map: block.map,
                lit: None,
                question: None,
                notice: None,
            },
        });
        if let Some(at) = self.board.boxed.take() {
            self.select_box(at);
        }
    }
}

impl Board {
    /// Whether going into what's selected shows it in place of the list, and
    /// whether the keys go through its places then.
    fn deeper(&self) -> (bool, bool) {
        let places = self.places().map(<[Place]>::len);
        if places.is_none() && matches!(self.item(), Some(Item::Fact(_))) {
            return (false, false);
        }
        let covers = !self.at.both && !self.over;
        let enters = !self.inside && places.is_some_and(|places| places > 1);
        (covers, enters)
    }

    /// What's plain from the change's lines, of what's listed `under` that.
    pub(super) fn plain(&self, under: facts::Under) -> impl Iterator<Item = &Fact> + Clone {
        let facts = self.facts.iter();
        facts.filter(move |fact| fact.plain && fact.under == under)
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
        let facts = (self.facts.iter().enumerate())
            .filter(|(_, fact)| self.sure && (fact.goes.is_some() || !fact.places.is_empty()))
            .map(|(i, _)| Item::Fact(i));
        facts.chain((0..self.said.decisions.len()).map(Item::Decision))
    }

    /// The code there is to show of `item`, its place at this index for a
    /// fact, and what it's called.
    fn code(&self, item: Item, place: usize) -> Option<(String, &[Place])> {
        let id = self.id(item);
        Some(match item {
            Item::Decision(at) => (id, &*self.said.decisions[at].places),
            Item::Fact(at) => {
                let place = self.facts[at].places.get(place..=place)?;
                (format!("{id} {:?}", place[0]), place)
            }
        })
    }

    /// The places of the fact selected, if it has any.
    fn places(&self) -> Option<&[Place]> {
        match self.item()? {
            Item::Fact(at) => Some(&*self.facts[at].places).filter(|of| !of.is_empty()),
            Item::Decision(_) => None,
        }
    }

    /// Whether the map is what's beside the list.
    fn maps(&self) -> bool {
        self.decision().is_none() && self.places().is_none()
    }

    /// Draws the code called `id` in `rows` rows at most. Returns the row
    /// after it.
    fn draw_code(
        &mut self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        rows: usize,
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
        let all = proof.lay(layout, end - x);
        let shown = if all > rows {
            rows.saturating_sub(1)
        } else {
            all
        };
        let top = self.scroll.unwrap_or_else(|| proof.start(shown));
        let top = top.min(all.saturating_sub(shown));
        proof.draw(grid, (x, y, end), (top, shown), theme);
        (self.at.height, self.at.scroll) = (shown, top);
        if all == shown || rows == 0 {
            return y + shown;
        }
        let says = match all.saturating_sub(top + shown) {
            0 => format!("↑ {top} rows above"),
            left => format!("↓ {left} more rows · J and K scroll"),
        };
        let says = fit_right(&says, end - inside);
        grid.put_str(inside, y + shown, end, &says, theme.style(Role::Hint));
        y + shown + 1
    }

    fn id(&self, item: Item) -> String {
        match item {
            Item::Fact(at) => format!("{:?} {}", self.facts[at].under, self.facts[at].what),
            Item::Decision(at) => self.said.decisions[at].id.clone(),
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
            Item::Fact(_) => None,
        }
    }

    fn select(&mut self, item: Option<Item>) {
        self.boxed = None;
        self.light(None);
        (self.scroll, self.place, self.inside) = (None, 0, false);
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
        if let Some(places) = self.places().filter(|_| self.inside) {
            let to = self.place.saturating_add_signed(by);
            (self.place, self.scroll) = (to.min(places.len() - 1), None);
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
    /// for what's gone, what's where it was is. The facts give way to the
    /// decisions, but not while one of them is selected.
    fn keep(&mut self) {
        let on_fact = matches!(self.item(), Some(Item::Fact(_)));
        let none = self.said.decisions.is_empty() && !self.said.read;
        self.sure = none || self.sure && on_fact;
        let places = self.places().map_or(0, <[Place]>::len);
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
    fn of(decisions: &[Decision], width: usize) -> Self {
        let room = width.saturating_sub(MARKED);
        let stakes = decisions.iter().map(|of| of.stake.width()).max();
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

    fn entry(&self, of: &Decision) -> Vec<Row> {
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
        let mut lines = lines.into_iter();
        let first = lines.next().unwrap_or_default();
        let (first, at) = if self.flows {
            let lead = of.stake.len() + 1;
            let (stake, says) = first.split_at_checked(lead).unwrap_or((&first, ""));
            let pieces = vec![bold(stake), piece(says, Role::Plain)];
            (row(MARKED, pieces), MARKED)
        } else {
            let at = MARKED + self.stakes + 2;
            let says = (at, piece(first, Role::Plain));
            (vec![(MARKED, bold(&*of.stake)), says], at)
        };
        std::iter::once(first)
            .chain(lines.map(|line| row(at, vec![piece(line, Role::Plain)])))
            .collect()
    }
}

/// All that a decision says, in a line.
fn claim(of: &Decision) -> String {
    format!("{}: {}", of.stake, of.says)
}

/// Whether the map fits in `height` rows as this, with its heading and the
/// words under it.
fn fits(drawing: &Drawing, height: usize) -> bool {
    drawing.lines.len() + 4 <= height
}

/// What's said of a decision under its code, in `room` columns: what it
/// means, what goes wrong if it's wrong, and its keys, or the box the user
/// writes in.
fn words(of: &Decision, room: usize, writing: Option<&mut Writing>) -> Vec<Row> {
    let lines = |text: &str, most, role| {
        let lines = cut(text, room, most).into_iter();
        lines.map(move |line| row(0, vec![piece(line, role)]))
    };
    let mut out: Vec<Row> = Vec::new();
    for (text, role) in &of.reads {
        out.extend(lines(text, SAYS, *role));
    }
    if let Some(doubt) = &of.doubt {
        out.extend(lines(doubt, SAYS, Role::Warn));
    }
    if let Some(note) = &of.note {
        out.extend(lines(note, 4, Role::Plain));
    }
    if let Some(wrong) = &of.wrong {
        out.extend((!out.is_empty()).then(Row::new));
        let lead = "If it goes in as is: ";
        let wrong = cut(&format!("{lead}{wrong}"), room, 3).into_iter();
        out.extend(wrong.enumerate().map(|(i, line)| {
            let lead = if i == 0 { lead.len() } else { 0 };
            let (lead, rest) = line.split_at_checked(lead).unwrap_or((&line, ""));
            let pieces = vec![strong(lead, Role::Warn), piece(rest, Role::Plain)];
            row(0, pieces)
        }));
    }
    if let Some(writing) = writing {
        out.extend((!out.is_empty()).then(Row::new));
        out.extend(writes(writing, room));
        return out;
    }
    if let Some(asks) = &of.asks {
        out.extend((!out.is_empty()).then(Row::new));
        out.extend(lines(asks, ASKS, Role::Dim));
    }
    out.extend((!out.is_empty()).then(Row::new));
    out.extend(keys(of, &of.keys, room));
    out
}

/// The box, in `room` columns: what to write in it, the rows of the text up
/// to the cursor's, as many as [`WRITES`] with how many more there are
/// above and below, and what the keys do.
fn writes(writing: &mut Writing, room: usize) -> Vec<Row> {
    let (asks, does) = match writing.made {
        Made::Fix => ("what should change?", "enter makes the thread"),
        Made::Ask => ("what to ask the author?", "enter drafts it"),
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
    out.push(row(
        0,
        vec![piece(format!("{does} · esc cancels"), Role::Dim)],
    ));
    out
}

/// What was decided of a decision, and the keys for it, in rows of `width`
/// columns.
fn keys(of: &Decision, keys: &[(String, String)], width: usize) -> Vec<Row> {
    let mut pieces: Vec<Vec<Piece>> = Vec::new();
    if let Some((sign, role, made)) = &of.made {
        let made = format!("{sign} {made}");
        let mut after = &of.after[..];
        let tail =
            |after: &[String]| -> String { after.iter().flat_map(|text| [" · ", text]).collect() };
        let mut said = tail(after);
        while after.len() > 1 && made.width() + said.width() > width {
            after = &after[1..];
            said = tail(after);
        }
        pieces.push(vec![strong(made, *role), piece(said, Role::Hint)]);
    }
    let caps = keys.iter();
    pieces.extend(caps.map(|(key, does)| vec![cap(key), piece(format!(" {does}"), Role::Plain)]));
    let mut out: Vec<Row> = Vec::new();
    let mut used = width;
    for group in pieces {
        let wide: usize = group.iter().map(|piece| piece.text.width()).sum();
        if let Some(last) = out.last_mut().filter(|_| used + 4 + wide <= width) {
            last.extend(row(used + 4, group));
            used += 4 + wide;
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

/// Draws `row` from column `x` of row `y`, up to column `end`.
fn put(grid: &mut Grid, (x, y, end): (usize, usize, usize), row: &Row, theme: &Theme) {
    for (column, piece) in row {
        let mut style = theme.style(piece.role);
        if piece.bold {
            style.attributes |= Attributes::BOLD;
        }
        if piece.role == CAP {
            style = Style {
                attributes: Attributes::REVERSE | Attributes::BOLD,
                ..theme.style(Role::Hint)
            };
        }
        grid.put_str(x + column, y, end, &piece.text, style);
    }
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
    let selected = |style: Style| theme.selected(style, true);
    for line in y..bottom {
        grid.map_styles(x, line, end, selected);
    }
    grid.put_str(x, y, end, "▸", selected(theme.style(Role::Hint)));
}

#[cfg(test)]
mod tests;
