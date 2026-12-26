//! The overview's page: laid out for the screen, with entries to select and
//! go to, and drawn. It opens on what there's to decide ([`board`]), and
//! turns to the details and back.
//!
//! The details are a list of sections, each with the fewest rows it's of use
//! in and those it would fill, and the screen's rows are dealt out among
//! them: first to those one decides by ([`decide`]), so that they're on the
//! first screen, and then to the rest ([`sections`]), which may be below it.
//! On a wide screen the map has a column of its own beside the former.

pub(in crate::tui) mod board;
mod cut;
mod decide;
mod sections;

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use dffy_core::bstr::BString;
use dffy_core::outline::{Id, Place};
use dffy_core::overview::{self, At, Cause, Check};
use dffy_core::view::{Attributes, Side, Syntax};
use dffy_graph::Drawing;

use super::{Asked, Model, Purpose, Summed};
use crate::columns::Columns as _;
use crate::term::Grid;
use crate::theme::{Ink, Role, Style, Theme};

/// The most columns a line of prose takes.
pub(super) const PROSE: usize = 100;

/// Where an entry's text starts: the mark of the one selected is left of
/// it.
const INDENT: usize = 2;

/// A page this wide has the map beside the rest: that of a terminal of 160
/// columns, the frame taken off. And what's between the two, and how much
/// of it the rest takes with nothing beside it.
const WIDE: usize = 156;
const BETWEEN: usize = 4;
const ALONE: usize = 120;

/// What an entry is of, the same however often the page is made again.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::tui) enum Spot {
    Definition {
        path: BString,
        id: Id,
    },
    File(BString),
    /// A part, by its path.
    Part(BString),
    /// The rest of what's said of the change.
    Words,
    /// What's plain from the change or worth a look, by what it's listed
    /// under and what it's of.
    Fact(board::facts::Under, String),
    /// One of a fact's places listed by name: its path and line, from 1.
    Place(BString, usize),
    /// A box of a part's diagram, by which of the part's changes it's of.
    Box(usize),
    /// A decision in a part, by its id.
    Decision(String),
    /// All that there's no room for.
    Rest,
}

/// Where `enter` on an entry goes.
#[derive(Debug, Clone)]
pub(in crate::tui) enum Goes {
    /// A definition changed or removed, where the overview has it.
    Change {
        path: BString,
        id: Id,
        place: Place,
    },
    /// The files of a part.
    Part {
        name: String,
        paths: Arc<HashSet<BString>>,
    },
    File(BString),
    /// Line `line`, 1-based, of the file that's at `path` on `side`.
    Line {
        path: String,
        side: Side,
        line: usize,
    },
    /// The thread with this first comment.
    Thread(String),
    /// What changed since the user last reviewed it.
    Since,
    /// The walkthrough's page at this place, at the change it names there,
    /// or what none of them names.
    Page(Option<usize>, Option<usize>),
    /// The decision with this id, in the list.
    Decision(String),
    /// Asks for a walkthrough, as the key beside it does.
    Explain,
    /// Opens the list of what to check the change for.
    Check,
    /// What's said of the change, whole ([`Page::words`]).
    Words,
    /// The whole outline.
    Outline,
}

/// A way to go among the entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Way {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
pub(in crate::tui) struct Page {
    board: board::Board,
    model: Model,
    /// The files' lines are counted: until then there are no parts.
    counted: bool,
    purpose: Purpose,
    /// The review whose authors say that, escaped.
    authors: Option<String>,
    /// What an agent makes of the change.
    summed: Summed,
    asked: Option<Asked>,
    /// Which of the places to look at were.
    looked: Vec<At>,
    /// The code changed since the places were found, and they're found
    /// again.
    unsettled: bool,
    /// What's still being read, in words.
    reading: Option<String>,
    /// The entry selected, by its section too, as two may have one of the
    /// same, and whether the user chose it.
    selected: Option<(Kind, Spot)>,
    chosen: bool,
    scroll: usize,
    /// The selected entry is scrolled to on the next frame.
    to_selected: bool,
    /// All of [`Laid::notice`] is on screen.
    notice_seen: bool,
    plan: Option<Plan>,
    laid: Option<Laid>,
}

/// What a page of some size has where.
#[derive(Debug)]
struct Plan {
    of: (usize, usize),
    /// The columns of the words and of the map beside them, where there's
    /// room for both.
    split: Option<(usize, usize)>,
    /// The map, where it can be drawn.
    drawing: Option<Drawing>,
}

/// The page, laid out.
#[derive(Debug)]
struct Laid {
    size: (usize, usize),
    /// It says something else now.
    stale: bool,
    rows: Vec<Row>,
    entries: Vec<Entry>,
    /// Where the map is, when it's drawn.
    map: Option<Map>,
    /// The map's rows as they are while the part at this index is selected.
    lit: Option<(usize, Vec<Row>)>,
    /// Where it's said how the user's prompts are kept.
    notice: Option<Range<usize>>,
}

/// Where the map's drawing and the words under it are on the page.
#[derive(Debug, Clone)]
struct Map {
    rows: Range<usize>,
    columns: Range<usize>,
}

/// The sections there are entries in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    What,
    Look,
    Sure,
    Breaks,
    Map,
}

/// A section, before it's known how many rows it gets.
struct Section<'a> {
    /// The fewest rows it's of use in, those it does well with and those it
    /// has something to put in.
    least: usize,
    good: usize,
    wish: usize,
    /// Those it has something less worth reading for, once every section
    /// has what it would fill.
    spare: usize,
    /// It takes what the others leave.
    fills: bool,
    /// One decides by it, so it comes before the others.
    decides: bool,
    /// What it shows in so many rows, [`Section::least`] or more.
    show: Box<dyn Fn(usize) -> Block + 'a>,
}

/// What a section shows.
#[derive(Clone, Default)]
struct Block {
    rows: Vec<Row>,
    /// Their rows are the block's, as those of the map are.
    entries: Vec<Entry>,
    map: Option<Map>,
    /// [`Laid::notice`].
    notice: Option<Range<usize>>,
    /// The rows that say what the keys do to what it's of.
    keys: Range<usize>,
    /// There's more of it than there was room for.
    cut: bool,
}

/// A row: what's on it, each from its column on.
type Row = Vec<(usize, Piece)>;

#[derive(Debug, Clone)]
struct Piece {
    text: String,
    role: Role,
    bold: bool,
    /// Inline code, colored as a comment's is.
    code: bool,
    /// On a plate of its color.
    plate: bool,
}

impl Piece {
    fn style(&self, theme: &Theme) -> Style {
        let mut style = if self.code {
            theme.ink_style(Ink {
                role: self.role,
                syntax: Some(Syntax::String),
                attributes: Attributes::NONE,
            })
        } else {
            theme.style(self.role)
        };
        if self.bold {
            style.attributes |= Attributes::BOLD;
        }
        if self.plate {
            style.attributes |= Attributes::REVERSE;
        }
        style
    }
}

/// Something to select.
#[derive(Debug, Clone)]
struct Entry {
    section: Kind,
    spot: Spot,
    goes: Goes,
    rows: Range<usize>,
    columns: Range<usize>,
    /// It's a box of the map.
    boxed: bool,
}

fn piece(text: impl Into<String>, role: Role) -> Piece {
    Piece {
        text: text.into(),
        role,
        bold: false,
        code: false,
        plate: false,
    }
}

fn bold(text: impl Into<String>) -> Piece {
    strong(text, Role::Plain)
}

fn strong(text: impl Into<String>, role: Role) -> Piece {
    Piece {
        bold: true,
        ..piece(text, role)
    }
}

/// A row of `pieces`, one after the other from column `x` on.
fn row(x: usize, pieces: Vec<Piece>) -> Row {
    let mut x = x;
    let place = |piece: Piece| {
        let at = x;
        x += piece.text.width();
        (at, piece)
    };
    pieces.into_iter().map(place).collect()
}

/// A section's first row: its name, and `note` at the right of `width`
/// columns where there's room.
fn heading(name: &str, note: &str, width: usize) -> Row {
    let mut out = row(0, vec![bold(name)]);
    if name.width() + 2 + note.width() <= width && !note.is_empty() {
        out.push((width - note.width(), piece(note, Role::Dim)));
    }
    out
}

impl Page {
    /// Takes what a worker made of the change. Until the files' lines are
    /// `counted` it has no parts.
    pub(in crate::tui) fn set_model(&mut self, mut model: Model, counted: bool) {
        // What's known of all the files stays until they're all read again.
        if model.told.is_none() && self.model.told.is_some() {
            return;
        }
        // And what takes the longest, until that's there again: the facts that
        // all the code says would go and come back.
        if let (Some(now), Some(before)) = (&mut model.told, &mut self.model.told)
            && now.places.is_none()
        {
            now.places = before.places.take();
            now.suggests = before.suggests.take();
            if before.sure.whole && !now.sure.whole {
                now.sure = std::mem::take(&mut before.sure);
            }
        }
        (self.model, self.counted) = (model, counted);
        self.plan = None;
        self.remake();
    }

    /// What the change shown is worth checking for, by what's plain from it.
    pub(in crate::tui) fn suggests(&self) -> Option<&(Check, Vec<Cause>)> {
        self.model.told.as_ref()?.suggests.as_ref()
    }

    pub(in crate::tui) fn set_purpose(&mut self, purpose: Purpose) {
        if self.purpose != purpose {
            self.purpose = purpose;
            self.remake();
        }
    }

    /// Says which review's authors say that, escaped, if it's one's.
    pub(in crate::tui) fn set_authors(&mut self, review: Option<String>) {
        if self.authors != review {
            self.authors = review;
            self.remake();
        }
    }

    pub(in crate::tui) fn set_summed(&mut self, summed: Summed) {
        if self.summed != summed {
            self.summed = summed;
            self.remake();
        }
    }

    pub(in crate::tui) fn set_asked(&mut self, asked: Option<Asked>) {
        if self.asked != asked {
            self.asked = asked;
            self.remake();
        }
    }

    /// Whether all of how the user's prompts are kept is on screen.
    pub(in crate::tui) fn notice_seen(&self) -> bool {
        self.notice_seen
    }

    /// How many rows the screen has.
    pub(in crate::tui) fn height(&self) -> usize {
        self.laid.as_ref().map_or(1, |laid| laid.size.1)
    }

    /// The places to look at that were are `looked`.
    pub(in crate::tui) fn set_looked(&mut self, looked: Vec<At>) {
        if self.looked != looked {
            self.looked = looked;
            self.remake();
        }
    }

    /// Says whether the places are of code that changed since.
    pub(in crate::tui) fn set_unsettled(&mut self, unsettled: bool) {
        if self.unsettled != unsettled {
            self.unsettled = unsettled;
            self.remake();
        }
    }

    /// Says what's still being read.
    pub(in crate::tui) fn set_reading(&mut self, reading: Option<String>) {
        if self.reading != reading {
            self.reading = reading;
            self.remake();
        }
    }

    /// What it says is something else now, which the next frame shows.
    fn remake(&mut self) {
        self.forget_map();
        if let Some(laid) = &mut self.laid {
            laid.stale = true;
        }
        if !self.chosen {
            self.selected = None;
        }
    }

    /// The places to look at.
    pub(in crate::tui) fn places(&self) -> impl Iterator<Item = &overview::Spot> {
        let told = self.model.told.iter();
        let places = told.filter_map(|told| told.places.as_ref()).flatten();
        places.map(|place| &place.spot)
    }

    /// The place to look at that's selected.
    pub(in crate::tui) fn place(&self) -> Option<&overview::Spot> {
        let (section, selected) = self.selected.as_ref()?;
        (self.places().filter(|_| *section == Kind::Look)).find(|spot| at(&spot.at) == *selected)
    }

    /// The files of the part of the change at `path`.
    pub(in crate::tui) fn part_files(&self, path: &BString) -> Option<Arc<HashSet<BString>>> {
        let mut parts = self.model.parts.iter();
        Some(Arc::clone(&parts.find(|part| part.path == *path)?.paths))
    }

    /// Those still to look at.
    fn left_to_look(&self) -> Vec<Spot> {
        let left = self.places().filter(|spot| !self.looked.contains(&spot.at));
        left.map(|spot| at(&spot.at)).collect()
    }

    /// Which of the places still to look at is selected.
    pub(in crate::tui) fn place_left(&self) -> Option<usize> {
        let (_, spot) = self.selected.as_ref()?;
        self.left_to_look().iter().position(|of| of == spot)
    }

    /// Selects the one of the places still to look at that's at `was` now,
    /// once the one that was there isn't one of them, if any is left.
    pub(in crate::tui) fn select_left(&mut self, was: usize) {
        let left = self.left_to_look();
        if let Some(last) = left.len().checked_sub(1) {
            self.selected = Some((Kind::Look, left[was.min(last)].clone()));
        }
        self.chosen = true;
        self.to_selected = true;
    }

    /// How many rows there are below the screen.
    pub(in crate::tui) fn below(&self) -> usize {
        let rows = self
            .laid
            .as_ref()
            .map(|laid| (laid.rows.len(), laid.size.1));
        rows.map_or(0, |(rows, height)| {
            rows.saturating_sub(self.scroll + height)
        })
    }

    pub(in crate::tui) fn reading(&self) -> Option<&str> {
        self.reading.as_deref()
    }

    /// Where `enter` goes.
    pub(in crate::tui) fn goes(&self) -> Option<Goes> {
        if self.on_board() {
            return self.decision_goes();
        }
        self.at().map(|at| self.entries()[at].goes.clone())
    }

    /// The entry selected.
    #[cfg(test)]
    pub(in crate::tui) fn spot(&self) -> Option<&Spot> {
        self.selected.as_ref().map(|(_, spot)| spot)
    }

    fn entries(&self) -> &[Entry] {
        self.laid.as_ref().map_or(&[], |laid| &laid.entries)
    }

    /// The place of the entry selected among them.
    fn at(&self) -> Option<usize> {
        let (section, spot) = self.selected.as_ref()?;
        (self.entries().iter()).position(|e| e.section == *section && e.spot == *spot)
    }

    fn select(&mut self, at: usize) {
        if let Some(entry) = self.entries().get(at) {
            self.selected = Some((entry.section, entry.spot.clone()));
            self.chosen = true;
            self.to_selected = true;
        }
    }

    /// Selects the entry `by` further, as far as there are any.
    pub(in crate::tui) fn step(&mut self, by: isize) {
        if self.on_board() {
            return self.decisions_step(by);
        }
        let last = self.entries().len().saturating_sub(1);
        let at = self.at().unwrap_or(0);
        self.select(at.saturating_add_signed(by).min(last));
    }

    /// Selects the nearest box that `way`, from a box; elsewhere, and past
    /// the last box that way, the entry before or after, or the one across
    /// in the page's other column.
    pub(in crate::tui) fn go(&mut self, way: Way) {
        if self.on_board() {
            return self.decisions_go(way);
        }
        let step = match way {
            Way::Up => -1,
            Way::Down => 1,
            Way::Left | Way::Right => 0,
        };
        let entries = self.entries();
        let Some(at) = self.at() else {
            return;
        };
        let from = &entries[at];
        let across = || {
            let there = (entries.iter().enumerate()).filter(|(_, to)| match way {
                Way::Left => to.columns.end <= from.columns.start,
                Way::Right => to.columns.start >= from.columns.end,
                Way::Up | Way::Down => false,
            });
            let near = there.min_by_key(|(_, to)| to.rows.start.abs_diff(from.rows.start));
            near.map(|(i, _)| i)
        };
        if !from.boxed {
            if step != 0 {
                self.step(step);
            } else if let Some(to) = across() {
                self.select(to);
            }
            return;
        }
        let boxes = || (entries.iter().enumerate()).filter(|(_, entry)| entry.boxed);
        let past = || {
            let all = boxes().map(|(i, _)| i);
            let to = match way {
                Way::Up => all.min().and_then(|i| i.checked_sub(1)),
                Way::Down => all.max().map(|i| i + 1).filter(|&i| i < entries.len()),
                Way::Left | Way::Right => across(),
            };
            // Beside the rest, the map has nothing above or below it.
            to.filter(|&i| step == 0 || entries[i].columns.end > from.columns.start)
        };
        if let Some(to) = toward(entries, at, way).or_else(past) {
            self.select(to);
        }
    }

    /// Selects the entry at column `x` of the page's row `y` on screen.
    /// Returns whether it was selected already.
    pub(in crate::tui) fn click(&mut self, x: usize, y: usize) -> bool {
        if self.on_board() {
            return self.click_decisions(x, y);
        }
        let y = y + self.scroll;
        let at = (self.entries().iter())
            .position(|entry| entry.rows.contains(&y) && entry.columns.contains(&x));
        let again = at.is_some() && at == self.at();
        if let Some(at) = at {
            self.select(at);
            self.to_selected = false;
        }
        again
    }

    /// Scrolls the page by `rows` where it's longer than the screen, else
    /// selects another entry. The wheel is `at` a column and row.
    pub(in crate::tui) fn wheel(&mut self, rows: isize, at: (usize, usize)) {
        if self.on_board() {
            return self.wheel_decisions(rows, at);
        }
        let longer = (self.laid.as_ref()).is_some_and(|laid| laid.rows.len() > laid.size.1);
        if longer {
            self.scroll_by(rows);
        } else {
            self.step(rows.signum());
        }
    }

    /// Scrolls the page by `rows`, as far as it goes.
    pub(in crate::tui) fn scroll_by(&mut self, rows: isize) {
        self.scroll = self.scroll.saturating_add_signed(rows);
    }

    /// Scrolls by a screen.
    pub(in crate::tui) fn page(&mut self, down: bool) {
        let height = self.height().cast_signed();
        self.scroll_by(if down { height } else { -height });
    }

    /// Draws the page on `grid` from column `x` of row `y` on, so wide and
    /// so high.
    pub(in crate::tui) fn draw(
        &mut self,
        grid: &mut Grid,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        theme: &Theme,
    ) {
        if width <= INDENT || height == 0 {
            return;
        }
        if self.shows_map() {
            self.draw_map_over(grid, (x, y), (width, height), theme);
            return;
        }
        if self.decides() {
            self.draw_decisions(grid, (x, y), (width, height), theme);
            return;
        }
        let resized = self.laid.as_ref().is_none_or(|l| l.size != (width, height));
        if resized || self.laid.as_ref().is_some_and(|l| l.stale) {
            let plan = (self.plan.take()).filter(|plan| plan.of == (width, height));
            let plan = plan.unwrap_or_else(|| self.plan(width, height));
            let start = |page: &Self| page.at().map(|at| page.entries()[at].rows.start);
            let before = start(self);
            self.laid = Some(self.lay(&plan, height));
            self.plan = Some(plan);
            self.to_selected |= resized;
            // The selected entry stays where it is on screen.
            if let (Some(before), Some(now)) = (before, start(self))
                && self.scroll > 0
            {
                let by = now.cast_signed() - before.cast_signed();
                self.scroll = self.scroll.saturating_add_signed(by);
            }
        }
        if self.at().is_none() {
            let mut entries = self.entries().iter();
            let first = entries.find(|of| of.section != Kind::What);
            let first = first.or_else(|| self.entries().first());
            self.selected = first.map(|entry| (entry.section, entry.spot.clone()));
            self.chosen = false;
        }
        self.light();
        let at = self.at();
        let Some(laid) = &self.laid else {
            return;
        };
        let to = match std::mem::take(&mut self.to_selected) {
            // The first entry shows what's above it.
            true if at == Some(0) => Some(0..laid.entries[0].rows.end),
            true => at.map(|at| laid.entries[at].rows.clone()),
            false => None,
        };
        if let Some(rows) = to {
            let bottom = rows.end.min(rows.start + height);
            self.scroll = (self.scroll).clamp(bottom.saturating_sub(height), rows.start);
        }
        self.scroll = (self.scroll).min(laid.rows.len().saturating_sub(height));
        let on_screen = self.scroll..self.scroll + height;
        self.notice_seen = laid.notice.as_ref().is_some_and(|rows| {
            rows.end > rows.start
                && on_screen.contains(&rows.start)
                && on_screen.contains(&(rows.end - 1))
        });
        let mut put = |pieces: &mut dyn Iterator<Item = &(usize, Piece)>, left, line| {
            for (column, piece) in pieces {
                let style = piece.style(theme);
                grid.put_str(left + column, y + line, x + width, &piece.text, style);
            }
        };
        let lit = laid.map.as_ref().zip(laid.lit.as_ref());
        let shown = laid.rows.iter().enumerate().skip(self.scroll).take(height);
        for (line, (at, row)) in shown.enumerate() {
            let lit = lit.filter(|(map, _)| map.rows.contains(&at));
            // What's of the map is the lit row's to draw.
            let of_map = |column: usize| lit.is_some_and(|(map, _)| map.columns.contains(&column));
            put(
                &mut row.iter().filter(|(column, _)| !of_map(*column)),
                x,
                line,
            );
            if let Some((map, (_, rows))) = lit
                && let Some(row) = rows.get(at - map.rows.start)
            {
                put(&mut row.iter(), x + map.columns.start, line);
            }
        }
        if let Some(at) = at {
            let shown = self.scroll..self.scroll + height;
            mark(grid, (x, y), &laid.entries[at], &shown, theme);
        }
    }

    /// What goes where on a page so wide and so high.
    fn plan(&self, width: usize, height: usize) -> Plan {
        let of = (width, height);
        if width < WIDE || !self.has_beside() {
            return Plan {
                of,
                split: None,
                drawing: self.drawing(width),
            };
        }
        // The words have more, unless that makes the map too tall a one.
        let plans = [(width * 11 / 20).min(120), (width * 9 / 20).min(100)].map(|words| {
            let map = width - words - BETWEEN;
            Plan {
                of,
                split: Some((words, map)),
                drawing: self.drawing(map),
            }
        });
        let rows = |plan: &Plan| {
            let drawing = plan.drawing.as_ref();
            drawing.map_or(usize::MAX, |drawing| drawing.lines.len())
        };
        let [first, second] = plans;
        if rows(&first) > height / 2 && rows(&second) < rows(&first) {
            second
        } else {
            first
        }
    }

    /// Lays the page out as `plan` has it, in `height` rows.
    fn lay(&self, plan: &Plan, height: usize) -> Laid {
        let (width, drawing) = (plan.of.0, plan.drawing.as_ref());
        let block = if let Some((left, right)) = plan.split {
            let drawn = self.beside(right, drawing);
            let beside = if least(&drawn) <= height {
                drawn
            } else {
                self.beside(right, None)
            };
            let words = column(&self.sections(left), height);
            words.beside(column(&beside, height), left + BETWEEN)
        } else {
            let small = drawing.filter(|drawing| drawing.lines.len() < height / 2);
            let width = if width < WIDE { width } else { ALONE };
            column(&self.all(width, small), height)
        };
        Laid {
            size: (width, height),
            stale: false,
            rows: block.rows,
            entries: block.entries,
            map: block.map,
            lit: None,
            notice: block.notice,
        }
    }

    /// Has the map show what's of the part selected, if one is.
    fn light(&mut self) {
        let entry = self.at().map(|at| &self.entries()[at]);
        let part = entry.filter(|entry| entry.boxed).and_then(|entry| {
            let parts = &mut self.model.parts.iter();
            parts.position(|part| entry.spot == Spot::Part(part.path.clone()))
        });
        let Some(laid) = &self.laid else {
            return;
        };
        if laid.lit.as_ref().map(|(lit, _)| *lit) == part {
            return;
        }
        let lit = (part.zip(laid.map.as_ref())).map(|(part, map)| (part, self.lit(part, map)));
        if let Some(laid) = &mut self.laid {
            laid.lit = lit;
        }
    }
}

/// The fewest rows that `sections` take, a blank one between each two.
fn least(sections: &[Section]) -> usize {
    let blank = sections.len().saturating_sub(1);
    sections.iter().map(|section| section.least).sum::<usize>() + blank
}

/// How many rows each of `sections` gets of `height`, those one decides by
/// first. The others may come below that.
fn deal(sections: &[Section], height: usize) -> Vec<usize> {
    let mut rows: Vec<usize> = sections.iter().map(|section| section.least).collect();
    let parted = sections
        .iter()
        .take_while(|section| section.decides)
        .count();
    let (first, rest) = sections.split_at(parted);
    // A blank row is above the rest too.
    let under = least(rest) + usize::from(!rest.is_empty() && !first.is_empty());
    let give = |rows: &mut [usize], left: &mut usize, to: &dyn Fn(&Section) -> usize| {
        for (section, rows) in sections.iter().zip(rows) {
            let more = to(section).saturating_sub(*rows).min(*left);
            *rows += more;
            *left -= more;
        }
    };
    let good = |section: &Section| section.good;
    let Some(mut left) = height.checked_sub(least(first)) else {
        // The last of them, and all that's under it, is scrolled to.
        for (i, section) in sections.iter().enumerate().skip(parted.saturating_sub(1)) {
            rows[i] = section.good;
        }
        return rows;
    };
    give(&mut rows[..parted], &mut left, &good);
    if left < under {
        give(&mut rows[..parted], &mut left, &|section| section.wish);
        let mut any = usize::MAX;
        give(&mut rows, &mut any, &good);
        return rows;
    }
    left -= under;
    give(&mut rows, &mut left, &good);
    give(&mut rows, &mut left, &|section| {
        if section.fills { 0 } else { section.wish }
    });
    give(&mut rows, &mut left, &|section| section.wish);
    give(&mut rows, &mut left, &|section| section.spare);
    rows
}

/// `sections` one above the other, dealt `height` rows.
fn column(sections: &[Section], height: usize) -> Block {
    let mut out = Block::default();
    for (section, rows) in sections.iter().zip(deal(sections, height)) {
        if !out.rows.is_empty() {
            out.rows.push(Row::new());
        }
        let block = (section.show)(rows).moved(out.rows.len(), 0);
        out.rows.extend(block.rows);
        out.entries.extend(block.entries);
        out.map = out.map.or(block.map);
        out.notice = out.notice.or(block.notice);
    }
    out
}

/// The nearest box of `entries` that's `way` of the one at `from`.
fn toward(entries: &[Entry], from: usize, way: Way) -> Option<usize> {
    let from = entries.get(from).filter(|entry| entry.boxed)?;
    let middle = |range: &Range<usize>| usize::midpoint(range.start, range.end);
    // How far it is that way, unless it isn't.
    let far = |to: &Entry| match way {
        Way::Left => from.columns.start.checked_sub(to.columns.end),
        Way::Right => to.columns.start.checked_sub(from.columns.end),
        Way::Up => from.rows.start.checked_sub(to.rows.end),
        Way::Down => to.rows.start.checked_sub(from.rows.end),
    };
    let boxes = (entries.iter().enumerate()).filter(|(_, entry)| entry.boxed);
    let near = boxes.filter_map(|(i, to)| {
        let far = far(to)?;
        if matches!(way, Way::Up | Way::Down) {
            let aside = middle(&to.columns).abs_diff(middle(&from.columns));
            return Some((far, aside, i));
        }
        let beside = to.rows.start < from.rows.end && from.rows.start < to.rows.end;
        beside.then_some((far, 0, i))
    });
    near.min().map(|(.., i)| i)
}

/// What the entry of the place at `of` is of.
fn at(of: &At) -> Spot {
    match of {
        At::Definition { path, id, .. } => Spot::Definition {
            path: path.clone(),
            id: id.clone(),
        },
        At::File(path) => Spot::File(path.clone()),
        At::Part(path) => Spot::Part(path.clone()),
    }
}

impl Block {
    /// The block `down` rows further down and `right` columns further
    /// right.
    fn moved(mut self, down: usize, right: usize) -> Self {
        let by = |range: &mut Range<usize>, by: usize| *range = range.start + by..range.end + by;
        for (column, _) in self.rows.iter_mut().flatten() {
            *column += right;
        }
        for entry in &mut self.entries {
            by(&mut entry.rows, down);
            by(&mut entry.columns, right);
        }
        if let Some(map) = &mut self.map {
            by(&mut map.rows, down);
            by(&mut map.columns, right);
        }
        if let Some(rows) = &mut self.notice {
            by(rows, down);
        }
        self
    }

    /// The block with `other` at its right, from column `x` on.
    fn beside(mut self, other: Self, x: usize) -> Self {
        let other = other.moved(0, x);
        let rows = self.rows.len().max(other.rows.len());
        self.rows.resize_with(rows, Row::new);
        for (row, more) in self.rows.iter_mut().zip(other.rows) {
            row.extend(more);
        }
        self.entries.extend(other.entries);
        self.map = self.map.or(other.map);
        self.notice = self.notice.or(other.notice);
        self
    }
}

/// Marks `entry` as selected, on the rows of it that show on a page from
/// `x`, `y` on whose rows `shown` do: a box by a heavy outline, anything
/// else by an arrow, and both by the selection's background.
fn mark(
    grid: &mut Grid,
    (x, y): (usize, usize),
    entry: &Entry,
    shown: &Range<usize>,
    theme: &Theme,
) {
    let (left, right) = (x + entry.columns.start, x + entry.columns.end);
    let selected = |style: Style| theme.selected(style, true);
    let rows = entry.rows.start.max(shown.start)..entry.rows.end.min(shown.end);
    for row in rows {
        let line = y + row - shown.start;
        if !entry.boxed {
            grid.map_styles(left, line, right, selected);
            if row == entry.rows.start {
                let style = selected(theme.style(Role::Hint));
                grid.put_str(left, line, right, "❯", style);
            }
            continue;
        }
        let edge = row == entry.rows.start || row + 1 == entry.rows.end;
        for column in left..right {
            let cell = grid.row(line)[column];
            let border = edge || column == left || column + 1 == right;
            if let Some(heavy) = heavy(cell.text()).filter(|_| border) {
                let mut style = cell.style();
                style.attributes |= Attributes::BOLD;
                grid.put_str(column, line, right, heavy, style);
            }
        }
        if !edge {
            grid.map_styles(left + 1, line, right - 1, selected);
        }
    }
}

/// A box's light line as a heavy one, where arrows join it or not.
fn heavy(line: &str) -> Option<&'static str> {
    Some(match line {
        "─" => "━",
        "│" => "┃",
        "┌" => "┏",
        "┐" => "┓",
        "└" => "┗",
        "┘" => "┛",
        "┬" => "┯",
        "┴" => "┷",
        "├" => "┠",
        "┤" => "┨",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
