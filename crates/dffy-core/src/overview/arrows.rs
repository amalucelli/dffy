//! Which parts of a change import which, told from the files it changes on
//! either side.
//!
//! An import that the changed files alone have anew may be one that another
//! file of the part, which the change leaves alone, has always had. So
//! those are read too, as many as it takes ([`Arrows::settle`]).

use std::cmp::Reverse;

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{File, Part, Parts, State};
use crate::git::{FileDiff, Repo};
use crate::highlight::{Language, MAX_TAGS_BYTES, Registry};
use crate::navigate::Navigator;
use crate::outline::Group;

/// How many of a part's files that the change leaves alone are read to
/// tell whether its arrows are new, at most: they take a moment.
const MOST_READ: usize = 400;

/// The files that a file of a change imports on each side.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Imports(pub(super) [Box<[BString]>; 2]);

impl Imports {
    /// Those of `diff`'s file, found among the files of the diff's old and
    /// its new side: `navigators` need no index for it. It reads what the
    /// side's imports are told by, such as a Go module's name.
    #[must_use]
    pub fn of(
        diff: &FileDiff,
        repo: &Repo,
        navigators: [&Navigator; 2],
        registry: &Registry,
    ) -> Self {
        let [old, new] = navigators;
        let side = |navigator: &Navigator, path: &BStr, text: &[u8]| {
            let found = imports(repo, navigator, registry, path, text);
            found.into_iter().map(BStr::to_owned).collect()
        };
        Self([
            side(old, diff.change.old_path(), diff.old.bytes()),
            side(new, diff.change.path.as_ref(), diff.new.bytes()),
        ])
    }
}

/// The files that `text`, the file at `path`, imports.
fn imports<'n>(
    repo: &Repo,
    navigator: &'n Navigator,
    registry: &Registry,
    path: &BStr,
    text: &[u8],
) -> Vec<&'n BStr> {
    if text.is_empty() || text.len() > MAX_TAGS_BYTES || Group::of(path, registry) != Group::Code {
        return Vec::new();
    }
    let language = registry.detect(path, text).map(Language::reads_as);
    language.map_or_else(Vec::new, |language| {
        navigator.direct_imports(repo, path, language, text)
    })
}

/// What a change does to one part's importing another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Link {
    /// It starts to.
    New,
    /// It does before and after.
    Kept,
    /// It no longer does.
    Removed,
}

/// One part's files importing another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrow {
    /// The part that imports, by its index in [`super::Overview::parts`].
    pub from: usize,
    /// The part imported.
    pub to: usize,
    /// What the change does to it.
    pub link: Link,
    /// How many of the files it changes import it, after it; before it for
    /// a removed one.
    pub files: usize,
}

/// The imports of a change's files.
#[derive(Debug, Default)]
pub(super) struct Arrows {
    /// By the path of the file that imports, the ids of those it does on
    /// either side.
    files: FxHashMap<BString, [Box<[u32]>; 2]>,
    /// The paths imported, by id, and the ids by path.
    paths: Vec<BString>,
    ids: FxHashMap<BString, u32>,
    /// By part, those imported by its files that the change leaves alone,
    /// and whether all of those were read.
    settled: FxHashMap<usize, (FxHashSet<usize>, bool)>,
}

impl Arrows {
    /// Takes in what the file at `path` imports, in place of what it did.
    pub(super) fn put(&mut self, path: BString, imports: Imports) {
        let ids = imports.0.map(|side| {
            let ids = side.into_iter().map(|path| self.id(path));
            ids.collect()
        });
        self.files.insert(path, ids);
    }

    fn id(&mut self, path: BString) -> u32 {
        if let Some(&id) = self.ids.get(&path) {
            return id;
        }
        let id = u32::try_from(self.paths.len()).unwrap_or(u32::MAX);
        self.paths.push(path.clone());
        self.ids.insert(path, id);
        id
    }

    /// Keeps what's known of the files `keep` takes; which parts they're in
    /// is told anew.
    pub(super) fn retain(&mut self, keep: impl Fn(&BString) -> bool) {
        self.files.retain(|path, _| keep(path));
        self.regroup();
    }

    /// The parts may be others now.
    pub(super) fn regroup(&mut self) {
        self.settled.clear();
    }

    /// Each part is now the one that `now` has at its index.
    pub(super) fn fold(&mut self, now: &[usize]) {
        self.settled = (std::mem::take(&mut self.settled).into_iter())
            .map(|(part, (has, all))| {
                let has = has.into_iter().map(|part| now[part]).collect();
                (now[part], (has, all))
            })
            .collect();
    }

    /// Every part's imports of another, by how many of the changed files
    /// have them on either side.
    fn counts(&self, map: &Map) -> FxHashMap<(usize, usize), [usize; 2]> {
        let named: Vec<[Option<usize>; 2]> = (self.paths.iter())
            .map(|path| [map.before(path.as_bstr()), map.after(path.as_bstr())])
            .collect();
        let mut counts: FxHashMap<(usize, usize), [usize; 2]> = FxHashMap::default();
        for (path, sides) in &self.files {
            let Some(from) = map.after(path.as_bstr()).filter(|&p| map.shows(p)) else {
                continue;
            };
            for (side, ids) in sides.iter().enumerate() {
                let parts = ids.iter().filter_map(|&id| named[id as usize][side]);
                let to: FxHashSet<usize> =
                    parts.filter(|&to| to != from && map.shows(to)).collect();
                for to in to {
                    counts.entry((from, to)).or_default()[side] += 1;
                }
            }
        }
        counts
    }

    /// Reads the files the change leaves alone in the parts whose arrows
    /// need it, at `navigator`'s side, the old one.
    pub(super) fn settle(
        &mut self,
        map: &Map,
        repo: &Repo,
        navigator: &Navigator,
        registry: &Registry,
    ) {
        let mut wanted: FxHashMap<usize, FxHashSet<usize>> = FxHashMap::default();
        for ((from, to), counts) in self.counts(map) {
            let settled = self.settled.get(&from);
            let known = settled.is_some_and(|(has, all)| *all || has.contains(&to));
            if map.doubts((from, to), counts) && !known {
                wanted.entry(from).or_default().insert(to);
            }
        }
        for (part, wanted) in wanted {
            let place = map.parts.list[part].place.join(&b'/');
            let alone: Vec<_> = (navigator.files_at(&place))
                .filter(|(path, _)| {
                    map.parts.around(path) == Some(part)
                        && !map.listed(path)
                        && Group::of(path, registry) == Group::Code
                })
                .collect();
            let step = alone.len().div_ceil(MOST_READ).max(1);
            let mut found = FxHashSet::default();
            let mut all = step == 1;
            for &(path, side) in alone.iter().step_by(step) {
                if wanted.is_subset(&found) {
                    all = false;
                    break;
                }
                let text = repo.load(path, side).unwrap_or_default();
                let targets = imports(repo, navigator, registry, path, &text);
                found.extend(targets.into_iter().filter_map(|path| map.before(path)));
            }
            self.settled.insert(part, (found, all));
        }
    }

    /// Whether the file at `path` is seen to import any.
    pub(super) fn has_any(&self, path: &BStr) -> bool {
        let sides = self.files.get(path);
        sides.is_some_and(|sides| sides.iter().any(|side| !side.is_empty()))
    }

    /// The changed files of part `from` that import one of part `to`, after
    /// the change, by path.
    pub(super) fn importers(&self, map: &Map, from: usize, to: usize) -> Vec<&BStr> {
        let mut out: Vec<&BStr> = (self.files.iter())
            .filter(|(path, _)| map.after(path.as_bstr()) == Some(from))
            .filter(|(_, [_, after])| {
                let mut paths = after.iter().map(|&id| self.paths[id as usize].as_bstr());
                paths.any(|path| map.after(path) == Some(to))
            })
            .map(|(path, _)| path.as_bstr())
            .collect();
        out.sort_unstable();
        out
    }

    /// Every arrow, the one most files have first.
    pub(super) fn all(&self, map: &Map) -> Vec<Arrow> {
        let mut arrows: Vec<Arrow> = (self.counts(map).into_iter())
            .map(|((from, to), counts)| Arrow {
                from,
                to,
                link: self.link(map, (from, to), counts),
                files: if counts[1] > 0 { counts[1] } else { counts[0] },
            })
            .collect();
        arrows.sort_unstable_by_key(|a| (Reverse(a.files), a.from, a.to));
        arrows
    }

    /// The arrows to show: every one the change adds or removes between
    /// parts that it doesn't, and of the rest as many as leave the map
    /// readable. A new part's arrows are all new, which it says itself.
    pub(super) fn shown(&self, map: &Map) -> Vec<Arrow> {
        let state = |part: usize| map.parts.list[part].state;
        let says = |a: &Arrow| {
            let parts = [a.from, a.to].map(state);
            a.link != Link::Kept && parts == [State::Changed; 2]
        };
        // What uses a new part first, then what it's built on. What's in a
        // part imports it as a matter of course.
        let rank = |a: &Arrow| {
            let [from, to] = [a.from, a.to].map(|part| &map.parts.list[part].place);
            match (a.link, state(a.from), state(a.to)) {
                _ if from.starts_with(to) => 3,
                (Link::New, _, State::New) => 0,
                (Link::New, ..) => 1,
                _ => 2,
            }
        };
        let (mut out, mut all): (Vec<Arrow>, Vec<Arrow>) =
            self.all(map).into_iter().partition(says);
        all.sort_by_key(rank);
        // Where parts import each other, the first says the most.
        let mut rest: Vec<Arrow> = Vec::new();
        for arrow in all {
            if !leads(out.iter().chain(&rest), arrow.to, arrow.from) {
                rest.push(arrow);
            }
        }
        // Those that others lead to say little, but of a new part.
        for i in (0..rest.len()).rev() {
            let arrow = rest.remove(i);
            let there = out.iter().chain(&rest);
            let led = leads(
                there.filter(|a| a.link != Link::Removed),
                arrow.from,
                arrow.to,
            );
            if rank(&arrow) == 0 || !led {
                rest.insert(i, arrow);
            }
        }
        let most = map.parts.list.len() + 1;
        for arrow in rest {
            // Past those, only for a part that would have none.
            let joined = |part| out.iter().any(|a| [a.from, a.to].contains(&part));
            if out.len() < most || !joined(arrow.from) || !joined(arrow.to) {
                out.push(arrow);
            }
        }
        out.sort_unstable_by_key(|a| (a.from, a.to));
        out
    }

    fn link(&self, map: &Map, (from, to): (usize, usize), counts: [usize; 2]) -> Link {
        let sure = !map.doubts((from, to), counts)
            || (self.settled.get(&from)).is_some_and(|(has, all)| *all && !has.contains(&to));
        match counts {
            [0, _] if sure => Link::New,
            [_, 0] if sure => Link::Removed,
            _ => Link::Kept,
        }
    }
}

/// Whether `arrows` lead from `from` to `to`.
fn leads<'a>(arrows: impl Iterator<Item = &'a Arrow>, from: usize, to: usize) -> bool {
    let arrows: Vec<&Arrow> = arrows.collect();
    let mut seen = vec![from];
    let mut next = 0;
    while let Some(&at) = seen.get(next) {
        next += 1;
        for arrow in arrows.iter().filter(|arrow| arrow.from == at) {
            if arrow.to == to {
                return true;
            }
            if !seen.contains(&arrow.to) {
                seen.push(arrow.to);
            }
        }
    }
    false
}

/// Which part each path of a change is in.
pub(super) struct Map<'a> {
    pub(super) files: &'a [File],
    pub(super) by_path: &'a FxHashMap<BString, usize>,
    /// The renamed files, by the path they had.
    pub(super) by_old: &'a FxHashMap<BString, usize>,
    pub(super) parts: &'a Parts,
}

impl Map<'_> {
    /// The part of `path` on the new side.
    pub(super) fn after(&self, path: &BStr) -> Option<usize> {
        match self.by_path.get(path) {
            Some(&file) => self.parts.file(file),
            None => self.parts.around(path),
        }
    }

    /// The part of `path` on the old side.
    fn before(&self, path: &BStr) -> Option<usize> {
        match self.by_old.get(path) {
            Some(&file) => self.parts.file(file),
            None => self.after(path),
        }
    }

    /// Whether files the change leaves alone may say otherwise than those
    /// it changes of an arrow, which so many of these have on either side.
    fn doubts(&self, (from, to): (usize, usize), counts: [usize; 2]) -> bool {
        let state = |part: usize| self.parts.list[part].state;
        match counts {
            [0, _] => state(from) != State::New && state(to) != State::New,
            [_, 0] => state(from) != State::Removed && state(to) != State::Removed,
            _ => false,
        }
    }

    /// Whether the change has `path` on the old side.
    fn listed(&self, path: &BStr) -> bool {
        self.by_old.contains_key(path)
            || (self.by_path.get(path)).is_some_and(|&f| self.files[f].state != State::New)
    }

    /// Whether the part has arrows: what shares no folder is no one thing
    /// to import.
    fn shows(&self, part: usize) -> bool {
        let Part { place, .. } = &self.parts.list[part];
        !place.is_empty()
    }
}
