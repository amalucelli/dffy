//! Hashes of what a diff changes, for telling later whether that's still as
//! it was. They're the same on any machine, as what a host keeps is marked
//! with them.

use rustc_hash::FxHashMap;

use super::Item;
use crate::cache;
use crate::diff::LineKind;
use crate::git::FileDiff;
use crate::view::Side;

/// A hash of the change of each of `items`, of `diff`: [`Item::hash`], which
/// leaves out whitespace, and the lines it's on as they're written. The
/// whitespace alone of what it was before doesn't count, nor that of its
/// comments.
#[must_use]
pub fn item_digests(diff: &FileDiff, items: &[Item]) -> Vec<u64> {
    // A minified file has all of its items on one line.
    let mut lines: FxHashMap<(usize, usize, usize), u64> = FxHashMap::default();
    (items.iter())
        .map(|item| {
            let (side, on) = (item.place.side, &item.place.lines);
            let text = match side {
                Side::Old => &diff.old,
                Side::New => &diff.new,
            };
            let key = (side.index(), on.start, on.end);
            let lines = (lines.entry(key))
                .or_insert_with(|| hash(&text.bytes()[text.offset(on.start)..text.offset(on.end)]));
            item.hash ^ *lines
        })
        .collect()
}

/// The lines `diff` changes, each with its side.
pub fn changed_lines(diff: &FileDiff) -> impl Iterator<Item = (Side, usize)> {
    let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
    lines.filter_map(|line| match line.kind {
        LineKind::Removed => Some((Side::Old, line.old)),
        LineKind::Added => Some((Side::New, line.new)),
        LineKind::Context => None,
    })
}

/// A hash of `lines`, changed ones of `diff`. For a file without any,
/// what's known of it without its text: a binary file of the working tree
/// that changes again hashes the same unless
/// [`Repo::identify`](crate::git::Repo::identify) told them apart.
#[must_use]
pub fn digest(diff: &FileDiff, lines: impl Iterator<Item = (Side, usize)>) -> u64 {
    let mut text = Vec::new();
    for (side, line) in lines {
        let (sign, line) = match side {
            Side::Old => (b'-', diff.old.line(line)),
            Side::New => (b'+', diff.new.line(line)),
        };
        text.push(sign);
        text.extend_from_slice(line);
    }
    if text.is_empty() {
        let change = &diff.change;
        text = format!("{:?} {:?} {:?}", change.status, change.old, change.new).into_bytes();
    }
    hash(&text)
}

/// The start of a digest of `bytes`.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    let id = cache::digest(bytes);
    (id.as_bytes().iter().take(8)).fold(0, |hash, &b| hash << 8 | u64::from(b))
}
