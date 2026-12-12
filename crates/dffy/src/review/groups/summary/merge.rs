//! What the readers of a change said, as one.

use std::collections::{HashMap, HashSet};

use super::order::{self, Order};
use super::request::TURNS;
use super::{Described, Summary, Telling, unread};
use crate::review::groups::decisions::raised::{Dropped, Raised};
use crate::review::groups::readers::Reader;
use crate::review::session::plural;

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
        let mut dropped = Dropped::default();
        let (mut unknown, mut unfinished) = (0, 0);
        let mut parts = HashMap::new();
        for telling in tellings() {
            dropped += telling.dropped;
            unknown += telling.unfit[0];
            unfinished += telling.unfit[1];
            for (&part, words) in &telling.parts {
                let part = described.parts[part].clone();
                parts.entry(part).or_insert_with(|| words.clone());
            }
        }
        let unfit = [
            (unknown, "not in the change"),
            (unfinished, "with words missing"),
        ];
        let unfit = unfit.into_iter().filter(|(n, _)| *n > 0);
        let unfit = unfit.map(|(n, why)| format!("{} {why}", plural(n, "part")));

        let mut decisions: Vec<Raised> = Vec::new();
        let mut merged: usize = tellings().map(|telling| telling.merged).sum();
        for raised in tellings().flat_map(|telling| &telling.decisions) {
            match decisions.iter().find(|of| of.repeats(raised)) {
                Some(of) => merged += usize::from(of.words() != raised.words()),
                None => decisions.push(Raised {
                    agent: agent.to_owned(),
                    mark: mark.map(str::to_owned),
                    ..raised.clone()
                }),
            }
        }
        let back: usize = tellings().map(|telling| telling.back.len()).sum();
        let others = [back_words(back), merged_words(merged)];
        let dropped_words = dropped
            .words()
            .into_iter()
            .chain(others.into_iter().flatten());
        // One that raised none yet may still.
        let going = readers.iter().any(|reader| reader.end.is_none());
        let decided = !going && tellings().any(Telling::is_decided);

        let opened = described.read(readers);
        let given = || readers.iter().zip(&described.shares);
        let whole = given().filter(|(reader, _)| reader.is_whole());
        Self {
            agent: agent.to_owned(),
            mark: mark.map(str::to_owned),
            at,
            dropped: unfit.chain(dropped_words).collect(),
            took: None,
            ours: true,
            partial: !readers.iter().all(Reader::is_whole),
            gaps: gaps(readers, described.left),
            text: tellings()
                .find_map(|telling| telling.summary.clone())
                .unwrap_or_default(),
            parts,
            files: described.files.clone(),
            decisions: (decided || !decisions.is_empty()).then_some(decisions),
            unsaid: Vec::new(),
            lost: dropped.decisions(),
            to_read: described.to_read.clone(),
            left_out: described.left_out.clone(),
            unread: unread(&described.to_read, opened.as_deref()),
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
