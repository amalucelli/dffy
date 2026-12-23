//! Token-level emphasis inside changed lines. Removed and added lines of a
//! change block are paired in order, the pair's tokens are diffed, and the
//! changed tokens become emphasis ranges. Pairs that share too little are left
//! unpaired so unrelated rewrites don't light up as noise.

use std::hash::BuildHasher as _;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustc_hash::FxBuildHasher;

use super::{Hunk, LineKind, MAX_INTRALINE_LINE_BYTES, Text, myers};
use crate::view::{Kind, Spans};

/// How far ahead in the added lines a removed line looks for a partner. Lets
/// pairing recover from an inserted or deleted line without going quadratic
/// on large rewrites.
const PAIR_WINDOW: usize = 4;

/// Splits a line into identifiers/words, numbers, whitespace runs, and single
/// punctuation bytes. Bytes of a multi-byte UTF-8 sequence count as word
/// bytes. Ranges cover the whole input in order.
#[must_use]
pub fn tokenize(line: &[u8]) -> Vec<Range<usize>> {
    let mut tokens = Vec::new();
    tokenize_into(line, &mut tokens);
    tokens
}

/// Appends the tokens of [`tokenize`] to `tokens`.
fn tokenize_into(line: &[u8], tokens: &mut Vec<Range<usize>>) {
    #[derive(Clone, Copy, PartialEq)]
    enum Class {
        Word,
        Space,
        Punct,
    }
    const CLASSES: [Class; 256] = {
        let mut classes = [Class::Punct; 256];
        let mut b = 0u8;
        loop {
            if b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80 {
                classes[b as usize] = Class::Word;
            } else if super::is_space(b) {
                classes[b as usize] = Class::Space;
            }
            if b == u8::MAX {
                break classes;
            }
            b += 1;
        }
    };
    let class = |b: u8| CLASSES[usize::from(b)];
    let mut i = 0;
    while i < line.len() {
        let start = i;
        let c = class(line[i]);
        i += 1;
        if c == Class::Word && line[start].is_ascii_digit() {
            // Numbers keep their suffixes, radix letters and decimal points:
            // `0x1f`, `1.5e3`, `10UL`.
            while i < line.len()
                && (line[i].is_ascii_alphanumeric() || line[i] == b'_' || line[i] == b'.')
            {
                i += 1;
            }
        } else if c != Class::Punct {
            while i < line.len() && class(line[i]) == c {
                i += 1;
            }
        }
        tokens.push(start..i);
    }
}

/// Intra-line emphasis for each line of `hunk`, in order. Lines without a
/// similar partner get none. [`super::hunks`] stores the same ranges in each
/// line; [`crate::git::Repo::file_diff`] leaves them out, so a viewer pays only
/// for the hunks it shows.
#[must_use]
pub fn emphasize(old: &Text, new: &Text, hunk: &Hunk) -> Vec<Emphasis> {
    emphasize_with(old, new, hunk, None, None)
}

/// [`emphasize`] with token boundaries from syntax spans: lines covered by
/// `old_spans` or `new_spans` split at leaf nodes ([`Spans::tokens`]), the
/// rest with [`tokenize`].
#[must_use]
pub fn emphasize_with(
    old: &Text,
    new: &Text,
    hunk: &Hunk,
    old_spans: Option<&Spans>,
    new_spans: Option<&Spans>,
) -> Vec<Emphasis> {
    paired_emphasis(old, new, hunk, old_spans, new_spans)
        .into_iter()
        .map(|(emphasis, _)| emphasis)
        .collect()
}

/// Sets [`super::Line::paired`] on the lines of `hunk` that [`emphasize`]
/// pairs, and clears it on the rest. Returns what [`emphasize`] would, for
/// a caller that needs both.
pub fn pair(old: &Text, new: &Text, hunk: &mut Hunk) -> Vec<Emphasis> {
    let paired = paired_emphasis(old, new, hunk, None, None);
    hunk.lines
        .iter_mut()
        .zip(paired)
        .map(|(line, (emphasis, paired))| {
            line.paired = paired;
            emphasis
        })
        .collect()
}

/// [`emphasize_with`], with whether each line was paired.
pub(crate) fn paired_emphasis(
    old: &Text,
    new: &Text,
    hunk: &Hunk,
    old_spans: Option<&Spans>,
    new_spans: Option<&Spans>,
) -> Vec<(Emphasis, bool)> {
    fn read<'a>(into: &mut Tokens<'a>, text: &'a Text, spans: Option<&Spans>, i: usize) {
        match spans {
            Some(spans) => into.read(content(text.line(i)), |t| *t = spans.tokens(text, i)),
            None => into.read_plain(text.line(i)),
        }
    }
    let lines = &hunk.lines;
    pair_blocks(
        (lines.len(), hunk_bytes(old, new, hunk)),
        |i| Some(lines[i].kind),
        |i| lines[i].block_start,
        |i, into| read(into, old, old_spans, lines[i].old),
        |i, into| read(into, new, new_spans, lines[i].new),
    )
}

/// [`pair`] for a hunk held as its lines rather than as two [`Text`]s, such
/// as one read from a patch: `line(i)` gives each of the `len` lines' kind
/// and its text without the sign (a terminator may stay). Returns each
/// line's emphasis and whether it was paired. A no-newline marker among a
/// change block's lines is skipped, as if it weren't there.
pub fn pair_lines<'a>(
    len: usize,
    line: impl Fn(usize) -> (Kind, &'a [u8]) + Sync,
) -> Vec<(Emphasis, bool)> {
    pair_blocks(
        (len, (0..len).map(|i| line(i).1.len()).sum()),
        |i| match line(i).0 {
            Kind::Context => Some(LineKind::Context),
            Kind::Removed => Some(LineKind::Removed),
            Kind::Added => Some(LineKind::Added),
            Kind::NoNewline => None,
        },
        |_| false,
        |i, into| into.read_plain(line(i).1),
        |i, into| into.read_plain(line(i).1),
    )
}

/// Emphasis and pairing for `len` hunk lines of `bytes` bytes in all, block
/// by block, on several threads when that's a lot. A change block is removed
/// lines, then added lines, up to context or a line that `block_start`s the
/// next block. `kind` is `None` for a line of neither side (a no-newline
/// marker), which a block takes in and pairing skips.
fn pair_blocks<'a>(
    (len, bytes): (usize, usize),
    kind: impl Fn(usize) -> Option<LineKind> + Sync,
    block_start: impl Fn(usize) -> bool,
    old_line: impl Fn(usize, &mut Tokens<'a>) + Sync,
    new_line: impl Fn(usize, &mut Tokens<'a>) + Sync,
) -> Vec<(Emphasis, bool)> {
    let mut out = vec![(Vec::new(), false); len];
    let blocks = |found: &mut dyn FnMut(Range<usize>, Range<usize>)| {
        let mut i = 0;
        while i < len {
            if kind(i) == Some(LineKind::Context) {
                i += 1;
                continue;
            }
            let start = i;
            let continues = |i: usize| i == start || !block_start(i);
            while i < len && matches!(kind(i), Some(LineKind::Removed) | None) && continues(i) {
                i += 1;
            }
            let plus = i;
            while i < len && matches!(kind(i), Some(LineKind::Added) | None) && continues(i) {
                i += 1;
            }
            if plus > start && i > plus {
                found(start..plus, plus..i);
            }
        }
    };
    let pair = |pairing: &mut Pairing<'a>, piece: &Piece, set: &mut dyn FnMut(Pair)| {
        pairing.pair_block(
            piece,
            |k| kind(k).is_some(),
            &old_line,
            &new_line,
            |a, b, old_emph, new_emph| set((a, b, old_emph, new_emph)),
        )
    };
    let mut set = |(a, b, old_emph, new_emph): Pair| {
        out[a] = (old_emph, true);
        out[b] = (new_emph, true);
    };
    let threads = threads_for(bytes);
    if threads < 2 {
        let mut pairing = Pairing::default();
        blocks(&mut |removed, added| {
            pair(&mut pairing, &Piece::whole(removed, added), &mut set);
        });
    } else {
        let lines = (len * PIECE_BYTES / bytes).max(1);
        let mut pieces = Vec::new();
        blocks(&mut |removed, added| Piece::cut(&removed, &added, lines, &mut pieces));
        pair_pieces(&pieces, lines, threads, pair, set);
    }
    out
}

/// A pair's lines, removed and added, and the emphasis of each.
type Pair = (usize, usize, Emphasis, Emphasis);

/// Threads worth using on hunks showing `bytes` bytes in all: one below the
/// point where starting them costs as much as they save.
pub(crate) fn threads_for(bytes: usize) -> usize {
    if bytes < 4 * PIECE_BYTES {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    cores.min(bytes / PIECE_BYTES)
}

/// The bytes of the lines `hunk` shows, both sides together.
pub(crate) fn hunk_bytes(old: &Text, new: &Text, hunk: &Hunk) -> usize {
    let side = |text: &Text, start, len| text.offset(start + len) - text.offset(start);
    side(old, hunk.old_start, hunk.old_len) + side(new, hunk.new_start, hunk.new_len)
}

/// About how much of a hunk a thread takes at a time.
const PIECE_BYTES: usize = 64 << 10;

/// A change block's removed lines, or some of a long block's, to pair with
/// its added lines.
struct Piece {
    removed: Range<usize>,
    added: Range<usize>,
    /// The first added line the first of them can pair with. In a block it's
    /// the one after the last paired, so for a later piece it's a guess: the
    /// line as far into the block, right for a block edited in place.
    from: usize,
    /// Whether the piece before is of the same block.
    follows: bool,
}

impl Piece {
    fn whole(removed: Range<usize>, added: Range<usize>) -> Self {
        Self {
            from: added.start,
            removed,
            added,
            follows: false,
        }
    }

    /// Appends the block's pieces to `pieces`, each of `lines` removed lines.
    fn cut(removed: &Range<usize>, added: &Range<usize>, lines: usize, pieces: &mut Vec<Self>) {
        for start in removed.clone().step_by(lines) {
            pieces.push(Self {
                removed: start..removed.end.min(start + lines),
                added: added.clone(),
                from: added.end.min(added.start + (start - removed.start)),
                follows: start > removed.start,
            });
        }
    }
}

/// Pairs `pieces` on `threads` threads, each taking about `lines` removed
/// lines at a time, and hands each pair to `set`. A piece that started from a
/// wrong guess is paired again from where the one before it ended, so the
/// pairs are those of one thread.
fn pair_pieces<'a>(
    pieces: &[Piece],
    lines: usize,
    threads: usize,
    pair: impl Fn(&mut Pairing<'a>, &Piece, &mut dyn FnMut(Pair)) -> usize + Sync,
    mut set: impl FnMut(Pair),
) {
    let mut batches = Vec::new();
    let (mut start, mut held) = (0, 0);
    for (i, piece) in pieces.iter().enumerate() {
        held += piece.removed.len();
        if held >= lines || i + 1 == pieces.len() {
            batches.push(start..i + 1);
            (start, held) = (i + 1, 0);
        }
    }
    let next = AtomicUsize::new(0);
    // A batch's pairs, and for each piece where its pairs end and the added
    // line the block goes on from.
    let work = || {
        let (mut pairing, mut done) = (Pairing::default(), Vec::new());
        while let Some(batch) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
            let (mut pairs, mut ends) = (Vec::new(), Vec::with_capacity(batch.len()));
            for piece in &pieces[batch.clone()] {
                let end = pair(&mut pairing, piece, &mut |found| pairs.push(found));
                ends.push((pairs.len(), end));
            }
            done.push((batch.start, pairs, ends));
        }
        done
    };
    let mut done: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        (threads.into_iter())
            .flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    done.sort_unstable_by_key(|&(start, ..)| start);
    let (mut pairing, mut last) = (Pairing::default(), 0);
    for (first, pairs, ends) in done {
        let (mut pairs, mut taken) = (pairs.into_iter(), 0);
        for (piece, (upto, end)) in pieces[first..].iter().zip(ends) {
            let found = pairs.by_ref().take(upto - taken);
            taken = upto;
            if piece.follows && piece.from != last {
                found.for_each(drop);
                let piece = Piece {
                    removed: piece.removed.clone(),
                    added: piece.added.clone(),
                    from: last,
                    follows: true,
                };
                last = pair(&mut pairing, &piece, &mut set);
            } else {
                found.for_each(&mut set);
                last = end;
            }
        }
    }
}

/// Emphasis for a change block given as its removed and added lines, for
/// callers that hold lines rather than a [`Text`]. Lines may keep their
/// terminators. Calls `set(i, j, removed_emphasis, added_emphasis)` for each
/// paired removed line `i` and added line `j`; unpaired lines get no
/// emphasis. Pairing is the same as for [`super::hunks`].
pub fn emphasize_lines(
    removed: &[&[u8]],
    added: &[&[u8]],
    mut set: impl FnMut(usize, usize, Emphasis, Emphasis),
) {
    // One index space for both: removed lines first, then added ones.
    let r = removed.len();
    Pairing::default().pair_block(
        &Piece::whole(0..r, r..r + added.len()),
        |_| true,
        |i, into| into.read_plain(removed[i]),
        |j, into| into.read_plain(added[j - r]),
        |i, j, old_emph, new_emph| set(i, j - r, old_emph, new_emph),
    );
}

/// Whether `old` and `new` share enough to pair as one edited into the
/// other, by the test that pairs lines for emphasis. Either may span
/// several lines; text over [`MAX_INTRALINE_LINE_BYTES`] never pairs.
#[must_use]
pub fn similar(old: &[u8], new: &[u8]) -> bool {
    let (mut a, mut b) = (Tokens::default(), Tokens::default());
    a.read_plain(old);
    b.read_plain(new);
    Matcher::default().emphasize(&a, &b).is_some()
}

/// A token's text, and how many of its bytes aren't whitespace.
struct Word<'a> {
    text: &'a [u8],
    solid: usize,
}

/// Groups of tokens by hash in [`Tokens::groups`].
const GROUPS: usize = 32;

/// Groups of tokens by other bits of the hash in [`Tokens::fine_groups`].
/// Enough that a line's tokens rarely share one.
const FINE_GROUPS: usize = 128;

/// A line cut into tokens, with what comparing it to many others needs.
/// Its buffers are reused from line to line.
struct Tokens<'a> {
    /// Over [`MAX_INTRALINE_LINE_BYTES`], so it pairs with nothing and has
    /// no tokens.
    too_long: bool,
    ranges: Vec<Range<usize>>,
    words: Vec<Word<'a>>,
    /// Each word's hash, on its own so that a diff compares them side by side.
    hashes: Vec<u64>,
    /// The line's bytes that aren't whitespace.
    solid: usize,
    /// Those bytes by the group their token's hash falls in. Tokens two
    /// lines share are in the same group, so the smaller of the two counts,
    /// summed over the groups, is at least what the lines have in common.
    groups: [u16; GROUPS],
    /// The same by [`FINE_GROUPS`]: a closer bound that takes longer, for
    /// lines the first doesn't tell apart.
    fine_groups: [u16; FINE_GROUPS],
}

impl Default for Tokens<'_> {
    fn default() -> Self {
        Self {
            too_long: false,
            ranges: Vec::new(),
            words: Vec::new(),
            hashes: Vec::new(),
            solid: 0,
            groups: [0; GROUPS],
            fine_groups: [0; FINE_GROUPS],
        }
    }
}

impl<'a> Tokens<'a> {
    /// Takes the line `content`, whose tokens `tokens` puts in the empty
    /// vector it's given.
    fn read(&mut self, content: &'a [u8], tokens: impl FnOnce(&mut Vec<Range<usize>>)) {
        self.ranges.clear();
        self.words.clear();
        self.hashes.clear();
        self.solid = 0;
        self.groups = [0; GROUPS];
        self.fine_groups = [0; FINE_GROUPS];
        self.too_long = content.len() > MAX_INTRALINE_LINE_BYTES;
        if self.too_long {
            return;
        }
        tokens(&mut self.ranges);
        for range in &self.ranges {
            let text = &content[range.clone()];
            let hash = FxBuildHasher.hash_one(text);
            let solid = solid(text);
            self.solid += solid;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "at most MAX_INTRALINE_LINE_BYTES"
            )]
            let bytes = solid as u16;
            let [coarse, fine, ..] = hash.to_le_bytes();
            self.groups[usize::from(coarse) % GROUPS] += bytes;
            self.fine_groups[usize::from(fine) % FINE_GROUPS] += bytes;
            self.words.push(Word { text, solid });
            self.hashes.push(hash);
        }
    }

    fn read_plain(&mut self, line: &'a [u8]) {
        let content = content(line);
        self.read(content, |tokens| tokenize_into(content, tokens));
    }

    /// Whether a diff of the two lines' tokens can leave as many bytes
    /// unchanged, whitespace aside, as `enough` asks for.
    fn can_share(&self, other: &Self, enough: impl Fn(usize) -> bool) -> bool {
        fn at_most<const N: usize>(a: &[u16; N], b: &[u16; N]) -> usize {
            (a.iter().zip(b))
                .map(|(&a, &b)| a.min(b))
                .sum::<u16>()
                .into()
        }
        enough(at_most(&self.groups, &other.groups))
            && enough(at_most(&self.fine_groups, &other.fine_groups))
    }
}

/// How many bytes of `text` aren't whitespace.
fn solid(text: &[u8]) -> usize {
    text.iter().filter(|&&b| !super::is_space(b)).count()
}

/// Pairs lines block by block, keeping its buffers between blocks.
#[derive(Default)]
struct Pairing<'a> {
    old: Tokens<'a>,
    /// The added lines last read, each at its index modulo the window, as
    /// one is tried against several removed lines.
    news: [(Option<usize>, Tokens<'a>); PAIR_WINDOW],
    matcher: Matcher,
}

impl<'a> Pairing<'a> {
    /// Pairs the removed lines of `piece` with its added lines, both hunk
    /// line indices; indices that aren't `is_line` (markers) are skipped.
    /// `old_line` and `new_line` read a line's tokens. Calls `set(i, j,
    /// removed_emphasis, added_emphasis)` for each pair. Returns the added
    /// line the block's next removed lines go on from.
    fn pair_block(
        &mut self,
        piece: &Piece,
        is_line: impl Fn(usize) -> bool,
        old_line: impl Fn(usize, &mut Tokens<'a>),
        new_line: impl Fn(usize, &mut Tokens<'a>),
        mut set: impl FnMut(usize, usize, Emphasis, Emphasis),
    ) -> usize {
        for (held, _) in &mut self.news {
            *held = None;
        }
        let (added, mut next_plus) = (&piece.added, piece.from);
        for i in piece.removed.clone().filter(|&i| is_line(i)) {
            if next_plus == added.end {
                break;
            }
            old_line(i, &mut self.old);
            for j in (next_plus..added.end)
                .filter(|&j| is_line(j))
                .take(PAIR_WINDOW)
            {
                let (held, new) = &mut self.news[j % PAIR_WINDOW];
                if *held != Some(j) {
                    new_line(j, new);
                    *held = Some(j);
                }
                if let Some((old_emph, new_emph)) = self.matcher.emphasize(&self.old, new) {
                    set(i, j, old_emph, new_emph);
                    next_plus = j + 1;
                    break;
                }
            }
        }
        next_plus
    }
}

/// A line without its terminator.
fn content(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Changed byte ranges within one line.
pub type Emphasis = Vec<Range<usize>>;

/// Diffs pairs of lines, keeping its buffers between pairs.
#[derive(Default)]
struct Matcher {
    removed: Vec<bool>,
    added: Vec<bool>,
    scratch: myers::Scratch,
}

impl Matcher {
    /// Diffs the tokens of two lines. Returns the changed byte ranges of
    /// each, or `None` if the lines are too long or too different to pair.
    fn emphasize(&mut self, old: &Tokens, new: &Tokens) -> Option<(Emphasis, Emphasis)> {
        // Pair when at least 40% of the non-whitespace bytes are shared
        // (delta's default `max-line-distance` of 0.6).
        let enough = |common: usize| common * 5 >= old.solid + new.solid;
        if old.too_long || new.too_long || !old.can_share(new, enough) {
            return None;
        }
        let Self {
            removed,
            added,
            scratch,
        } = self;
        for (flags, tokens) in [(&mut *removed, old), (&mut *added, new)] {
            flags.clear();
            flags.resize(tokens.words.len(), false);
        }
        myers::diff_in(scratch, &old.hashes, &new.hashes, removed, added);
        let mut common = 0;
        for (a, b) in kept(&old.words, removed).zip(kept(&new.words, added)) {
            // Different words of one hash. Lines can be made to have them, and
            // must not show a changed word as unchanged.
            if a.text != b.text {
                return None;
            }
            common += a.solid;
        }
        enough(common).then(|| (ranges(&old.ranges, removed), ranges(&new.ranges, added)))
    }
}

/// The words that aren't changed.
fn kept<'a>(words: &'a [Word<'a>], changed: &'a [bool]) -> impl Iterator<Item = &'a Word<'a>> {
    (words.iter().zip(changed)).filter_map(|(word, &changed)| (!changed).then_some(word))
}

/// Merges the changed tokens into maximal contiguous byte ranges.
fn ranges(tokens: &[Range<usize>], changed: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (r, _) in tokens.iter().zip(changed).filter(|&(_, &c)| c) {
        match out.last_mut() {
            Some(last) if last.end == r.start => last.end = r.end,
            _ => out.push(r.clone()),
        }
    }
    out
}
