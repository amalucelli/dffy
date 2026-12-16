//! The few places in a change to look at before deciding on it, and how
//! much of it a test reaches.
//!
//! A host marks the ones looked at by their [`Spot::at`] and their
//! [`Spot::digest`], so one whose code changes is no longer looked at.

use std::cmp::Reverse;

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::FxHashMap;

use super::{
    Break, Caught, File, First, Kind, Link, Overview, Reading, Reason, State, Sure, Where, Why,
};
use crate::outline::{Codebase, Group, Id, Reach, Reached, Risk, Silent, Silently, Uses, digest};

/// How many there are at most.
const MOST: usize = 10;

/// How many of each kind there are at most, so that one kind doesn't hide
/// the others: the declarations that changed, and those of them that a
/// build checks, the code that changed silently, the files of functions
/// that no test reaches, the new arrows, the new parts and files, and the
/// files that change most.
const MOST_BREAKS: usize = 4;
const MOST_SLIGHT: usize = 2;
const MOST_SILENT: usize = 5;
const MOST_UNREACHED: usize = 3;
const MOST_ARROWS: usize = 2;
const MOST_PARTS: usize = 3;
const MOST_NEW: usize = 2;
const MOST_EDITED: usize = 3;

/// How many definitions use what changed silently at least for it to be a
/// place, and the [`Risk::weight`] it has.
const LEAST_USERS: usize = 2;
const LEAST_WEIGHT: usize = 12;

/// How many lines of functions that no test reaches a file has at least to
/// be a place for them.
const LEAST_UNREACHED: usize = 10;

/// A new file is a place when it has one in this many of the code's lines
/// added, or more.
const MUCH: usize = 16;

/// How many of a part's new and changed functions a test reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Checked {
    /// The part, by its index in [`Overview::parts`]; `None` for files in
    /// none.
    pub part: Option<usize>,
    /// Those one does.
    pub reached: usize,
    /// Those it can't be told of.
    pub unknown: usize,
    /// Those none does.
    pub unreached: usize,
}

/// A place to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// Which.
    pub at: At,
    /// Why, the strongest first: one or more, each once.
    pub reasons: Vec<Because>,
    /// A hash of its code: of a definition's, or the changes of all that a
    /// file or a part holds. `None` while some of that isn't read.
    pub digest: Option<u64>,
}

/// Which place it is: the same while it's there, whatever its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// A definition.
    Definition {
        /// The file it's in.
        path: BString,
        /// Which of the file's.
        id: Id,
        /// Where it is now, which doesn't tell it from others.
        place: crate::outline::Place,
    },
    /// The file at this path.
    File(BString),
    /// The part at this path ([`super::Part::path`]).
    Part(BString),
}

/// Why a place is one to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Because {
    /// It's gone, and changed code still uses it.
    StillUsed,
    /// What it writes, reads or accepts changed, as [`Why::Format`] says.
    Format,
    /// Its type got looser, as [`Why::Looser`] says.
    Looser,
    /// What it declares changed or went, and this many other files use it,
    /// which nothing checks before it runs, or code elsewhere may.
    UsedIn(usize),
    /// It changed silently, as [`Silent`] says.
    ///
    /// [`Silent`]: crate::outline::Silent
    Silent(Risk),
    /// It makes its part import this one, by its index in
    /// [`Overview::parts`], which it didn't before.
    Imports(usize),
    /// It's new, and this many other parts import it.
    ImportedBy(usize),
    /// This many of its functions, or it alone, no test reaches.
    Unreached(usize),
    /// It's a new part, or much of the new code.
    New,
    /// It's as much, and says that a program wrote it, as anyone may have
    /// it say.
    Marked,
    /// It's among the files whose existing code changes most.
    Edited,
    /// What it declares changed or went, and this many other files use it,
    /// which a build checks.
    BuiltWith(usize),
    /// What it declares changed or went, and code elsewhere may use it.
    Exposed,
    /// It does this many kinds of things it couldn't, as
    /// [`super::Kind::is_power`] has them. Only of a file that changes most.
    Powers(usize),
    /// This many of its new or changed functions no test names, as
    /// [`super::Kind::Untested`] has them, though a test may reach them
    /// through other code. Only of a file that changes most, and none no
    /// test reaches.
    Untested(usize),
}

impl Because {
    /// What it's in order by, the strongest first.
    fn rank(self) -> (usize, Reverse<usize>) {
        match self {
            Self::StillUsed => (0, Reverse(0)),
            Self::Format => (1, Reverse(0)),
            Self::Looser => (2, Reverse(0)),
            Self::UsedIn(files) => (3, Reverse(files)),
            Self::Silent(risk) => (4, Reverse(risk.weight())),
            Self::Imports(_) => (5, Reverse(0)),
            Self::ImportedBy(parts) => (6, Reverse(parts)),
            Self::New | Self::Marked => (7, Reverse(0)),
            Self::Powers(kinds) => (7, Reverse(kinds)),
            Self::Unreached(functions) | Self::Untested(functions) => (8, Reverse(functions)),
            Self::Edited => (9, Reverse(0)),
            Self::BuiltWith(files) => (10, Reverse(files)),
            Self::Exposed => (11, Reverse(0)),
        }
    }
}

impl Overview {
    /// How many of each part's functions a test reaches, as `reached` has
    /// them: the part with the most that none does first. Those without any
    /// to reach are left out.
    #[must_use]
    pub fn checked(&self, reached: &[Reached]) -> Vec<Checked> {
        let mut parts: FxHashMap<Option<usize>, Checked> = FxHashMap::default();
        for of in reached {
            let part = self.part_of(of.path);
            let counts = parts.entry(part).or_default();
            counts.part = part;
            *match of.reach {
                Reach::Directly | Reach::Through => &mut counts.reached,
                Reach::Unknown => &mut counts.unknown,
                Reach::No => &mut counts.unreached,
            } += 1;
        }
        let mut out: Vec<Checked> = parts.into_values().collect();
        out.sort_unstable_by_key(|of| (Reverse(of.unreached), of.part));
        out
    }

    /// The places to look at first, at most 10, by what `uses`, of the same
    /// files, and `codebase`, of the new side, say: the declarations that
    /// changed where nothing finds what they break, the code that changed
    /// silently, the files that make a part import another, the new parts
    /// and the largest new files, what no test reaches, the files whose code
    /// changes most, and last the declarations that a build checks. Fewer
    /// when fewer have a reason. The reasons of one inside another are the
    /// other's.
    ///
    /// Without `codebase` none changed silently, and what no test reaches
    /// is as little as [`Uses::reached`] tells.
    #[must_use]
    pub fn places(&self, uses: &Uses, codebase: Option<&Codebase>) -> Vec<Spot> {
        let mut found = Found::default();
        self.broken(uses, codebase, &mut found);
        Self::silent(&self.relied_on(uses, codebase), &mut found);
        self.imports(&mut found);
        self.unreached(&uses.reached(codebase), &mut found);
        self.new_code(&mut found);
        self.edited(&mut found);
        let mut places = self.merged(found);
        places.sort_by_cached_key(|of| {
            let rank = of.reasons[0].rank();
            (rank, Reverse(of.reasons.len()), key(&of.at))
        });
        self.spots(places, uses)
    }

    /// The places for a person to look at, beside a list of what could break
    /// that has the definitions: [`Overview::places`], each definition its
    /// file, so they're parts and files alone. A file that's one only as it
    /// changes most gives the stronger reasons that `sure` and the code tell
    /// of it, those that other files use what changed in it, its new powers
    /// and what no test reaches in it, or else calls directly, and goes last
    /// when it has none.
    #[must_use]
    pub fn files_to_look_at(
        &self,
        uses: &Uses,
        codebase: Option<&Codebase>,
        sure: &Sure,
    ) -> Vec<Spot> {
        let mut found = Found::default();
        self.broken(uses, codebase, &mut found);
        Self::silent(&self.relied_on(uses, codebase), &mut found);
        self.imports(&mut found);
        let reached = uses.reached(codebase);
        self.unreached(&reached, &mut found);
        self.new_code(&mut found);
        for of in &mut found.0 {
            if let At::Definition { path, .. } = &of.at {
                of.at = At::File(path.clone());
            }
        }
        let mut files = Found::default();
        for of in found.0 {
            for why in of.reasons {
                files.add(of.at.clone(), why, of.items.iter().copied());
            }
        }
        self.edited_files(uses, codebase, (&reached, sure), &mut files);
        let mut places = self.merged(files);
        for of in &mut places {
            of.reasons.sort_by_key(|why| *why == Because::Edited);
        }
        places.sort_by_cached_key(|of| {
            let alone = of.reasons == [Because::Edited];
            (
                alone,
                of.reasons[0].rank(),
                Reverse(of.reasons.len()),
                key(&of.at),
            )
        });
        self.spots(places, uses)
    }

    /// The first [`MOST`] of `places`, as spots.
    fn spots(&self, mut places: Vec<Place>, uses: &Uses) -> Vec<Spot> {
        places.truncate(MOST);
        (places.into_iter())
            .map(|of| Spot {
                digest: self.digest(uses, &of),
                at: of.at,
                reasons: of.reasons,
            })
            .collect()
    }

    /// The code that changed silently and enough relies on to be worth a
    /// look, as [`Uses::silent`] has it in order.
    #[must_use]
    pub fn relied_on<'a>(&self, uses: &'a Uses, codebase: Option<&Codebase>) -> Vec<Silent<'a>> {
        let mut all = uses.silent(codebase);
        all.retain(|of| is_relied_on(of) && self.is_code(of.path));
        all
    }

    /// Adds the files whose existing code changes most, as
    /// [`Overview::edited`] does but for every one of them, each with the
    /// stronger reasons there are of it when it isn't a place already:
    /// that other files use what changed in it, by `uses` and `codebase`,
    /// its new powers in `sure`, and its functions that no test reaches,
    /// of those `reached`.
    fn edited_files(
        &self,
        uses: &Uses,
        codebase: Option<&Codebase>,
        (reached, sure): (&[Reached], &Sure),
        found: &mut Found,
    ) {
        let files = self.read_first().into_iter().filter_map(|of| match of {
            First {
                place: Where::File(file),
                reason: Reason::Edited,
            } => Some(&self.files()[file].path),
            _ => None,
        });
        let files: Vec<&BString> = files.take(MOST_EDITED).collect();
        let breaks = self.breaks(uses);
        let relied = self.relied_on(uses, codebase);
        for path in files {
            let at = At::File(path.clone());
            if found.0.iter().any(|of| of.at == at) {
                found.add(at, Because::Edited, None);
                continue;
            }
            let mut reasons = vec![Because::Edited];
            let elsewhere = (breaks.list.iter())
                .filter(|of| of.path == path.as_bstr())
                .filter_map(|of| match of.why {
                    Why::UsedIn(files) => Some(used_in(of, files.0, codebase)),
                    _ => None,
                })
                .min_by_key(|why| why.rank());
            reasons.extend(elsewhere);
            let silent = relied.iter().filter(|of| of.path == path.as_bstr());
            let silent = silent.max_by_key(|of| of.risk.weight());
            reasons.extend(silent.map(|of| Because::Silent(of.risk)));
            let powers = (sure.facts.iter().chain(&sure.look))
                .filter(|fact| fact.kind.is_power())
                .filter(|fact| fact.places.iter().any(|seen| seen.path == *path))
                .count();
            reasons.extend((powers > 0).then_some(Because::Powers(powers)));
            let unreached = (reached.iter())
                .filter(|of| of.reach == Reach::No && of.path == path.as_bstr())
                .count();
            reasons.extend((unreached > 0).then_some(Because::Unreached(unreached)));
            let untested = (sure.facts.iter().chain(&sure.look))
                .filter(|fact| fact.kind == Kind::Untested)
                .flat_map(|fact| &fact.places)
                .filter(|seen| seen.path == *path)
                .count();
            reasons.extend((unreached == 0 && untested > 0).then_some(Because::Untested(untested)));
            for why in reasons {
                found.add(at.clone(), why, None);
            }
        }
    }

    /// Adds the declarations that changed and others use.
    fn broken(&self, uses: &Uses, codebase: Option<&Codebase>, found: &mut Found) {
        let breaks = self.breaks(uses);
        let (mut most, mut slight) = (MOST_BREAKS, MOST_SLIGHT);
        for of in &breaks.list {
            let why = match of.why {
                Why::StillUsed => Because::StillUsed,
                Why::Format => Because::Format,
                Why::Looser => Because::Looser,
                Why::UsedIn(files) => used_in(of, files.0, codebase),
                Why::Exposed => Because::Exposed,
                Why::Unseen | Why::Slight => break,
            };
            let left = match why {
                Because::BuiltWith(_) | Because::Exposed => &mut slight,
                _ => &mut most,
            };
            if *left == 0 {
                continue;
            }
            *left -= 1;
            let first = of.of[0];
            let at = At::Definition {
                path: of.path.to_owned(),
                id: first.id.clone(),
                place: first.place.clone(),
            };
            let items = of.of.iter().map(|broken| broken.declaration.item);
            found.add(at, why, items);
        }
    }

    /// Adds the files that make a part import another.
    fn imports(&self, found: &mut Found) {
        let parts = self.parts();
        let changed = |part: usize| parts[part].state == State::Changed;
        let mut arrows = self.arrows.all(&self.map());
        arrows.retain(|arrow| arrow.link == Link::New && changed(arrow.from) && changed(arrow.to));
        for arrow in arrows.iter().take(MOST_ARROWS) {
            let files = self.arrows.importers(&self.map(), arrow.from, arrow.to);
            if let Some(file) = files.first() {
                let at = At::File((*file).to_owned());
                found.add(at, Because::Imports(arrow.to), None);
            }
        }
    }

    /// Adds the new parts, those that most others import first, and the
    /// largest new files.
    fn new_code(&self, found: &mut Found) {
        let mut imported = vec![0; self.parts().len()];
        for arrow in self.arrows.all(&self.map()) {
            if arrow.link != Link::Removed {
                imported[arrow.to] += 1;
            }
        }
        let parts = self.parts().iter().zip(imported);
        let mut parts: Vec<_> = parts.filter(|(of, _)| of.state == State::New).collect();
        // Those most import alike, the largest first as they come.
        parts.sort_by_key(|(_, imported)| Reverse(*imported));
        for (part, imported) in parts.into_iter().take(MOST_PARTS) {
            let why = match imported {
                0 => Because::New,
                parts => Because::ImportedBy(parts),
            };
            found.add(At::Part(part.path()), why, None);
        }
        let lines = |file: &File| {
            let worth = self.read.get(&file.path).and_then(Reading::worth);
            file.added.min(worth.unwrap_or(usize::MAX))
        };
        let mut files: Vec<&File> = (self.files().iter())
            .filter(|file| (file.group, file.state) == (Group::Code, State::New))
            .filter(|file| lines(file) * MUCH >= self.size().code.added)
            .collect();
        files.sort_by_key(|file| (Reverse(lines(file)), &file.path));
        for file in files.into_iter().take(MOST_NEW) {
            found.add(At::File(file.path.clone()), Because::New, None);
        }
        let marked = self.files().iter().filter(|file| file.marked);
        let mut marked: Vec<&File> = marked.filter(|file| file.state == State::New).collect();
        let all = marked.iter().map(|file| file.added).sum::<usize>() + self.size().code.added;
        marked.retain(|file| file.added * MUCH >= all);
        marked.sort_by_key(|file| (Reverse(file.added), &file.path));
        for file in marked.into_iter().take(MOST_NEW) {
            found.add(At::File(file.path.clone()), Because::Marked, None);
        }
    }

    /// Adds the files whose existing code changes most, but for those of
    /// which something is a place for a stronger reason.
    fn edited(&self, found: &mut Found) {
        let edited = Because::Edited.rank();
        let files = self.read_first().into_iter().filter_map(|of| match of {
            First {
                place: Where::File(file),
                reason: Reason::Edited,
            } => Some(&self.files()[file].path),
            _ => None,
        });
        for path in files.take(MOST_EDITED) {
            let told = found.0.iter().any(|of| match &of.at {
                At::Definition { path: its, .. } => {
                    its == path && of.reasons.iter().any(|why| why.rank() < edited)
                }
                At::File(_) | At::Part(_) => false,
            });
            if !told {
                found.add(At::File(path.clone()), Because::Edited, None);
            }
        }
    }

    /// `found`, the reasons of each place inside another made that one's.
    fn merged(&self, found: Found) -> Vec<Place> {
        let mut list = found.0;
        let is_part = |path: &BString, of: &Place| {
            let part = self.part_of(path.as_bstr());
            let part = part.map(|part| At::Part(self.parts()[part].path()));
            part.as_ref() == Some(&of.at)
        };
        for i in 0..list.len() {
            let outer = match &list[i].at {
                At::Definition { path, .. } => list
                    .iter()
                    .position(|of| is_part(path, of))
                    .or_else(|| list.iter().position(|of| of.at == At::File(path.clone()))),
                At::File(path) => list.iter().position(|of| is_part(path, of)),
                At::Part(_) => None,
            };
            if let Some(outer) = outer {
                let reasons = std::mem::take(&mut list[i].reasons);
                list[outer].reasons.extend(reasons);
            }
        }
        list.retain(|of| !of.reasons.is_empty());
        for of in &mut list {
            of.reasons = summed(std::mem::take(&mut of.reasons));
        }
        list
    }

    /// [`Spot::digest`] of the place `of`.
    fn digest(&self, uses: &Uses, of: &Place) -> Option<u64> {
        match &of.at {
            At::Definition { path, .. } => {
                let mut text = Vec::new();
                for &item in &of.items {
                    let digest = uses.item_digest(path.as_bstr(), item)?;
                    text.extend_from_slice(&digest.to_le_bytes());
                }
                Some(digest::hash(&text))
            }
            At::File(path) => uses.digest(path.as_bstr()),
            At::Part(path) => {
                let part = self.parts().iter().find(|part| part.path() == *path)?;
                let mut paths: Vec<&BStr> = (part.files.iter())
                    .map(|&file| self.files()[file].path.as_bstr())
                    .collect();
                paths.sort_unstable();
                let mut text = Vec::new();
                for path in paths {
                    text.extend_from_slice(path);
                    text.push(0);
                    text.extend_from_slice(&uses.digest(path)?.to_le_bytes());
                }
                Some(digest::hash(&text))
            }
        }
    }

    /// Adds the first of the code that changed silently, `list`.
    fn silent(list: &[Silent], found: &mut Found) {
        for of in list.iter().take(MOST_SILENT) {
            let at = At::Definition {
                path: of.path.to_owned(),
                id: of.id.clone(),
                place: of.place.clone(),
            };
            found.add(at, Because::Silent(of.risk), Some(of.item));
        }
    }

    /// Adds the files with the most lines of functions that no test reaches,
    /// or the function where it's one alone.
    fn unreached(&self, reached: &[Reached], found: &mut Found) {
        let not = |of: &&Reached| of.reach == Reach::No && self.is_code(of.path);
        let mut files: FxHashMap<&BStr, Vec<&Reached>> = FxHashMap::default();
        for of in reached.iter().filter(not) {
            files.entry(of.path).or_default().push(of);
        }
        let lines = |of: &[&Reached]| of.iter().map(|of| of.place.lines.len()).sum::<usize>();
        let mut files: Vec<(&BStr, Vec<&Reached>)> = files.into_iter().collect();
        files.retain(|(_, of)| lines(of) >= LEAST_UNREACHED);
        files.sort_unstable_by_key(|(path, of)| (Reverse(lines(of)), *path));
        for (path, of) in files.into_iter().take(MOST_UNREACHED) {
            let at = match of[..] {
                [of] => At::Definition {
                    path: path.to_owned(),
                    id: of.id.clone(),
                    place: of.place.clone(),
                },
                _ => At::File(path.to_owned()),
            };
            let items = of.iter().map(|of| of.item);
            found.add(at, Because::Unreached(of.len()), items);
        }
    }
}

/// Why the declaration `of` is a place, as `files` other files use it: as
/// no build checks them, or one does. One of a published package may be
/// used where no build of this repository looks.
fn used_in(of: &Break, files: usize, codebase: Option<&Codebase>) -> Because {
    let checked = match of.caught {
        Caught::Never => false,
        Caught::Inside => !codebase.is_some_and(|all| all.is_published(of.path)),
        Caught::Always => true,
    };
    if checked {
        Because::BuiltWith(files)
    } else {
        Because::UsedIn(files)
    }
}

/// Whether enough relies on what changed silently for it to be worth a
/// look.
fn is_relied_on(of: &Silent) -> bool {
    let relied = of.risk.users >= LEAST_USERS || of.risk.what == Silently::Gone;
    relied && of.risk.weight() >= LEAST_WEIGHT
}

/// A place as it's found.
struct Place {
    at: At,
    reasons: Vec<Because>,
    /// What a definition's code is, as indices in its file's
    /// [`crate::outline::Outline::items`]: several fields of one type are
    /// one place.
    items: Vec<usize>,
}

/// The places found so far, each once.
#[derive(Default)]
struct Found(Vec<Place>);

impl Found {
    fn add(&mut self, at: At, why: Because, items: impl IntoIterator<Item = usize>) {
        match self.0.iter_mut().find(|of| of.at == at) {
            Some(of) => of.reasons.push(why),
            None => self.0.push(Place {
                at,
                reasons: vec![why],
                items: items.into_iter().collect(),
            }),
        }
    }
}

/// `reasons`, the strongest first, one of each kind: the strongest, or of
/// functions that no test reaches, all.
fn summed(mut reasons: Vec<Because>) -> Vec<Because> {
    reasons.sort_by_key(|why| why.rank());
    // What's imported is said to be new already.
    if reasons
        .iter()
        .any(|why| matches!(why, Because::ImportedBy(_)))
    {
        reasons.retain(|why| *why != Because::New);
    }
    let mut out: Vec<Because> = Vec::new();
    for why in reasons {
        let kind = std::mem::discriminant(&why);
        let mut same = out.iter_mut();
        match (same.find(|of| std::mem::discriminant(*of) == kind), why) {
            (Some(Because::Unreached(all)), Because::Unreached(more)) => *all += more,
            (Some(_), _) => {}
            (None, why) => out.push(why),
        }
    }
    out
}

/// What places that are otherwise alike are in order by.
fn key(at: &At) -> (BString, usize) {
    match at {
        At::Definition { path, place, .. } => (path.clone(), place.lines.start),
        At::File(path) | At::Part(path) => (path.clone(), 0),
    }
}

#[cfg(test)]
mod tests;
