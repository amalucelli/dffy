//! What the readers of a change said, as one.

use std::collections::{HashMap, HashSet};

use super::order::{self, Order};
use super::request::TURNS;
use super::{Described, Summary, Telling, unread};
use crate::review::groups::decisions::raised::{Agreed, Dropped, Raised};
use crate::review::groups::readers::Reader;
use crate::review::session::plural;

/// What one read of a change couldn't use.
#[derive(Clone, Default)]
struct Counted {
    dropped: Dropped,
    /// Parts not in the change, and with words missing.
    unfit: [usize; 2],
    /// Decisions said again in other words, and taken back.
    merged: usize,
    back: usize,
}

impl Reader {
    /// Whether it said all it was to.
    fn is_whole(&self) -> bool {
        matches!(self.end, Some(Ok(_))) && self.telling.is_decided()
    }
}

impl Summary {
    /// What `readers` of what was `described` say so far, `by` being their
    /// agent's name and its mark, and `at` when.
    pub(in crate::review::groups) fn of(
        readers: &[Reader],
        described: &Described,
        (agent, mark): (&str, Option<&str>),
        at: String,
    ) -> Self {
        let tellings = || readers.iter().map(|reader| &reader.telling);
        // Each read counts what it couldn't use, and two reads of the same
        // files likely miss the same: the one that counts the most is taken.
        let reads = readers
            .iter()
            .map(|reader| reader.read + 1)
            .max()
            .unwrap_or(1);
        let mut counted = vec![Counted::default(); reads];
        let mut parts = HashMap::new();
        for reader in readers {
            let counted = &mut counted[reader.read];
            let telling = &reader.telling;
            counted.dropped += telling.dropped;
            counted.unfit[0] += telling.unfit[0];
            counted.unfit[1] += telling.unfit[1];
            counted.merged += telling.merged;
            counted.back += telling.back.len();
            for (&part, words) in &telling.parts {
                let part = described.parts[part].clone();
                parts.entry(part).or_insert_with(|| words.clone());
            }
        }
        let most = |of: fn(&Counted) -> usize| counted.iter().map(of).max().unwrap_or(0);
        let (unknown, unfinished) = (most(|of| of.unfit[0]), most(|of| of.unfit[1]));
        let dropped = (counted.iter()).fold(Dropped::default(), |most, of| most.most(of.dropped));
        let unfit = [
            (unknown, "not in the change"),
            (unfinished, "with words missing"),
        ];
        let unfit = unfit.into_iter().filter(|(n, _)| *n > 0);
        let unfit = unfit.map(|(n, why)| format!("{} {why}", plural(n, "part")));

        let (decisions, merged) = raised(readers, (agent, mark));
        let merged = merged + most(|of| of.merged);
        let others = [back_words(most(|of| of.back)), merged_words(merged)];
        let dropped_words = dropped
            .words()
            .into_iter()
            .chain(others.into_iter().flatten());
        // One that raised none yet may still.
        let going = readers.iter().any(|reader| reader.end.is_none());
        let decided = !going && tellings().any(Telling::is_decided);

        let opened = described.read(readers);
        let [given, seen] = described.given(readers);
        let whole = (readers.iter().filter(|reader| reader.is_whole()))
            .filter_map(|reader| Some((reader, described.shares.get(reader.share)?)));
        Self {
            agent: agent.to_owned(),
            mark: mark.map(str::to_owned),
            at,
            dropped: unfit.chain(dropped_words).collect(),
            took: None,
            ours: true,
            partial: !readers.iter().all(Reader::is_whole),
            reads: Some(
                (0..reads)
                    .filter(|&read| {
                        let mut of = readers.iter().filter(|reader| reader.read == read);
                        of.all(Reader::is_whole)
                    })
                    .count(),
            ),
            gaps: gaps(readers, described.left),
            text: tellings()
                .find_map(|telling| telling.summary.clone())
                .unwrap_or_default(),
            parts,
            files: described.files.clone(),
            decisions: (decided || !decisions.is_empty()).then_some(decisions),
            unsaid: Vec::new(),
            gone: Vec::new(),
            lost: dropped.decisions(),
            to_read: described.to_read.clone(),
            left_out: described.left_out.clone(),
            unread: unread(&described.to_read, opened.as_deref()),
            given: opened.as_ref().map(|_| given),
            seen: opened.as_ref().map(|_| seen),
            opened,
            covered: whole.flat_map(|(_, files)| files.iter().cloned()).collect(),
        }
    }

    /// Adds what `before` says of the files that weren't given to anyone
    /// now, as they're what they were then, but for what there is to decide
    /// ([`Summary::keep_of`]).
    pub(in crate::review::groups) fn rest(&mut self, before: &Self, described: &Described) {
        let given: HashSet<&String> = described.shares.iter().flatten().collect();
        let rest = |path: &&String| self.files.contains_key(*path) && !given.contains(path);
        let covered: Vec<String> = before.covered.iter().filter(rest).cloned().collect();
        // What wasn't given again is none of those opened now.
        self.opened = match (self.opened.take(), &before.opened) {
            (Some(mut opened), Some(before)) => {
                let now: HashSet<String> = opened.iter().cloned().collect();
                let rest = before.iter().filter(rest);
                opened.extend(rest.filter(|path| !now.contains(*path)).cloned());
                Some(opened)
            }
            _ => None,
        };
        self.unread = unread(&self.to_read, self.opened.as_deref());
        for (now, before) in [
            (&mut self.given, &before.given),
            (&mut self.seen, &before.seen),
        ] {
            *now = match (now.take(), before) {
                (Some(mut now), Some(before)) => {
                    now.extend(before.iter().filter(rest).cloned());
                    Some(now)
                }
                _ => None,
            };
        }
        self.covered.extend(covered);
        if self.text.is_empty() {
            self.text.clone_from(&before.text);
        }
        for (part, words) in &before.parts {
            let part = self.parts.entry(part.clone());
            part.or_insert_with(|| words.clone());
        }
    }

    /// Ends it: puts what's to decide as `order` says ([`order::put`]).
    pub(in crate::review::groups) fn end(&mut self, order: Option<&Order>) {
        let Some(decisions) = &mut self.decisions else {
            self.dropped.push("no word on what to decide".to_owned());
            return;
        };
        let (lost, merged) = order::put(decisions, order);
        if lost > 0 {
            let words = format!("{} left out", plural(lost, "decision"));
            self.dropped.push(words);
        }
        self.dropped.extend(merged_words(merged));
        self.lost += lost;
    }
}

/// What `readers` raised, as one list, `by` being whose it is: each with
/// which of two reads raised it. With how many one read said again in other
/// words.
fn raised(readers: &[Reader], (agent, mark): (&str, Option<&str>)) -> (Vec<Raised>, usize) {
    let mut decisions: Vec<Raised> = Vec::new();
    let mut merged = 0;
    // Of one read only, it says nothing which raised it.
    let two = readers.iter().any(|reader| reader.read > 0);
    let all = readers.iter().flat_map(|reader| {
        let read = 1u8 << reader.read.min(7);
        let of = reader.telling.decisions.iter();
        of.map(move |raised| (read, reader.share, raised))
    });
    // The share of each, as the first that raised it was given.
    let mut shares = Vec::new();
    for (read, share, raised) in all {
        // Two reads agree only of what both were given: the same share's.
        let repeated = (0..decisions.len()).filter(|&at| decisions[at].repeats(raised));
        let at =
            (repeated.clone().find(|&at| shares[at] == share)).or_else(|| repeated.clone().next());
        match at.map(|at| (&mut decisions[at], shares[at] == share)) {
            Some((of, true)) if two && of.agreed.by & read == 0 => {
                of.agreed.by |= read;
                if of.words() != raised.words() {
                    of.agreed.twin = Some(raised.says.clone());
                }
            }
            Some((of, _)) => merged += usize::from(of.words() != raised.words()),
            None => {
                shares.push(share);
                decisions.push(Raised {
                    agent: agent.to_owned(),
                    mark: mark.map(str::to_owned),
                    agreed: Agreed {
                        by: if two { read } else { 0 },
                        ..Agreed::default()
                    },
                    ..raised.clone()
                });
            }
        }
    }
    // Which read raised it says nothing until both reads of its share said
    // all they would: the other may raise it still, or never got to.
    let whole = |share: usize| {
        let mut of = readers.iter().filter(|reader| reader.share == share);
        of.clone().count() > 1 && of.all(Reader::is_whole)
    };
    for (raised, &share) in decisions.iter_mut().zip(&shares) {
        if !whole(share) {
            raised.agreed = Agreed::default();
        }
    }
    (decisions, merged)
}

/// What's said of decisions that show as one with another.
fn merged_words(merged: usize) -> Option<String> {
    let words = format!("{} shown as one with another", plural(merged, "decision"));
    (merged > 0).then_some(words)
}

/// What's said of those their agent took back.
fn back_words(back: usize) -> Option<String> {
    let words = format!("{} it took back", plural(back, "decision"));
    (back > 0).then_some(words)
}

/// What of the change nobody read, and why, `left` files being too many for
/// anyone.
fn gaps(readers: &[Reader], left: usize) -> Vec<String> {
    let mut out = Vec::new();
    let failed = readers.iter().filter_map(|reader| match &reader.end {
        Some(Err(why)) => Some(why),
        _ => None,
    });
    let failed: Vec<&String> = failed.collect();
    if let [why, ..] = failed[..]
        && readers.len() > 1
    {
        let (n, of) = (failed.len(), readers.len());
        out.push(format!("{n} of {of} readers failed: {why}"));
    }
    // Of what one read alone said, nothing says whether the other agrees.
    let shares = readers
        .iter()
        .map(|reader| reader.share + 1)
        .max()
        .unwrap_or(0);
    let once = (0..shares).filter(|&share| {
        let of = readers.iter().filter(|reader| reader.share == share);
        let failed = of
            .clone()
            .filter(|reader| matches!(reader.end, Some(Err(_))));
        of.count() > 1 && failed.count() == 1
    });
    match (once.count(), shares) {
        (0, _) => {}
        (_, 1) => out.push("read once, as the other read failed".to_owned()),
        _ => out.push("some of it read once, as its other read failed".to_owned()),
    }
    let out_of_turns = readers.iter().filter(|reader| reader.out_of_turns).count();
    match (out_of_turns, readers.len()) {
        (0, _) => {}
        (_, 1) => out.push(format!("the agent ran out of its {TURNS} turns")),
        (n, of) => out.push(format!("{n} of {of} readers ran out of its {TURNS} turns")),
    }
    if left > 0 {
        let files = plural(left, "file");
        out.push(format!("no reader had room for {files}"));
    }
    out
}
