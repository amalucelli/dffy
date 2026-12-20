//! Showing part of a diff: the lines a host chooses, the order it gives
//! them, and the folds the other changed lines make (see [`Place`] for what
//! folds). Nothing here knows why lines are chosen.
//!
//! A file's folds are worked out from its hunks when its rows are first
//! asked for with lines chosen, and again only once the choice, the diff
//! shown or what's revealed of its gaps changes. Rows, positions, search and
//! blocks all go by that one list.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::blocks::At;
use super::entries::next_version;
use super::{
    Arrange, Counts, File, Gap, HunkView, Partly, Pos, Reading, Segment, Shape, Side, line_on,
};
use crate::diff::{Hunk, Line, LineKind, Text, emphasize_lines};
use crate::git::{FileDiff, Picked};
use crate::view::{Kind, LineState, Row, line_bytes};

/// Lines of a file, by side, as the line diff numbers them (0-based). Only
/// the changed ones count; unchanged lines among them do no harm.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    /// Per side: in order, none empty or touching another.
    sides: [Vec<Range<usize>>; 2],
}

impl Lines {
    /// The lines in `old` of the old side and in `new` of the new one, each
    /// in any order.
    #[must_use]
    pub fn new(
        old: impl IntoIterator<Item = Range<usize>>,
        new: impl IntoIterator<Item = Range<usize>>,
    ) -> Self {
        Self {
            sides: [old.into_iter().collect(), new.into_iter().collect()].map(joined),
        }
    }

    /// The changed lines of `diff` in `n` sets, `of` giving the index of the
    /// set each is in, if any. A line edited into another takes it along:
    /// both versions are in the set of either, so acting on one set never
    /// leaves half an edit.
    ///
    /// # Panics
    ///
    /// When `of` gives an index past the last set.
    #[must_use]
    pub fn split(diff: &FileDiff, n: usize, of: impl Fn(&Line) -> Option<usize>) -> Vec<Self> {
        let mut sets = vec![[Vec::new(), Vec::new()]; n];
        for hunk in &diff.hunks {
            for block in blocks(hunk) {
                let (old, new) =
                    block.split_at(block.partition_point(|l| l.kind == LineKind::Removed));
                let mut put = |set: Option<usize>, side: Side, line: &Line| {
                    if let Some(set) = set {
                        let at = line_on(line, side);
                        sets[set][side.index()].push(at..at + 1);
                    }
                };
                for (side, lines) in [(Side::Old, old), (Side::New, new)] {
                    for line in lines {
                        put(of(line), side, line);
                    }
                }
                if old.iter().chain(new).map(&of).is_sorted_by(|a, b| a == b) {
                    continue;
                }
                let text = |line: &Line| line_bytes(&diff.old, &diff.new, line);
                let [a, b] = [old, new].map(|lines| lines.iter().map(text).collect::<Vec<_>>());
                emphasize_lines(&a, &b, |i, j, _, _| {
                    put(of(&new[j]), Side::Old, &old[i]);
                    put(of(&old[i]), Side::New, &new[j]);
                });
            }
        }
        (sets.into_iter())
            .map(|[old, new]| Self::new(old, new))
            .collect()
    }

    /// Where these lines of `before` are in `now`, a later diff of the same
    /// file, until what they were chosen by says so of it: those above all
    /// that changed between the two and those below it are the same lines,
    /// and any among what changed are all that's there now.
    #[must_use]
    pub fn follow(&self, before: &FileDiff, now: &FileDiff) -> Self {
        self.carried(before, now, true)
    }

    /// [`Lines::follow`], with those `among` what changed or without them.
    fn carried(&self, before: &FileDiff, now: &FileDiff, among: bool) -> Self {
        let on = |side: Side, was: &Text, is: &Text| {
            let (n, m) = (was.len(), is.len());
            let least = n.min(m);
            let top = (0..least).take_while(|&i| was.line(i) == is.line(i));
            let top = top.count();
            let bottom = (1..=least - top).take_while(|&i| was.line(n - i) == is.line(m - i));
            let bottom = bottom.count();
            let moved = |line: usize| line.max(n - bottom) + m - n;
            let mut lines = Vec::new();
            for of in self.on(side) {
                lines.push(of.start..of.end.min(top));
                if among && of.start < n - bottom && top < of.end {
                    lines.push(top..m - bottom);
                }
                lines.push(moved(of.start)..moved(of.end));
            }
            lines
        };
        Self::new(
            on(Side::Old, &before.old, &now.old),
            on(Side::New, &before.new, &now.new),
        )
    }

    /// Those that aren't among `others`.
    #[must_use]
    pub fn without(&self, others: &Self) -> Self {
        let on = |side: Side| {
            let mut left = Vec::new();
            for of in self.on(side) {
                let mut from = of.start;
                let gone = others.on(side);
                let gone = &gone[gone.partition_point(|r| r.end <= of.start)..];
                for r in gone.iter().take_while(|r| r.start < of.end) {
                    left.push(from..r.start.max(from));
                    from = r.end;
                }
                left.push(from..of.end.max(from));
            }
            left
        };
        Self::new(on(Side::Old), on(Side::New))
    }

    /// These and `others`.
    #[must_use]
    pub fn and(&self, others: &Self) -> Self {
        let on = |side: Side| {
            let both = self.on(side).iter().chain(others.on(side));
            both.cloned().collect::<Vec<_>>()
        };
        Self::new(on(Side::Old), on(Side::New))
    }

    /// How many there are, on both sides.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sides
            .iter()
            .flatten()
            .map(ExactSizeIterator::len)
            .sum()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sides.iter().all(Vec::is_empty)
    }

    /// Whether line `line` of `side` is among them.
    #[must_use]
    pub fn contains(&self, side: Side, line: usize) -> bool {
        self.overlaps(side, &(line..line + 1))
    }

    /// The first of them on `side`.
    #[must_use]
    pub fn first(&self, side: Side) -> Option<usize> {
        self.on(side).first().map(|lines| lines.start)
    }

    /// Those on `side`, in order, none of the runs touching another.
    #[must_use]
    pub fn ranges(&self, side: Side) -> &[Range<usize>] {
        self.on(side)
    }

    pub(super) fn overlaps(&self, side: Side, lines: &Range<usize>) -> bool {
        let on = self.on(side);
        (on.get(on.partition_point(|r| r.end <= lines.start))).is_some_and(|r| r.start < lines.end)
    }

    pub(super) fn on(&self, side: Side) -> &[Range<usize>] {
        &self.sides[side.index()]
    }

    /// Whether any of them is in `hunk`.
    fn reach(&self, hunk: &Hunk) -> bool {
        [Side::Old, Side::New]
            .into_iter()
            .any(|side| self.overlaps(side, &hunk_lines(hunk, side)))
    }
}

/// The changed lines of `hunk`, in runs of those removed and then those put
/// in their place, if any.
fn blocks(hunk: &Hunk) -> impl Iterator<Item = &[Line]> {
    let blocks = hunk
        .lines
        .chunk_by(|a, b| (a.kind, b.kind) != (LineKind::Added, LineKind::Removed));
    blocks
        .flat_map(|block| block.split(|line| line.kind == LineKind::Context))
        .filter(|block| !block.is_empty())
}

/// The side that the changed line `line` is on.
fn changed_side(line: &Line) -> Side {
    match line.kind {
        LineKind::Removed => Side::Old,
        _ => Side::New,
    }
}

/// `ranges` in order, joined where they overlap or touch.
fn joined(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_unstable_by_key(|r| r.start);
    ranges.dedup_by(|next, last| {
        let joins = next.start <= last.end;
        if joins {
            last.end = last.end.max(next.end);
        }
        joins
    });
    ranges
}

/// The lines of `side` that `hunk` covers.
pub(super) fn hunk_lines(hunk: &Hunk, side: Side) -> Range<usize> {
    match side {
        Side::Old => hunk.old_start..hunk.old_start + hunk.old_len,
        Side::New => hunk.new_start..hunk.new_start + hunk.new_len,
    }
}

/// Which changed lines a file shows: those chosen that aren't set aside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shows {
    /// Those chosen; `None` for all of them.
    pub lines: Option<Lines>,
    /// Those that fold all the same, in kinds that the host tells apart: a
    /// line is of the first kind that has it.
    pub aside: Arc<[Lines]>,
}

impl Shows {
    fn is_all(&self) -> bool {
        self.lines.is_none() && self.aside.is_empty()
    }

    /// What line `line` of `side` folds as, by [`crate::view::Row::Fold`]'s
    /// kind; `None` when it shows.
    fn kind(&self, side: Side, line: usize) -> Option<u8> {
        if (self.lines.as_ref()).is_some_and(|lines| !lines.contains(side, line)) {
            return Some(0);
        }
        let kind = (self.aside.iter()).position(|lines| lines.contains(side, line))?;
        u8::try_from(kind + 1).ok()
    }
}

/// Changes of one file to go through together: some of its lines, or all of
/// them. A host shows an ordered list of places alone with
/// [`super::Document::set_places`], and has lines fold, in a place or with
/// none, with [`super::Document::set_aside`].
///
/// The changed lines in no place fold, and those set aside. A fold is a run
/// of them of one kind, and the unchanged lines they have among them. It's
/// one row, a [`crate::view::Row::Fold`] that counts its changed lines, in
/// both arrangements. It goes on over gaps and later hunks, so a file with
/// nothing that shows is one fold of each kind; parts it holds whole have no
/// rows, but for the one it starts in.
///
/// - A run of one changed line, or of blank ones only, shows when each hunk
///   it's in has a line that does beside it: a fold would take as much room.
/// - A hunk's unchanged lines show beside a changed line that does, and fold
///   with the fold they're beside otherwise.
/// - A gap folds between two folded lines while none of its lines is
///   revealed, and shows as without folds otherwise.
/// - Each line is chosen by itself, not its pair. One whose pair folds keeps
///   its state, and in split view has an empty half; the pair counts in its
///   fold.
/// - A block on a folded line hangs under its fold's row.
/// - A file read on one side alone, a rendered view and a conflicted file
///   show whole, with no folds: the lines are the line diff's, and no
///   conflict is folded away. Places still lead through them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The entry.
    pub file: usize,
    /// The lines; `None` for the whole file.
    pub lines: Option<Lines>,
}

/// A run of lines on both sides, as ranges of the old one and the new.
pub(super) type Span = [Range<usize>; 2];

fn overlap(a: &Span, b: &Span) -> bool {
    a.iter()
        .zip(b)
        .any(|(a, b)| a.start < b.end && b.start < a.end)
}

/// A file's hunks opened in place while a side is read alone (see
/// [`super::Document::set_opened`]).
pub(super) struct Opened {
    /// The entry.
    pub file: usize,
    /// In order.
    pub hunks: Vec<usize>,
    /// The gaps around the hunks they were opened among. Kept here, as the
    /// diff may be evicted before the one a reload brings: the numbers in
    /// `hunks` are that one's only when its gaps are the same.
    pub gaps: Box<[Gap]>,
}

/// The lines chosen in one file.
pub(super) struct Chosen {
    /// The entry.
    file: usize,
    choice: Shows,
    /// The runs opened in place: a fold with a line of one is open.
    opened: Vec<Span>,
    /// The gaps of the diff they were opened in, as [`Opened::gaps`].
    gaps: Box<[Gap]>,
    /// New whenever folds made before may no longer hold.
    generation: u64,
}

impl Chosen {
    fn new(file: usize, choice: Shows) -> Self {
        Self {
            file,
            choice,
            opened: Vec::new(),
            gaps: Box::default(),
            generation: next_version(),
        }
    }

    /// None of the lines of a file in no place.
    fn none(file: usize) -> Self {
        let choice = Shows {
            lines: Some(Lines::default()),
            ..Shows::default()
        };
        Self::new(file, choice)
    }

    pub(super) fn shows(&self) -> &Shows {
        &self.choice
    }

    /// Whether the fold that line `line` of `side` was in was opened.
    pub(super) fn opens(&self, side: Side, line: usize) -> bool {
        (self.opened.iter()).any(|span| span[side.index()].contains(&line))
    }

    fn open(&mut self, gaps: &[Gap], span: Span) {
        self.opened.push(span);
        self.gaps = gaps.into();
        self.generation = next_version();
    }

    /// Folds the lines of `span` again, leaving open what else was opened
    /// with them.
    fn close(&mut self, span: &Span) {
        let [old, new] = span;
        self.opened = std::mem::take(&mut self.opened)
            .into_iter()
            .flat_map(|o| {
                if !overlap(&o, span) {
                    return [Some(o), None];
                }
                let above = [
                    o[0].start..old.start.min(o[0].end),
                    o[1].start..new.start.min(o[1].end),
                ];
                let below = [
                    old.end.max(o[0].start)..o[0].end,
                    new.end.max(o[1].start)..o[1].end,
                ];
                [above, below].map(|s| s.iter().any(|r| !r.is_empty()).then_some(s))
            })
            .flatten()
            .collect();
        self.generation = next_version();
    }
}

/// The places as given, and by file.
pub(super) struct Listed {
    pub places: Vec<Place>,
    /// Indices into `places`, by file, then in order.
    by_file: Vec<usize>,
}

impl Listed {
    fn new(places: Vec<Place>) -> Self {
        let mut by_file: Vec<usize> = (0..places.len()).collect();
        by_file.sort_by_key(|&i| places[i].file);
        Self { places, by_file }
    }

    /// The places in entry `file`, in order.
    pub(super) fn of(&self, file: usize) -> &[usize] {
        let at = |i: &usize| self.places[*i].file;
        let from = self.by_file.partition_point(|i| at(i) < file);
        let to = self.by_file.partition_point(|i| at(i) <= file);
        &self.by_file[from..to]
    }
}

/// The ordered places shown (see [`super::Document::set_places`]).
pub(super) struct Places {
    /// Shared, for a walk of it while the document changes.
    pub listed: Arc<Listed>,
    /// The place last gone to.
    pub at: Option<usize>,
    /// The row it was gone to at: while changes count from there, the view is
    /// on that place, whatever others have the row.
    pub went: Option<Pos>,
    /// The lines chosen in each file with a place, by file, and in the
    /// others a fold was opened in.
    files: Vec<Chosen>,
    /// Any other file: none of its lines.
    rest: Chosen,
    /// The lines that were on screen, by file (see
    /// [`super::Document::saw`]).
    seen: Vec<(usize, Lines)>,
    /// The file being entered shows from the first of its place's lines that
    /// weren't.
    pub afresh: bool,
}

impl Places {
    /// `places`, with the lines that `apart` sets aside in their files.
    fn new(places: Vec<Place>, apart: &[Chosen]) -> Self {
        let listed = Listed::new(places);
        let files = (listed.by_file)
            .chunk_by(|&a, &b| listed.places[a].file == listed.places[b].file)
            .map(|of| {
                let mut sides = [Vec::new(), Vec::new()];
                let mut whole = false;
                for &i in of {
                    match &listed.places[i].lines {
                        Some(lines) => {
                            for (all, side) in sides.iter_mut().zip(&lines.sides) {
                                all.extend(side.iter().cloned());
                            }
                        }
                        None => whole = true,
                    }
                }
                let [old, new] = sides;
                let file = listed.places[of[0]].file;
                let aside = search(apart, file).map(|i| Arc::clone(&apart[i].choice.aside));
                let choice = Shows {
                    lines: (!whole).then(|| Lines::new(old, new)),
                    aside: aside.unwrap_or_default(),
                };
                Chosen::new(file, choice)
            })
            .collect();
        Self {
            listed: Arc::new(listed),
            at: None,
            went: None,
            files,
            rest: Chosen::none(usize::MAX),
            seen: Vec::new(),
            afresh: false,
        }
    }

    /// The lines of `file` that were on screen.
    pub(super) fn seen(&self, file: usize) -> Option<&Lines> {
        let mut seen = self.seen.iter();
        seen.find(|(of, _)| *of == file).map(|(_, lines)| lines)
    }

    pub(super) fn saw(&mut self, file: usize, lines: &Lines) {
        match self.seen.iter_mut().find(|(of, _)| *of == file) {
            Some((_, seen)) => *seen = seen.and(lines),
            None => self.seen.push((file, lines.clone())),
        }
    }

    pub(super) fn forget_seen(&mut self) {
        self.seen.clear();
    }

    /// What was on screen of `file`, whose diff was `before`, is what's left
    /// of it in `now`: what changed wasn't.
    pub(super) fn reloaded(&mut self, file: usize, before: &FileDiff, now: &FileDiff) {
        if let Some((_, seen)) = self.seen.iter_mut().find(|(of, _)| *of == file) {
            *seen = seen.carried(before, now, false);
        }
    }

    /// Keeps what of `before`, the places shown until now, still holds: the
    /// folds opened where the same lines are chosen, the place gone to and
    /// what was on screen.
    fn follow(&mut self, before: Self) {
        self.seen = before.seen;
        let mut same = Vec::new();
        for chosen in before.files {
            let file = chosen.file;
            match search(&self.files, file) {
                Ok(i) if self.files[i].choice == chosen.choice => self.files[i] = chosen,
                Err(i) if chosen.choice == self.rest.choice => self.files.insert(i, chosen),
                Ok(_) | Err(_) => continue,
            }
            same.push(file);
        }
        self.rest = before.rest;
        if let Some(at) = before.at {
            let was = &before.listed.places[at];
            let mut of = self.listed.of(was.file).iter().copied();
            self.at = of.find(|&i| self.listed.places[i] == *was);
            let kept = self.at.is_some() && same.binary_search(&was.file).is_ok();
            self.went = before.went.filter(|_| kept);
        }
    }

    /// The place a move to `file` goes to: the one last gone to when it's
    /// there, else the next after it there, else the first.
    pub(super) fn enter(&self, file: usize) -> Option<usize> {
        let of = self.listed.of(file);
        let from = self.at.unwrap_or(0);
        (of.iter().copied().find(|&i| i >= from)).or_else(|| of.first().copied())
    }
}

/// What few files of a document have, apart from its entries, which every
/// pass over the list goes through.
#[derive(Default)]
pub(super) struct Folding {
    /// Hunks opened in place while a side is read alone.
    pub opened: Vec<Opened>,
    pub places: Option<Places>,
    /// The files with lines set aside, by file, and how they show without
    /// places.
    apart: Vec<Chosen>,
}

fn search(of: &[Chosen], file: usize) -> Result<usize, usize> {
    of.binary_search_by_key(&file, |c| c.file)
}

impl Folding {
    fn is_empty(&self) -> bool {
        self.opened.is_empty() && !self.chooses()
    }

    /// Whether lines are chosen in any file.
    pub(super) fn chooses(&self) -> bool {
        self.places.is_some() || !self.apart.is_empty()
    }

    /// The hunks of entry `file` opened in place.
    pub(super) fn opened_in(&self, file: usize) -> &[usize] {
        (self.opened.iter())
            .find(|o| o.file == file)
            .map_or(&[], |o| &o.hunks)
    }

    /// The lines chosen in `file`; `None` when it shows whole.
    #[inline(never)]
    pub(super) fn chosen(&self, file: usize) -> Option<&Chosen> {
        let (of, rest) = match &self.places {
            Some(places) => (&places.files, Some(&places.rest)),
            None => (&self.apart, None),
        };
        let chosen = search(of, file).ok().map(|i| &of[i]).or(rest)?;
        (!chosen.choice.is_all()).then_some(chosen)
    }

    fn chosen_mut(&mut self, file: usize) -> Option<&mut Chosen> {
        let Some(places) = &mut self.places else {
            let i = search(&self.apart, file).ok()?;
            return Some(&mut self.apart[i]);
        };
        let of = &mut places.files;
        let i = search(of, file).unwrap_or_else(|i| {
            of.insert(i, Chosen::none(file));
            i
        });
        Some(&mut of[i])
    }

    /// Shows `places` in order, in place of any before, or with none of them
    /// every file whole but for what's set aside.
    pub(super) fn set_places(&mut self, places: Vec<Place>) {
        let before = self.places.take();
        self.places = (!places.is_empty()).then(|| Places::new(places, &self.apart));
        if let (Some(places), Some(before)) = (&mut self.places, before) {
            places.follow(before);
        }
    }

    /// The lines of `file` set aside.
    pub(super) fn aside(&self, file: usize) -> &[Lines] {
        let at = search(&self.apart, file);
        at.map_or(&[], |i| &self.apart[i].choice.aside)
    }

    /// Sets `aside` lines of `file`, or with none of them has them all show.
    pub(super) fn set_aside(&mut self, file: usize, aside: &Arc<[Lines]>) {
        if let Some(places) = &mut self.places
            && let Ok(i) = search(&places.files, file)
        {
            let choice = Shows {
                lines: places.files[i].choice.lines.clone(),
                aside: Arc::clone(aside),
            };
            places.files[i] = Chosen::new(file, choice);
        }
        let choice = Shows {
            lines: None,
            aside: Arc::clone(aside),
        };
        match search(&self.apart, file) {
            Ok(i) if aside.is_empty() => drop(self.apart.remove(i)),
            Ok(i) => self.apart[i] = Chosen::new(file, choice),
            Err(_) if aside.is_empty() => {}
            Err(i) => self.apart.insert(i, Chosen::new(file, choice)),
        }
    }

    /// Opens the folds of `file` with a line of `span`, or with `open` false
    /// folds its lines again. `gaps` are its diff's.
    pub(super) fn set_open(&mut self, file: usize, gaps: &[Gap], span: Span, open: bool) {
        if let Some(chosen) = self.chosen_mut(file) {
            if open {
                chosen.open(gaps, span);
            } else {
                chosen.close(&span);
            }
        }
    }

    /// Has `file`'s folds made again, as once other lines of its gaps show.
    pub(super) fn refold(&mut self, file: usize) {
        if let Some(places) = &mut self.places {
            match search(&places.files, file) {
                Ok(i) => places.files[i].generation = next_version(),
                Err(_) => places.rest.generation = next_version(),
            }
        }
        if let Ok(i) = search(&self.apart, file) {
            self.apart[i].generation = next_version();
        }
    }

    /// Folds again what was opened in `file`, whose diff now has `gaps`
    /// (`None` without one), unless they're those it was opened among.
    pub(super) fn loaded(&mut self, file: usize, gaps: Option<&[Gap]>) {
        let places = self.places.as_mut().map(|p| &mut p.files);
        for of in places.into_iter().chain([&mut self.apart]) {
            if let Ok(i) = search(of, file)
                && gaps != Some(&*of[i].gaps)
            {
                of[i].opened.clear();
            }
        }
    }

    /// The entries it names.
    fn files(&self) -> impl Iterator<Item = usize> + '_ {
        let places = self.places.iter().flat_map(|p| &p.files);
        let opened = self.opened.iter().map(|o| o.file);
        let seen = self.places.iter().flat_map(|p| &p.seen);
        (opened.chain(places.chain(&self.apart).map(|c| c.file))).chain(seen.map(|(file, _)| *file))
    }

    /// Moves all it has of each entry to the one `to` gives, letting go of
    /// those it gives none for: the list moved.
    pub(super) fn remap(&mut self, to: impl Fn(usize) -> Option<usize>) {
        if self.is_empty() {
            return;
        }
        let moved = |of: &mut Vec<Chosen>| {
            *of = (std::mem::take(of).into_iter())
                .filter_map(|c| {
                    Some(Chosen {
                        file: to(c.file)?,
                        ..c
                    })
                })
                .collect();
            of.sort_unstable_by_key(|c| c.file);
        };
        self.opened = (std::mem::take(&mut self.opened).into_iter())
            .filter_map(|o| {
                Some(Opened {
                    file: to(o.file)?,
                    ..o
                })
            })
            .collect();
        moved(&mut self.apart);
        let Some(places) = &mut self.places else {
            return;
        };
        moved(&mut places.files);
        places.seen = (std::mem::take(&mut places.seen).into_iter())
            .filter_map(|(file, lines)| Some((to(file)?, lines)))
            .collect();
        let mut at = None;
        let mut kept = Vec::new();
        for (i, place) in places.listed.places.iter().enumerate() {
            if let Some(file) = to(place.file) {
                if places.at == Some(i) {
                    at = Some(kept.len());
                }
                let lines = place.lines.clone();
                kept.push(Place { file, lines });
            }
        }
        if kept.is_empty() {
            self.places = None;
            return;
        }
        (places.at, places.went) = (at, None);
        places.listed = Arc::new(Listed::new(kept));
    }

    /// The entries it names, once each, for [`Folding::remap`] to find again
    /// after the list moved.
    pub(super) fn named(&self) -> Vec<usize> {
        let mut files: Vec<usize> = self.files().collect();
        files.sort_unstable();
        files.dedup();
        files
    }
}

/// A fold: a run of lines of a file's shown hunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fold {
    /// The hunk and the line of its body it starts at.
    pub from: (usize, usize),
    /// Past its last line: a line of the last hunk it has lines of.
    to: (usize, usize),
    /// The lines of each side from its first to its last, those of the gaps
    /// among them included.
    pub lines: Span,
    /// [`Shows::kind`] of its changed lines.
    kind: u8,
    counts: Counts,
    /// Opened in place: its row stays, above its lines.
    pub opened: bool,
}

impl Fold {
    /// Its lines of the body of hunk `hunk`, of `len` lines, one it
    /// has lines of.
    fn within(&self, hunk: usize, len: usize) -> Range<usize> {
        let from = if self.from.0 == hunk { self.from.1 } else { 0 };
        let to = if self.to.0 == hunk { self.to.1 } else { len };
        from..to
    }

    /// Its row in hunk `hunk`, the one it starts in, of `len` lines.
    pub(super) fn row(&self, hunk: usize, len: usize) -> Row {
        let hidden = if self.opened {
            0
        } else {
            self.within(hunk, len).len()
        };
        Row::Fold {
            from: self.from.1,
            len: u32::try_from(hidden).unwrap_or(u32::MAX),
            n: u32::try_from(self.counts.added + self.counts.removed).unwrap_or(u32::MAX),
            kind: self.kind,
        }
    }
}

/// What a file's folds were made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    generation: u64,
    structural: bool,
    full: bool,
}

/// A file's folds.
#[derive(Debug, Clone)]
pub(super) struct Folds {
    made: Made,
    /// Tells the rows laid out for these from any others'.
    pub id: u32,
    /// In order.
    list: Vec<Fold>,
    /// The lines of those not opened.
    pub closed: Arc<[Span]>,
    /// The changed lines that show.
    pub shown: Counts,
}

impl Folds {
    /// Where the fold starts that stands for the file, which shows none of
    /// its changed lines.
    pub(super) fn stop(&self) -> Option<(usize, usize)> {
        let first = self.list.first()?;
        (self.shown == Counts::default()).then_some(first.from)
    }

    /// The folds with lines of hunk `hunk`.
    pub(super) fn in_hunk(&self, hunk: usize) -> &[Fold] {
        let from = self.list.partition_point(|f| f.to.0 < hunk);
        let to = self.list.partition_point(|f| f.from.0 <= hunk);
        &self.list[from..to]
    }

    /// The fold with line `i` of the body of hunk `hunk`.
    pub(super) fn at(&self, hunk: usize, i: usize) -> Option<&Fold> {
        let k = self.list.partition_point(|f| f.to <= (hunk, i));
        self.list.get(k).filter(|f| f.from <= (hunk, i))
    }

    /// [`Folds::at`] of one that isn't opened.
    pub(super) fn hiding(&self, hunk: usize, i: usize) -> Option<&Fold> {
        self.at(hunk, i).filter(|f| !f.opened)
    }

    /// The fold with the gap before hunk `gap`.
    fn over_gap(&self, gap: usize) -> Option<&Fold> {
        let k = self.list.partition_point(|f| f.to.0 < gap);
        self.list.get(k).filter(|f| f.from.0 < gap)
    }

    /// [`Folds::over_gap`] of one that isn't opened.
    pub(super) fn hiding_gap(&self, gap: usize) -> Option<&Fold> {
        self.over_gap(gap).filter(|f| !f.opened)
    }

    /// The fold hiding line `line` of `side`.
    fn holding(&self, side: Side, line: usize) -> Option<&Fold> {
        let on = |f: &Fold| f.lines[side.index()].clone();
        let k = self.list.partition_point(|f| on(f).end <= line);
        (self.list.get(k)).filter(|f| !f.opened && on(f).contains(&line))
    }
}

/// A fold being made, from its first line to its last so far.
struct Run {
    from: (usize, usize),
    to: (usize, usize),
    kind: u8,
    counts: Counts,
    blank: bool,
    /// The changed line before it, in its hunk, shows.
    beside: bool,
}

/// Where a line of a file is, to compare places by: its part, then the line
/// of the hunk's body, 0 in a gap.
type Spot = (usize, usize);

impl Run {
    /// The fold it makes, ended by the line at `next`, which `shows` or is in
    /// another; `None` where its lines show as they're too few to fold.
    fn fold(
        mut self,
        ((next, at), shows): (Spot, bool),
        (cores, views): (&[Hunk], &[HunkView]),
        chosen: &Chosen,
    ) -> Option<Fold> {
        if self.to.0 < next {
            self.to.1 = views[self.to.0].body.len();
        } else if !shows {
            // The unchanged lines between two folds are beside nothing that
            // shows.
            self.to.1 = at;
        }
        let n = self.counts.added + self.counts.removed;
        let before = self.to.0 == next && shows;
        let beside_chosen = match self.to.0 - self.from.0 {
            0 => self.beside || before,
            1 => self.beside && before,
            _ => false,
        };
        if beside_chosen && (n <= 1 || self.blank) {
            return None;
        }
        let line = |(h, i): Spot| &cores[h].lines[views[h].body[i].line as usize];
        let (first, last) = (line(self.from), line((self.to.0, self.to.1 - 1)));
        let old = first.old..last.old + usize::from(last.kind != LineKind::Added);
        let new = first.new..last.new + usize::from(last.kind != LineKind::Removed);
        let lines = [old, new];
        let opened = chosen.opened.iter().any(|o| overlap(o, &lines));
        Some(Fold {
            from: self.from,
            to: self.to,
            lines,
            kind: self.kind,
            counts: self.counts,
            opened,
        })
    }
}

impl File {
    /// The folds the rows are laid out with; `None` when every line shows,
    /// and while those made are of another choice.
    // Asked for every row drawn or moved over, as the others inlined here
    // are: while everything shows, they cost a test.
    #[inline]
    pub(super) fn folded<A>(&self, shape: &Shape<'_, A>) -> Option<&Folds> {
        match shape.partly {
            Some(Partly::Chosen(chosen)) => self.made_folds(shape, chosen),
            Some(Partly::Read(..)) | None => None,
        }
    }

    #[inline(never)]
    fn made_folds<A>(&self, shape: &Shape<'_, A>, chosen: &Chosen) -> Option<&Folds> {
        let folds = self.folds.as_deref()?;
        (folds.made == self.made(shape, chosen)).then_some(folds)
    }

    /// [`File::folded`], made here when they aren't yet.
    pub(super) fn folds<A>(&self, shape: &Shape<'_, A>) -> Option<Cow<'_, Folds>> {
        let Some(Partly::Chosen(chosen)) = shape.partly else {
            return None;
        };
        match self.folded(shape) {
            Some(folds) => Some(Cow::Borrowed(folds)),
            None => self.fold(shape, chosen).map(Cow::Owned),
        }
    }

    /// Makes the folds `shape` shows the file with, unless they are.
    #[inline]
    pub(super) fn ensure_folds<A>(&mut self, shape: &Shape<'_, A>) {
        if let Some(Partly::Chosen(chosen)) = shape.partly {
            self.make_folds(shape, chosen);
        }
    }

    #[inline(never)]
    fn make_folds<A>(&mut self, shape: &Shape<'_, A>, chosen: &Chosen) {
        if self.made_folds(shape, chosen).is_none() {
            self.folds = self.fold(shape, chosen).map(Box::new);
        }
    }

    fn made<A>(&self, shape: &Shape<'_, A>, chosen: &Chosen) -> Made {
        Made {
            generation: chosen.generation,
            structural: self.uses_structural(shape.structural),
            full: shape.full,
        }
    }

    fn fold<A>(&self, shape: &Shape<'_, A>, chosen: &Chosen) -> Option<Folds> {
        static IDS: AtomicU32 = AtomicU32::new(0);
        if self.rendered.is_some() || self.conflicted.is_some() || self.diff.hunks.is_empty() {
            return None;
        }
        let (cores, views) = self.shown_hunks(shape.structural);
        let mut folds: Vec<Fold> = Vec::new();
        let mut shown = Counts::default();
        // Line `at` of hunk `next`, which `shows` or is in a fold, is the
        // first after the run.
        let mut finish = |run: Option<Run>, next: Spot, shows: bool| {
            let Some(run) = run else {
                return;
            };
            let counts = run.counts;
            let fold = run.fold((next, shows), (cores, views), chosen);
            if fold.as_ref().is_none_or(|fold| fold.opened) {
                shown.added += counts.added;
                shown.removed += counts.removed;
            }
            folds.extend(fold);
        };
        let mut chose = Counts::default();
        let mut run: Option<Run> = None;
        for (h, (core, view)) in cores.iter().zip(views).enumerate() {
            let gap = self.revealed(shape, h);
            if gap.hidden() < gap.len {
                finish(run.take(), (h, 0), false);
            }
            let mut first = true;
            let mut beside = false;
            for (i, b) in view.body.iter().enumerate() {
                let line = &core.lines[b.line as usize];
                let (side, number) = match b.state.kind() {
                    Kind::Context => continue,
                    Kind::NoNewline => {
                        if let Some(run) = run.as_mut().filter(|r| r.to == (h, i)) {
                            run.to.1 += 1;
                        }
                        continue;
                    }
                    Kind::Removed => (Side::Old, line.old),
                    Kind::Added => (Side::New, line.new),
                };
                let start = if std::mem::take(&mut first) { 0 } else { i };
                let kind = chosen.choice.kind(side, number);
                if run.as_ref().is_some_and(|run| Some(run.kind) != kind) {
                    finish(run.take(), (h, start), kind.is_none());
                }
                let was = std::mem::replace(&mut beside, kind.is_none());
                let counts = if let Some(kind) = kind {
                    let run = run.get_or_insert_with(|| Run {
                        from: (h, start),
                        to: (h, start),
                        kind,
                        counts: Counts::default(),
                        blank: true,
                        beside: was,
                    });
                    run.to = (h, i + 1);
                    run.blank &= line_bytes(&self.diff.old, &self.diff.new, line)
                        .iter()
                        .all(u8::is_ascii_whitespace);
                    &mut run.counts
                } else {
                    &mut chose
                };
                match side {
                    Side::Old => counts.removed += 1,
                    Side::New => counts.added += 1,
                }
            }
        }
        finish(run, (cores.len(), 0), false);
        shown.added += chose.added;
        shown.removed += chose.removed;
        let closed = folds.iter().filter(|f| !f.opened);
        Some(Folds {
            made: self.made(shape, chosen),
            id: IDS.fetch_add(1, Ordering::Relaxed),
            closed: closed.map(|f| f.lines.clone()).collect(),
            list: folds,
            shown,
        })
    }

    /// How this file reads with `choice` of it shown, for a search of a file
    /// no document shows: as [`super::Document::reading_in`] says of one that
    /// does, its line diff shown and nothing opened. `None` when every line
    /// shows.
    #[must_use]
    pub fn reading(&self, choice: Shows) -> Option<Reading> {
        let chosen = Chosen::new(0, choice);
        let shape = Shape {
            structural: false,
            full: false,
            partly: Some(Partly::Chosen(&chosen)),
            reveal: &[],
            arrange: &(),
            blocks: None,
        };
        let folded = self.fold(&shape, &chosen)?.closed;
        (!folded.is_empty()).then(|| Reading {
            side: None,
            opened: Vec::new(),
            folded,
            structural: None,
        })
    }

    /// The changed lines that show; every one while none are folded.
    pub(super) fn shown_counts<A>(&self, shape: &Shape<'_, A>) -> Counts {
        self.folds(shape).map_or(self.counts, |f| f.shown)
    }

    /// [`super::Document::taken_lines`] of hunk `hunk` of the line diff, of
    /// which `chosen` shows.
    pub(super) fn taken_lines<A>(
        &self,
        shape: &Shape<'_, A>,
        chosen: Option<&Shows>,
        hunk: usize,
    ) -> Option<(Picked, Lines)> {
        let hunk = self.diff.hunks.get(hunk)?;
        let Some(chosen) = chosen else {
            return Some((Picked::hunk(hunk), Lines::default()));
        };
        let own = |line: &Line| {
            let side = changed_side(line);
            (chosen.lines.as_ref()).is_none_or(|own| own.contains(side, line_on(line, side)))
        };
        let folds = self.folds(shape);
        let (mut picked, mut first) = (Picked::default(), [Vec::new(), Vec::new()]);
        for block in blocks(hunk) {
            let mut goes: Vec<bool> = block.iter().map(own).collect();
            self.with_replaced(block, &mut goes);
            for (line, _) in block.iter().zip(goes).filter(|(_, goes)| *goes) {
                let side = changed_side(line);
                let at = line_on(line, side);
                let folded = (folds.as_ref()).is_some_and(|f| f.holding(side, at).is_some());
                if folded || !own(line) {
                    first[side.index()].push(at..at + 1);
                }
                match side {
                    Side::Old => picked.old.push(at),
                    Side::New => picked.new.push(at),
                }
            }
        }
        let [old, new] = first;
        Some((picked, Lines::new(old, new)))
    }

    /// Adds to the lines of `block` that go those without which a removed
    /// line would be lost or come twice: the other version of an edited one,
    /// and where a removed one was edited into none, so that any of those
    /// added may be what took its place, all of them.
    fn with_replaced(&self, block: &[Line], goes: &mut [bool]) {
        let removed = block.partition_point(|line| line.kind == LineKind::Removed);
        if removed == 0 || removed == block.len() || goes.iter().is_sorted_by(|a, b| a == b) {
            return;
        }
        let text = |line| line_bytes(&self.diff.old, &self.diff.new, line);
        let text: Vec<&[u8]> = block.iter().map(text).collect();
        let (old, new) = text.split_at(removed);
        let mut edits = Vec::new();
        emphasize_lines(old, new, |i, j, _, _| edits.push((i, removed + j)));
        if edits.len() < removed {
            goes.fill(true);
        }
        for (i, j) in edits {
            let either = goes[i] || goes[j];
            (goes[i], goes[j]) = (either, either);
        }
    }

    /// The fold with every line of part `part`, which has no rows then: it
    /// starts in a hunk above.
    #[inline]
    pub(super) fn above<A>(&self, shape: &Shape<'_, A>, part: usize) -> Option<&Fold> {
        self.above_in(self.folded(shape)?, part)
    }

    #[inline(never)]
    fn above_in<'f>(&self, folds: &'f Folds, part: usize) -> Option<&'f Fold> {
        match self.segment(part)? {
            Segment::Gap(gap) => folds.hiding_gap(gap),
            Segment::Hunk(h) => self.hiding_in(folds, h).filter(|fold| fold.from.0 < h),
            Segment::Start => None,
        }
    }

    /// The fold with every line of hunk `hunk`.
    #[inline]
    pub(super) fn hiding_hunk<A>(&self, shape: &Shape<'_, A>, hunk: usize) -> Option<&Fold> {
        self.hiding_in(self.folded(shape)?, hunk)
    }

    fn hiding_in<'f>(&self, folds: &'f Folds, hunk: usize) -> Option<&'f Fold> {
        let len = self.shown_hunks(folds.made.structural).1[hunk].body.len();
        (folds.hiding(hunk, 0)).filter(|fold| fold.to >= (hunk, len))
    }

    /// The part after `part` with rows; `None` after the last.
    #[inline]
    pub(super) fn next_part<A>(&self, shape: &Shape<'_, A>, part: usize) -> Option<usize> {
        let mut next = part + 1;
        if let Some(folds) = self.folded(shape) {
            // Goes over a fold's parts at once: it may have thousands.
            while let Some(fold) = self.above_in(folds, next) {
                let last = self.segment_part(Segment::Hunk(fold.to.0))?;
                next = if next < last { last } else { next + 1 };
            }
        }
        (next < self.parts()).then_some(next)
    }

    /// The part with rows that `part` shows in: itself, or the one the fold
    /// with all its lines starts in.
    #[inline]
    pub(super) fn part_shown<A>(&self, shape: &Shape<'_, A>, part: usize) -> usize {
        match self.above(shape, part) {
            Some(fold) => (self.segment_part(Segment::Hunk(fold.from.0))).unwrap_or(part),
            None => part,
        }
    }

    /// The part showing line `line` of `side`, or the row of the fold it's
    /// in; `None` when no part does.
    pub(super) fn line_part<A>(
        &self,
        shape: &Shape<'_, A>,
        side: Side,
        line: usize,
    ) -> Option<usize> {
        if let Some(fold) = (self.folds(shape)).and_then(|f| f.holding(side, line).cloned()) {
            return self.segment_part(Segment::Hunk(fold.from.0));
        }
        self.own_part(shape.structural, side, line)
    }

    /// The part with the row of the fold hiding line `line` of `side`, and
    /// that row among the part's own.
    pub(super) fn fold_row(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        side: Side,
        line: usize,
    ) -> Option<(usize, usize)> {
        let from = self.folded(shape)?.holding(side, line)?.from;
        self.row_of_fold(shape, from)
    }

    /// [`File::fold_row`] of the fold from `from` on.
    pub(super) fn row_of_fold(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        (hunk, line): (usize, usize),
    ) -> Option<(usize, usize)> {
        self.ensure_rows(shape, hunk);
        let rows = &self.shown_hunks(shape.structural).1[hunk].rows;
        let row =
            (rows.iter()).position(|r| matches!(*r, Row::Fold { from, .. } if from == line))?;
        Some((self.segment_part(Segment::Hunk(hunk))?, row))
    }

    /// The fold the row at `pos` stands for, or is in when it's opened: its
    /// lines and whether it is.
    pub(super) fn fold_at(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        pos: Pos,
    ) -> Option<(Span, bool)> {
        self.folded(shape)?;
        self.ensure_part(shape, pos.part);
        let At::Own(row) = self.at(shape, pos.part, pos.row) else {
            return None;
        };
        let folds = self.folded(shape)?;
        let fold = match self.segment(pos.part)? {
            Segment::Gap(gap) => folds.over_gap(gap)?,
            Segment::Start => return None,
            Segment::Hunk(h) => {
                let line = match *self.shown_hunks(shape.structural).1[h].rows.get(row)? {
                    Row::Fold { from, .. } => from,
                    row => first_line(row)?,
                };
                folds.at(h, line)?
            }
        };
        Some((fold.lines.clone(), fold.opened))
    }

    /// The first row, or with `forward` false the last, of a place of `lines`
    /// (the whole file's without) that's in `parts` and for which `is` holds.
    /// Blank lines and folded ones are none of its rows, unless `loosely`,
    /// and neither are those with only lines that were `seen`.
    pub(super) fn place_row(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        (file, lines, seen): (usize, Option<&Lines>, Option<&Lines>),
        parts: Range<usize>,
        (forward, loosely): (bool, bool),
        is: impl Fn(Pos) -> bool,
    ) -> Option<Pos> {
        let lines = match lines {
            Some(lines) => Some(self.place_lines(lines)?),
            None => None,
        };
        let seen = seen.and_then(|seen| self.place_lines(seen));
        let parts = parts.start.max(1)..parts.end.min(self.parts());
        (0..parts.len()).find_map(|k| {
            let part = if forward {
                parts.start + k
            } else {
                parts.end - 1 - k
            };
            let at = |row| Pos {
                file,
                part,
                row,
                offset: 0,
            };
            let of = (lines.as_deref(), seen.as_deref());
            let rows = self.place_rows(shape, part, of, loosely);
            let mut rows = rows.into_iter().map(at);
            if forward {
                rows.find(|&pos| is(pos))
            } else {
                rows.rfind(|&pos| is(pos))
            }
        })
    }

    /// `lines` of the line diff as lines of the diff shown; `None` for a
    /// preview of a conflict's choices, whose lines are others.
    fn place_lines<'l>(&self, lines: &'l Lines) -> Option<Cow<'l, Lines>> {
        match &self.rendered {
            Some(rendered) => Some(Cow::Owned(rendered.shown_lines(lines))),
            None => (!self.is_resolution()).then_some(Cow::Borrowed(lines)),
        }
    }

    /// The rows of part `part` with a changed line among `lines`, or with
    /// none given any changed line, that wasn't `seen`.
    fn place_rows(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        part: usize,
        (lines, seen): (Option<&Lines>, Option<&Lines>),
        loosely: bool,
    ) -> Vec<usize> {
        let Some(Segment::Hunk(h)) = self.segment(part) else {
            return Vec::new();
        };
        if lines.is_some_and(|lines| !lines.reach(&self.shown_hunks(shape.structural).0[h])) {
            return Vec::new();
        }
        self.ensure_part(shape, part);
        // What a side read alone leaves out is the place's still.
        let folds = !loosely && matches!(shape.partly, Some(Partly::Chosen(_)));
        let on = |i: usize| {
            self.is_placed(shape, (h, i), lines)
                && !seen.is_some_and(|seen| self.is_placed(shape, (h, i), Some(seen)))
        };
        let blank = |i: usize| !loosely && self.is_blank(shape, (h, i));
        let view = &self.shown_hunks(shape.structural).1[h];
        let is = |row: &Row| match *row {
            Row::Line(i) => on(i) && !blank(i),
            Row::Pair(old, new) => (old.into_iter().chain(new)).any(|i| on(i) && !blank(i)),
            Row::One { line, paired } => (on(line) || paired.is_some_and(&on)) && !blank(line),
            Row::Hidden { from, n: len } | Row::Fold { from, len, .. } => {
                !folds && (from..from + len as usize).any(|i| on(i) && !blank(i))
            }
            Row::Header | Row::Marker => false,
        };
        let rows = view.rows.iter().enumerate().filter(|(_, row)| is(row));
        rows.map(|(r, _)| self.row_at(shape, part, r)).collect()
    }

    /// Whether line `i` of the body of hunk `h` changed and is among `lines`,
    /// or with none given any.
    fn is_placed<A>(&self, shape: &Shape<'_, A>, (h, i): Spot, lines: Option<&Lines>) -> bool {
        let (cores, views) = self.shown_hunks(shape.structural);
        let body = views[h].body[i];
        let line = &cores[h].lines[body.line as usize];
        match body.state.kind() {
            Kind::Removed => lines.is_none_or(|lines| lines.contains(Side::Old, line.old)),
            Kind::Added => lines.is_none_or(|lines| lines.contains(Side::New, line.new)),
            Kind::Context | Kind::NoNewline => false,
        }
    }

    fn is_blank<A>(&self, shape: &Shape<'_, A>, (h, i): Spot) -> bool {
        let (cores, views) = self.shown_hunks(shape.structural);
        let line = &cores[h].lines[views[h].body[i].line as usize];
        let bytes = line_bytes(&self.diff.old, &self.diff.new, line);
        bytes.iter().all(u8::is_ascii_whitespace)
    }

    /// How many of the changed lines that show of a place of `lines` are down
    /// to the row at `pos`, and how many there are.
    pub(super) fn place_progress(
        &mut self,
        shape: &Shape<'_, impl Arrange>,
        lines: Option<&Lines>,
        pos: Pos,
    ) -> (usize, usize) {
        let lines = match lines {
            Some(lines) => match self.place_lines(lines) {
                Some(lines) => Some(lines),
                None => return (0, 0),
            },
            None => None,
        };
        let (_, last) = self.spot_at(shape, pos);
        let folds = self.folded(shape);
        let (cores, views) = self.shown_hunks(shape.structural);
        let (mut down, mut all) = (0, 0);
        for (h, (core, view)) in cores.iter().zip(views).enumerate() {
            if lines.as_deref().is_some_and(|lines| !lines.reach(core)) {
                continue;
            }
            let part = self.segment_part(Segment::Hunk(h)).unwrap_or(0);
            for i in 0..view.body.len() {
                if self.is_placed(shape, (h, i), lines.as_deref())
                    && !self.is_blank(shape, (h, i))
                    && folds.is_none_or(|folds| folds.hiding(h, i).is_none())
                {
                    all += 1;
                    down += usize::from((part, i) <= last);
                }
            }
        }
        (down, all)
    }

    /// Where the first and the last line of the row at `pos` are, those it
    /// hides included; a row that has none is where the one above it is.
    pub(super) fn spot_at(&mut self, shape: &Shape<'_, impl Arrange>, pos: Pos) -> (Spot, Spot) {
        self.ensure_part(shape, pos.part);
        let at = |line| (pos.part, line);
        let Some(Segment::Hunk(h)) = self.segment(pos.part) else {
            return (at(0), at(0));
        };
        let own = self.at(shape, pos.part, pos.row).own();
        let rows = &self.shown_hunks(shape.structural).1[h].rows;
        let lines = (rows.iter().take(own + 1).rev()).find_map(|&row| {
            let first = first_line(row)?;
            let other = match row {
                Row::Pair(_, Some(i)) => i,
                Row::One { paired, .. } => paired.unwrap_or(first),
                Row::Hidden { n: len, .. } | Row::Fold { len, .. } => {
                    first + (len as usize).saturating_sub(1)
                }
                _ => first,
            };
            Some((first.min(other), first.max(other)))
        });
        let (first, last) = lines.unwrap_or((0, 0));
        (at(first), at(last))
    }

    /// Where the first and the last changed line of a place of `lines` are
    /// (the whole file's without); `None` when it has none.
    pub(super) fn place_span(
        &self,
        structural: bool,
        lines: Option<&Lines>,
    ) -> Option<(Spot, Spot)> {
        let Some(lines) = lines else {
            return Some(((0, 0), (usize::MAX, 0)));
        };
        let lines = self.place_lines(lines)?;
        let mut span: Option<(Spot, Spot)> = None;
        for side in [Side::Old, Side::New] {
            let on = lines.on(side);
            let find = |range, last| self.changed_in(structural, side, range, last);
            let first = on.iter().find_map(|range| find(range, false));
            let last = on.iter().rev().find_map(|range| find(range, true));
            if let Some((first, last)) = first.zip(last) {
                let (from, to) = span.unwrap_or((first, last));
                span = Some((from.min(first), to.max(last)));
            }
        }
        span
    }

    /// Where the first (or `last`) changed line of `side` in `range` is.
    fn changed_in(
        &self,
        structural: bool,
        side: Side,
        range: &Range<usize>,
        last: bool,
    ) -> Option<Spot> {
        let (cores, views) = self.shown_hunks(structural);
        let from = cores.partition_point(|h| hunk_lines(h, side).end <= range.start);
        let to = cores.partition_point(|h| hunk_lines(h, side).start < range.end);
        let in_hunk = |h: usize| {
            let (core, body) = (&cores[h], &views[h].body);
            // As `line_row` searches a body.
            let key = |i: &super::BodyLine| {
                let line = &core.lines[i.line as usize];
                match side {
                    Side::Old => (line.old, line.kind != LineKind::Added),
                    Side::New => (line.new, line.kind != LineKind::Removed),
                }
            };
            let first = body.partition_point(|b| key(b) < (range.start, true));
            let end = body.partition_point(|b| key(b) < (range.end, false));
            let changed = |i: &usize| {
                let kind = core.lines[body[*i].line as usize].kind;
                let on = match side {
                    Side::Old => LineKind::Removed,
                    Side::New => LineKind::Added,
                };
                kind == on && body[*i].state != LineState::NoNewline
            };
            let mut lines = first..end;
            let line = if last {
                lines.rfind(changed)
            } else {
                lines.find(changed)
            };
            Some((self.segment_part(Segment::Hunk(h))?, line?))
        };
        let mut hunks = from..to.max(from);
        if last {
            hunks.by_ref().rev().find_map(in_hunk)
        } else {
            hunks.find_map(in_hunk)
        }
    }
}

/// The first body line `row` shows, or the first a run's row hides; `None`
/// for a row that names none.
pub(super) fn first_line(row: Row) -> Option<usize> {
    match row {
        Row::Line(i)
        | Row::Pair(Some(i), _)
        | Row::Pair(None, Some(i))
        | Row::One { line: i, .. }
        | Row::Hidden { from: i, .. }
        | Row::Fold { from: i, .. } => Some(i),
        Row::Header | Row::Marker | Row::Pair(None, None) => None,
    }
}

#[cfg(test)]
mod tests;
