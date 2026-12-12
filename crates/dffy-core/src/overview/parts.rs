//! Which parts a change's code is in: folders and modules, a module being a
//! file with the folder of its name (`x.rs` and `x/`).
//!
//! All the code starts as one part. The largest part gives up its largest
//! folder or module, again and again, until there are about
//! [`ENOUGH`]; what a part is left with stays its own. A module the change
//! adds whole is given up first, and isn't split itself. Parts too small
//! to show go to the one nearest them, or with the rest of the small.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{File, State};
use crate::outline::Group;

/// Past this many parts none splits but for what stands out.
const ENOUGH: usize = 8;

/// How many parts there are at most.
const MOST: usize = 10;

/// A part under one in this many of the lines goes with another.
const SMALL: usize = 40;

/// A part under one in this many of the lines doesn't split.
const WHOLE: usize = 8;

/// A module the change adds or removes whole stands out when it's at least
/// one in this many of the lines.
const STANDS_OUT: usize = 10;

/// A file of more lines than this is generated.
const GENERATED: usize = 10_000;

/// Folders that say where code is kept, not what it is.
const PLACES: &[&[u8]] = &[
    b"src",
    b"source",
    b"lib",
    b"crates",
    b"packages",
    b"pkg",
    b"internal",
];

/// Files that are the folder they're in.
const FOLDERS: &[&[u8]] = &[b"mod", b"lib", b"main", b"index", b"__init__", b"init"];

/// A part of a change: a folder or a module its code is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The end of its path, as much as tells it from the rest of the
    /// change's folders and modules. `None` for what shares no folder.
    pub name: Option<String>,
    /// Its files, as indices in [`super::Overview::files`], ascending.
    pub files: Vec<usize>,
    /// Whether the change adds all of it, removes all of it, or neither.
    pub state: State,
    /// Lines added.
    pub added: usize,
    /// Lines removed.
    pub removed: usize,
    /// The folder or module it is, as [`segments`] has paths; what's in
    /// another part inside it isn't its.
    pub(super) place: Vec<BString>,
}

impl Part {
    fn new(files: &[File], of: Vec<usize>, place: Vec<BString>) -> Self {
        let state = |state| of.iter().all(|&f| files[f].state == state);
        Self {
            name: None,
            state: if state(State::New) {
                State::New
            } else if state(State::Removed) {
                State::Removed
            } else {
                State::Changed
            },
            added: of.iter().map(|&f| files[f].added).sum(),
            removed: of.iter().map(|&f| files[f].removed).sum(),
            place,
            files: of,
        }
    }

    /// The path of the folder or module it is, the same while it's one of
    /// the change's parts, whatever its name; empty for what shares no
    /// folder.
    #[must_use]
    pub fn path(&self) -> BString {
        self.place.join(&b'/').into()
    }
}

/// `path` as the folders and modules it's in, outermost first: its file's
/// name without what's after its first dot, unless the file is its folder.
pub(super) fn segments(path: &BStr) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
    if let Some(name) = out.pop() {
        let dot = name.iter().skip(1).position(|&b| b == b'.');
        let stem = &name[..dot.map_or(name.len(), |at| at + 1)];
        let own = FOLDERS.contains(&stem) || out.last() == Some(&stem);
        if !own || out.is_empty() {
            out.push(stem);
        }
    }
    out
}

/// The part at each file of a change that has one, and any other path.
#[derive(Debug, Default)]
pub(super) struct Parts {
    pub(super) list: Vec<Part>,
    /// The part of each file.
    of: Vec<Option<usize>>,
    /// By [`Part::place`].
    places: FxHashMap<Vec<BString>, usize>,
}

impl Parts {
    /// The parts of the code among `files`: every file of it in one.
    pub(super) fn of(files: &[File]) -> Self {
        let code: Vec<usize> = (0..files.len())
            .filter(|&f| files[f].group == Group::Code)
            .collect();
        let mut out = Self {
            of: vec![None; files.len()],
            ..Self::default()
        };
        if code.is_empty() {
            return out;
        }
        let split = Split {
            segments: (files.iter()).map(|f| segments(f.path.as_ref())).collect(),
            lines: (files.iter())
                .map(|f| (f.added + f.removed).max(1))
                .collect(),
            states: files.iter().map(|f| f.state).collect(),
        };
        let mut list: Vec<Part> = (split.run(code).into_iter())
            .map(|(place, mut of)| {
                of.sort_unstable();
                let place = place.iter().map(|&s| s.into()).collect();
                Part::new(files, of, place)
            })
            .collect();
        // The largest first, the small ones that share no folder last.
        list.sort_by_cached_key(|part| {
            let lines = part.added + part.removed;
            (part.place.is_empty(), Reverse(lines), part.place.clone())
        });
        Names::of(files).give(&mut list, files);
        for (i, part) in list.iter().enumerate() {
            for &f in &part.files {
                out.of[f] = Some(i);
            }
            if !part.place.is_empty() {
                out.places.insert(part.place.clone(), i);
            }
        }
        out.list = list;
        out
    }

    /// Puts the parts `little`, ascending, with those that share no folder.
    /// By part as they were, which it is now.
    pub(super) fn fold(&mut self, little: &[usize], files: &[File]) -> Vec<usize> {
        let goes = |i: usize, part: &Part| little.contains(&i) || part.place.is_empty();
        let (folded, kept): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.list).into_iter())
            .enumerate()
            .partition(|(i, part)| goes(*i, part));
        let rest = kept.len();
        let mut now = vec![rest; folded.len() + rest];
        for (new, (old, _)) in kept.iter().enumerate() {
            now[*old] = new;
        }
        self.list = kept.into_iter().map(|(_, part)| part).collect();
        let mut of: Vec<usize> = folded
            .into_iter()
            .flat_map(|(_, part)| part.files)
            .collect();
        of.sort_unstable();
        self.list.push(Part::new(files, of, Vec::new()));
        for part in self.of.iter_mut().flatten() {
            *part = now[*part];
        }
        for part in self.places.values_mut() {
            *part = now[*part];
        }
        now
    }

    /// The part of file `file`, if it's code.
    pub(super) fn file(&self, file: usize) -> Option<usize> {
        self.of.get(file).copied().flatten()
    }

    /// The part whose folder or module the file at `path`, which the change
    /// leaves alone, is in.
    pub(super) fn around(&self, path: &BStr) -> Option<usize> {
        let mut place: Vec<BString> = segments(path).iter().map(|&s| s.into()).collect();
        while !place.is_empty() {
            if let Some(&part) = self.places.get(&place) {
                return Some(part);
            }
            place.pop();
        }
        None
    }
}

/// A part as it's split: its folder or module, and its files.
type Piece<'a> = (Vec<&'a [u8]>, Vec<usize>);

/// Splitting a change's code, by file.
struct Split<'a> {
    segments: Vec<Vec<&'a [u8]>>,
    /// Lines changed, at least 1.
    lines: Vec<usize>,
    states: Vec<State>,
}

impl<'a> Split<'a> {
    fn size(&self, files: &[usize]) -> usize {
        files.iter().map(|&f| self.lines[f]).sum()
    }

    /// `files` with the innermost folder or module they're all in.
    fn piece(&self, files: Vec<usize>) -> Piece<'a> {
        let mut place = self.segments[files[0]].clone();
        for &f in &files[1..] {
            let same = place.iter().zip(&self.segments[f]);
            place.truncate(same.take_while(|(a, b)| a == b).count());
        }
        (place, files)
    }

    /// The folders and modules right inside `piece`, with their files, the
    /// largest first.
    fn inside(&self, (place, files): &Piece<'a>) -> Vec<Vec<usize>> {
        let mut inside: FxHashMap<&[u8], Vec<usize>> = FxHashMap::default();
        for &f in files {
            if let Some(&next) = self.segments[f].get(place.len()) {
                inside.entry(next).or_default().push(f);
            }
        }
        let mut inside: Vec<(&[u8], Vec<usize>)> = inside.into_iter().collect();
        inside.sort_by_key(|(name, files)| (Reverse(self.size(files)), *name));
        inside.into_iter().map(|(_, files)| files).collect()
    }

    /// Whether the change adds or removes all of `files`.
    fn alike(&self, files: &[usize]) -> bool {
        let state = self.states[files[0]];
        state != State::Changed && files.iter().all(|&f| self.states[f] == state)
    }

    /// The files of the largest folder or module in `piece` that the change
    /// adds or removes whole, when that's `least` lines or more.
    fn stands_out(&self, piece: &Piece<'a>, least: usize) -> Option<Vec<usize>> {
        let mut out: Option<Vec<usize>> = None;
        let mut left = self.inside(piece);
        while let Some(files) = left.pop() {
            let size = self.size(&files);
            let smaller = out.as_ref().is_some_and(|out| self.size(out) >= size);
            let generated = files.len() == 1 && size > GENERATED;
            if size < least || smaller || generated {
                continue;
            }
            if self.alike(&files) {
                out = Some(files);
            } else {
                left.extend(self.inside(&self.piece(files)));
            }
        }
        out
    }

    fn run(&self, files: Vec<usize>) -> Vec<Piece<'a>> {
        let total = self.size(&files);
        let (mut small, whole) = (total.div_ceil(SMALL), total.div_ceil(WHOLE));
        let all_alike = self.alike(&files);
        let mut pieces = vec![self.piece(files)];
        loop {
            let shown = pieces.iter().filter(|(_, of)| self.size(of) >= small);
            let many = shown.count();
            if many >= MOST - 1 {
                break;
            }
            let splits = pieces.iter().enumerate().filter_map(|(i, piece)| {
                let (place, files) = piece;
                let size = self.size(files);
                // A module the change adds or removes is one thing, unless
                // it's most of the change.
                let alike = self.alike(files) && !all_alike;
                if size < whole || (alike && size < total.div_ceil(3)) {
                    return None;
                }
                let one = (self.stands_out(piece, total.div_ceil(STANDS_OUT)))
                    .filter(|one| one.len() < files.len() && !alike);
                let stands_out = one.is_some();
                let of = one.or_else(|| self.inside(piece).into_iter().next())?;
                let splits = of.len() < files.len() && self.size(&of) >= small;
                // What shares no folder, or only where code is kept, is no
                // one part.
                let loose = place.iter().all(|s| PLACES.contains(s));
                let weight = if loose { 2 * size } else { size };
                (splits && (many < ENOUGH || stands_out || loose)).then_some((
                    (stands_out, weight, Reverse(place)),
                    i,
                    of,
                ))
            });
            let Some((_, i, of)) = splits.max_by(|a, b| a.0.cmp(&b.0)) else {
                break;
            };
            let mut left = std::mem::take(&mut pieces[i].1);
            let out: FxHashSet<usize> = of.iter().copied().collect();
            left.retain(|f| !out.contains(f));
            pieces[i] = self.piece(left);
            pieces.push(self.piece(of));
        }
        loop {
            let merged = self.merge(pieces.clone(), small);
            if merged.len() <= MOST {
                return self.rests(merged, total.div_ceil(STANDS_OUT));
            }
            small *= 2;
        }
    }

    /// `pieces` with what's left of a folder put with what's left of the one
    /// it's in, when that's under `least` lines.
    fn rests(&self, mut pieces: Vec<Piece<'a>>, least: usize) -> Vec<Piece<'a>> {
        let is_in = |inner: &Piece, outer: &Piece| {
            inner.0.len() > outer.0.len() && inner.0.starts_with(&outer.0)
        };
        // The innermost first.
        pieces.sort_by_key(|(place, _)| (Reverse(place.len()), place.clone()));
        let mut i = 0;
        while i < pieces.len() {
            let of = &pieces[i];
            let holds = pieces.iter().any(|other| is_in(other, of));
            let outer = pieces
                .iter()
                .position(|other| is_in(of, other) && !other.0.is_empty());
            match outer.filter(|_| holds && self.size(&of.1) < least) {
                Some(outer) => {
                    let files = std::mem::take(&mut pieces[i].1);
                    pieces[outer].1.extend(files);
                    pieces.remove(i);
                }
                None => i += 1,
            }
        }
        pieces
    }

    /// `pieces` with those under `small` lines put in the piece they share
    /// the most folders with, or together when they share none.
    fn merge(&self, mut pieces: Vec<Piece<'a>>, small: usize) -> Vec<Piece<'a>> {
        // The innermost first, so one merged may make the next large enough.
        pieces.sort_by_key(|(place, _)| (Reverse(place.len()), place.clone()));
        let mut others: Vec<Vec<usize>> = Vec::new();
        let mut i = 0;
        while i < pieces.len() {
            if self.size(&pieces[i].1) >= small {
                i += 1;
                continue;
            }
            let (place, mut files) = pieces.remove(i);
            // What's left of a folder doesn't join what it gave up, nor a
            // module the change only edits one it adds.
            let near = (pieces.iter_mut())
                .filter(|(other, of)| {
                    (*other == place || !other.starts_with(&place)) && !self.alike(of)
                })
                .map(|piece| {
                    let same = place.iter().zip(&piece.0).take_while(|(a, b)| a == b);
                    (same.map(|(a, _)| *a).collect::<Vec<_>>(), piece)
                })
                .filter(|(same, _)| same.iter().any(|s| !PLACES.contains(s)))
                .max_by_key(|(same, (other, _))| {
                    (same == other, same.len(), Reverse(other.clone()))
                });
            match near {
                Some((_, piece)) => {
                    files.append(&mut piece.1);
                    *piece = self.piece(files);
                }
                None => others.push(files),
            }
        }
        let rest = pieces.iter().position(|(place, _)| place.is_empty());
        if let Some(rest) = rest.filter(|_| !others.is_empty()) {
            pieces[rest].1.extend(others.concat());
        } else if others.len() > 1 {
            pieces.push((Vec::new(), others.concat()));
        } else {
            pieces.extend(others.pop().map(|files| self.piece(files)));
        }
        // Two joined may be the folder another is what's left of.
        pieces.sort_by(|a, b| a.0.cmp(&b.0));
        pieces.dedup_by(|b, a| {
            let same = a.0 == b.0;
            if same {
                a.1.append(&mut b.1);
            }
            same
        });
        pieces
    }
}

/// The names of a change's folders and modules.
struct Names {
    /// Every one's path, without the folders that only say where code is.
    all: BTreeSet<Vec<BString>>,
}

impl Names {
    fn of(files: &[File]) -> Self {
        let mut all = BTreeSet::new();
        for file in files.iter().filter(|f| f.group == Group::Code) {
            let segments = segments(file.path.as_ref());
            for len in 1..=segments.len() {
                all.insert(named(&segments[..len]));
            }
        }
        Self { all }
    }

    /// Names each of `parts`, of `files`, that is a folder or a module, each
    /// otherwise. One that another is in is the rest of it.
    fn give(&self, parts: &mut [Part], files: &[File]) {
        let kept = kept_in(parts, files);
        for part in &mut *parts {
            part.name = self.name(&part.place);
        }
        for i in 0..parts.len() {
            let [all, kept] = [&parts[i].place, &kept[i]].map(|of| named(&slices(of)));
            let whole = all.join(&b'/').to_str_lossy().into_owned();
            let own = all.strip_prefix(&kept[..]).filter(|own| !own.is_empty());
            if parts[i].name.as_ref() == Some(&whole)
                && let Some(own) = own
            {
                // Of all of its path, what's the same for the others says
                // nothing, unless another's is the same without it.
                let own = own.join(&b'/').to_str_lossy().into_owned();
                let end = format!("/{own}");
                let mut others = parts.iter().enumerate().filter(|(other, _)| *other != i);
                let names = |(_, of): (usize, &Part)| {
                    let name = of.name.as_ref();
                    name.is_some_and(|name| *name == own || name.ends_with(&end))
                };
                if !others.any(names) {
                    parts[i].name = Some(own);
                }
            }
        }
        for i in alike(parts) {
            let name = named(&slices(&parts[i].place)).join(&b'/');
            parts[i].name = Some(name.to_str_lossy().into_owned());
        }
        // Two may differ by a folder that's left out of both.
        for i in alike(parts) {
            let name = parts[i].place[kept[i].len()..].join(&b'/');
            parts[i].name = Some(name.to_str_lossy().into_owned());
        }
        if !alike(parts).is_empty() {
            for part in parts.iter_mut().filter(|part| !part.place.is_empty()) {
                part.name = Some(part.place.join(&b'/').to_str_lossy().into_owned());
            }
        }
        let places: Vec<Vec<BString>> = parts.iter().map(|part| part.place.clone()).collect();
        for part in parts {
            let holds = |other: &Vec<BString>| {
                other.len() > part.place.len() && other.starts_with(&part.place)
            };
            if let Some(name) = part.name.take_if(|_| places.iter().any(holds)) {
                part.name = Some(format!("rest of {name}"));
            }
        }
    }

    /// The name of the folder or module at `place`: as much of its path's
    /// end as no other's has. One that's in another of its package has the
    /// other's name too, as its own alone says little.
    fn name(&self, place: &[BString]) -> Option<String> {
        let segments: Vec<&[u8]> = place.iter().map(|s| s.as_slice()).collect();
        if segments.is_empty() {
            return None;
        }
        let path = named(&segments);
        let package = segments
            .iter()
            .rposition(|s| matches!(*s, b"src" | b"source"));
        let inside = segments.len() - package.map_or(0, |at| at + 1);
        let least = inside.clamp(1, 2);
        let unique = (least..path.len()).find(|&len| {
            let end = &path[path.len() - len..];
            (self.all.iter()).all(|other| *other == path || !other.ends_with(end))
        });
        let name = &path[path.len() - unique.unwrap_or(path.len())..];
        Some(name.join(&b'/').to_str_lossy().into_owned())
    }
}

fn slices(place: &[BString]) -> Vec<&[u8]> {
    place.iter().map(|segment| segment.as_slice()).collect()
}

/// Those of `parts` with another's name.
fn alike(parts: &[Part]) -> Vec<usize> {
    let named = |name: &String| {
        let all = parts.iter().filter(|part| part.name.as_ref() == Some(name));
        all.count()
    };
    let alike = |i: &usize| parts[*i].name.as_ref().is_some_and(|name| named(name) > 1);
    (0..parts.len()).filter(alike).collect()
}

/// By each of `parts`, of `files`, the folders that all the parts in its
/// language are in, short of the part itself.
fn kept_in(parts: &[Part], files: &[File]) -> Vec<Vec<BString>> {
    // A part's language is its largest file's, by how that's called.
    let language = |part: &Part| {
        let largest = part
            .files
            .iter()
            .max_by_key(|&&f| (files[f].added + files[f].removed, Reverse(&files[f].path)));
        let path = largest.map(|&f| files[f].path.as_bstr());
        match path.and_then(|path| path.rsplit_once_str(".")) {
            Some((_, b"js" | b"jsx" | b"mjs" | b"cjs" | b"tsx")) => &b"ts"[..],
            Some((_, b"cc" | b"cpp" | b"h" | b"hpp")) => b"c",
            Some((_, extension)) => extension,
            None => b"",
        }
    };
    let mut kept: FxHashMap<&[u8], (Vec<BString>, usize)> = FxHashMap::default();
    for part in parts.iter().filter(|part| !part.place.is_empty()) {
        let (all, count) = (kept.entry(language(part))).or_insert_with(|| (part.place.clone(), 0));
        let same = all.iter().zip(&part.place).take_while(|(a, b)| a == b);
        let same = same.count();
        all.truncate(same);
        *count += 1;
    }
    (parts.iter())
        .map(|part| match kept.get(language(part)) {
            Some((all, 2..)) => all[..all.len().min(part.place.len().saturating_sub(1))].to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

/// The path of a folder or module as it's named.
fn named(segments: &[&[u8]]) -> Vec<BString> {
    let says = |s: &&[u8]| !PLACES.contains(s);
    let mut out: Vec<BString> = segments
        .iter()
        .copied()
        .filter(says)
        .map(BString::from)
        .collect();
    if out.is_empty() {
        out.extend(segments.last().map(|&s| s.into()));
    }
    out
}
