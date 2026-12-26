//! The decisions an agent raised, as its answer has them and as they're kept.

use std::cmp::Reverse;
use std::ops::{AddAssign, Range};

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::document::Side;

use super::super::answer::{self, side};
use super::super::summary::line;
use super::super::{hash, kept};
use super::settle::Code;
use super::{Kind, MOST, Needs};
use crate::plugin::json::Value;
use crate::review::number;
use crate::review::session::plural;

/// How many pieces of code prove one, and how many lines of each are taken.
const MOST_PROOF: usize = 3;
const MOST_LINES: usize = 40;

/// The most that's kept of the words, in characters.
const MAX_STAKE: usize = 32;
const MAX_SAYS: usize = 200;
const MAX_WRONG: usize = 400;
const MAX_QUESTION: usize = 1000;
const MAX_NOTE: usize = 160;

/// A decision, with the code it was raised on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review::groups) struct Raised {
    pub kind: Kind,
    pub id: String,
    /// Whose it is, and how that agent ran.
    pub agent: String,
    pub mark: Option<String>,
    /// When it was last raised, in RFC 3339; empty where that isn't known.
    pub at: String,
    pub stake: String,
    pub says: String,
    pub wrong: Option<String>,
    pub question: Option<String>,
    pub needs: Needs,
    /// Whether it can be undone once it's out, if its agent said.
    pub undo: Option<bool>,
    /// How bad it is if it's wrong, from 1 to [`WORST`].
    pub harm: usize,
    /// One or more, some of it in what changes.
    pub proof: Vec<Pinned>,
    pub agreed: Agreed,
    /// What else was raised in other words that shows as this, by what's at
    /// stake and what it says.
    pub merged: Vec<(String, String)>,
}

/// Which of a run's two reads raised a decision, and what the other said of
/// its code.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::review::groups) struct Agreed {
    /// A bit for each read that raised it, by its number; none of one that
    /// a run of one read raised.
    pub by: u8,
    /// What the other read said of the same code, when that's the opposite
    /// of this.
    pub against: Option<String>,
    /// What the other read said of it in other words, for the ask that puts
    /// them in order to tell whether that's the opposite. It isn't kept.
    pub twin: Option<String>,
}

impl Agreed {
    /// Both reads raised it.
    pub(in crate::review::groups) fn is_both(&self) -> bool {
        self.by.count_ones() > 1
    }

    /// Only one of two reads raised it.
    pub(in crate::review::groups) fn is_one(&self) -> bool {
        self.by.is_power_of_two() && self.against.is_none()
    }
}

/// The most harm one does, and how much one does that its agent didn't say
/// it of.
pub(in crate::review::groups) const WORST: usize = 5;
const UNSAID: usize = 3;

/// Lines that prove a decision, as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review::groups) struct Pinned {
    /// The file's on that side.
    pub path: String,
    pub side: Side,
    /// The first line, 0-based.
    pub start: usize,
    pub anchor: Anchor,
    pub note: Option<String>,
    /// What changes that they're in; `None` for code that the change leaves
    /// alone.
    pub within: Option<Within>,
}

/// What changes around some lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review::groups) struct Within {
    /// Its file's path now.
    pub path: String,
    /// [`super::super::Entry::id`] of a definition, with the line it
    /// started on, 0-based; `None` for any other line of the file.
    pub definition: Option<(String, usize)>,
}

/// What finds lines by a path as an agent writes it and 0-based numbers;
/// `None` when they aren't there.
pub(in crate::review::groups) type Find<'a> =
    &'a dyn Fn(&str, Side, Range<usize>) -> Option<Pinned>;

/// What of an answer's decisions isn't used, by why.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::review::groups) struct Dropped {
    /// Those without what's at stake, or what happens.
    unfinished: usize,
    /// Those that no line of the change proves.
    unproven: usize,
    /// Those past [`MOST`].
    pub extra: usize,
    /// What it said that can't be read, which may be any.
    pub unread: usize,
    /// Pieces of proof that aren't in the file.
    misplaced: usize,
    /// Those that it took back without saying which of several.
    pub unclear: usize,
}

impl Dropped {
    /// How many decisions aren't used.
    pub(in crate::review::groups) fn decisions(&self) -> usize {
        self.unfinished + self.unproven + self.extra + self.unread
    }

    /// A few words for each reason there is.
    pub(in crate::review::groups) fn words(&self) -> Vec<String> {
        let past = format!("past the first {MOST}");
        [
            (self.unfinished, "decision", "with a part missing"),
            (
                self.unproven,
                "decision",
                "with no line of the change to show",
            ),
            (self.extra, "decision", past.as_str()),
            (self.unread, "line", "of its answer that can't be read"),
            (self.misplaced, "proof", "on no line of the files"),
            (self.unclear, "decision", "taken back, but not which"),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, what, why)| format!("{} {why}", plural(n, what)))
        .collect()
    }
}

impl Dropped {
    /// The most of each of it and `other`.
    pub(in crate::review::groups) fn most(self, other: Self) -> Self {
        Self {
            unfinished: self.unfinished.max(other.unfinished),
            unproven: self.unproven.max(other.unproven),
            extra: self.extra.max(other.extra),
            unread: self.unread.max(other.unread),
            misplaced: self.misplaced.max(other.misplaced),
            unclear: self.unclear.max(other.unclear),
        }
    }
}

impl AddAssign for Dropped {
    fn add_assign(&mut self, other: Self) {
        self.unfinished += other.unfinished;
        self.unproven += other.unproven;
        self.extra += other.extra;
        self.unread += other.unread;
        self.misplaced += other.misplaced;
        self.unclear += other.unclear;
    }
}

/// The decision `value` of an answer, its lines found by `find`, without
/// whose it is.
pub(in crate::review::groups) fn read(
    value: &Value,
    find: Find,
    dropped: &mut Dropped,
) -> Option<Raised> {
    let (Some(stake), Some(says)) = (
        line(value, "stake", MAX_STAKE),
        line(value, "says", MAX_SAYS),
    ) else {
        dropped.unfinished += 1;
        return None;
    };
    let proof = proof(value, find, dropped);
    if proof.iter().all(|pinned| pinned.within.is_none()) {
        dropped.unproven += 1;
        return None;
    }
    let needs = value.get("needs").and_then(Value::as_str);
    let mut raised = Raised {
        kind: Kind::Decision,
        id: String::new(),
        agent: String::new(),
        mark: None,
        at: String::new(),
        stake: short(&stake),
        says,
        wrong: line(value, "wrong", MAX_WRONG),
        question: answer::text(value, "question", MAX_QUESTION),
        needs: if needs.is_some_and(|needs| needs.trim().eq_ignore_ascii_case("fix")) {
            Needs::Fix
        } else {
            Needs::You
        },
        undo: value.get("undo").and_then(yes),
        harm: harm(value).unwrap_or(UNSAID),
        proof,
        agreed: Agreed::default(),
        merged: Vec::new(),
    };
    raised.id = format!("{:016x}", hash(raised.named().as_bytes()));
    Some(raised)
}

/// Whether `value` says yes, or no.
pub(in crate::review::groups) fn yes(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(yes) => Some(*yes),
        Value::String(word) => match word.trim().to_lowercase().as_str() {
            "true" | "yes" => Some(true),
            "false" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// How much harm the decision `value` says it does.
fn harm(value: &Value) -> Option<usize> {
    let harm = match value.get("harm")? {
        Value::String(harm) => harm.trim().parse().ok()?,
        harm => harm.as_usize()?,
    };
    (1..=WORST).contains(&harm).then_some(harm)
}

/// What's at stake, in two words.
fn short(stake: &str) -> String {
    stake
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// What proves the decision `value`: what's in the change first.
fn proof(value: &Value, find: Find, dropped: &mut Dropped) -> Vec<Pinned> {
    let mut out = Vec::new();
    let listed = match value.get("proof") {
        Some(Value::Array(listed)) => listed,
        Some(one) => std::slice::from_ref(one),
        None => &[],
    };
    for value in listed {
        match pinned(value, find) {
            Some(pinned) => out.push(pinned),
            None => dropped.misplaced += 1,
        }
    }
    out.sort_by_key(|pinned: &Pinned| pinned.within.is_none());
    out.truncate(MOST_PROOF);
    out
}

fn pinned(value: &Value, find: Find) -> Option<Pinned> {
    let side = match value.get("side") {
        None | Some(Value::Null) => Side::New,
        Some(Value::String(side)) => match side.trim().to_lowercase().as_str() {
            "new" | "after" | "added" => Side::New,
            "old" | "before" | "removed" => Side::Old,
            _ => return None,
        },
        Some(_) => return None,
    };
    let path = answer::text(value, "path", usize::MAX)?;
    let lines = lines(value)?;
    let lines = lines.start..lines.end.min(lines.start + MOST_LINES);
    let found = find(&path, side, lines)?;
    Some(Pinned {
        note: line(value, "note", MAX_NOTE),
        ..found
    })
}

/// The lines a proof or a page's change names, 0-based: `"12-20"`, `12` or
/// `[12, 20]`, or a `line`.
pub(in crate::review::groups) fn lines(value: &Value) -> Option<Range<usize>> {
    let (first, last) = match value.get("lines").or_else(|| value.get("line"))? {
        Value::String(text) => {
            let (first, last) = text.split_once(['-', '–']).unwrap_or((text, text));
            (first.trim().parse().ok()?, last.trim().parse().ok()?)
        }
        Value::Array(of) => (of.first()?.as_usize()?, of.last()?.as_usize()?),
        only => (only.as_usize()?, only.as_usize()?),
    };
    (first <= last).then_some(())?;
    Some(first.checked_sub(1)?..last)
}

impl Raised {
    /// What isn't a decision, as `kind` says: called `id`, said by `agent`,
    /// with no more than its words and `proof`.
    pub(in crate::review::groups) fn other(
        kind: Kind,
        (id, agent): (String, String),
        (says, wrong): (String, Option<String>),
        proof: Vec<Pinned>,
    ) -> Self {
        Self {
            stake: kind.stake(),
            kind,
            id,
            agent,
            mark: None,
            at: String::new(),
            says,
            wrong,
            question: None,
            needs: Needs::Fix,
            undo: None,
            harm: UNSAID,
            proof,
            agreed: Agreed::default(),
            merged: Vec::new(),
        }
    }

    /// What it's told from others by. Its line is part of that: code that
    /// reads alike elsewhere is another's.
    fn named(&self) -> String {
        let first = &self.proof[0];
        let code = first.anchor.lines.join("\n");
        let (stake, path) = (self.stake.to_lowercase(), &first.path);
        format!("{stake}\n{path}\n{:?} {}\n{code}", first.side, first.start)
    }

    /// A digest of what it says, whatever its case and its punctuation:
    /// what someone decided was of that.
    pub(in crate::review::groups) fn words(&self) -> u64 {
        let wrong = self.wrong.as_deref().unwrap_or_default();
        let all = format!("{}\n{wrong}", self.says).to_lowercase();
        let words = all.split(|c: char| !c.is_alphanumeric());
        let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
        hash(format!("{} {:?}", words.join(" "), self.undo).as_bytes())
    }

    /// A digest of the code that proves it, as it was.
    pub(super) fn digest(&self) -> u64 {
        digest(self.proof.iter().map(|pinned| {
            let path = pinned.path.as_bytes().as_bstr();
            (path, pinned.side, pinned.anchor.lines.clone())
        }))
    }

    /// Whether `stake` is what's at stake.
    pub(in crate::review::groups) fn is_called(&self, stake: &str) -> bool {
        self.stake.to_lowercase() == short(stake).to_lowercase()
    }

    /// What its place among others goes by, the first first: what can't be
    /// undone, then what does the most harm. Of the same, as it was raised.
    pub(in crate::review::groups) fn rank(&self) -> impl Ord + use<> {
        let undone = self.undo != Some(false);
        (undone, Reverse(self.harm))
    }

    /// The path of the file of the change that the first of its proof is in.
    pub(in crate::review::groups) fn file(&self) -> &str {
        let within = self.proof[0].within.as_ref();
        within.map_or(&self.proof[0].path, |within| &within.path)
    }

    /// Whether it may be the same as `other`, which takes someone who reads
    /// both to tell: they show some of the same lines, or what's at stake
    /// and the file are the same.
    pub(in crate::review::groups) fn is_like(&self, other: &Self) -> bool {
        self.any_proof(other, Pinned::meets)
            || (self.is_called(&other.stake) && self.file() == other.file())
    }

    /// Whether an agent that puts them in order can say it's the same as
    /// `other`: [`Raised::is_like`], or what's at stake is the same, whatever
    /// code shows it, as one where something is kept and one that turns that
    /// on.
    pub(in crate::review::groups) fn may_be(&self, other: &Self) -> bool {
        self.is_like(other) || self.is_called(&other.stake)
    }

    /// Whether it's `other` said again in one run: what's at stake is the
    /// same, and they show some of the same lines of what changes.
    pub(in crate::review::groups) fn repeats(&self, other: &Self) -> bool {
        let same = |a: &Pinned, b: &Pinned| a.within.is_some() && b.within.is_some() && a.meets(b);
        self.is_called(&other.stake) && self.any_proof(other, same)
    }

    /// Whether what's at stake is the same as for `other`, in one of the
    /// same definitions.
    fn shares_definition(&self, other: &Self) -> bool {
        let same = |a: &Pinned, b: &Pinned| match (&a.within, &b.within) {
            (Some(a), Some(b)) => {
                let id = |of: &Within| of.definition.as_ref().map(|(id, _)| id.clone());
                a.path == b.path && id(a).is_some() && id(a) == id(b)
            }
            _ => false,
        };
        self.is_called(&other.stake) && self.any_proof(other, same)
    }

    fn any_proof(&self, other: &Self, is: impl Fn(&Pinned, &Pinned) -> bool) -> bool {
        let mut proof = self.proof.iter();
        proof.any(|a| other.proof.iter().any(|b| is(a, b)))
    }

    pub(in crate::review::groups) fn value(&self) -> Value {
        let mut fields = vec![
            ("id", kept::string(&self.id)),
            ("agent", kept::string(&self.agent)),
            ("at", kept::string(&self.at)),
            ("stake", kept::string(&self.stake)),
            ("says", kept::string(&self.says)),
            ("fix", Value::Bool(self.needs == Needs::Fix)),
            ("harm", number(self.harm)),
        ];
        fields.extend(self.undo.map(|undo| ("undo", Value::Bool(undo))));
        let more = [
            ("wrong", &self.wrong),
            ("question", &self.question),
            ("mark", &self.mark),
        ];
        for (key, text) in more {
            fields.extend(text.as_deref().map(|text| (key, kept::string(text))));
        }
        let proof = self.proof.iter().map(Pinned::value);
        fields.push(("proof", Value::Array(proof.collect())));
        if self.agreed.by != 0 {
            let reads = (0..8).filter(|read| self.agreed.by >> read & 1 == 1);
            fields.push(("reads", Value::Array(reads.map(number).collect())));
        }
        let against = self.agreed.against.as_deref();
        fields.extend(against.map(|says| ("against", kept::string(says))));
        if !self.merged.is_empty() {
            let merged = self.merged.iter().map(|(stake, says)| {
                kept::object(vec![
                    ("stake", kept::string(stake)),
                    ("says", kept::string(says)),
                ])
            });
            fields.push(("merged", Value::Array(merged.collect())));
        }
        kept::object(fields)
    }

    /// Shows `other` as this: what it was raised as goes with it, but for
    /// what this says itself or lists already.
    pub(in crate::review::groups) fn take_in(&mut self, other: Self) {
        let titles = std::iter::once((other.stake, other.says)).chain(other.merged);
        for title in titles {
            let own =
                (title.0 == self.stake && title.1 == self.says) || self.merged.contains(&title);
            if !own {
                self.merged.push(title);
            }
        }
    }

    /// Whether it shows some of the same lines as `other`.
    pub(in crate::review::groups) fn meets(&self, other: &Self) -> bool {
        self.any_proof(other, Pinned::meets)
    }

    pub(in crate::review::groups) fn decode(value: &Value) -> Option<Self> {
        let proof = kept::list(value, "proof", Pinned::decode)?;
        (!proof.is_empty()).then_some(())?;
        Some(Self {
            kind: Kind::Decision,
            id: kept::text(value, "id")?,
            agent: kept::text(value, "agent")?,
            mark: kept::text(value, "mark"),
            at: kept::text(value, "at").unwrap_or_default(),
            stake: kept::text(value, "stake")?,
            says: kept::text(value, "says")?,
            wrong: kept::text(value, "wrong"),
            question: kept::text(value, "question"),
            needs: match value.get("fix")? {
                Value::Bool(true) => Needs::Fix,
                _ => Needs::You,
            },
            undo: value.get("undo").and_then(yes),
            harm: harm(value).unwrap_or(UNSAID),
            proof,
            // One kept before a run had two reads says neither.
            agreed: Agreed {
                by: (value
                    .get("reads")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten())
                .filter_map(Value::as_usize)
                .filter(|&read| read < 8)
                .fold(0, |by, read| by | 1u8 << read),
                against: kept::text(value, "against"),
                twin: None,
            },
            // One kept before these were says none.
            merged: kept::list(value, "merged", |of| {
                Some((kept::text(of, "stake")?, kept::text(of, "says")?))
            })
            .unwrap_or_default(),
        })
    }
}

/// A decision that another run raised too, so that what the user did about
/// it holds still.
pub(in crate::review::groups) struct Carried {
    pub id: String,
    /// The digest its code has now, as it was raised before.
    pub was: u64,
    /// And as it is now.
    pub digest: u64,
}

/// Has each of `raised` be the one of those raised `earlier` that it's the
/// same as, and gives those that are, whose code is in `code` now: it shows
/// some of the same lines, or else lines of the same definition. Of several
/// it's the one that says the same.
pub(in crate::review::groups) fn follow<'a>(
    raised: &mut [Raised],
    earlier: impl Iterator<Item = &'a Raised>,
    code: &mut Code,
) -> Vec<Carried> {
    let earlier: Vec<(&Raised, Raised)> = earlier.map(|was| (was, code.moved(was))).collect();
    let mut left = vec![true; earlier.len()];
    let mut follows = vec![None; raised.len()];
    let same: [fn(&Raised, &Raised) -> bool; 3] = [
        |a, b| a.words() == b.words() && (a.repeats(b) || a.shares_definition(b)),
        Raised::repeats,
        Raised::shares_definition,
    ];
    for is in same {
        for (raised, follows) in raised.iter().zip(&mut follows) {
            if follows.is_none() {
                let mut all = (0..earlier.len()).filter(|&at| left[at]);
                *follows = all.find(|&at| is(raised, &earlier[at].1));
                if let Some(at) = *follows {
                    left[at] = false;
                }
            }
        }
    }
    let mut carried = Vec::new();
    for (raised, follows) in raised.iter_mut().zip(follows) {
        let Some(at) = follows else {
            // What was decided of another isn't of this one.
            while earlier.iter().any(|(was, _)| was.id == raised.id) {
                raised.id.push('+');
            }
            continue;
        };
        let was = earlier[at].0;
        raised.id.clone_from(&was.id);
        if let Some(now) = code.settle(was) {
            carried.push(Carried {
                id: was.id.clone(),
                was: now.digest,
                digest: raised.digest(),
            });
        }
    }
    carried
}

/// A digest of these lines, each piece of them in its file's side.
pub(super) fn digest<'a>(of: impl Iterator<Item = (&'a BStr, Side, Vec<String>)>) -> u64 {
    let mut text = Vec::new();
    for (path, side, lines) in of {
        text.extend_from_slice(path);
        text.push(match side {
            Side::Old => b'-',
            Side::New => b'+',
        });
        for line in lines {
            text.extend_from_slice(line.as_bytes());
            text.push(b'\n');
        }
        text.push(0);
    }
    hash(&text)
}

impl Pinned {
    /// Whether they're some of the same lines as `other`.
    fn meets(&self, other: &Self) -> bool {
        let lines = |of: &Self| of.start..of.start + of.anchor.lines.len();
        (&self.path, self.side) == (&other.path, other.side)
            && lines(self).start < lines(other).end
            && lines(other).start < lines(self).end
    }

    pub(in crate::review::groups) fn value(&self) -> Value {
        let list = |lines: &[String]| {
            let lines = lines.iter().map(|line| kept::string(line));
            Value::Array(lines.collect())
        };
        let side = match self.side {
            Side::Old => "old",
            Side::New => "new",
        };
        let mut fields = vec![
            ("path", kept::string(&self.path)),
            ("side", kept::string(side)),
            ("start", number(self.start)),
            ("before", list(&self.anchor.before)),
            ("lines", list(&self.anchor.lines)),
            ("after", list(&self.anchor.after)),
        ];
        let note = self.note.as_deref();
        fields.extend(note.map(|note| ("note", kept::string(note))));
        if let Some(within) = &self.within {
            let mut of = vec![("path", kept::string(&within.path))];
            if let Some((id, start)) = &within.definition {
                of.extend([("id", kept::string(id)), ("start", number(*start))]);
            }
            fields.push(("within", kept::object(of)));
        }
        kept::object(fields)
    }

    pub(in crate::review::groups) fn decode(value: &Value) -> Option<Self> {
        let list = |key| kept::list(value, key, |line| line.as_str().map(str::to_owned));
        let anchor = Anchor {
            before: list("before")?,
            lines: list("lines")?,
            after: list("after")?,
        };
        (!anchor.lines.is_empty()).then_some(())?;
        Some(Self {
            path: kept::text(value, "path")?,
            side: side(value)?,
            start: value.get("start")?.as_usize()?,
            anchor,
            note: kept::text(value, "note"),
            within: match value.get("within") {
                Some(of) => Some(Within {
                    path: kept::text(of, "path")?,
                    definition: kept::text(of, "id").zip(of.get("start").and_then(Value::as_usize)),
                }),
                None => None,
            },
        })
    }
}
