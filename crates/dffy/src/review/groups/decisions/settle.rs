//! What's so of the decisions on a diff now: where the code that proves each
//! is, whether it's as it was, and which went with it.

use std::collections::HashMap;
use std::ops::Range;

use dffy_core::annotation::{self, Anchor, Place};
use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::Text;
use dffy_core::document::Side;
use dffy_core::git::{MAX_DIFF_BYTES, Repo, Snapshot};

use super::raised::{Pinned, Raised, digest};
use super::{Agreement, Decision, Kind, Proof, State};
use crate::review::groups::findings::{Others, Since};
use crate::review::groups::summary::{Now, Summary};

/// The diff as it is now, for [`Settled::read`].
pub(crate) struct Basis<'a> {
    pub repo: &'a Repo,
    /// Its old and its new side; `None` outside git, where no code is read.
    pub snapshots: Option<[Snapshot; 2]>,
    /// Every change of it.
    pub now: &'a [Now<'a>],
}

/// What's so of the decisions on a diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Settled {
    /// Which they are; `None` before an agent raised any.
    of: Option<Which>,
    /// Those whose code is still there, none of them decided yet.
    pub(super) decisions: Vec<Decision>,
    /// Those that went with their code, as it was when they were raised.
    pub(super) gone: Vec<Decision>,
    /// How many files changed since the agent answered.
    pub(super) files: usize,
    /// What was found and what was asked for, each as it is now: `None`
    /// where its code isn't in the change.
    others: Vec<(One, Option<Decision>)>,
    /// What the checks that were made don't tell of.
    pub(crate) since: Vec<Since>,
}

/// Some decisions, and when their agent said so.
type Which = (String, Vec<One>);

/// One of them, with digests of its code as it was and of what it says.
type One = (String, [u64; 2]);

fn one(raised: &Raised) -> One {
    (raised.id.clone(), [raised.digest(), raised.words()])
}

fn which(summary: &Summary) -> Option<Which> {
    summary.raised()?;
    let all = summary.all().map(|(of, _)| one(of));
    Some((summary.at.clone(), all.collect()))
}

impl Settled {
    /// Those that the agent of `summary` raised, and the `others` there are.
    /// It reads the code of each, so it's work for another thread than one
    /// that draws.
    pub(crate) fn read(basis: &Basis, summary: Option<&Summary>, others: &Others) -> Self {
        let summary = summary.and_then(|summary| Some((summary, which(summary)?)));
        if summary.is_none() && others.is_empty() {
            return Self::default();
        }
        let since = others.since(basis.now);
        let load = loader(basis.repo, basis.snapshots);
        let changes = basis.now.iter().map(|now| {
            let path = now.entry.path.to_str_lossy().into_owned();
            (path, now.entry.id.as_str(), now.start)
        });
        let mut code = Code::new(&load, changes);
        let others = others.raised.iter().map(|of| (one(of), code.settle(of)));
        let others = others.collect();
        let Some((summary, of)) = summary else {
            return Self {
                others,
                since,
                ..Self::default()
            };
        };
        let (mut decisions, mut gone) = (Vec::new(), Vec::new());
        for (raised, unsaid) in summary.all() {
            match code.settle(raised) {
                Some(settled) => decisions.push(Decision { unsaid, ..settled }),
                None => gone.push(as_raised((raised, unsaid))),
            }
        }
        Self {
            gone,
            of: Some(of),
            files: summary.changed_since(basis.now),
            decisions,
            others,
            since,
        }
    }

    /// Whether it's of what the agent of `summary` raised.
    pub(super) fn is_of(&self, summary: Option<&Summary>) -> bool {
        self.of == summary.and_then(which)
    }
}

/// `raised`, which was found or asked for, its code where `settled` has it,
/// or until it was looked for as it was. `None` when that isn't in the
/// change; what was asked for is listed without it.
pub(super) fn other(raised: &Raised, settled: Option<&Settled>) -> Option<Decision> {
    let of = one(raised);
    let known = settled.and_then(|settled| settled.others.iter().find(|(was, _)| *was == of));
    let now = match known {
        Some((_, now)) => now.clone(),
        None => Some(as_raised((raised, false))),
    };
    match (&raised.kind, now) {
        (Kind::Asked(_), None) => Some(Decision {
            proof: Vec::new(),
            ..as_raised((raised, false))
        }),
        // Who found it and what they know may be more since.
        (_, now) => now.map(|now| Decision {
            kind: raised.kind.clone(),
            agent: raised.agent.clone(),
            at: raised.at.clone(),
            ..now
        }),
    }
}

/// `raised`, its code as it was then.
pub(super) fn as_raised((raised, unsaid): (&Raised, bool)) -> Decision {
    Decision {
        unsaid,
        ..decision(
            raised,
            raised.proof.iter().map(was).collect(),
            raised.digest(),
        )
    }
}

/// `pinned` as it was then.
fn was(pinned: &Pinned) -> Proof {
    Proof {
        path: pinned.path.as_str().into(),
        side: pinned.side,
        lines: pinned.start..pinned.start + pinned.anchor.lines.len(),
        note: pinned.note.clone(),
        code: pinned.anchor.clone(),
        gone: false,
    }
}

fn decision(raised: &Raised, proof: Vec<Proof>, digest: u64) -> Decision {
    Decision {
        kind: raised.kind.clone(),
        id: raised.id.clone(),
        stake: raised.stake.clone(),
        says: raised.says.clone(),
        wrong: raised.wrong.clone(),
        question: raised.question.clone(),
        proof,
        needs: raised.needs,
        undo: raised.undo,
        agent: raised.agent.clone(),
        mark: raised.mark.clone(),
        changed: digest != raised.digest(),
        at: raised.at.clone(),
        state: State::Open,
        came: None,
        answered: String::new(),
        again: false,
        before: None,
        yours: None,
        to_agent: None,
        reads: Agreement::of(&raised.agreed),
        merged: raised.merged.clone(),
        unsaid: false,
        digest,
        words: raised.words(),
    }
}

/// What reads a file of a diff's side.
pub(in crate::review::groups) type Load<'a> = &'a dyn Fn(&BStr, Side) -> Option<Text>;

/// Reads the files of `repo` that `snapshots` have.
pub(in crate::review::groups) fn loader(
    repo: &Repo,
    snapshots: Option<[Snapshot; 2]>,
) -> impl Fn(&BStr, Side) -> Option<Text> {
    move |path, side| {
        let inside = path
            .split(|&b| b == b'/')
            .all(|of| !of.is_empty() && of != b"." && of != b"..");
        let at = snapshots.filter(|_| inside)?[side.index()];
        let side = repo.side_at(at, path).ok()??;
        let bytes = repo.load(path, &side).ok()?;
        let read = u64::try_from(bytes.len()).is_ok_and(|len| len < MAX_DIFF_BYTES);
        (read && !bytes.contains(&0)).then(|| Text::new(bytes))
    }
}

/// The code of a diff, to find in it what proves a decision.
pub(in crate::review::groups) struct Code<'a> {
    load: Load<'a>,
    read: HashMap<(BString, usize), Option<Text>>,
    /// By path, the definitions that change, by [`super::super::Entry::id`],
    /// each with the line it starts on.
    changes: HashMap<String, HashMap<&'a str, Option<usize>>>,
}

impl<'a> Code<'a> {
    /// Of what `load` reads, with the `changes` of the diff: each one's path,
    /// id and the line it starts on.
    pub(in crate::review::groups) fn new(
        load: Load<'a>,
        changes: impl IntoIterator<Item = (String, &'a str, Option<usize>)>,
    ) -> Self {
        let mut by_path: HashMap<String, HashMap<&str, Option<usize>>> = HashMap::new();
        for (path, id, start) in changes {
            by_path.entry(path).or_default().insert(id, start);
        }
        Self {
            load,
            read: HashMap::new(),
            changes: by_path,
        }
    }

    /// The text of the file at `path` on `side`.
    pub(super) fn text(&mut self, path: &BStr, side: Side) -> Option<&Text> {
        let load = self.load;
        let key = (path.to_owned(), side.index());
        let read = self.read.entry(key).or_insert_with(|| load(path, side));
        read.as_ref()
    }

    /// `raised` with its code as it's now; `None` when what it's of in the
    /// change is gone.
    pub(in crate::review::groups) fn settle(&mut self, raised: &Raised) -> Option<Decision> {
        let mut there = false;
        let mut found = Vec::new();
        let mut of = Vec::new();
        for pinned in &raised.proof {
            let Some(place) = self.place(raised, pinned) else {
                continue;
            };
            there |= pinned.within.is_some();
            let path = pinned.path.as_bytes().as_bstr();
            let proof = match place {
                At::Lines(lines, code) => Proof {
                    lines,
                    code,
                    ..was(pinned)
                },
                At::Gone(_) => Proof {
                    gone: true,
                    ..was(pinned)
                },
            };
            let says = if proof.gone {
                Vec::new()
            } else {
                proof.code.lines.clone()
            };
            of.push((path, pinned.side, says));
            found.push(proof);
        }
        there.then(|| decision(raised, found, digest(of.into_iter())))
    }

    /// `raised` with its lines where they are now, or likely were, but for
    /// those of what doesn't change any more.
    pub(super) fn moved(&mut self, raised: &Raised) -> Raised {
        let proof = raised.proof.iter().filter_map(|pinned| {
            let start = match self.place(raised, pinned)? {
                At::Lines(lines, _) => lines.start,
                At::Gone(likely) => likely,
            };
            Some(Pinned {
                start,
                ..pinned.clone()
            })
        });
        Raised {
            proof: proof.collect(),
            ..raised.clone()
        }
    }

    /// Where the lines of `pinned`, of `raised`'s proof, are now; `None` when
    /// what they're in doesn't change any more.
    fn place(&mut self, raised: &Raised, pinned: &Pinned) -> Option<At> {
        // Of its definition, the line it started on and what it changes now.
        let mut home = None;
        if let Some(within) = &pinned.within {
            let changes = self.changes.get(&within.path)?;
            let definition = within.definition.as_ref();
            home = definition.map(|(id, was)| (*was, changes.get(id.as_str()).copied()));
        }
        let text = self.text(pinned.path.as_bytes().as_bstr(), pinned.side);
        let text = text.filter(|text| !text.is_empty())?;
        // A finding's comes from the comments file, which others write too.
        let place = match raised.kind.found() {
            Some(_) => pinned.anchor.place(text, pinned.start),
            None => pinned.anchor.place_own(text, pinned.start),
        };
        let lines = match (place, home) {
            (Place::Same(lines), _) => lines,
            // Its definition doesn't change any more, or isn't there.
            (_, Some((_, None))) => return None,
            (Place::Changed(lines, annotation::Since::Edited), _) => lines,
            (Place::Changed(lines, annotation::Since::Removed), _) => {
                return Some(At::Gone(lines.start));
            }
            (Place::Lost, Some((was, Some(Some(now))))) => {
                return Some(At::Gone((pinned.start + now).saturating_sub(was)));
            }
            (Place::Lost, _) => return Some(At::Gone(pinned.start)),
        };
        let said = Anchor::new(text, lines.clone());
        Some(At::Lines(lines, said))
    }
}

/// Where some lines of a file are, as it is now.
enum At {
    /// There, or others in their place, and what they say.
    Lines(Range<usize>, Anchor),
    /// Nowhere: they were removed, or can't be found. With where they'd
    /// start if they were there.
    Gone(usize),
}
