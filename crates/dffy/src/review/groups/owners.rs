//! Whose each changed line of a file is: the one rule that puts the lines of
//! a diff with its changes, for an agent told of them and for a frontend
//! that shows some of them alone.

use std::ops::Range;
use std::sync::Arc;

use dffy_core::diff::{Line, LineKind, Text};
use dffy_core::document::{Lines, Side};
use dffy_core::git::FileDiff;
use dffy_core::outline::{self, Outline};

use super::{Entry, What};

/// The changed lines of each of `entries`, those of `diff`'s file, for
/// [`dffy_core::document::Place::lines`]: `None` for a file that's one
/// change. Both versions of an edited line are in either's change.
pub(crate) fn lines_of(
    diff: &FileDiff,
    outline: &Outline,
    entries: &[Entry],
) -> Arc<[Option<Lines>]> {
    let whats: Vec<What> = entries.iter().map(|entry| entry.what).collect();
    let owners = Owners::new(diff, Some(outline), &whats);
    let lines = Lines::split(diff, entries.len(), |line| owners.of(line));
    (entries.iter().zip(lines))
        .map(|(entry, lines)| (entry.what != What::File).then_some(lines))
        .collect()
}

/// The changed lines of those of `outline`'s items that `is` takes, both
/// versions of an edited line too, with the comments above them.
pub(crate) fn lines_where(
    diff: &FileDiff,
    outline: &Outline,
    is: impl Fn(&outline::Item) -> bool,
) -> Lines {
    let taken: Vec<bool> = outline.items.iter().map(is).collect();
    if !taken.contains(&true) {
        return Lines::default();
    }
    let mut whats: Vec<What> = (0..taken.len()).map(What::Item).collect();
    whats.push(What::Outside);
    let owners = Owners::new(diff, Some(outline), &whats);
    let lines = Lines::split(diff, 1, |line| {
        let taken = *taken.get(owners.of(line)?)?;
        taken.then_some(0)
    });
    lines.into_iter().next().unwrap_or_default()
}

/// Which of a file's entries each changed line of it is.
pub(super) struct Owners {
    old: Places,
    new: Places,
    /// By old line, the first from it on that doesn't look like a
    /// definition's comment or attribute, in any language.
    code: Vec<usize>,
    /// The entry of the lines outside every definition, or else the last.
    rest: usize,
}

impl Owners {
    /// Of `entries`, by what each is. Without its `outline`, the file is its
    /// one entry.
    pub(super) fn new(diff: &FileDiff, outline: Option<&Outline>, entries: &[What]) -> Self {
        let rest = entries.len() - 1;
        let places = |side, text: &Text| {
            let items = (entries.iter().enumerate()).filter_map(|(i, what)| match what {
                What::Item(item) => {
                    let place = &outline?.items.get(*item)?.place;
                    (place.side == side).then(|| (place.lines.clone(), i))
                }
                What::Outside | What::File => None,
            });
            let outside = outline.iter().flat_map(|outline| &outline.outside);
            let outside = outside.filter(|place| place.side == side);
            Places::new(
                text.len(),
                items.collect(),
                outside.map(|place| place.lines.clone()),
            )
        };
        let old = &diff.old;
        let mut code = vec![old.len(); old.len() + 1];
        for line in (0..old.len()).rev() {
            let first = old.line(line).trim_ascii_start().first();
            let comment = first.is_some_and(|b| b"/#*-;@\"'[<".contains(b));
            code[line] = if comment { code[line + 1] } else { line };
        }
        Self {
            old: places(Side::Old, old),
            new: places(Side::New, &diff.new),
            code,
            rest,
        }
    }

    /// The entry changed line `line` is; `None` for one kept.
    pub(super) fn of(&self, line: &Line) -> Option<usize> {
        let (places, at) = match line.kind {
            LineKind::Removed => (&self.old, line.old),
            LineKind::Added => (&self.new, line.new),
            LineKind::Context => return None,
        };
        if places.outside.get(at) == Some(&true) {
            return Some(self.rest);
        }
        let now = || (self.new.around(line.new)).or_else(|| Some(self.new.below(line.new)?.1));
        let owner = match line.kind {
            LineKind::Removed => (self.old.around(line.old))
                .or_else(|| {
                    let (start, entry) = self.old.below(line.old)?;
                    (self.code[line.old] >= start).then_some(entry)
                })
                // Of what's on both sides only the new one's place is
                // known: it's what is now where the line was.
                .or_else(now),
            _ => now(),
        };
        Some(owner.unwrap_or(self.rest))
    }
}

/// Where the definitions on one side of a file are.
struct Places {
    /// By line, the entry of the innermost one on it.
    on: Vec<Option<usize>>,
    /// By line, whether it's a changed one outside every definition.
    outside: Vec<bool>,
    /// The line each starts on and its entry, in order.
    starts: Vec<(usize, usize)>,
}

impl Places {
    /// Of the side's `len` lines, those that definitions are on, each with
    /// its entry, and those `outside` every one.
    fn new(
        len: usize,
        mut items: Vec<(Range<usize>, usize)>,
        outside: impl Iterator<Item = Range<usize>>,
    ) -> Self {
        let mut starts: Vec<_> = items.iter().map(|(lines, i)| (lines.start, *i)).collect();
        starts.sort_unstable();
        // The innermost on a line is the shortest, so a line goes to the
        // first of these that has it.
        items.sort_by_key(|(lines, _)| lines.len());
        let mut on = vec![None; len];
        // By line, one no further than the first from it on that's left.
        let mut left: Vec<usize> = (0..=len).collect();
        for (lines, entry) in items {
            let mut at = first_left(&mut left, lines.start);
            while at < lines.end.min(len) {
                on[at] = Some(entry);
                left[at] = at + 1;
                at = first_left(&mut left, at);
            }
        }
        let mut is_outside = vec![false; len];
        for line in outside.flatten() {
            is_outside[line] = true;
        }
        Self {
            on,
            outside: is_outside,
            starts,
        }
    }

    /// The innermost definition on line `at`.
    fn around(&self, at: usize) -> Option<usize> {
        self.on.get(at).copied().flatten()
    }

    /// The first definition below line `at`, whose comment or attribute the
    /// line may be, with the line it starts on.
    fn below(&self, at: usize) -> Option<(usize, usize)> {
        let after = self.starts.partition_point(|(start, _)| *start <= at);
        self.starts.get(after).copied()
    }
}

/// The first line from `at` on that `left` leads to, which it leads to at
/// once from then on.
fn first_left(left: &mut [usize], at: usize) -> usize {
    let mut first = at;
    while left[first] != first {
        first = left[first];
    }
    let mut at = at;
    while left[at] != first {
        at = std::mem::replace(&mut left[at], first);
    }
    first
}
