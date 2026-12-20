//! The code a decision is about, for beside it: the lines that matter as the
//! viewer's diff draws them, with a few around them. A worker reads it
//! ([`Excerpt::read`]), and it's laid out for the width it's shown in.

use std::ops::Range;
use std::sync::Arc;

use dffy_core::annotation::{self, Anchor, Since};
use dffy_core::bstr::BString;
use dffy_core::diff::{Emphasis, Hunk, Line, LineKind, Options, Whitespace, pair};
use dffy_core::document::{self, File, Side, diff_line, file_header, hunk_header};
use dffy_core::git::{FileChange, FileDiff, Repo};
use dffy_core::highlight::{HunkSyntax, Registry};
use dffy_core::view::{self, Attributes, LineState};

use crate::columns::Columns as _;
use crate::render::{Canvas, Layout, escape};
use crate::review::model::snippet::numbered;
use crate::term::Grid;
use crate::theme::{Ink, Role, Theme};
use crate::tui::tree::{fit_left, fit_right};
use crate::tui::view::paint;

/// Lines shown on each side of those that matter.
const AROUND: usize = 3;

/// The most lines shown of a run of them: the file itself has the rest.
const MOST: usize = 80;

/// The most columns of a note, which is read and not looked over.
const MOST_NOTE: usize = 90;

/// What's said of a place whose lines changed since what's said of it came.
const SINCE: &str = "Its code changed since: this is what's there now.";

/// The columns left of the code, which has the mark of a line that matters.
pub(crate) const MARK: usize = 2;

/// Lines of a file that show what a decision is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The file's on that side.
    pub path: BString,
    pub side: Side,
    /// 0-based; `None` for what changes first in the file.
    pub lines: Option<Range<usize>>,
    /// What the code there does, escaped.
    pub note: Option<String>,
    /// What those lines said as they were read, to find them again in a file
    /// that changed since.
    pub was: Option<Anchor>,
    /// The lines were removed or can't be found, and these are where they
    /// were.
    pub gone: Option<Range<usize>>,
}

/// A place to read, with its file's change when the diff has it.
#[derive(Debug, Clone)]
pub(crate) struct Wanted {
    pub place: Place,
    pub change: Option<FileChange>,
}

/// Lines of a file, read and highlighted.
#[derive(Debug)]
pub(crate) struct Excerpt {
    /// Escaped.
    path: String,
    /// Those of the places that it's of.
    notes: Vec<String>,
    /// What's shown of it, or why nothing is.
    shown: Result<Shown, String>,
}

/// A place whose lines aren't in its file: its note, and what became of them.
type Gone = (Option<String>, String);

#[derive(Debug)]
struct Shown {
    diff: Arc<FileDiff>,
    hunk: Hunk,
    syntax: HunkSyntax,
    emphasis: Vec<Emphasis>,
    /// Which lines of the hunk matter.
    marked: Vec<bool>,
    /// The first of those, 1-based, and the side it's on.
    line: usize,
    side: Side,
    /// The definitions that's in, as the diff's title has those of its top
    /// line, escaped: empty in none, or where that isn't known.
    heading: String,
    /// How many more matter than are shown.
    left: usize,
    /// [`Place::note`] of those that start there.
    notes: Vec<String>,
}

impl Excerpt {
    /// What's at each of `wanted`, a file's lines together. A worker's to
    /// run.
    pub(crate) fn read(
        wanted: &[Wanted],
        repo: Option<&Repo>,
        (whitespace, highlight): (Whitespace, bool),
        grammars: &Registry,
    ) -> Vec<Self> {
        let mut files: Vec<(&Wanted, Vec<&Place>)> = Vec::new();
        for one in wanted {
            let path = |of: &Wanted| of.change.as_ref().map(|change| change.path.clone());
            let file = files.iter_mut().find(|(of, _)| {
                of.place.path == one.place.path || path(one).is_some() && path(of) == path(one)
            });
            match file {
                Some((_, places)) => places.push(&one.place),
                None => files.push((one, vec![&one.place])),
            }
        }
        (files.into_iter())
            .flat_map(|(one, places)| {
                let read = Shown::read(one.change.as_ref(), &places, repo, whitespace);
                let grammars = highlight.then_some(grammars);
                Self::all(&one.place.path, &places, read, grammars)
            })
            .collect()
    }

    /// What was `read` of the file at `path`, where `places` are, highlighted
    /// with `grammars`.
    fn all(
        path: &BString,
        places: &[&Place],
        read: Result<(Vec<Shown>, Vec<Gone>), String>,
        grammars: Option<&Registry>,
    ) -> Vec<Self> {
        let path = escape(path);
        let of = |(notes, shown)| Self {
            path: path.clone(),
            notes,
            shown,
        };
        match read {
            Ok((mut shown, gone)) => {
                if let Some(grammars) = grammars {
                    Shown::highlight(&mut shown, grammars);
                }
                let shown = shown.into_iter().map(|mut shown| {
                    let notes = std::mem::take(&mut shown.notes);
                    of((notes, Ok(shown)))
                });
                let gone = gone.into_iter().map(|(note, words)| {
                    let note = note.into_iter().collect();
                    of((note, Err(words)))
                });
                shown.chain(gone).collect()
            }
            Err(why) => {
                let notes = places.iter().filter_map(|of| of.note.clone());
                vec![of((notes.collect(), Err(why)))]
            }
        }
    }

    /// What's at `places` of `diff`, all of whose lines are in its hunk.
    #[cfg(test)]
    pub(crate) fn of(diff: FileDiff, places: &[Place]) -> Vec<Self> {
        let path = diff.change.path.clone();
        let whole = diff.hunks[0].clone();
        let places: Vec<&Place> = places.iter().collect();
        let shown = Shown::of(&Arc::new(diff), &whole, &places);
        Self::all(&path, &places, Ok(shown), Some(crate::grammars()))
    }
}

impl Shown {
    fn read(
        change: Option<&FileChange>,
        places: &[&Place],
        repo: Option<&Repo>,
        whitespace: Whitespace,
    ) -> Result<(Vec<Self>, Vec<Gone>), String> {
        let change = change.ok_or("it isn't in this diff")?;
        let repo = repo.ok_or("there's no repository to read it from")?;
        // Whole, as what matters may be lines that don't change.
        let options = Options {
            context: usize::MAX / 4,
            whitespace,
        };
        let mut diff = (repo.file_diff(change.clone(), &options)).map_err(|e| e.to_string())?;
        let hunks = std::mem::take(&mut diff.hunks);
        let Some(whole) = hunks.into_iter().next() else {
            return Err(document::note(&diff)
                .unwrap_or("none of its lines change")
                .to_owned());
        };
        Ok(Self::of(&Arc::new(diff), &whole, places))
    }

    /// The runs of `whole`, all the lines of `diff`, that `places` are, and
    /// those of them whose lines aren't there.
    fn of(diff: &Arc<FileDiff>, whole: &Hunk, places: &[&Place]) -> (Vec<Self>, Vec<Gone>) {
        let lines = &whole.lines;
        let mut matters = vec![false; lines.len()];
        // Where each note's place starts.
        let mut notes: Vec<(usize, &str)> = Vec::new();
        let mut gone = Vec::new();
        for place in places {
            let Some(range) = place.gone.as_ref().or(place.lines.as_ref()) else {
                let changed = lines.iter().position(|l| l.kind != LineKind::Context);
                let first = changed.unwrap_or(0);
                let run = lines[first..].iter();
                let run = run.take_while(|l| changed.is_none() || l.kind != LineKind::Context);
                let end = first + run.count();
                matters[first..end].fill(true);
                notes.extend(place.note.as_deref().map(|note| (first, note)));
                continue;
            };
            let text = match place.side {
                Side::Old => &diff.old,
                Side::New => &diff.new,
            };
            let mut since = false;
            let range = &match place.was.as_ref().map(|was| was.place(text, range.start)) {
                Some(annotation::Place::Same(now)) => now,
                Some(annotation::Place::Changed(now, Since::Edited)) => {
                    since = true;
                    now
                }
                Some(annotation::Place::Changed(_, Since::Removed)) => {
                    let words = format!("{} removed since then", numbered(range));
                    gone.push((place.note.clone(), words));
                    continue;
                }
                Some(annotation::Place::Lost) => {
                    let words = format!("{} not found any more", numbered(range));
                    gone.push((place.note.clone(), words));
                    continue;
                }
                None => {
                    let start = range.start.min(text.len().saturating_sub(1));
                    start..start + range.len()
                }
            };
            let within = |line: &Line| {
                range.contains(match place.side {
                    Side::Old => &line.old,
                    Side::New => &line.new,
                })
            };
            for (line, matters) in lines.iter().zip(&mut matters) {
                *matters |= within(line);
            }
            let at = lines.iter().position(within);
            notes.extend(at.filter(|_| since).map(|at| (at, SINCE)));
            notes.extend(at.zip(place.note.as_deref()));
        }
        let shown = runs(&matters)
            .into_iter()
            .map(|run| {
                let shown = run.start..run.end.min(run.start + MOST);
                let hunk = sliced(whole, shown.clone());
                let mut marked = matters[shown.clone()].to_vec();
                // What changes of them, where any does.
                let changes: Vec<bool> = (marked.iter().zip(&hunk.lines))
                    .map(|(matters, line)| *matters && line.kind != LineKind::Context)
                    .collect();
                if changes.contains(&true) {
                    marked = changes;
                }
                let first = marked.iter().position(|&m| m).unwrap_or(0);
                let first = &hunk.lines[first];
                let (side, line) = match (first.kind, &diff.change.new) {
                    (LineKind::Removed, _) | (_, None) => (Side::Old, first.old),
                    _ => (Side::New, first.new),
                };
                Self {
                    side,
                    line: line + 1,
                    left: matters[shown.end..run.end].iter().filter(|&&m| m).count(),
                    notes: (notes.iter())
                        .filter(|(at, _)| run.contains(at))
                        .map(|(_, note)| (*note).to_owned())
                        .collect(),
                    heading: String::new(),
                    emphasis: Vec::new(),
                    syntax: HunkSyntax::default(),
                    diff: Arc::clone(diff),
                    marked,
                    hunk,
                }
            })
            .map(Self::paired);
        (shown.collect(), gone)
    }

    fn paired(mut self) -> Self {
        self.emphasis = pair(&self.diff.old, &self.diff.new, &mut self.hunk);
        self
    }

    /// Highlights `all`, which are of one file, and finds the definitions
    /// they're in.
    fn highlight(all: &mut [Self], grammars: &Registry) {
        let Some(first) = all.first() else { return };
        let diff = Arc::clone(&first.diff);
        let syntax = File::prepare(grammars, None).syntax(&diff, false);
        if syntax.is_empty() {
            return;
        }
        syntax.find_scopes(&diff.old, &diff.new);
        let scopes = syntax.scopes().unwrap_or_default();
        for shown in all {
            let around = scopes[shown.side.index()].map(|of| of.at(shown.line - 1));
            shown.heading = escape(around.unwrap_or_default().join(" › ").as_bytes());
            shown.syntax = syntax.hunk(&diff.old, &diff.new, &shown.hunk);
            shown.emphasis = shown.syntax.emphasis(&diff.old, &diff.new, &shown.hunk);
        }
    }
}

/// The runs of lines to show for those that `matter`, with the ones around
/// them.
fn runs(matter: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, _) in matter.iter().enumerate().filter(|(_, m)| **m) {
        let run = i.saturating_sub(AROUND)..(i + 1 + AROUND).min(matter.len());
        match out.last_mut() {
            Some(last) if run.start <= last.end + 1 => last.end = run.end,
            _ => out.push(run),
        }
    }
    out
}

/// The `lines` of `whole` as a hunk.
fn sliced(whole: &Hunk, lines: Range<usize>) -> Hunk {
    let lines = whole.lines[lines].to_vec();
    let count = |other: LineKind| lines.iter().filter(|line| line.kind != other).count();
    Hunk {
        old_start: lines.first().map_or(0, |line| line.old),
        old_len: count(LineKind::Added),
        new_start: lines.first().map_or(0, |line| line.new),
        new_len: count(LineKind::Removed),
        lines,
    }
}

/// A decision's code, laid out for the width it's shown in.
#[derive(Debug, Default)]
pub(crate) struct Proof {
    excerpts: Vec<Excerpt>,
    /// As it was laid out, and which excerpt was open then.
    laid: Option<(Layout, Option<usize>, Laid)>,
}

#[derive(Debug, Default)]
struct Laid {
    canvas: Canvas,
    /// Which of its rows are of a line that matters.
    marked: Vec<bool>,
    /// The rows that say where what follows is and what it does.
    heads: Vec<Range<usize>>,
    /// Of each row, the line of its file it's of, by path, side and number
    /// from 1.
    lines: Vec<Option<(String, Side, usize)>>,
    /// Where each excerpt not laid out is.
    folded: Vec<String>,
}

impl Proof {
    pub(crate) fn new(excerpts: Vec<Excerpt>) -> Self {
        Self {
            excerpts,
            laid: None,
        }
    }

    /// How many places of code it has, each of which [`Proof::lay`] can
    /// have open.
    pub(crate) fn excerpts(&self) -> usize {
        self.excerpts.len()
    }

    /// Where each excerpt but the one open is, `path:line`, escaped, as
    /// [`Proof::lay`] laid it out last.
    pub(crate) fn folded(&self) -> &[String] {
        self.laid.as_ref().map_or(&[], |(.., laid)| &laid.folded)
    }

    /// Lays it out in `width` columns as `layout` has the viewer's diff:
    /// only the excerpt `open`, or with `None` all of them. Returns how
    /// many rows it is.
    pub(crate) fn lay(&mut self, layout: &Layout, width: usize, open: Option<usize>) -> usize {
        // One column of code: what matters is read down, and the pane is
        // narrower than the screen the diff's arrangement was chosen for.
        let layout = Layout {
            split: false,
            width: Some(width.saturating_sub(MARK).max(1)),
            wrap: true,
            words: true,
            scroll: 0,
            one_sided: None,
            ..*layout
        };
        let open = open.filter(|_| self.excerpts.len() > 1);
        if (self.laid.as_ref()).is_none_or(|(of, was, _)| (*of, *was) != (layout, open)) {
            let mut laid = Laid::default();
            let (shown, folded): (Vec<_>, Vec<_>) = (self.excerpts.iter().enumerate())
                .partition(|(i, _)| open.is_none_or(|open| open == *i));
            laid.folded = folded
                .into_iter()
                .map(|(_, excerpt)| excerpt.place())
                .collect();
            for (i, (_, excerpt)) in shown.into_iter().enumerate() {
                if i > 0 {
                    laid.canvas.end_line();
                }
                excerpt.lay(&layout, &mut laid, open.map(|_| "▾ "));
                laid.marked.resize(laid.canvas.len(), false);
                laid.lines.resize(laid.canvas.len(), None);
            }
            self.laid = Some((layout, open, laid));
        }
        self.laid.as_ref().map_or(0, |(.., laid)| laid.canvas.len())
    }

    /// The row to start at for the first lines that matter to show in
    /// `height` rows.
    pub(crate) fn start(&self, height: usize) -> usize {
        let marked = self.laid.iter().flat_map(|(.., laid)| &laid.marked);
        let before = marked.clone().take_while(|marked| !**marked).count();
        let first = marked.skip(before).take_while(|marked| **marked).count();
        (before + first)
            .saturating_sub(height)
            .min(before.saturating_sub(self.head()))
    }

    /// How many rows say where the first place laid out is, and what its
    /// code does.
    pub(crate) fn head(&self) -> usize {
        let laid = self.laid.as_ref();
        laid.and_then(|(.., laid)| laid.heads.first())
            .map_or(0, ExactSizeIterator::len)
    }

    /// The rows there are from `top` on: those of the head of what's there
    /// always, so that `top` counts the ones after them.
    fn rows(laid: &Laid, top: usize) -> impl Iterator<Item = usize> {
        let first = laid.heads.first().map_or(0, ExactSizeIterator::len);
        let top = top + first.saturating_sub(1);
        let head = laid.heads.iter().rev().find(|head| head.start <= top);
        let head = head.cloned().unwrap_or(0..0);
        (0..laid.canvas.len()).filter(move |row| head.contains(row) || *row > top)
    }

    /// Where excerpt `at` is: its file's path on its side, the side and the
    /// first line of it that matters, from 1.
    pub(crate) fn start_of(&self, at: usize) -> Option<(String, Side, usize)> {
        let shown = self.excerpts.get(at)?.shown.as_ref().ok()?;
        let change = &shown.diff.change;
        let path = match shown.side {
            Side::Old => change.old_path(),
            Side::New => change.path.as_ref(),
        };
        Some((path.to_string(), shown.side, shown.line))
    }

    /// The line of its file that the `nth` row [`Proof::draw`] draws from
    /// `top` is of: its path, side and number from 1. `None` for a row
    /// that says where the code is.
    pub(crate) fn line_at(&self, top: usize, nth: usize) -> Option<(&str, Side, usize)> {
        let (.., laid) = self.laid.as_ref()?;
        let row = Self::rows(laid, top).nth(nth)?;
        let (path, side, line) = laid.lines.get(row)?.as_ref()?;
        Some((path, *side, *line))
    }

    /// Draws the rows from `top` on of what [`Proof::lay`] laid out, in
    /// `height` rows from column `x` of row `y`, up to column `end`. The
    /// first of them says where the others are.
    pub(crate) fn draw(
        &self,
        grid: &mut Grid,
        (x, y, end): (usize, usize, usize),
        (top, height): (usize, usize),
        theme: &Theme,
    ) {
        let Some((.., laid)) = &self.laid else { return };
        let drawn: Vec<usize> = Self::rows(laid, top).take(height).collect();
        let rows = laid.canvas.rows().enumerate();
        let rows = rows.filter(|(i, _)| drawn.binary_search(i).is_ok());
        for (at, (i, row)) in rows.enumerate() {
            let line = y + at;
            if laid.marked[i] {
                grid.put_str(x, line, end, "▌", theme.style(Role::Hint));
            }
            let after = paint(grid, x + MARK, line, end, row, theme, Attributes::NONE);
            if let Some(fill) = laid.canvas.fill(i) {
                grid.fill(after, line, end, theme.ink_style(fill));
            }
        }
    }
}

impl Excerpt {
    /// `path:line`, escaped, or the path where it couldn't be read.
    fn place(&self) -> String {
        match &self.shown {
            Ok(shown) => format!("{}:{}", self.path, shown.line),
            Err(_) => self.path.clone(),
        }
    }

    /// What its code does, in lines of `width` columns under its path.
    fn lay_notes(&self, c: &mut Canvas, width: usize, sign: &str) {
        let at = " ".repeat(sign.width());
        let room = width.saturating_sub(sign.width()).clamp(1, MOST_NOTE);
        for note in &self.notes {
            for line in dffy_graph::wrap(note, room) {
                c.line(Role::Plain, &format!("{at}{line}"));
            }
        }
    }

    /// Lays it out: after `sign`, where it has one, its path and line, what
    /// its code does, and that code.
    fn lay(&self, layout: &Layout, out: &mut Laid, sign: Option<&str>) {
        let c = &mut out.canvas;
        let head = c.len();
        let width = layout.width.unwrap_or(80);
        let all = width;
        let name = Ink {
            attributes: Attributes::BOLD,
            ..Role::FileHeader.into()
        };
        let sign = sign.unwrap_or_default();
        c.push(Role::Hint, sign);
        let width = width.saturating_sub(sign.width());
        let shown = match &self.shown {
            Ok(shown) => shown,
            Err(why) => {
                c.push_ink(name, &fit_left(&self.path, width));
                c.end_line();
                self.lay_notes(c, all, sign);
                out.heads.push(head..c.len());
                c.line(Role::Dim, &fit_right(&escape(why.as_bytes()), width));
                return;
            }
        };
        let line = format!(":{}", shown.line);
        let path = fit_left(&self.path, width.saturating_sub(line.width()));
        let used = path.width() + line.width();
        c.push_ink(name, &path);
        c.push(Role::FileHeader, &line);
        if !shown.heading.is_empty() && width > used + 8 {
            let heading = fit_left(&shown.heading, width - used - 2);
            c.push(Role::Dim, &format!("  {heading}"));
        }
        c.end_line();
        self.lay_notes(c, all, sign);
        out.heads.push(head..c.len());
        let status = file_header(&shown.diff.change, None).status;
        let lines = shown.diff.old.len().max(shown.diff.new.len());
        let layout = layout.for_file(status, lines);
        let header = hunk_header(&shown.hunk, b"");
        for (i, matters) in shown.marked.iter().enumerate() {
            let row = |i: usize| {
                let line = &shown.hunk.lines[i];
                let (state, emphasis) = (LineState::of(line), &shown.emphasis[i]);
                diff_line(&shown.diff, line, state, emphasis, Some(&shown.syntax))
            };
            out.marked.resize(out.canvas.len(), false);
            out.lines.resize(out.canvas.len(), None);
            layout.hunk_row(&header, view::Row::Line(i), row, &mut out.canvas);
            out.marked.resize(out.canvas.len(), *matters);
            let line = &shown.hunk.lines[i];
            let change = &shown.diff.change;
            let at = match (line.kind, &change.new) {
                (LineKind::Removed, _) | (_, None) => (change.old_path(), Side::Old, line.old),
                _ => (change.path.as_ref(), Side::New, line.new),
            };
            let at = (at.0.to_string(), at.1, at.2 + 1);
            out.lines.resize(out.canvas.len(), Some(at));
        }
        if shown.left > 0 {
            let words = format!("… {} more lines", shown.left);
            out.canvas.line(Role::Dim, &words);
        }
    }
}
