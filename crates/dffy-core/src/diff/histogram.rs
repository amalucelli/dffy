//! Histogram diff, following git's `xhistogram.c`: find the longest common
//! region seeded by the rarest lines of the old side, split around it, and
//! repeat on both halves. When every common line is too frequent to seed a
//! region, the range goes to Myers, as git does.
//!
//! Each search reads its whole range, so a large file whose edits split off
//! a little at a time would take quadratic time in git's version. Here a diff
//! that has read more than [`Limits::exact`] lines splits around every region
//! as good as the best one at once, and past [`Limits::total`] the ranges
//! left go to Myers.

use std::ops::Range;

use super::myers;

/// Lines occurring more often than this in the old range can't seed a region
/// (git's `max_chain_length`).
const MAX_CHAIN_LEN: u32 = 64;

const NONE: u32 = u32::MAX;

/// How many lines the searches of one diff may read.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Up to here the regions found are git's.
    pub(super) exact: usize,
    /// Past here nothing more is searched.
    pub(super) total: usize,
}

impl Limits {
    /// The limits for two sides of `lines` lines in all. Splits that land
    /// evenly read each line about 2 ln(regions) times, under 30 for a
    /// million regions. The constants keep files small enough for a quadratic
    /// search to take milliseconds the same as git's.
    fn new(lines: usize) -> Self {
        Self {
            exact: (4 * lines).max(1 << 21),
            total: (32 * lines).max(1 << 23),
        }
    }
}

pub(super) fn diff(
    before: &[u32],
    after: &[u32],
    tokens: usize,
    removed: &mut [bool],
    added: &mut [bool],
) {
    let limits = Limits::new(before.len() + after.len());
    diff_within(before, after, tokens, removed, added, limits);
}

/// [`diff`] with its limits given. Returns how many lines the searches read.
pub(super) fn diff_within(
    before: &[u32],
    after: &[u32],
    tokens: usize,
    removed: &mut [bool],
    added: &mut [bool],
    limits: Limits,
) -> usize {
    let mut h = Histogram {
        before,
        after,
        count: vec![0; tokens],
        first: vec![NONE; tokens],
        next: vec![NONE; before.len()],
        ties: Vec::new(),
    };
    let mut left = vec![(0..before.len(), 0..after.len())];
    let mut read = h.split::<false>(&mut left, 0, limits.exact, removed, added);
    if !left.is_empty() {
        read = h.split::<true>(&mut left, read, limits.total, removed, added);
    }
    for (a, b) in left {
        h.myers(a, b, removed, added);
    }
    read
}

enum Lcs {
    /// Common lines exist, but all occur too often in the old range.
    Fallback,
    /// No line is common to both ranges.
    None,
    /// The region to split around, before those in [`Histogram::ties`].
    Found(Region),
}

/// Equal lines: `len` of them, from `a` in the old side and `b` in the new.
struct Region {
    a: usize,
    b: usize,
    len: usize,
}

struct Histogram<'a> {
    before: &'a [u32],
    after: &'a [u32],
    /// Occurrences of each token in the old range being searched.
    count: Vec<u32>,
    /// First position of each token in that range; `next` chains the rest in
    /// ascending order. Both are cleared after each search.
    first: Vec<u32>,
    next: Vec<u32>,
    /// The regions after the last search's best that are as good, in order on
    /// both sides.
    ties: Vec<Region>,
}

impl Histogram<'_> {
    /// Diffs the ranges in `left`, splitting each around its best region, or
    /// with `TIES` around every region as good. `read` is how many lines the
    /// searches have read; returns the new count. Stops once it's past `limit`,
    /// with the ranges not yet diffed in `left`.
    fn split<const TIES: bool>(
        &mut self,
        left: &mut Vec<(Range<usize>, Range<usize>)>,
        mut read: usize,
        limit: usize,
        removed: &mut [bool],
        added: &mut [bool],
    ) -> usize {
        while read <= limit
            && let Some((a, b)) = left.pop()
        {
            if a.is_empty() {
                added[b].fill(true);
                continue;
            }
            if b.is_empty() {
                removed[a].fill(true);
                continue;
            }
            read += a.len() + b.len();
            match self.find_lcs::<TIES>(a.clone(), b.clone()) {
                Lcs::Fallback => self.myers(a, b, removed, added),
                Lcs::None => {
                    removed[a].fill(true);
                    added[b].fill(true);
                }
                Lcs::Found(best) => {
                    left.push((a.start..best.a, b.start..best.b));
                    let (mut a0, mut b0) = (best.a + best.len, best.b + best.len);
                    if TIES {
                        for region in &self.ties {
                            left.push((a0..region.a, b0..region.b));
                            (a0, b0) = (region.a + region.len, region.b + region.len);
                        }
                    }
                    left.push((a0..a.end, b0..b.end));
                }
            }
        }
        read
    }

    /// Finds the best region of the two ranges, and with `TIES` puts those
    /// after it that are as long and as rare in [`Self::ties`].
    fn find_lcs<const TIES: bool>(&mut self, a: Range<usize>, b: Range<usize>) -> Lcs {
        let (before, after) = (self.before, self.after);
        for i in a.clone().rev() {
            let t = before[i] as usize;
            self.next[i] = self.first[t];
            self.first[t] = pos(i);
            self.count[t] = self.count[t].saturating_add(1);
        }

        let mut best: Option<Region> = None;
        let mut best_len = 0;
        let mut best_cnt = MAX_CHAIN_LEN;
        let mut has_common = false;
        let mut bi = b.start;
        while bi < b.end {
            let t = after[bi] as usize;
            let cnt = self.count[t];
            let mut b_next = bi + 1;
            if cnt == 0 {
                bi = b_next;
                continue;
            }
            has_common = true;
            if cnt > best_cnt {
                bi = b_next;
                continue;
            }
            let mut ai = self.first[t] as usize;
            loop {
                let (mut a0, mut b0, mut rc) = (ai, bi, cnt);
                while a0 > a.start && b0 > b.start && before[a0 - 1] == after[b0 - 1] {
                    a0 -= 1;
                    b0 -= 1;
                    if rc > 1 {
                        rc = rc.min(self.count[before[a0] as usize]);
                    }
                }
                let (mut a1, mut b1) = (ai + 1, bi + 1);
                while a1 < a.end && b1 < b.end && before[a1] == after[b1] {
                    if rc > 1 {
                        rc = rc.min(self.count[before[a1] as usize]);
                    }
                    a1 += 1;
                    b1 += 1;
                }
                b_next = b_next.max(b1);
                let len = a1 - a0;
                if len > best_len || rc < best_cnt {
                    if TIES {
                        self.ties.clear();
                    }
                    best = Some(Region { a: a0, b: b0, len });
                    best_len = len;
                    best_cnt = rc;
                } else if TIES
                    && (len, rc) == (best_len, best_cnt)
                    && (self.ties.last().or(best.as_ref()))
                        .is_some_and(|last| a0 >= last.a + last.len && b0 >= last.b + last.len)
                {
                    self.ties.push(Region { a: a0, b: b0, len });
                }
                let mut np = self.next[ai];
                while np != NONE && (np as usize) < a1 {
                    np = self.next[np as usize];
                }
                if np == NONE {
                    break;
                }
                ai = np as usize;
            }
            bi = b_next;
        }

        for i in a {
            let t = before[i] as usize;
            self.count[t] = 0;
            self.first[t] = NONE;
        }

        match best {
            Some(best) => Lcs::Found(best),
            None if has_common => Lcs::Fallback,
            None => Lcs::None,
        }
    }

    /// Diffs the two ranges with Myers. A line the other range lacks is
    /// changed whatever Myers finds, and its time grows with the changes, so
    /// it runs on the other lines alone.
    #[inline(never)]
    fn myers(
        &mut self,
        a: Range<usize>,
        b: Range<usize>,
        removed: &mut [bool],
        added: &mut [bool],
    ) {
        let (before, after) = (self.before, self.after);
        let old = shared(before, a.clone(), &after[b.clone()], &mut self.count);
        let new = shared(after, b.clone(), &before[a.clone()], &mut self.count);
        let ids =
            |side: &[u32], kept: &[usize]| -> Vec<u32> { kept.iter().map(|&i| side[i]).collect() };
        let mut old_changed = vec![false; old.len()];
        let mut new_changed = vec![false; new.len()];
        myers::diff(
            &ids(before, &old),
            &ids(after, &new),
            &mut old_changed,
            &mut new_changed,
        );
        for (flags, range, kept, changed) in
            [(removed, a, old, old_changed), (added, b, new, new_changed)]
        {
            flags[range].fill(true);
            for (i, changed) in kept.into_iter().zip(changed) {
                flags[i] = changed;
            }
        }
    }
}

/// The positions in `range` of `side` whose token is also in `other`.
/// `count` is scratch space, zero for every token before and after.
fn shared(side: &[u32], range: Range<usize>, other: &[u32], count: &mut [u32]) -> Vec<usize> {
    for &t in other {
        count[t as usize] = 1;
    }
    let kept = range.filter(|&i| count[side[i] as usize] != 0).collect();
    for &t in other {
        count[t as usize] = 0;
    }
    kept
}

#[expect(
    clippy::expect_used,
    reason = "positions index a side's lines, and 2^32 lines take at least 4 GiB of text; sides read from git stop at MAX_DIFF_BYTES (64 MiB), other callers aren't capped"
)]
fn pos(i: usize) -> u32 {
    u32::try_from(i).expect("fewer than 2^32 lines")
}
