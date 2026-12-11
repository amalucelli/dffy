//! The sections of the details that one decides by: what the change is, what
//! was asked for and what the checks say, and the places to look at.

use super::sections::flow;
use super::{
    Block, Entry, Goes, INDENT, Kind, PROSE, Page, Piece, Row, Section, Spot, at, bold, piece, row,
};
use crate::columns::Columns as _;
use crate::render::thousands;
use crate::theme::Role;
use crate::tui::overview::{Asked, Check, Checks, Place, Purpose};
use crate::tui::tree::{fit_left, fit_right};

/// Where the words start of a row that says left of them what it's of.
const WORDS: usize = INDENT + "YOU ASKED".len() + 3;

/// A page this wide has room for a command beside what it's of.
const BESIDE: usize = 4 * WORDS;

/// The fewest rows a summary is of use in.
const SUMMARY: usize = 3;

/// The rows that what the authors say the change is does well with, and the
/// most commits listed.
const SAID_WELL: usize = 3;
const COMMITS: usize = 10;

/// The rows kept for the places to look at until they're known.
const HELD: usize = 11;

/// The most columns a place's name takes.
const NAME: usize = 36;

/// Said of the places while the code is read again.
const CHECKING: &str = "checking what changed since…";

impl Section<'_> {
    fn deciding(self) -> Self {
        Self {
            decides: true,
            ..self
        }
    }
}

impl Page {
    /// Those with something to say, in order.
    pub(super) fn deciding(&self, width: usize) -> Vec<Section<'_>> {
        let sections = [self.what(width), self.facts(width), self.look(width)];
        let sections = sections.into_iter().flatten();
        sections.map(Section::deciding).collect()
    }

    /// What the change is: in an agent's words, or else its authors'.
    fn what(&self, width: usize) -> Option<Section<'_>> {
        let prose = width.min(PROSE);
        if let Some(text) = &self.summed.text {
            let words = Words::new(None, std::slice::from_ref(text), prose);
            let notes = flow(
                (self.summed.notes.iter()).map(|(text, role)| vec![piece(text.as_str(), *role)]),
                prose,
            );
            let all = words.rows() + notes.len();
            return Some(Section {
                least: all.min(SUMMARY + notes.len()),
                ..Section::of(all, move |rows| {
                    let mut out = words.show(rows.saturating_sub(notes.len()));
                    // What its authors say isn't on the page: the way to it.
                    let said = matches!(self.purpose, Purpose::Said { .. } | Purpose::Commits(_));
                    if said && out.entries.is_empty() {
                        out.opens("what its authors say · enter opens it", width);
                    }
                    out.rows.extend(notes.clone());
                    out
                })
            });
        }
        let says: Section<'_> = match &self.purpose {
            Purpose::Nothing => return None,
            Purpose::Unread => {
                let words = piece("reading what it's for…", Role::Dim);
                return Some(Section::of(1, move |_| {
                    Block::of(vec![row(0, vec![words.clone()])])
                }));
            }
            Purpose::Said { title, body } => {
                let words = Words::new(Some(title), body, prose);
                Section::of(words.rows(), move |rows| words.show(rows))
            }
            Purpose::Commits(subjects) => Section::of(subjects.len().min(COMMITS), move |rows| {
                commits(subjects, rows, width)
            }),
        };
        // It's where a verdict would be, so it says whose words they are.
        let mut heading = vec![bold("THE AUTHORS SAY")];
        heading.extend((self.authors.iter()).map(|name| piece(format!("  {name}"), Role::Dim)));
        let heading = row(0, heading);
        let Section { wish, show, .. } = says;
        Some(Section {
            least: 2,
            good: 1 + wish.min(SAID_WELL),
            ..Section::of(1 + wish, move |rows| {
                let mut out = Block::of(vec![heading.clone()]);
                let says = show(rows.saturating_sub(1)).moved(1, 0);
                out.rows.extend(says.rows);
                out.entries = says.entries;
                out
            })
        })
    }

    /// What the change is, whole: what says so, and the lines of that.
    pub(in crate::tui) fn words(&self) -> (&str, Vec<String>) {
        let apart = |lines: &[String]| -> Vec<String> {
            let lines = lines.iter().flat_map(|line| [line.clone(), String::new()]);
            lines.collect()
        };
        let theirs = match &self.purpose {
            Purpose::Said { title, body } => {
                [apart(std::slice::from_ref(title)), apart(body)].concat()
            }
            Purpose::Commits(subjects) => subjects.clone(),
            Purpose::Unread | Purpose::Nothing => Vec::new(),
        };
        let says = "What its authors say";
        let Some(text) = &self.summed.text else {
            return (says, theirs);
        };
        let mut out = vec![text.clone()];
        if !theirs.is_empty() {
            out.extend([String::new(), format!("{says}:"), String::new()]);
            out.extend(theirs);
        }
        ("What the change is", out)
    }

    /// What was asked for, and what the checks say.
    fn facts(&self, width: usize) -> Option<Section<'_>> {
        let asked = self.asked.as_ref();
        let asked = asked.map_or_else(Vec::new, |asked| asked_rows(asked, width));
        let mut checks = Block::default();
        match &self.checks {
            Some(of) => checks_rows(of, &mut checks, width),
            // Its place, until they're read.
            None if self.reading.is_some() || self.model.told.is_some() => {
                (checks.rows).push(labeled("CHECKS", "reading…", Role::Dim, width));
            }
            None => {}
        }
        // How prompts are kept is said whole, or else the first one tells.
        let told = matches!(&self.asked, Some(Asked::For { first: true, .. }));
        let fewest = if told {
            asked.len()
        } else {
            asked.len().min(1)
        };
        let rows = asked.len() + checks.rows.len();
        (rows > 0).then(|| Section {
            least: fewest + checks.rows.len(),
            ..Section::of(rows, move |rows| {
                let some = &asked[..rows.saturating_sub(checks.rows.len()).min(asked.len())];
                let mut out = checks.clone().moved(some.len(), 0);
                out.rows.splice(0..0, some.iter().cloned());
                out.notice = (told && some.len() == asked.len()).then_some(0..some.len());
                out
            })
        })
    }

    /// The places to look at, those looked at last.
    fn look(&self, width: usize) -> Option<Section<'_>> {
        let told = self.model.told.as_ref();
        let Some(places) = told.and_then(|told| told.places.as_ref()) else {
            let note = self
                .reading
                .as_deref()
                .filter(|_| self.held() || told.is_some())?;
            let note = if told.is_some() {
                "reading the code that relies on the change…"
            } else {
                note
            };
            let heading = heading("", note, width);
            return Some(Section {
                least: 2,
                ..Section::of(HELD, move |rows| {
                    let mut out = vec![heading.clone()];
                    out.resize_with(rows, Row::new);
                    Block::of(out)
                })
            });
        };
        if places.is_empty() {
            return None;
        }
        let (seen, left): (Vec<&Place>, Vec<&Place>) =
            places.iter().partition(|place| self.looked.at(&place.spot));
        let least = 1 + places.len();
        Some(Section {
            least,
            ..Section::of(least + places.len(), move |rows| {
                let (count, hint) = match left.len() {
                    0 => (format!("all {} looked at", places.len()), ""),
                    n => {
                        let of = places.len();
                        (format!("{n} of {of} left"), "v marks one as looked at")
                    }
                };
                let hint = if self.unsettled { CHECKING } else { hint };
                let mut out = Block::of(vec![heading(&count, hint, width)]);
                let names = places.iter().map(|place| place.name.width()).max();
                let names = names.unwrap_or(0).min(NAME).min(width * 2 / 5);
                let two = rows.saturating_sub(least);
                let all = left.iter().map(|place| (*place, false));
                let all = all.chain(seen.iter().map(|place| (*place, true)));
                for (i, (place, seen)) in all.enumerate() {
                    let lines = place_rows(place, seen, i < two, (names, width));
                    out.entry(Kind::Look, self.place_entry(place), lines, width);
                }
                out
            })
        })
    }

    /// What `place` is as an entry, and where that goes.
    fn place_entry(&self, place: &Place) -> (Spot, Goes) {
        let spot = at(&place.spot.at);
        let goes = match &place.spot.at {
            dffy_core::overview::At::Definition { path, id, place } => Goes::Change {
                path: path.clone(),
                id: id.clone(),
                place: place.clone(),
            },
            dffy_core::overview::At::File(path) => Goes::File(path.clone()),
            dffy_core::overview::At::Part(path) => {
                let mut parts = self.model.parts.iter();
                match parts.position(|part| part.path == *path) {
                    Some(part) => self.part(part).1,
                    None => Goes::Outline,
                }
            }
        };
        (spot, goes)
    }
}

/// The first row of the places: `count` after what they're called, and
/// `note` at the right where there's room.
fn heading(count: &str, note: &str, width: usize) -> Row {
    let name = "LOOK AT";
    let mut pieces = vec![bold(name)];
    if !count.is_empty() {
        pieces.push(piece(format!("  {count}"), Role::Plain));
    }
    let used: usize = pieces.iter().map(|piece| piece.text.width()).sum();
    let mut out = row(0, pieces);
    if !note.is_empty() && used + 2 + note.width() <= width {
        out.push((width - note.width(), piece(note, Role::Dim)));
    }
    out
}

/// A row that says left of its words what it's of.
fn labeled(label: &str, words: &str, role: Role, width: usize) -> Row {
    let words = fit_right(words, width.saturating_sub(WORDS));
    vec![(0, bold(label)), (WORDS, piece(words, role))]
}

/// The first `rows` of `lines`, the last of them cut where there are more
/// with something on them.
fn cut_lines(lines: &[String], rows: usize, width: usize) -> Vec<String> {
    let mut out: Vec<String> = lines.iter().take(rows).cloned().collect();
    let more = lines.iter().skip(rows).any(|line| !line.is_empty());
    if let Some(last) = out.last_mut().filter(|_| more) {
        *last = fit_right(&format!("{last} …"), width);
    }
    out
}

/// What says what the change is, broken into lines.
struct Words<'a> {
    title: Option<&'a str>,
    body: &'a [String],
    lines: Vec<String>,
    width: usize,
}

impl<'a> Words<'a> {
    /// The paragraphs of `body` under `title`, in `width` columns.
    fn new(title: Option<&'a String>, body: &'a [String], width: usize) -> Self {
        Self {
            title: title.map(String::as_str),
            body,
            lines: (body.iter())
                .flat_map(|text| dffy_graph::wrap(text, width))
                .collect(),
            width,
        }
    }

    fn rows(&self) -> usize {
        usize::from(self.title.is_some()) + self.lines.len()
    }

    /// It in `rows` rows: where that isn't all, whole sentences, and an
    /// entry that says how much more there is and opens it.
    fn show(&self, rows: usize) -> Block {
        let mut out = Block::default();
        let title = self.title.map(|title| fit_right(title, self.width));
        out.rows
            .extend(title.map(|title| row(0, vec![bold(title)])));
        let room = rows.saturating_sub(out.rows.len());
        let add = |out: &mut Block, lines: Vec<String>| {
            let lines = lines.into_iter();
            out.rows
                .extend(lines.map(|line| row(0, vec![piece(line, Role::Plain)])));
        };
        if room >= self.lines.len() {
            add(&mut out, self.lines.clone());
            return out;
        }
        let more = |shown: usize| match self.lines.len() - shown.min(self.lines.len() - 1) {
            1 => "1 more line · enter opens it".to_owned(),
            n => format!("{} more lines · enter opens them", thousands(n)),
        };
        let mut kept = self.sentences(room);
        let fits = |line: &String| tail_fits(line.width(), &more(kept.len()), self.width);
        if !kept.last().is_some_and(fits) {
            let room = room.saturating_sub(1);
            kept = self.sentences(room);
            if kept.is_empty() {
                kept = cut_lines(&self.lines, room, self.width);
            }
        }
        let words = more(kept.len());
        add(&mut out, kept);
        out.opens(&words, self.width);
        out
    }

    /// The most whole sentences that `most` lines hold.
    fn sentences(&self, most: usize) -> Vec<String> {
        let mut kept: Vec<String> = Vec::new();
        for text in self.body {
            let before = kept.clone();
            for end in sentence_ends(text) {
                let lines = dffy_graph::wrap(&text[..end], self.width);
                if before.len() + lines.len() > most {
                    return kept;
                }
                kept.truncate(before.len());
                kept.extend(lines);
            }
        }
        kept
    }
}

/// Whether `words` to open have room in `width` columns, after a row that
/// goes to `end`.
fn tail_fits(end: usize, words: &str, width: usize) -> bool {
    end + INDENT + words.width() <= width
}

impl Block {
    /// Puts `words`, which open all that's said of the change, after the
    /// last row's own, or under it where `width` columns have no room.
    fn opens(&mut self, words: &str, width: usize) {
        let ends = |row: &Row| row.iter().map(|(x, piece)| x + piece.text.width()).max();
        let end = self.rows.last().and_then(ends).unwrap_or(0);
        let top = self.rows.len().saturating_sub(1);
        let last = self.rows.last_mut();
        let Some(last) = last.filter(|_| tail_fits(end, words, width)) else {
            let line = row(INDENT, vec![piece(words, Role::Hint)]);
            self.entry(Kind::What, (Spot::Words, Goes::Words), vec![line], width);
            return;
        };
        last.push((end + INDENT, piece(words, Role::Hint)));
        self.entries.push(Entry {
            section: Kind::What,
            spot: Spot::Words,
            goes: Goes::Words,
            rows: top..top + 1,
            columns: end..end + INDENT + words.width(),
            boxed: false,
        });
    }
}

/// Where each sentence of `text` ends.
fn sentence_ends(text: &str) -> impl Iterator<Item = usize> {
    let stops = text.match_indices(['.', '!', '?']).filter(|(at, stop)| {
        let after = &text[at + stop.len()..];
        let next = after.trim_start();
        next.len() < after.len() && !next.starts_with(char::is_lowercase)
    });
    let ends = stops.map(|(at, stop)| at + stop.len());
    ends.chain([text.len()])
}

/// The first of the commits of `subjects` that `rows` rows hold, and how
/// many more there are.
fn commits(subjects: &[String], rows: usize, width: usize) -> Block {
    let some = if subjects.len() > rows {
        rows.saturating_sub(1)
    } else {
        subjects.len()
    };
    let line = |subject: &String| row(0, vec![piece(fit_right(subject, width), Role::Plain)]);
    let mut out = Block::of(subjects.iter().take(some).map(line).collect());
    let words = match subjects.len() - some {
        0 => return out,
        left if some == 0 => format!("{} commits · enter lists them", thousands(left)),
        left => format!("{} more · enter lists them", thousands(left)),
    };
    let line = row(INDENT, vec![piece(words, Role::Hint)]);
    out.entry(Kind::What, (Spot::Words, Goes::Words), vec![line], width);
    out
}

fn asked_rows(asked: &Asked, width: usize) -> Vec<Row> {
    let label = "YOU ASKED";
    let (lines, more, first) = match asked {
        Asked::Nothing(why) => return vec![labeled(label, why, Role::Dim, width)],
        Asked::For { lines, more, first } => (lines, *more, *first),
    };
    let more = match more {
        0 => String::new(),
        n => format!("  and {} more", thousands(n)),
    };
    let room = width.saturating_sub(WORDS);
    let mut out: Vec<Row> = Vec::new();
    for (i, text) in lines.iter().enumerate() {
        let last = i + 1 == lines.len();
        let after = if last { more.as_str() } else { "" };
        let text = fit_right(text, room.saturating_sub(after.width()));
        let mut pieces = vec![piece(text, Role::Plain)];
        pieces.extend((!after.is_empty()).then(|| piece(after, Role::Dim)));
        let mut line = row(WORDS, pieces);
        if i == 0 {
            line.insert(0, (0, bold(label)));
        }
        out.push(line);
    }
    if first {
        let lines = dffy_graph::wrap(KEPT, room.max(1)).into_iter();
        out.extend(lines.map(|line| row(WORDS, vec![piece(line, Role::Dim)])));
    }
    out
}

/// What's said of the prompts the first time they show.
const KEPT: &str = "Kept only on this machine for 30 days. dffy asked rm --all deletes them, keep-prompts = false stops it";

/// Adds what `checks` say: on one row where they fit.
fn checks_rows(checks: &Checks, out: &mut Block, width: usize) {
    let label = "CHECKS";
    if checks.listed.is_empty() {
        out.rows
            .push(labeled(label, &checks.note, Role::Dim, width));
        return;
    }
    if let Some(root) = &checks.asking {
        let top = out.rows.len();
        let words = format!("enter runs these in {root}, esc doesn't:");
        // Whole, however little room there is: it's what the user agrees
        // to.
        let x = if width >= BESIDE {
            out.rows.push(labeled(label, &words, Role::Hint, width));
            WORDS + INDENT
        } else {
            out.rows.push(row(0, vec![bold(label)]));
            let lines = dffy_graph::wrap(&words, width).into_iter();
            let lines = lines.map(|line| row(0, vec![piece(line, Role::Hint)]));
            out.rows.extend(lines);
            INDENT
        };
        for check in &checks.listed {
            let room = width.saturating_sub(x).max(1);
            let lines = dffy_graph::wrap(&check.command, room).into_iter();
            out.rows.extend(lines.map(|line| row(x, vec![bold(line)])));
        }
        out.question = Some(top..out.rows.len());
        return;
    }
    let says = |check: &Check| {
        vec![
            piece(format!("{} ", check.sign), check.role),
            bold(check.name.as_str()),
            piece(format!(" {}", check.says), check.role),
        ]
    };
    let wide = |pieces: &[Piece]| pieces.iter().map(|piece| piece.text.width()).sum::<usize>();
    // Each with room left of it for the selection's mark.
    let start = WORDS - INDENT;
    let all: usize = (checks.listed.iter())
        .map(|check| INDENT + wide(&says(check)) + 1)
        .sum();
    let note = checks.note.width();
    if start + all + INDENT + note <= width {
        let top = out.rows.len();
        let mut line = vec![(0, bold(label))];
        let mut x = start;
        for check in &checks.listed {
            let pieces = says(check);
            let end = x + INDENT + wide(&pieces);
            line.extend(row(x + INDENT, pieces));
            out.entries.push(Entry {
                section: Kind::Checks,
                spot: Spot::Check(check.command.clone()),
                goes: Goes::Output(check.command.clone()),
                rows: top..top + 1,
                columns: x..end,
                boxed: false,
            });
            x = end + 1;
        }
        line.push((x + INDENT, piece(checks.note.as_str(), Role::Dim)));
        out.rows.push(line);
        return;
    }
    let names = checks.listed.iter().map(|check| check.name.width()).max();
    let names = names.unwrap_or(0).min(width / 4);
    for (i, check) in checks.listed.iter().enumerate() {
        let top = out.rows.len();
        let x = WORDS + 2;
        let after = x + names + 1;
        let mut room = width.saturating_sub(after);
        let mut line = Row::new();
        if i == 0 {
            line.push((0, bold(label)));
            // At the right of the first.
            if room > 2 * note {
                line.push((width - note, piece(checks.note.as_str(), Role::Dim)));
                room -= note + 2;
            }
        }
        line.extend([
            (WORDS, piece(check.sign, check.role)),
            (x, bold(fit_right(&check.name, names))),
            (after, piece(fit_right(&check.says, room), check.role)),
        ]);
        out.rows.push(line);
        out.entries.push(Entry {
            section: Kind::Checks,
            spot: Spot::Check(check.command.clone()),
            goes: Goes::Output(check.command.clone()),
            rows: top..top + 1,
            columns: start.min(width)..width,
            boxed: false,
        });
    }
}

/// `place` in one row or `two`: what it means beside its name, and why it's
/// one under that or after it.
fn place_rows(place: &Place, seen: bool, two: bool, (names, width): (usize, usize)) -> Vec<Row> {
    let x = INDENT + 2;
    let after = x + names + 2;
    let room = width.saturating_sub(after);
    let name = fit_left(&place.name, names);
    let (mark, name, plain) = if seen {
        (piece("✓", Role::Dim), piece(name, Role::Dim), Role::Dim)
    } else {
        (piece("○", Role::Hint), bold(name), Role::Plain)
    };
    let means = if two || place.means.is_empty() {
        place.means.clone()
    } else {
        format!("{} · {}", place.means, place.why)
    };
    let mut out = vec![vec![
        (INDENT, mark),
        (x, name),
        (after, piece(fit_right(&means, room), plain)),
    ]];
    if two {
        let why = fit_right(&place.why, width.saturating_sub(x));
        out.push(row(x, vec![piece(why, Role::Dim)]));
    }
    out
}
