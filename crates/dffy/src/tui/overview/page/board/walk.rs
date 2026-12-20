//! What the page opens on: what the change is in a few words, then the
//! parts to read it by and what none of them covers, as a walkthrough has
//! them. The one selected is in full where the map is otherwise. With no
//! walkthrough, what the change's authors say is there in its place.

use std::sync::Arc;

use dffy_graph::canvas::Stroke;
use dffy_graph::{Direction, Drawing, Edge, Graph, Head, Node, Role as Change, Shape};

use super::super::decide::{cut_lines, paragraph_rows};
use super::super::sections::drawn_rows;
use super::super::{Block, Entry, Goes, INDENT, Kind, Page, Piece, Purpose, Row, Spot};
use super::super::{bold, piece, row, strong};
use super::{Decision, Item, MARKED, READ, cap, claim, cut};
use crate::columns::Columns as _;
use crate::render::thousands;
use crate::review::session::plural;
use crate::theme::Role;
use crate::tui::overview::Paragraph;
use crate::tui::overview::proof::MARK;
use crate::tui::tree::{LensOf, Progress, READ_SIGN, ToSettle, fit_left, fit_right};

/// The most rows that what the authors say takes on a high page, and on
/// another. What a walkthrough says shows whole.
const THEIRS: [usize; 2] = [6, 3];

/// The rows of what a part says that it keeps in a small pane.
const FIRST_WORDS: usize = 2;

/// A walkthrough as the page has it, its words escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Walk {
    pub what: String,
    /// Whose words they are: `by claude, who wrote the change`, and short.
    pub by: String,
    pub agent: String,
    /// Those that the diff has something of.
    pub pages: Vec<Part>,
    /// What none of them covers, once every file is read.
    pub left: Option<Left>,
    /// `None` until something was marked.
    pub progress: Option<Progress>,
    /// With nothing marked yet, that some of it is other code than what was
    /// written on, in full and short.
    pub older: Option<[String; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Part {
    /// Its title as it's kept, which is what tells it from the others.
    pub named: String,
    pub title: String,
    /// What the list says of it.
    pub line: String,
    pub text: Vec<Paragraph>,
    /// `8 changes in 3 files`, and how far that's what was written on.
    pub notes: Vec<String>,
    /// All of it was read; or how much of that is other code since, in
    /// words.
    pub read: bool,
    pub changed: Option<String>,
    /// Each with which of the page's changes it's of.
    pub boxes: Vec<(String, usize)>,
    pub arrows: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Left {
    /// By path, with how many lines: the code first.
    pub files: Arc<[(String, usize)]>,
    /// How many of them are of each kind: `1 code file · 24 of tests`.
    pub kinds: String,
    /// What else isn't, with nothing in it to read: `imports in 3 files`.
    pub unsaid: Option<String>,
    /// There's only that, and the files are those with some of it.
    pub alone: bool,
    /// As [`Part`] has these.
    pub read: bool,
    pub changed: Option<String>,
}

impl Walk {
    /// The first of what's left to read, if anything is.
    pub(super) fn first_unread(&self) -> Option<Item> {
        let part = self.pages.iter().position(|part| !part.read);
        let left = self.left.as_ref();
        let left = left.is_some_and(|left| !(left.read || left.alone || left.files.is_empty()));
        part.map(Item::Part).or_else(|| left.then_some(Item::Left))
    }
}

impl Left {
    /// `everything but imports in 3 files`, where only those are left.
    fn but(&self) -> Option<String> {
        let unsaid = self.unsaid.as_ref().filter(|_| self.alone)?;
        Some(format!("everything but {unsaid}"))
    }

    fn says(&self) -> String {
        if self.files.is_empty() {
            "nothing: every change is in a part".to_owned()
        } else if let Some(but) = self.but() {
            but
        } else {
            (self.changed.clone()).unwrap_or_else(|| self.kinds.clone())
        }
    }
}

/// Where a change has no walkthrough yet, how it gets one, all of it
/// escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Asks {
    pub going: Option<Going>,
    /// Why the last try gave none.
    pub failed: Option<String>,
    /// That there's one which isn't of the diff shown.
    pub other: Option<String>,
    /// The key that gets one, and what it does.
    pub does: Option<(String, String)>,
}

/// What's being done to get a walkthrough.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Going {
    /// In full, and where that has no room beside the key.
    pub words: String,
    pub short: String,
    /// The key that stops it, and what it says it does.
    pub stops: Option<(String, String)>,
}

/// All the `lines` of a text with what's between backticks drawn as code.
fn coded(lines: impl Iterator<Item = String>, indent: usize, role: Role) -> Vec<Row> {
    let lines: Vec<String> = lines.collect();
    let of = super::coded(&lines, &lines.concat(), &piece("", role));
    of.into_iter().map(|line| row(indent, line)).collect()
}

/// What the change is, and whose words those are.
#[derive(Debug, Default)]
pub(super) struct What {
    pub lines: Vec<Row>,
    pub by: String,
}

impl Page {
    /// What the change is, in lines of `width` columns: as a walkthrough has
    /// it, or an agent that read it, or else its authors.
    pub(super) fn says_what(&self, width: usize, high: bool) -> What {
        let said = &self.board.said;
        let most = THEIRS[usize::from(!high)];
        let lines = |text: &str, most: usize, role: Role| {
            let lines = cut(text, width, most).into_iter();
            lines.map(move |line| row(0, vec![piece(line, role)]))
        };
        let plain = |text: &str, most: usize| lines(text, most, Role::Plain).collect();
        if let Some(walk) = &said.walk {
            let mut lines = coded(
                cut(&walk.what, width, usize::MAX).into_iter(),
                0,
                Role::Plain,
            );
            if let Some(going) = &said.asks.going {
                lines.push(Row::new());
                if let Some(row) = going.beside(width) {
                    lines.push(row);
                } else {
                    let says = cut(&going.short, width, 2).into_iter();
                    lines.extend(says.map(|line| row(0, vec![piece(line, Role::Hint)])));
                    lines.extend(going.stops.as_ref().map(stops));
                }
            }
            return What {
                lines,
                by: String::new(),
            };
        }
        if let Some(sentence) = &said.sentence {
            return What {
                lines: plain(sentence, most),
                by: said.by.clone(),
            };
        }
        let theirs = |of: &str| match &self.authors {
            Some(review) => format!("as {review} says"),
            None => format!("as {of} says"),
        };
        match &self.purpose {
            Purpose::Said { title, body } => {
                let mut out: Vec<Row> = (cut(title, width, 2).into_iter())
                    .map(|line| row(0, vec![bold(line)]))
                    .collect();
                let first = body.iter().find_map(|of| match of {
                    Paragraph::Prose { words, .. } => Some(words),
                    Paragraph::Code(_) | Paragraph::Gap => None,
                });
                if let Some(words) = first {
                    let text: String = words.iter().map(|(text, _)| text.as_str()).collect();
                    let most = most.saturating_sub(out.len()).max(1);
                    let mut first = cut(&text, width, most);
                    // The details have the rest.
                    let blocks = body.iter().filter(|of| **of != Paragraph::Gap);
                    if blocks.count() > 1
                        && let Some(last) = first.last_mut().filter(|of| !of.ends_with('…'))
                    {
                        *last = fit_right(&format!("{last} …"), width);
                    }
                    let first = first.into_iter();
                    out.extend(first.map(|line| row(0, vec![piece(line, Role::Plain)])));
                }
                What {
                    lines: out,
                    by: theirs("its commit"),
                }
            }
            Purpose::Commits(subjects) => {
                let some = if subjects.len() > most {
                    most - 1
                } else {
                    most
                };
                let mut out: Vec<Row> = (subjects.iter().take(some))
                    .map(|subject| {
                        let subject = fit_right(subject, width.saturating_sub(2));
                        row(0, vec![piece("• ", Role::Dim), piece(subject, Role::Plain)])
                    })
                    .collect();
                let more = subjects.len().saturating_sub(some);
                if more > 0 {
                    let more = format!("  and {} more", plural(more, "commit"));
                    out.push(row(0, vec![piece(more, Role::Dim)]));
                }
                What {
                    lines: out,
                    by: format!("as its {} say", plural(subjects.len(), "commit")),
                }
            }
            Purpose::Nothing => What {
                lines: plain(&said.name, most),
                by: String::new(),
            },
            Purpose::Unread => What::default(),
        }
    }

    /// Under what the change is, in lines of `width` columns, how it gets a
    /// walkthrough or what came of that, and then the key that does.
    pub(super) fn asks_for_walk(&self, width: usize) -> (Vec<Row>, Option<Row>) {
        let asks = &self.board.said.asks;
        if self.board.said.walk.is_some() {
            return (Vec::new(), None);
        }
        // Where the parts will be, with what doesn't fit beside that under it.
        let heading = strong("IN PARTS", Role::Dim);
        let after = heading.text.width() + 2;
        let beside = width.saturating_sub(after);
        let says = |text: &str, most: usize, role: Role| {
            let lines = cut(text, width, most).into_iter();
            lines.map(move |line| row(0, vec![piece(line, role)]))
        };
        let failed = asks.failed.as_ref().map(|why| (why, Role::Warn));
        let none = failed.or_else(|| Some((asks.other.as_ref()?, Role::Plain)));
        let mut rows: Vec<Row> = if let Some(going) = &asks.going {
            going.beside(beside).map_or_else(
                || {
                    let stops = going.stops.as_ref().map_or_else(Row::new, stops);
                    let under = says(&going.short, 2, Role::Hint);
                    std::iter::once(stops).chain(under).collect()
                },
                |row| vec![row],
            )
        } else if let Some((why, role)) = none {
            if why.width() <= beside {
                says(why, 1, role).collect()
            } else {
                let under = says(why, 2, role);
                std::iter::once(Row::new()).chain(under).collect()
            }
        } else {
            Vec::new()
        };
        if let Some(first) = rows.first_mut() {
            for (at, _) in first.iter_mut() {
                *at += after;
            }
            first.insert(0, (0, heading));
        }
        let does = asks.does.as_ref().map(|(key, does)| {
            let does = fit_right(&format!(" {does}"), width.saturating_sub(key.width() + 2));
            row(0, vec![cap(key), piece(does, Role::Plain)])
        });
        (rows, does)
    }

    /// The title, as it's kept, of the walkthrough's part at `at`.
    pub(in crate::tui) fn part_named(&self, at: usize) -> Option<&str> {
        let walk = self.board.said.walk.as_ref()?;
        Some(&walk.pages.get(at)?.named)
    }

    /// The part selected, or what none covers.
    pub(in crate::tui) fn part_selected(&self) -> Option<LensOf> {
        Some(match self.board.part()? {
            Item::Part(at) => LensOf::Page(self.part_named(at)?.to_owned()),
            _ => LensOf::Rest,
        })
    }

    pub(in crate::tui) fn select_part(&mut self, part: &LensOf) {
        let mut pages = self.board.said.walk.iter().flat_map(|walk| &walk.pages);
        let item = match part {
            LensOf::Page(named) => pages.position(|of| of.named == *named).map(Item::Part),
            LensOf::Rest => Some(Item::Left),
        };
        if item.is_some() {
            self.board.select(item);
        }
    }

    /// Selects the part `by` further, what none covers after the last. False
    /// where there's none.
    pub(in crate::tui) fn step_part(&mut self, by: isize) -> bool {
        let parts = self.board.items();
        let parts: Vec<Item> = parts
            .filter(|item| matches!(item, Item::Part(_) | Item::Left))
            .collect();
        let at = parts
            .iter()
            .position(|item| Some(*item) == self.board.part());
        let to = at.and_then(|at| at.checked_add_signed(by));
        let Some(&to) = to.and_then(|to| parts.get(to)) else {
            return false;
        };
        let over = self.board.over;
        self.board.select(Some(to));
        self.board.over = over;
        true
    }

    /// Whether a part of a walkthrough is selected, or what none covers.
    pub(in crate::tui) fn on_part(&self) -> bool {
        self.board.part().is_some()
    }

    /// What marking part `item`, or what none covers, does, where there's
    /// anything of it to read.
    pub(super) fn marking(&self, item: Item) -> Option<&'static str> {
        let walk = self.board.said.walk.as_ref()?;
        let read = match item {
            Item::Part(at) => walk.pages.get(at)?.read,
            _ => {
                walk.left
                    .as_ref()
                    .filter(|left| !left.files.is_empty())?
                    .read
            }
        };
        Some(if read {
            " takes the mark back"
        } else {
            " marks it read"
        })
    }

    /// Part `item` in full, or what none covers, in so many columns and
    /// rows: what it says, its diagram where there's room for it, and what
    /// the keys do.
    pub(super) fn part_block(&self, item: Item, (width, height): (usize, usize)) -> Block {
        let room = width.saturating_sub(MARK).clamp(1, READ);
        let Some(walk) = &self.board.said.walk else {
            return Block::default();
        };
        let Item::Part(at) = item else {
            return self.left_block(walk, (room, height));
        };
        let Some(part) = walk.pages.get(at) else {
            return Block::default();
        };
        let prose = |text: &str, role: Role| prose(text, room, role);
        let mut out = Block::default();
        let title = format!("{} {}", at + 1, part.title);
        let title = cut(&title, room, 2).into_iter();
        out.rows
            .extend(title.map(|line| row(MARK, vec![bold(line)])));
        out.rows.push(Row::new());
        // The list says that in the part's own row.
        let changed = part.changed.iter().filter(|_| self.board.over);
        let mut foot: Vec<Row> = changed.flat_map(|says| prose(says, Role::Warn)).collect();
        foot.extend(prose(&part.notes.join(" · "), Role::Dim));
        let mut says: Vec<Row> = (part.text.iter())
            .flat_map(|of| paragraph_rows(of, usize::MAX, room))
            .map(|line| line.into_iter().map(|(x, of)| (x + MARK, of)).collect())
            .collect();
        // Its keys keep their rows, the blank one over the foot too, and its
        // first words; then what there's to decide, and that it has a diagram
        // which isn't drawn. The rest of the rows are its words'.
        let drawn = !part.boxes.is_empty();
        let least = out.rows.len() + 1 + foot.len() + 2;
        let mut left = height.saturating_sub(least + says.len().min(FIRST_WORDS));
        let mut decides = Block::default();
        let more = self.decisions_in(item, (room, left.saturating_sub(2)), &mut decides);
        if left < 3 && !decides.rows.is_empty() {
            (decides, out.cut) = (Block::default(), true);
        }
        out.cut |= more;
        let gap = (!decides.entries.is_empty()).then(Row::new);
        let under = decides.rows.len() + usize::from(gap.is_some());
        left = height.saturating_sub(least + under + says.len() + 1);
        let drawing = drawn.then(|| diagram(part, room, left)).flatten();
        let undrawn = drawn && drawing.is_none();
        // That it isn't drawn, under a blank row where there's one for that.
        let spare = height.saturating_sub(least + under + says.len().min(FIRST_WORDS));
        let note = if undrawn { spare.min(2) } else { 0 };
        let rows = (height.saturating_sub(least + under + note)).max(1);
        // The rows between its paragraphs go before any words do.
        if says.len() > rows {
            says.retain(|line| !line.is_empty());
        }
        out.cut |= undrawn || says.len() > rows;
        out.rows.extend(cut_lines(&says, rows, room + MARK));
        let into = match (&drawing, decides.entries.is_empty()) {
            _ if out.cut && !self.board.over => Some("shows all of it"),
            (Some(_), _) => Some("goes into the diagram, arrows move there"),
            (None, false) => Some("goes to its decisions"),
            (None, true) => None,
        };
        let keys = self.part_keys(item, "reads it", into);
        if let Some(drawing) = drawing {
            out.rows.push(Row::new());
            let top = out.rows.len();
            out.rows.extend(drawn_rows(&drawing));
            let boxes = drawing.boxes.iter().zip(&part.boxes);
            out.entries.extend(boxes.map(|(of, (_, name))| Entry {
                section: Kind::Map,
                spot: Spot::Box(*name),
                goes: Goes::Page(Some(at), Some(*name)),
                rows: top + of.y..top + of.y + of.height,
                columns: INDENT + of.x..INDENT + of.x + of.width,
                boxed: true,
            }));
        } else if note > 0 {
            out.rows.extend((note > 1).then(Row::new));
            let says = "It has a diagram, which needs more room.";
            out.rows
                .push(row(MARK, vec![piece(fit_right(says, room), Role::Dim)]));
        }
        out.rows.push(Row::new());
        out.rows.extend(foot);
        let decides = decides.moved(out.rows.len(), 0);
        out.rows.extend(decides.rows);
        out.entries.extend(decides.entries);
        out.rows.extend(gap);
        let top = out.rows.len();
        out.rows.extend(keys);
        out.keys = top..out.rows.len();
        out
    }

    /// [`Page::part_block`] of what none of `walk`'s parts covers.
    fn left_block(&self, walk: &Walk, (room, height): (usize, usize)) -> Block {
        let prose = |text: &str, role: Role| prose(text, room, role);
        let mut out = Block::default();
        let left = walk.left.as_ref();
        let but = left.and_then(Left::but);
        let title = match &but {
            Some(but) => bold(format!("Covered: {but}")),
            None => bold("Not covered"),
        };
        out.rows.extend([row(MARK, vec![title]), Row::new()]);
        let nothing = if but.is_some() {
            " There's nothing in it to read."
        } else {
            ""
        };
        let says = format!(
            "What none of the parts {} is about. dffy works it out, line by line.{nothing}",
            walk.by
        );
        out.rows.extend(prose(&says, Role::Plain));
        out.rows.push(Row::new());
        let Some(left) = left else {
            let reading = &self.board.said.reading_files;
            out.rows.extend(prose(reading, Role::Dim));
            return out;
        };
        if let Some(changed) = &left.changed {
            out.rows.extend(prose(changed, Role::Warn));
            out.rows.push(Row::new());
        }
        let spare = height.saturating_sub(out.rows.len() + 4);
        let mut decides = Block::default();
        out.cut |= self.decisions_in(Item::Left, (room, spare / 2), &mut decides);
        let most = spare.saturating_sub(decides.rows.len()).max(1);
        out.cut |= left.files.len() > most;
        out.rows.extend(listed(&left.files, (room, most)));
        if let Some(unsaid) = left.unsaid.as_ref().filter(|_| !left.alone) {
            out.rows.extend(prose(&format!("and {unsaid}"), Role::Dim));
        }
        let into = if out.cut && !self.board.over {
            Some("shows more of it")
        } else {
            (!decides.entries.is_empty()).then_some("goes to its decisions")
        };
        let decides = decides.moved(out.rows.len(), 0);
        out.rows.extend(decides.rows);
        out.entries.extend(decides.entries);
        if !left.files.is_empty() {
            out.rows.push(Row::new());
            let top = out.rows.len();
            out.rows
                .extend(self.part_keys(Item::Left, "reads them", into));
            out.keys = top..out.rows.len();
        }
        out
    }

    /// What the keys do to part `item`: `enter` `reads` it, the one that goes
    /// `into` something there's in it, and the one that marks it.
    fn part_keys(&self, item: Item, reads: &str, into: Option<&str>) -> impl Iterator<Item = Row> {
        let said = &self.board.said;
        let mut keys = vec![cap("enter"), piece(format!(" {reads}"), Role::Plain)];
        let deeper = said.into_part.as_ref().zip(into);
        keys.extend(deeper.into_iter().flat_map(|(key, into)| {
            let does = piece(format!(" {into}"), Role::Plain);
            [piece("   ", Role::Plain), cap(key), does]
        }));
        let marks = said.marks.as_ref().zip(self.marking(item));
        let marks = marks.map(|(key, does)| row(MARK, vec![cap(key), piece(does, Role::Plain)]));
        std::iter::once(row(MARK, keys)).chain(marks)
    }

    /// The keys for what's selected inside the part shown, in place of the
    /// part's own.
    pub(super) fn boxed_keys(&self) -> Option<Vec<Row>> {
        let (board, at) = (&self.board, self.board.boxed?);
        board.part()?;
        let entry = board.map.as_ref()?.laid.entries.get(at)?;
        let does = match entry.goes {
            Goes::Decision(_) => " goes to it",
            _ => " reads it",
        };
        let mut keys = vec![cap("enter"), piece(does, Role::Plain)];
        keys.extend(board.said.back.iter().flat_map(|key| {
            let does = piece(" back to the part", Role::Plain);
            [piece("   ", Role::Plain), cap(key), does]
        }));
        Some(vec![row(MARK, keys)])
    }

    /// Puts the decisions that are in part `item` under what `out` has, in so
    /// many columns and rows at most, a row each, after a blank one: the open
    /// ones first. Returns whether there's no room for all.
    fn decisions_in(&self, item: Item, (room, most): (usize, usize), out: &mut Block) -> bool {
        let all = self.board.said.decisions.iter();
        let mut all: Vec<&Decision> = all.filter(|of| self.board.has(item, of)).collect();
        all.sort_by_key(|of| of.made.is_some());
        if all.is_empty() {
            return false;
        }
        let (most, n) = (most.max(1), all.len());
        if n > most {
            all.truncate(most - 1);
        }
        out.rows.push(Row::new());
        for &of in &all {
            let (sign, role) = match &of.made {
                Some((sign, role, _)) => (*sign, *role),
                None if of.lasts => ("!", Role::Warn),
                None => ("•", Role::Warn),
            };
            let says = if of.made.is_some() {
                Role::Dim
            } else {
                Role::Plain
            };
            let claim = claim(of);
            let line = fit_right(&claim, room.saturating_sub(2));
            let mut pieces = vec![piece(format!("{sign} "), role)];
            let coded = super::coded(&[line], &claim, &piece("", says));
            pieces.extend(coded.into_iter().flatten());
            let top = out.rows.len();
            let line = row(MARK, pieces);
            let last = line.last();
            let end = last.map_or(MARK, |(at, piece)| at + piece.text.width());
            out.rows.push(line);
            out.entries.push(Entry {
                section: Kind::Map,
                spot: Spot::Decision(of.id.clone()),
                goes: Goes::Decision(of.id.clone()),
                rows: top..top + 1,
                columns: 0..end,
                boxed: false,
            });
        }
        let more = n - all.len();
        if more > 0 {
            let says = if all.is_empty() {
                format!("{more} to decide")
            } else {
                format!("and {more} more")
            };
            out.rows.push(row(MARK, vec![piece(says, Role::Dim)]));
        }
        more > 0
    }
}

/// `text` in lines of `room` columns, in line with the code of a pane.
fn prose(text: &str, room: usize, role: Role) -> Vec<Row> {
    coded(dffy_graph::wrap(text, room).into_iter(), MARK, role)
}

/// `files` with how many lines each, in at most so many columns and rows.
fn listed(files: &[(String, usize)], (width, height): (usize, usize)) -> Vec<Row> {
    let shown = if files.len() > height {
        height.saturating_sub(1)
    } else {
        files.len()
    };
    let lines = |lines: usize| match lines {
        0 => String::new(),
        lines => plural(lines, "line"),
    };
    let wide = files.iter().take(shown).map(|(_, n)| lines(*n).width());
    let wide = wide.max().unwrap_or(0);
    let file = |(path, n): &(String, usize)| {
        let lines = format!("{:>wide$}  ", lines(*n));
        let path = fit_left(path, width.saturating_sub(lines.width()));
        row(
            MARK,
            vec![piece(lines, Role::Dim), piece(path, Role::Plain)],
        )
    };
    let mut out: Vec<Row> = files[..shown].iter().map(file).collect();
    if files.len() > shown {
        let more = format!("and {} more", thousands(files.len() - shown));
        out.push(row(MARK, vec![piece(more, Role::Dim)]));
    }
    out
}

/// The diagram of `part` in at most so many columns and rows: from left to
/// right, or else from top to bottom.
fn diagram(part: &Part, width: usize, height: usize) -> Option<Drawing> {
    let graph = |direction| Graph {
        direction,
        nodes: (part.boxes.iter())
            .map(|(label, _)| Node {
                label: label.clone(),
                shape: Shape::Rect,
                group: None,
                role: Change::Plain,
            })
            .collect(),
        edges: (part.arrows.iter())
            .map(|&(from, to)| Edge {
                from,
                to,
                stroke: Some(Stroke::Light),
                heads: [Head::None, Head::Arrow],
                label: None,
                role: Change::Plain,
            })
            .collect(),
        groups: Vec::new(),
    };
    let fits = |drawing: &Drawing| {
        let wide = |line: &Vec<_>| -> usize {
            line.iter()
                .map(|span: &dffy_graph::canvas::Span<_>| span.text.width())
                .sum()
        };
        drawing.lines.len() <= height && drawing.lines.iter().all(|line| wide(line) <= width)
    };
    let across = graph(Direction::Right).draw(width).filter(fits);
    across.or_else(|| {
        let down = graph(Direction::Down).draw_folded(width);
        down.filter(fits)
    })
}

/// The key that stops what's being done, and what it says it does.
fn stops((key, does): &(String, String)) -> Row {
    row(0, vec![cap(key), piece(format!(" {does}"), Role::Plain)])
}

impl Going {
    /// What's being done, from column `at` on in `width` columns, with the
    /// key that stops it beside it or under it.
    pub(super) fn rows(&self, at: usize, width: usize) -> Vec<Row> {
        let mut rows: Vec<Row> = if let Some(row) = self.beside(width) {
            vec![row]
        } else {
            let says = cut(&self.short, width, 2).into_iter();
            let says = says.map(|line| row(0, vec![piece(line, Role::Hint)]));
            says.chain(self.stops.as_ref().map(stops)).collect()
        };
        for (column, _) in rows.iter_mut().flatten() {
            *column += at;
        }
        rows
    }

    /// What's being done and at its right the key that stops that, in full
    /// or short: `None` where neither fits a row of `width` columns.
    fn beside(&self, width: usize) -> Option<Row> {
        let stops = self.stops.as_ref().map_or_else(Row::new, stops);
        let wide: usize = stops.iter().map(|(_, piece)| piece.text.width()).sum();
        // Each with how far from the key.
        let mut words = [(&self.words, 4), (&self.short, 2)].into_iter();
        let (words, gap) = words.find(|(words, gap)| {
            let key = if wide == 0 { 0 } else { gap + wide };
            words.width() + key <= width
        })?;
        let mut out = row(0, vec![piece(words.as_str(), Role::Hint)]);
        let after = words.width() + gap;
        out.extend(stops.into_iter().map(|(at, piece)| (after + at, piece)));
        Some(out)
    }
}

impl super::Board {
    /// The part selected, or what none covers.
    pub(super) fn part(&self) -> Option<Item> {
        self.item()
            .filter(|item| matches!(item, Item::Part(_) | Item::Left))
    }

    /// Whether `decision` is in part `item`, or in what none covers.
    pub(super) fn has(&self, item: Item, decision: &Decision) -> bool {
        let pages = self.said.walk.iter().flat_map(|walk| &walk.pages);
        decision.parts.iter().any(|part| match (part, item) {
            (LensOf::Page(named), Item::Part(at)) => {
                pages.clone().nth(at).is_some_and(|of| of.named == *named)
            }
            (LensOf::Rest, Item::Left) => true,
            _ => false,
        })
    }

    /// What says how many things part `item` has to decide, in full and
    /// short: nothing with none, and dim where it was `read`.
    fn to_decide(&self, item: Item, read: bool) -> Option<[Piece; 2]> {
        let mut left = ToSettle::default();
        for of in self.said.decisions.iter().filter(|of| self.has(item, of)) {
            of.count_in(&mut left);
        }
        let role = if read { Role::Dim } else { Role::Warn };
        Some([
            piece(left.words(true)?, role),
            piece(left.words(false)?, role),
        ])
    }

    /// The rows over the decisions in a list `width` columns wide, each with
    /// what it's of: the parts, then what none of them covers.
    pub(super) fn walk_rows(&self, width: usize) -> Vec<(Option<Item>, Vec<Row>)> {
        let Some(walk) = &self.said.walk else {
            return Vec::new();
        };
        let one = |row: Row| (None, vec![row]);
        let mut out = vec![one(self.parts_heading(walk, width))];
        let number = walk.pages.len().to_string().len() + 1;
        let at = MARKED + number;
        let line = |part: &Part| match &part.changed {
            Some(changed) => (changed.clone(), Role::Warn),
            None => (part.line.clone(), Role::Dim),
        };
        let parts = walk.pages.iter().enumerate();
        let mut signs: Vec<Option<[Piece; 2]>> = parts
            .map(|(i, part)| self.to_decide(Item::Part(i), part.read))
            .collect();
        // What it says is beside the title where it all fits, with how much
        // there is to decide between the two: its sign alone before what it
        // says is under it. That's in words everywhere or nowhere.
        let in_words = self.left_row(walk, width, true).1;
        let titles = |short: usize| {
            let wide = |(part, sign): (&Part, &Option<[Piece; 2]>)| {
                let sign = sign.as_ref().map_or(0, |of| 2 + of[short].text.width());
                part.title.width() + sign
            };
            let wide = walk.pages.iter().zip(&signs).map(wide).max();
            let wide = wide.unwrap_or(0);
            let room = width.saturating_sub(at + wide + 2);
            let fits = walk.pages.iter().all(|part| line(part).0.width() <= room);
            fits.then_some((wide, short))
        };
        let beside = titles(0).filter(|_| in_words).or_else(|| titles(1));
        let in_words = in_words
            && beside.map_or_else(
                || {
                    let mut each = walk.pages.iter().zip(&signs);
                    each.all(|(part, sign)| {
                        let sign = sign.as_ref().map_or(0, |of| 2 + of[0].text.width());
                        sign == 0 || at + part.title.width() + sign <= width
                    })
                },
                |(_, short)| short == 0,
            );
        for (i, part) in walk.pages.iter().enumerate() {
            let (sign, role) = if part.read {
                (READ_SIGN.to_owned(), Role::Dim)
            } else {
                ((i + 1).to_string(), Role::Plain)
            };
            let lead = piece(format!("{sign:<number$}"), Role::Dim);
            let room = width.saturating_sub(at);
            let decide = signs[i].take();
            let decide = decide.map(|[full, short]| if in_words { full } else { short });
            let wide = decide.as_ref().map_or(0, |of| 2 + of.text.width());
            let title = fit_right(&part.title, room.saturating_sub(wide));
            let title = if part.read {
                piece(title, role)
            } else {
                strong(title, role)
            };
            let mut pieces = vec![lead, title];
            pieces.extend(decide.into_iter().flat_map(|of| [piece("  ", of.role), of]));
            let mut first: Row = row(MARKED, pieces);
            let mut rows = Vec::new();
            let (line, role) = line(part);
            if let Some((titles, _)) = beside {
                first.push((at + titles + 2, piece(line, role)));
                rows.push(first);
            } else {
                rows.push(first);
                let lines = cut(&line, width.saturating_sub(at), 2).into_iter();
                rows.extend(lines.map(|line| row(at, vec![piece(line, role)])));
            }
            out.push((Some(Item::Part(i)), rows));
        }
        out.push(one(Row::new()));
        let nothing = walk.left.as_ref().is_some_and(|left| left.files.is_empty());
        let (left, _) = self.left_row(walk, width, in_words);
        out.push(((!nothing).then_some(Item::Left), vec![left]));
        out.push(one(Row::new()));
        if let Some(listed) = &self.pieces {
            let (pieces, keys) = listed.rows(width);
            let pieces = pieces.into_iter().enumerate();
            out.extend(pieces.map(|(i, rows)| (Some(Item::Piece(i)), rows)));
            out.push((None, keys));
            out.push(one(Row::new()));
        }
        out
    }

    /// How many parts `walk` has and is left to read of them, and whose words
    /// they are, in `width` columns.
    fn parts_heading(&self, walk: &Walk, width: usize) -> Row {
        let says = match walk.pages.len() {
            1 => "IN 1 PART".to_owned(),
            n => format!("IN {n} PARTS"),
        };
        let mut heading = row(MARKED, vec![strong(&says, Role::Dim)]);
        let mut used = MARKED + says.width();
        if let Some(progress) = walk.progress {
            let mut left = progress.says();
            if progress.is_all() {
                left = format!("{left} · {}", self.said.headline.still());
            }
            heading.push((used + 2, piece(&*left, Role::Plain)));
            used += 2 + left.width();
        } else if let Some(older) = &walk.older {
            let mut older = older.iter();
            if let Some(older) = older.find(|of| used + 2 + of.width() <= width) {
                heading.push((used + 2, piece(&**older, Role::Warn)));
                used += 2 + older.width();
            }
        }
        let mut by = [&walk.by, &walk.agent].into_iter();
        if let Some(by) = by.find(|by| used + 2 + by.width() <= width) {
            heading.push((width - by.width(), piece(&**by, Role::Dim)));
        }
        heading
    }

    /// The list's row of what none of `walk`'s parts covers, how much there is
    /// to decide in it `in_words` or not, and whether it has room for those.
    fn left_row(&self, walk: &Walk, width: usize, in_words: bool) -> (Row, bool) {
        let left = walk.left.as_ref();
        let says = left.map_or_else(|| self.said.reading_files.clone(), Left::says);
        let read = left.is_some_and(|left| left.read);
        let changed = left.is_some_and(|left| left.changed.is_some());
        let alone = left.is_some_and(|left| left.alone);
        let name = if alone { "COVERED" } else { "NOT COVERED" };
        let heading = if read {
            format!("{READ_SIGN} {name}")
        } else {
            name.to_owned()
        };
        let room = width.saturating_sub(MARKED + heading.width() + 2);
        let decide = self.to_decide(Item::Left, read);
        let wide = decide.as_ref().map_or(0, |of| 2 + of[0].text.width());
        // The first of its kinds stays with them, and ` · …`.
        let least = says.split_once(" · ");
        let least = least.map_or_else(|| says.width(), |(first, _)| first.width() + 4);
        let fits = wide == 0 || least + wide <= room;
        let decide = decide.map(|[full, short]| if in_words { full } else { short });
        let wide = decide.as_ref().map_or(0, |of| 2 + of.text.width());
        let says = kinds_in(&says, room.saturating_sub(wide));
        let role = match (read || alone, changed) {
            (true, _) => Role::Dim,
            (_, true) => Role::Warn,
            _ => Role::Plain,
        };
        let mut pieces: Vec<Piece> = vec![strong(heading, Role::Dim)];
        pieces.extend(decide.into_iter().flat_map(|of| [piece("  ", of.role), of]));
        pieces.push(piece(format!("  {says}"), role));
        (row(MARKED, pieces), fits)
    }
}

/// `kinds` in `width` columns: without the last of them where they don't all
/// fit, as one cut in its number says another.
pub(super) fn kinds_in(kinds: &str, width: usize) -> String {
    if kinds.width() <= width {
        return kinds.to_owned();
    }
    let fits = kinds.rmatch_indices(" · ").find_map(|(at, _)| {
        let some = format!("{} · …", &kinds[..at]);
        (some.width() <= width).then_some(some)
    });
    fits.unwrap_or_else(|| fit_right(kinds, width))
}

/// A section's name, with `note` at the right of `width` columns where
/// there's room.
pub(super) fn noted(name: &str, note: &str, width: usize) -> Row {
    let mut out = row(MARKED, vec![strong(name, Role::Dim)]);
    if MARKED + name.width() + 2 + note.width() <= width && !note.is_empty() {
        out.push((width - note.width(), piece(note, Role::Dim)));
    }
    out
}
