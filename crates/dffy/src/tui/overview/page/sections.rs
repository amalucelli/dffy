//! What the overview's page says, a section at a time: here, all but what
//! one decides by ([`super::decide`]). To add one:
//!
//! 1. Write a method of [`Page`] that makes its [`Section`], with the rows
//!    it wants and what it shows in those it gets.
//! 2. Name it in [`Kind`], if it has entries to select.
//! 3. List it in [`Page::all`], whose order is the page's, and in
//!    [`Page::sections`] or [`Page::beside`], which a wide page has beside
//!    each other.

use std::borrow::Cow;
use std::sync::Arc;

use dffy_core::overview::{Lines, Link, State, Touch};
use dffy_graph::canvas::Stroke;
use dffy_graph::{Direction, Drawing, Edge, Graph, Head, Node, Part as Of, Role as Change, Shape};

use super::board::facts::{self, Under};
use super::cut::{Spans, cut};
use super::{
    Block, Entry, Goes, INDENT, Kind, Map, PROSE, Page, Piece, Row, Section, Spot, bold, heading,
    piece, row,
};
use crate::columns::Columns as _;
use crate::render::{escape, thousands};
use crate::review::session::plural;
use crate::theme::Role;
use crate::tui::overview::proof::Place;
use crate::tui::overview::{Broken, MOST_BREAKS, Part, Text, Told, mermaid};
use crate::tui::tree::{fit_left, fit_right};

/// A page this wide has room for a part's folder beside its name.
const WITH_FOLDERS: usize = 100;

/// What tells the arrows of the part selected from the others.
const LIT: Change = Change::Changed;

/// Fewer parts than this are no map.
const FEWEST_PARTS: usize = 2;

impl Section<'_> {
    /// `rows` rows of something, as `show` has it.
    pub(super) fn of<'a>(rows: usize, show: impl Fn(usize) -> Block + 'a) -> Section<'a> {
        Section {
            least: rows,
            good: rows,
            wish: rows,
            spare: rows,
            fills: false,
            decides: false,
            show: Box::new(show),
        }
    }
}

impl Block {
    /// Rows with nothing to select.
    pub(super) fn of(rows: Vec<Row>) -> Self {
        Self {
            rows,
            ..Self::default()
        }
    }

    /// An entry of `rows`, `width` columns wide.
    pub(super) fn entry(
        &mut self,
        section: Kind,
        (spot, goes): (Spot, Goes),
        rows: Vec<Row>,
        width: usize,
    ) {
        let top = self.rows.len();
        self.rows.extend(rows);
        self.entries.push(Entry {
            section,
            spot,
            goes,
            rows: top..self.rows.len(),
            columns: 0..width,
            boxed: false,
        });
    }
}

impl Page {
    /// The sections of a page that has them all in one column, the map as
    /// `drawing` when there's room for it: those with something to say.
    pub(super) fn all<'a>(
        &'a self,
        width: usize,
        drawing: Option<&'a Drawing>,
    ) -> Vec<Section<'a>> {
        let mut out = self.deciding(width);
        let rest = [
            self.plain(Under::Sure, width),
            self.plain(Under::Powers, width),
            self.plain(Under::Look, width),
            self.breaks(width),
            Some(self.size(width)),
            self.map(width, drawing),
        ];
        out.extend(rest.into_iter().flatten());
        out
    }

    /// The sections of the column that the map is beside.
    pub(super) fn sections(&self, width: usize) -> Vec<Section<'_>> {
        let mut out = self.deciding(width);
        for under in [Under::Sure, Under::Powers, Under::Look] {
            out.extend(self.plain(under, width));
        }
        out.push(self.size(width));
        out
    }

    /// Those of the map's own.
    pub(super) fn beside<'a>(
        &'a self,
        width: usize,
        drawing: Option<&'a Drawing>,
    ) -> Vec<Section<'a>> {
        let sections = [self.map(width, drawing), self.breaks(width)];
        sections.into_iter().flatten().collect()
    }

    /// Whether [`Page::beside`] has any, or may have soon.
    pub(super) fn has_beside(&self) -> bool {
        let breaks = self
            .model
            .told
            .as_ref()
            .is_some_and(|told| told.breakable > 0);
        self.maps() || breaks || self.held()
    }

    /// Whether what the files tell is still to come.
    pub(super) fn held(&self) -> bool {
        self.model.told.is_none() && self.reading.is_some()
    }

    /// What's plain from the change's lines and listed `under` that, each an
    /// entry that goes to the first place it counts.
    fn plain(&self, under: Under, width: usize) -> Option<Section<'static>> {
        let facts = self.board.plain(under);
        let mut block = Block::of(vec![heading(under.title(), "", width)]);
        for (fact, rows) in facts.clone().zip(facts::lines(facts, width)) {
            let Some(Place { path, side, lines }) = fact.places.first() else {
                continue;
            };
            let goes = Goes::Line {
                path: path.to_string(),
                side: *side,
                line: lines.as_ref().map_or(1, |lines| lines.start + 1),
            };
            let spot = Spot::Fact(under, fact.what.clone());
            block.entry(Kind::Sure, (spot, goes), rows, width);
            if fact.named {
                named(&mut block, fact, width);
            }
        }
        let rows = block.rows.len();
        (rows > 1).then(|| Section::of(rows, move |_| block.clone()))
    }

    fn size(&self, width: usize) -> Section<'static> {
        let rows = self.size_rows(width);
        Section::of(rows.len(), move |_| Block::of(rows.clone()))
    }

    /// How large the change is.
    pub(super) fn size_rows(&self, width: usize) -> Vec<Row> {
        let size = &self.model.sure.size;
        let files = |n: usize, what: &str| match n {
            1 => format!("1 {what}"),
            n => format!("{} {what}s", thousands(n)),
        };
        let sum = |lines: &[Lines]| Lines {
            files: lines.iter().map(|l| l.files).sum(),
            added: lines.iter().map(|l| l.added).sum(),
            removed: lines.iter().map(|l| l.removed).sum(),
        };
        let dim = |text: String| piece(text, Role::Dim);
        let all = sum(&[size.code, size.tests, size.docs, size.other]).files;
        if all == 0 {
            let note = self.reading.as_deref().unwrap_or("No changes.");
            return vec![row(0, vec![dim(note.to_owned())])];
        }
        if !self.counted {
            return vec![row(0, vec![piece(files(all, "file"), Role::Plain)])];
        }
        let rest = sum(&[size.docs, size.other]);
        let groups = [
            ("Code", size.code),
            ("Tests", size.tests),
            ("Docs and other", rest),
        ];
        let groups = groups.into_iter().filter(|(_, lines)| lines.files > 0);
        let mut out = flow(
            groups.enumerate().map(|(i, (name, lines))| {
                let mut group = vec![piece(name, Role::Plain)];
                let signed = [
                    ('+', lines.added, Role::Added),
                    ('-', lines.removed, Role::Removed),
                ];
                group.extend(
                    (signed.into_iter().filter(|(_, n, _)| *n > 0))
                        .map(|(sign, n, role)| piece(format!(" {sign}{}", thousands(n)), role)),
                );
                // Of the rest the lines say enough.
                if i == 0 {
                    group.push(dim(format!(" in {}", files(lines.files, "file"))));
                }
                if name == "Code" && size.new.files > 0 && lines.added > 0 {
                    let share = 100 * size.new.added / lines.added;
                    group.push(dim(format!(", {share}% of it new")));
                }
                group
            }),
            width,
        );
        let touches = self.model.sure.touches.iter().enumerate();
        out.extend(flow(
            touches.map(|(i, (what, files))| {
                let lead = if i == 0 { "Also changes " } else { "" };
                vec![dim(lead.to_owned()), dim(touched(*what, files.len()))]
            }),
            width,
        ));
        if let Some(pace) = &self.model.pace {
            let each = pace.per_thousand();
            let secs = each.time.as_secs();
            let time = if secs < 60 {
                format!("{secs}s")
            } else {
                format!("{}m {}s", secs / 60, secs % 60)
            };
            let cost = each.cost.map_or(String::new(), |cost| {
                let least = if cost.whole { "" } else { "at least " };
                let cents = (cost.millionths + 5_000) / 10_000;
                format!(
                    ", and a run costs {least}${}.{:02} for each 1,000, read twice",
                    cents / 100,
                    cents % 100
                )
            });
            let runs = plural(pace.runs, "earlier run");
            let words = format!(
                "What a read of a piece takes is from {runs} here: a reader takes {time} for each 1,000 changed lines it has{cost}. Readers read side by side, so the time goes by the lines each has."
            );
            let lines = dffy_graph::wrap(&words, width.min(PROSE));
            out.extend(lines.into_iter().map(|line| row(0, vec![dim(line)])));
        }
        let unread = self.model.told.as_ref().map_or(0, |told| told.unread);
        if unread > 0 {
            let words = format!(
                "{} too large or in conflict: the rest leaves {} out",
                files(unread, "file"),
                if unread == 1 { "it" } else { "them" }
            );
            out.push(row(0, vec![piece(fit_right(&words, width), Role::Warn)]));
        }
        out
    }

    fn breaks(&self, width: usize) -> Option<Section<'_>> {
        if self.held() {
            let most = 2 * MOST_BREAKS + 2;
            return Some(Section {
                least: 2,
                good: 2,
                fills: true,
                ..Section::of(most, move |rows| {
                    let note = self.reading.as_deref().unwrap_or_default();
                    let mut out = vec![heading("COULD BREAK", note, width)];
                    out.resize_with(rows, Row::new);
                    Block::of(out)
                })
            });
        }
        let told = self.model.told.as_ref().filter(|told| told.breakable > 0)?;
        let all = told.breaks.len().min(MOST_BREAKS);
        let used = all.min(told.used);
        // A row says how many more there are.
        let rows =
            move |some: usize| 1 + 2 * some + usize::from(some < told.breakable || told.own > 0);
        Some(Section {
            least: rows(used.min(1)),
            good: rows(used.min(2)),
            wish: rows(used),
            spare: rows(all),
            fills: true,
            decides: false,
            show: Box::new(move |given| {
                let some = (0..=all).rev().find(|&some| rows(some) <= given);
                breaks(told, some.unwrap_or(0), width)
            }),
        })
    }

    /// Whether the map says something of the change: a part or an arrow of
    /// it is new or gone, an agent says what a part is, or it shows which
    /// parts are a piece's.
    pub(super) fn maps(&self) -> bool {
        let parts = &self.model.parts;
        let mut arrows = self.model.told.iter().flat_map(|told| &told.arrows);
        let says = |part: &Part| part.state != State::Changed || part.words.is_some();
        self.counted
            && parts.len() >= FEWEST_PARTS
            && (parts.iter().any(says)
                || self.pieced()
                || arrows.any(|arrow| arrow.link != Link::Kept))
    }

    /// Why there's no map, in words, while there isn't one.
    pub(super) fn no_map(&self) -> Option<Cow<'static, str>> {
        let parts = self.model.parts.len();
        Some(Cow::Borrowed(match () {
            () if self.maps() => return None,
            () if !self.counted => "The map comes once the lines are counted.",
            () if parts == 0 => return Some(format!("No map: {}.", self.no_code()).into()),
            () if parts < FEWEST_PARTS => "No map: all of the change's code is in one part.",
            () if self.model.told.is_none() => {
                "No part of the change is new or gone. Whether an import between its parts is, which a map would show, is known once every file is read."
            }
            () if self.model.told.as_ref().is_some_and(|told| !told.linked) => {
                "No map: no part of the change is new or gone, and which part imports which isn't known here."
            }
            () => {
                "No map: no part of the change is new or gone, and no import between its parts is, so a map would say nothing of it. tab has its size and what could break."
            }
        }))
    }

    /// Why a change has no part: it has no code, or what may be its code is
    /// in languages dffy doesn't read, which it names, at most three.
    fn no_code(&self) -> String {
        let listed = match &self.model.unknown[..] {
            [] => return "the change has no code".to_owned(),
            [one] => one.clone(),
            [a, b] => format!("{a} or {b}"),
            [a, b, c] => format!("{a}, {b} or {c}"),
            [a, b, c, rest @ ..] => format!("{a}, {b}, {c} and {} more", rest.len()),
        };
        format!("dffy doesn't read {listed} yet")
    }

    /// The map as Markdown for a pull request's description, with what that
    /// holds in words, or why there's none yet.
    pub(in crate::tui) fn map_markdown(&self) -> Result<(String, String), String> {
        let parts = &self.model.parts;
        let told = match &self.model.told {
            _ if !self.counted => return Err("the map comes once the lines are counted".into()),
            _ if parts.is_empty() => return Err(format!("{}, so no map", self.no_code())),
            None => return Err("the map comes once every file is read".into()),
            Some(told) if !told.linked => {
                return Err("which part imports which isn't known here, so there's no map".into());
            }
            Some(told) => told,
        };
        let text = mermaid::markdown(parts, &told.arrows);
        let note = format!(
            "copied the map as Markdown: {}, {}",
            plural(parts.len(), "part"),
            plural(told.arrows.len(), "arrow")
        );
        Ok((text, note))
    }

    pub(super) fn map<'a>(
        &'a self,
        width: usize,
        drawing: Option<&'a Drawing>,
    ) -> Option<Section<'a>> {
        if !self.maps() {
            return None;
        }
        if let Some(drawing) = drawing {
            let rows = 1 + drawing.lines.len() + self.most_under(width);
            return Some(Section::of(rows, move |_| self.drawn(drawing, width)));
        }
        let all = self.model.parts.len();
        let rows = 1 + all;
        Some(Section {
            least: rows.min(4),
            ..Section::of(rows, move |given| self.listed(given, width))
        })
    }

    /// The map drawn for `width` columns, if there's one to show that fits.
    pub(super) fn drawing(&self, width: usize) -> Option<Drawing> {
        let room = width.saturating_sub(INDENT);
        let drawing = (self.maps().then(|| self.graph(None).draw_folded(room))).flatten();
        // It may be wider than asked for.
        drawing.filter(|drawing| {
            (drawing.lines.iter())
                .all(|line| line.iter().map(|span| span.text.width()).sum::<usize>() <= room)
        })
    }

    /// The parts and which import which, the arrows of the part `lit` told
    /// apart by a role, which moves nothing.
    fn graph(&self, lit: Option<usize>) -> Graph {
        let parts = &self.model.parts;
        let nodes = parts.iter().enumerate().map(|(i, part)| {
            let (lines, what) = self.changed(i);
            let what = what.map(|what| format!(" · {what}")).unwrap_or_default();
            let folder = (part.words.as_ref()).map(|_| format!("{}\n", part.name));
            let read = self.board.read(part).map(|read| format!("\n{read}"));
            Node {
                label: format!(
                    "{} {}\n{}{lines}{what}{}",
                    sign(part.state).0,
                    called(part),
                    folder.unwrap_or_default(),
                    read.unwrap_or_default()
                ),
                shape: Shape::Rect,
                group: None,
                role: match part.state {
                    State::New => Change::New,
                    State::Changed => Change::Changed,
                    State::Removed => Change::Removed,
                },
            }
        });
        let arrows = self.model.told.iter().flat_map(|told| &told.arrows);
        let edges = arrows.map(|arrow| {
            let said = match arrow.link {
                Link::New => Some("new"),
                Link::Removed => Some("gone"),
                Link::Kept => None,
            };
            // A box that's new or gone says so of its arrows.
            let both = [arrow.from, arrow.to].map(|part| parts[part].state) == [State::Changed; 2];
            let is_lit = lit.is_some_and(|lit| [arrow.from, arrow.to].contains(&lit));
            Edge {
                from: arrow.from,
                to: arrow.to,
                stroke: Some(match arrow.link {
                    Link::Removed => Stroke::Dotted,
                    Link::New | Link::Kept => Stroke::Light,
                }),
                heads: [Head::None, Head::Arrow],
                label: said.filter(|_| both).map(str::to_owned),
                role: if is_lit { LIT } else { Change::Plain },
            }
        });
        Graph {
            direction: Direction::Down,
            nodes: nodes.collect(),
            edges: edges.collect(),
            groups: Vec::new(),
        }
    }

    /// How many lines of part `i` change, and what else of it.
    fn changed(&self, i: usize) -> (String, Option<String>) {
        let part = &self.model.parts[i];
        let lines = match (part.added, part.removed) {
            (added, 0) => format!("+{}", thousands(added)),
            (0, removed) => format!("-{}", thousands(removed)),
            (added, removed) => format!("+{} -{}", thousands(added), thousands(removed)),
        };
        let edits = self.model.told.as_ref().map_or(0, |told| told.edits[i]);
        let what = match (part.state, edits) {
            (State::New, _) => Some("new".to_owned()),
            (State::Removed, _) => Some("removed".to_owned()),
            (State::Changed, 0) => None,
            (State::Changed, 1) => Some("1 edit".to_owned()),
            (State::Changed, edits) => Some(format!("{} edits", thousands(edits))),
        };
        (lines, what)
    }

    /// Part `i` as an entry.
    pub(super) fn part(&self, i: usize) -> (Spot, Goes) {
        let part = &self.model.parts[i];
        let goes = Goes::Part {
            name: part.name.clone(),
            paths: Arc::clone(&part.paths),
        };
        (Spot::Part(part.path.clone()), goes)
    }

    /// The map as it's drawn.
    fn drawn(&self, drawing: &Drawing, width: usize) -> Block {
        let note = match &self.model.told {
            Some(told) if !told.linked => {
                "which import which isn't known    + new  ~ changed  - removed"
            }
            _ => "A ──▶ B: A imports B    + new  ~ changed  - removed",
        };
        let note = if self.pieced() {
            format!("{note}  dim: other pieces")
        } else {
            note.to_owned()
        };
        let mut out = Block::default();
        out.rows.push(heading("MAP", &note, width));
        out.rows.extend(self.lines(drawing));
        let hint = "Select a part to see what it imports and what imports it.";
        let hint = fit_right(hint, width.saturating_sub(INDENT));
        out.rows.push(row(INDENT, vec![piece(hint, Role::Dim)]));
        let rows = 1 + drawing.lines.len() + self.most_under(width);
        out.rows.resize_with(rows, Row::new);
        out.map = Some(Map {
            rows: 1..rows,
            columns: 0..width,
        });
        // In the order they're read in.
        let mut boxes: Vec<_> = drawing.boxes.iter().enumerate().collect();
        boxes.sort_by_key(|(_, at)| (at.y, at.x));
        out.entries.extend(boxes.into_iter().map(|(i, at)| {
            let (spot, goes) = self.part(i);
            Entry {
                section: Kind::Map,
                spot,
                goes,
                rows: 1 + at.y..1 + at.y + at.height,
                columns: INDENT + at.x..INDENT + at.x + at.width,
                boxed: true,
            }
        }));
        out
    }

    /// The rows of the map, drawn as `drawing`.
    fn lines(&self, drawing: &Drawing) -> Vec<Row> {
        let folders = self.folders(drawing);
        (drawing.lines.iter().enumerate())
            .map(|(y, line)| {
                let spans = line.iter().map(|span| (span.text.clone(), span.style));
                let mut pieces = row(
                    INDENT,
                    spans
                        .map(|(text, style)| {
                            let (role, bold) = match (style.part, style.role) {
                                (Of::Text | Of::Border, Change::New) => (Role::Added, false),
                                (Of::Text | Of::Border, Change::Removed) => (Role::Removed, false),
                                (Of::Text, _) => (Role::Plain, false),
                                (Of::Edge | Of::EdgeLabel, LIT) => (Role::Plain, true),
                                _ => (Role::Dim, false),
                            };
                            Piece { text, role, bold }
                        })
                        .collect(),
                );
                for (_, columns) in folders.iter().filter(|(at, _)| *at == y) {
                    let inside = pieces.iter_mut().filter(|(x, _)| columns.contains(x));
                    inside.for_each(|(_, piece)| piece.role = Role::Dim);
                }
                for (part, at) in self.model.parts.iter().zip(&drawing.boxes) {
                    if !(at.y..at.y + at.height).contains(&y) || !self.pieced() {
                        continue;
                    }
                    let columns = INDENT + at.x..INDENT + at.x + at.width;
                    let inside = pieces.iter_mut().filter(|(x, _)| columns.contains(x));
                    for (_, piece) in inside {
                        if part.elsewhere {
                            (piece.role, piece.bold) = (Role::Dim, false);
                        } else {
                            piece.bold = true;
                        }
                    }
                }
                pieces
            })
            .collect()
    }

    /// Whether the map is a piece's, whose parts stand out from the others.
    fn pieced(&self) -> bool {
        self.model.parts.iter().any(|part| part.elsewhere)
    }

    /// Where, in the boxes of `drawing` with an agent's name for the part,
    /// its folder is: each the row and the columns. A box may break either
    /// into several rows.
    fn folders(&self, drawing: &Drawing) -> Vec<(usize, std::ops::Range<usize>)> {
        let solid = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
        let mut out = Vec::new();
        for (part, at) in self.model.parts.iter().zip(&drawing.boxes) {
            let Some(words) = &part.words else { continue };
            let inside = INDENT + at.x + 1..INDENT + at.x + at.width - 1;
            let name = solid(sign(part.state).0) + solid(&words.name);
            let folder = name..name + solid(&part.name);
            let mut seen = 0;
            let lines = drawing.lines.iter().enumerate();
            for (y, line) in lines.skip(at.y + 1).take(at.height - 2) {
                if folder.contains(&seen) {
                    out.push((y, inside.clone()));
                }
                let mut x = INDENT;
                for span in line {
                    if inside.contains(&x) {
                        seen += solid(&span.text);
                    }
                    x += span.text.width();
                }
            }
        }
        out
    }

    /// The rows the words under the map take for the part that has the
    /// most of them.
    fn most_under(&self, width: usize) -> usize {
        let parts = 0..self.model.parts.len();
        let most = parts.map(|part| self.under(part, width).len()).max();
        most.unwrap_or(0).max(1)
    }

    /// What's said under the map of part `i`, in `width` columns: what an
    /// agent says the change does there, what it imports and what imports
    /// it, and what `enter` does.
    fn under(&self, i: usize, width: usize) -> Vec<Row> {
        let part = &self.model.parts[i];
        let width = width.saturating_sub(INDENT).min(PROSE);
        let lines = |text: &str, role: Role| -> Vec<Row> {
            (dffy_graph::wrap(text, width).into_iter())
                .map(|line| row(INDENT, vec![piece(line, role)]))
                .collect()
        };
        let does = part.words.as_ref().map(|words| words.does.as_str());
        let mut out = does.map_or_else(Vec::new, |does| lines(does, Role::Plain));
        let opens = "enter opens its files";
        let told = self.model.told.as_ref().filter(|told| told.linked);
        let words = match told {
            Some(told) => format!("{} · {opens}", self.linked(i, told)),
            None => opens.to_owned(),
        };
        out.extend(lines(&words, Role::Dim));
        out
    }

    /// Which parts the one at `i` imports and which import it, in words.
    fn linked(&self, i: usize, told: &Told) -> String {
        let parts = &self.model.parts;
        let names = |of: &dyn Fn(usize, usize, Link) -> Option<usize>| {
            let names: Vec<String> = (told.arrows.iter())
                .filter_map(|arrow| Some((of(arrow.from, arrow.to, arrow.link)?, arrow.link)))
                .map(|(part, link)| {
                    let both = [i, part].map(|part| parts[part].state) == [State::Changed; 2];
                    let new = if link == Link::New && both {
                        " (new)"
                    } else {
                        ""
                    };
                    format!("{}{new}", called(&parts[part]))
                })
                .collect();
            (!names.is_empty()).then(|| names.join(", "))
        };
        let there = |link| link != Link::Removed;
        let says = [
            (
                "imports",
                names(&|from, to, link| (from == i && there(link)).then_some(to)),
            ),
            (
                "imported by",
                names(&|from, to, link| (to == i && there(link)).then_some(from)),
            ),
            (
                "no longer imports",
                names(&|from, to, link| (from == i && !there(link)).then_some(to)),
            ),
            (
                "no longer imported by",
                names(&|from, to, link| (to == i && !there(link)).then_some(from)),
            ),
        ];
        let says: Vec<String> = (says.into_iter())
            .filter_map(|(how, names)| Some(format!("{how} {}", names?)))
            .collect();
        if says.is_empty() {
            "imports no other part, and none imports it".to_owned()
        } else {
            says.join(" · ")
        }
    }

    /// The map's rows with the arrows of `part` lit, and the words on it
    /// under them, as they are at `map`.
    pub(super) fn lit(&self, part: usize, map: &Map) -> Vec<Row> {
        let drawing = self
            .graph(Some(part))
            .draw_folded(map.columns.len() - INDENT);
        let mut out = drawing.map_or_else(Vec::new, |drawing| self.lines(&drawing));
        out.extend(self.under(part, map.columns.len()));
        out
    }

    /// The map's parts, a row each, those that `rows` have room for.
    fn listed(&self, rows: usize, width: usize) -> Block {
        let parts = &self.model.parts;
        let some = if rows > parts.len() {
            parts.len()
        } else {
            rows.saturating_sub(2)
        };
        let mut out = Block::default();
        let note = if self.pieced() {
            "+ new  ~ changed  - removed  dim: other pieces"
        } else {
            "+ new  ~ changed  - removed"
        };
        out.rows.push(heading("MAP", note, width));
        // Those new or gone are what it's there for.
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by_key(|&i| parts[i].state == State::Changed);
        let folder = |part: &Part| {
            if part.words.is_some() && width >= WITH_FOLDERS {
                format!(" {}", part.name)
            } else {
                String::new()
            }
        };
        let names = (parts.iter()).map(|part| called(part).width() + folder(part).width());
        let names = names.max().unwrap_or(0).min(width / 2);
        let changed: Vec<_> = (0..parts.len()).map(|i| self.changed(i)).collect();
        let long = changed.iter().map(|(lines, _)| lines.len()).max();
        let at = INDENT + 2 + names + 2;
        let after = at + long.unwrap_or(0) + 2;
        for &i in &order[..some] {
            let part = &parts[i];
            let (sign, role) = sign(part.state);
            let (lines, what) = changed[i].clone();
            let does = part.words.as_ref().map(|words| words.does.clone());
            let says = self.board.read(part).into_iter().chain(what);
            let says: Vec<String> = match does {
                Some(does) => says.chain([does]).collect(),
                None => says.chain(self.relinked(i)).collect(),
            };
            let says = fit_right(&says.join(" · "), width.saturating_sub(after));
            let name = fit_left(called(part), names);
            let room = names - name.width();
            let folder = fit_right(&folder(part), room);
            let mut line = vec![(INDENT, piece(sign, role))];
            line.extend(row(INDENT + 2, vec![bold(name), piece(folder, Role::Dim)]));
            line.extend([
                (at, piece(lines, Role::Plain)),
                (after, piece(says, Role::Dim)),
            ]);
            if part.elsewhere {
                for (_, piece) in &mut line {
                    (piece.role, piece.bold) = (Role::Dim, false);
                }
            }
            out.entry(Kind::Map, self.part(i), vec![line], width);
        }
        if some < parts.len() {
            let words = format!("{} more", parts.len() - some);
            out.rows.push(row(INDENT, vec![piece(words, Role::Dim)]));
        }
        out
    }

    /// The parts that part `i` starts or stops importing, in words.
    fn relinked(&self, i: usize) -> Vec<String> {
        let parts = &self.model.parts;
        let Some(told) = (self.model.told.as_ref()).filter(|_| parts[i].state == State::Changed)
        else {
            return Vec::new();
        };
        let links = [
            (Link::New, "now imports"),
            (Link::Removed, "no longer imports"),
        ];
        (links.into_iter())
            .filter_map(|(link, does)| {
                let names: Vec<&str> = (told.arrows.iter())
                    .filter(|arrow| arrow.from == i && arrow.link == link)
                    .map(|arrow| called(&parts[arrow.to]))
                    .collect();
                (!names.is_empty()).then(|| format!("{does} {}", names.join(", ")))
            })
            .collect()
    }
}

/// The most places of a fact that are listed by name under it.
const NAMED: usize = 5;

/// Adds the first [`NAMED`] places of `fact` to `block`, each its name and
/// where it is, an entry that goes there, and how many more there are.
fn named(block: &mut Block, fact: &facts::Fact, width: usize) {
    let at = INDENT + 2;
    let room = width.saturating_sub(at);
    let shown = fact.places.iter().zip(&fact.about).take(NAMED);
    for (place, name) in shown {
        let line = place.lines.as_ref().map_or(1, |lines| lines.start + 1);
        let path = format!("{}:{line}", escape(&place.path));
        let name = fit_right(name, room / 2);
        let path = fit_left(&path, room.saturating_sub(name.width() + 2));
        let pieces = vec![
            piece(name, Role::Plain),
            piece(format!("  {path}"), Role::Dim),
        ];
        let goes = Goes::Line {
            path: place.path.to_string(),
            side: place.side,
            line,
        };
        let spot = Spot::Place(place.path.clone(), line);
        block.entry(Kind::Sure, (spot, goes), vec![row(at, pieces)], width);
    }
    let more = fact.places.len().saturating_sub(NAMED);
    if more > 0 {
        let words = format!("… and {} more", thousands(more));
        block.rows.push(row(at, vec![piece(words, Role::Dim)]));
    }
}

/// `files` files of a kind, in words.
fn touched(what: Touch, files: usize) -> String {
    let kind = match what {
        Touch::Dependencies => "package manifest or lock file",
    };
    plural(files, kind)
}

/// What `part` is called: by an agent, or else by its folder.
fn called(part: &Part) -> &str {
    (part.words.as_ref()).map_or(&part.name, |words| &words.name)
}

/// `groups` with dots between them, on as few rows of `width` columns as
/// hold them. One that alone is wider is broken into several.
pub(super) fn flow(groups: impl Iterator<Item = Vec<Piece>>, width: usize) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut used = width;
    for group in groups {
        let long: usize = group.iter().map(|piece| piece.text.width()).sum();
        if long > width {
            for part in group {
                let lines = dffy_graph::wrap(&part.text, width).into_iter();
                out.extend(lines.map(|text| row(0, vec![Piece { text, ..part }])));
            }
            used = width;
        } else if let Some(last) = out.last_mut().filter(|_| used + 3 + long <= width) {
            last.push((used, piece(" · ", Role::Dim)));
            last.extend(row(used + 3, group));
            used += 3 + long;
        } else {
            out.push(row(0, group));
            used = long;
        }
    }
    out
}

/// The first `some` of what could break, and how many more there are.
fn breaks(told: &Told, some: usize, width: usize) -> Block {
    let [all, used] = told.declarations;
    let s = if all == 1 { "" } else { "s" };
    let all = format!("{} changed declaration{s}", thousands(all));
    let note = match used {
        0 => format!("{all}, unused in other files"),
        used => format!("{} of {all} used in other files", thousands(used)),
    };
    let mut out = Block::default();
    out.rows.push(heading("COULD BREAK", &note, width));
    let list = &told.breaks[..some];
    // No wider than they need, which leaves more for the declarations.
    let names = list.iter().flat_map(|b| [b.name.width(), b.at.width()]);
    let left = names
        .max()
        .unwrap_or(0)
        .clamp(12, (width * 3 / 10).clamp(12, 36));
    for broken in list {
        let spot = Spot::Definition {
            path: broken.path.clone(),
            id: broken.id.clone(),
        };
        let goes = Goes::Change {
            path: broken.path.clone(),
            id: broken.id.clone(),
            place: broken.place.clone(),
        };
        out.entry(
            Kind::Breaks,
            (spot, goes),
            broken_rows(broken, left, width),
            width,
        );
    }
    let left = told.breakable - some;
    let more = thousands(left);
    let more = match (some, some >= told.used) {
        (0, true) => format!("{more} less likely to"),
        (_, true) => format!("{more} more, less likely"),
        (_, false) => format!("{more} more"),
    };
    let own = format!("{} only their own file uses", thousands(told.own));
    let words: Vec<String> = [(left, more), (told.own, own)]
        .into_iter()
        .filter_map(|(n, words)| (n > 0).then_some(words))
        .collect();
    if !words.is_empty() {
        let more = row(INDENT, vec![piece(words.join(" · "), Role::Dim)]);
        out.entry(Kind::Breaks, (Spot::Rest, Goes::Outline), vec![more], width);
    }
    out
}

/// What could break and where it's used, in `left` columns, beside what it
/// was and is.
fn broken_rows(broken: &Broken, left: usize, width: usize) -> Vec<Row> {
    let right = INDENT + left + 2;
    let room = width.saturating_sub(right + 2).max(1);
    let mut first = vec![(INDENT, bold(fit_left(&broken.name, left)))];
    let mut second = vec![(INDENT, piece(fit_left(&broken.at, left), Role::Dim))];
    match &broken.text {
        Text::Changed([old, new]) => {
            let [old, new] = cut([old, new], room);
            first.extend(signed("- ", right, old, Role::Removed));
            second.extend(signed("+ ", right, new, Role::Added));
        }
        Text::Removed(old) => {
            let [old] = cut([old], room);
            let gone = old.into_iter().map(|(text, _)| (text, true)).collect();
            first.extend(signed("- ", right, gone, Role::Removed));
            second.push((right + 2, piece("removed", Role::Dim)));
        }
        Text::Several(says) => {
            first.push((right + 2, piece(fit_right(says, room), Role::Plain)));
        }
    }
    vec![first, second]
}

/// `sign` and then `text` from column `x` on, in `role` where it's
/// emphasized. The text's own color tells that apart, as the selection's
/// background would cover any other.
fn signed(sign: &str, x: usize, text: Spans, role: Role) -> Row {
    let mut pieces = vec![piece(sign, role)];
    pieces.extend((text.into_iter()).map(|(text, emphasized)| Piece {
        text,
        role: if emphasized { role } else { Role::Plain },
        bold: emphasized,
    }));
    row(x, pieces)
}

/// A part's sign, as the map's legend has it.
fn sign(state: State) -> (&'static str, Role) {
    match state {
        State::New => ("+", Role::Added),
        State::Changed => ("~", Role::Warn),
        State::Removed => ("-", Role::Removed),
    }
}
