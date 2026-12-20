//! Where the changes a walkthrough names are in a file, and what of the
//! file it names nothing of, down to its lines.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use dffy_core::diff::{Line, LineKind, Text};
use dffy_core::document::{Lines, Side};
use dffy_core::git::FileDiff;
use dffy_core::highlight;
use dffy_core::outline::Outline;

use super::super::owners::Owners;
use super::super::read::{Cover, Few};
use super::super::sorted::{Changed, Part, Put, Quiet};
use super::super::{Entry, What, hash};
use super::{Name, Walkthrough, Was, Which};

/// All of entry `at` of a file's `count`, or of each with none.
fn whole(at: Option<usize>, count: usize) -> Arc<[Cover]> {
    match at {
        Some(at) => Arc::new([Cover::whole(at)]),
        None => (0..count).map(Cover::whole).collect(),
    }
}

/// A file's diff and what it changes, to find names in.
pub(super) struct File<'a> {
    diff: &'a FileDiff,
    outline: Option<&'a Outline>,
    entries: &'a [Entry],
    /// The changed lines of each of `entries`.
    all: Vec<Lines>,
    owners: Owners,
    /// What [`File::quiet`] looks for in the file, once it's asked: where the
    /// imports are on each side, and the lines of changes that add some.
    imports: [OnceCell<Vec<Range<usize>>>; 2],
    edited: OnceCell<Lines>,
    /// Which of `entries`, and of the outline's items, has an id, once that's
    /// asked: a page may name each of a file's many.
    by_id: OnceCell<[HashMap<String, usize>; 2]>,
}

/// One of a file's changes, by its place among them, or `None` for the
/// whole file, and which of its lines, `None` for all.
pub(super) type At = (Option<usize>, Option<Lines>);

impl<'a> File<'a> {
    pub(super) fn new(
        diff: &'a FileDiff,
        outline: Option<&'a Outline>,
        entries: &'a [Entry],
    ) -> Self {
        let whats: Vec<_> = entries.iter().map(|entry| entry.what).collect();
        let owners = Owners::new(diff, outline, &whats);
        let all = Lines::split(diff, entries.len(), |line| owners.of(line));
        Self {
            diff,
            outline,
            entries,
            all,
            owners,
            imports: Default::default(),
            edited: OnceCell::new(),
            by_id: OnceCell::new(),
        }
    }

    /// Which of the entries, and which of the outline's items, is `id`.
    fn with_id(&self, id: &str) -> [Option<usize>; 2] {
        let by_id = self.by_id.get_or_init(|| {
            let first = |ids: &mut dyn Iterator<Item = String>| {
                let mut out = HashMap::new();
                for (at, id) in ids.enumerate() {
                    out.entry(id).or_insert(at);
                }
                out
            };
            let items = self.outline.iter().flat_map(|outline| &outline.items);
            [
                first(&mut self.entries.iter().map(|entry| entry.id.clone())),
                first(&mut items.map(|item| crate::encode::item_id(&item.id))),
            ]
        });
        by_id.each_ref().map(|ids| ids.get(id).copied())
    }

    fn text(&self, side: Side) -> &'a Text {
        match side {
            Side::Old => &self.diff.old,
            Side::New => &self.diff.new,
        }
    }

    /// The changed lines of what's at `at`.
    fn lines(&self, (entry, lines): &At) -> Lines {
        match (entry, lines) {
            (_, Some(lines)) => lines.clone(),
            (Some(entry), None) => self.all[*entry].clone(),
            (None, None) => self.every(),
        }
    }

    /// Which of the file's changes what's at `at` is.
    fn covers(&self, (entry, lines): &At) -> Arc<[Cover]> {
        let Some(lines) = lines else {
            return whole(*entry, self.entries.len());
        };
        let mut out = Vec::new();
        for at in (0..self.entries.len()).filter(|at| entry.is_none_or(|of| of == *at)) {
            let all = &self.all[at];
            let these = all.without(&all.without(lines));
            if these.is_empty() {
                continue;
            }
            let few = (these != *all).then(|| {
                let all = self.hashes(all);
                let some = all
                    .iter()
                    .filter(|(side, at, _)| these.contains(*side, *at));
                Arc::new(Few::new(
                    some.map(|(.., hash)| *hash).collect(),
                    all.iter().map(|(.., hash)| *hash).collect(),
                ))
            });
            out.push(Cover { at, few });
        }
        out.into()
    }

    /// What each of `lines`, a whole change's, says, after the line it's
    /// under: one that comes between two makes the second another. Those that
    /// are alike are told apart by their order.
    fn hashes(&self, lines: &Lines) -> Vec<(Side, usize, u64)> {
        let mut alike: HashMap<u64, u64> = HashMap::new();
        let mut out = Vec::new();
        for side in [Side::Old, Side::New] {
            let text = self.text(side);
            for line in lines.ranges(side).iter().flat_map(Clone::clone) {
                let above = line
                    .checked_sub(1)
                    .map_or(&[][..], |above| text.line(above));
                let on = [u8::from(side == Side::New)];
                let mut says = hash(&[&on[..], above, b"\0", text.line(line)].concat());
                let before = alike.entry(says).or_default();
                if *before > 0 {
                    says = hash(&[says.to_le_bytes(), before.to_le_bytes()].concat());
                }
                *before += 1;
                out.push((side, line, says));
            }
        }
        out
    }

    /// Whether `lines` have all that entry `at` is now, or was if it's gone,
    /// but for blank lines.
    pub(super) fn is_all(&self, at: usize, lines: &Lines) -> bool {
        let all = &self.all[at];
        let gone = all.ranges(Side::New).is_empty();
        let side = if gone { Side::Old } else { Side::New };
        self.said(&all.without(lines), side).is_empty()
    }

    /// Every changed line.
    fn every(&self) -> Lines {
        (self.all.iter()).fold(Lines::default(), |all, of| all.and(of))
    }

    /// What `which` names: nothing when it isn't there.
    pub(super) fn find(&self, which: &Which) -> Vec<At> {
        match which {
            Which::File | Which::Folder => vec![(None, None)],
            Which::Id(id) => {
                let [entry, item] = self.with_id(id);
                if entry.is_some() {
                    return vec![(entry, None)];
                }
                // A type that only its members changed of names those.
                let Some((outline, of)) = self.outline.zip(item) else {
                    return Vec::new();
                };
                let within = |entry: &Entry| {
                    let What::Item(mut item) = entry.what else {
                        return false;
                    };
                    while let Some(parent) = outline.items[item].parent {
                        if parent == of {
                            return true;
                        }
                        item = parent;
                    }
                    false
                };
                (self.entries.iter().enumerate())
                    .filter(|(_, entry)| within(entry))
                    .map(|(at, _)| (Some(at), None))
                    .collect()
            }
            Which::Lines {
                side,
                lines,
                anchor,
            } => {
                let text = self.text(*side);
                let now = if anchor.lines.is_empty() {
                    Some(lines.clone()).filter(|lines| lines.end <= text.len())
                } else {
                    anchor.place(text, lines.start).same()
                };
                now.map_or_else(Vec::new, |now| self.on(*side, &now))
            }
            Which::Unchanged { .. } => Vec::new(),
        }
    }

    /// The changed lines among `lines` of `side`, by the change they're of.
    /// With all that a run of changes has on that side, what they took the
    /// place of, or what did theirs, is named too.
    fn on(&self, side: Side, lines: &Range<usize>) -> Vec<At> {
        let place = |line: &Line| match line.kind {
            LineKind::Removed => Some((Side::Old, line.old)),
            LineKind::Added => Some((Side::New, line.new)),
            LineKind::Context => None,
        };
        let among = |(of, at): (Side, usize)| of == side && lines.contains(&at);
        let mut whole = [Vec::new(), Vec::new()];
        let runs = (self.diff.hunks.iter())
            .flat_map(|hunk| hunk.lines.split(|line| line.kind == LineKind::Context));
        for run in runs {
            let mut on = run.iter().filter_map(place).filter(|of| of.0 == side);
            if on.next().is_some_and(among) && on.all(among) {
                for (of, at) in run.iter().filter_map(place) {
                    whole[usize::from(of == Side::New)].push(at..at + 1);
                }
            }
        }
        let [old, new] = whole;
        let whole = Lines::new(old, new);
        let sets = Lines::split(self.diff, self.entries.len(), |line| {
            let named = place(line).is_some_and(|of| among(of) || whole.contains(of.0, of.1));
            named.then(|| self.owners.of(line)).flatten()
        });
        (sets.into_iter().zip(&self.all).enumerate())
            .filter(|(_, (set, _))| !set.is_empty())
            .map(|(at, (set, all))| (Some(at), (set != *all).then_some(set)))
            .collect()
    }

    /// [`Was`] of what `which` names, as it is now.
    pub(super) fn was(&self, which: &Which) -> Was {
        let file = || match (self.diff.new.bytes(), self.diff.old.bytes()) {
            ([], old) => hash(old),
            (new, _) => hash(new),
        };
        let entry = |at: usize| &self.entries[at];
        match which {
            Which::File | Which::Folder => Was {
                text: file(),
                change: self.entries.first().map_or(0, |entry| entry.file),
            },
            Which::Id(id) => {
                let item = self.outline.zip(self.with_id(id)[1]);
                let item = item.map(|(outline, item)| &outline.items[item]);
                let text = item.map_or_else(file, |item| {
                    let (text, on) = (self.text(item.place.side), &item.place.lines);
                    hash(&text.bytes()[text.offset(on.start)..text.offset(on.end)])
                });
                let found = self.find(which).into_iter().filter_map(|(at, _)| at);
                Was {
                    text,
                    change: found.fold(0, |all, at| all ^ entry(at).hash),
                }
            }
            // Found by their text, they're as they were.
            Which::Lines { .. } | Which::Unchanged { .. } => Was::default(),
        }
    }

    /// The `lines` of `side` that aren't blank.
    fn said(&self, lines: &Lines, side: Side) -> Vec<usize> {
        let text = self.text(side);
        let said = lines.ranges(side).iter().flat_map(Clone::clone);
        said.filter(|&line| !text.line(line).trim_ascii().is_empty())
            .collect()
    }

    /// What `lines`, on either side, are if they have nothing to read: blank
    /// lines, and imports. One that was removed and edited into none that's
    /// there now isn't: what it brought in is gone.
    fn quiet(&self, lines: &Lines) -> Option<Quiet> {
        let sides = [Side::Old, Side::New];
        let rest = sides.map(|side| self.said(lines, side));
        if rest.iter().all(Vec::is_empty) {
            return Some(Quiet::Blank);
        }
        let [gone, _] = &rest;
        if !gone.is_empty() {
            let edited = self.edited.get_or_init(|| {
                let added = |line: &Line| (line.kind == LineKind::Added).then_some(0);
                // Both versions of an edited line are in the set of either.
                let mut edited = Lines::split(self.diff, 1, added);
                edited.pop().unwrap_or_default()
            });
            if !gone.iter().all(|line| edited.contains(Side::Old, *line)) {
                return None;
            }
        }
        let imports = sides.into_iter().zip(&rest).all(|(side, rest)| {
            let imported = |line: &usize| {
                let imports = self.imports(side);
                let after = imports.partition_point(|of| of.start <= *line);
                after > 0 && imports[after - 1].contains(line)
            };
            rest.iter().all(imported)
        });
        imports.then_some(Quiet::Imports)
    }

    /// The lines of `side` with imports and nothing else, in order.
    fn imports(&self, side: Side) -> &[Range<usize>] {
        let change = &self.diff.change;
        let path = match side {
            Side::Old => change.old_path(),
            Side::New => change.path.as_ref(),
        };
        self.imports[usize::from(side == Side::New)].get_or_init(|| {
            highlight::import_lines(crate::grammars(), path, self.text(side).bytes())
        })
    }
}

/// What a walkthrough's pages name in one file, and what they don't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    held: Vec<Held>,
    /// What's left of each of the file's changes, on no page, and how many
    /// lines that is.
    rest: Vec<Held>,
    lines: usize,
    /// What else is, with nothing to read.
    quiet: Vec<(Held, Quiet)>,
    /// The names that the file has something of, by their page and their
    /// place there: one of all of it may have nothing that the others don't.
    pub(in crate::review::groups) names: Vec<(usize, usize)>,
    /// Code that doesn't change, by its page, the place of its name there and
    /// its first line now.
    pub(in crate::review::groups) unchanged: Vec<(usize, usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    page: usize,
    /// The place of its name on the page.
    name: usize,
    /// `None` for the whole file.
    at: Option<usize>,
    lines: Option<Arc<Lines>>,
    changed: bool,
    covers: Arc<[Cover]>,
}

impl Held {
    /// Entry `at`, or so many of its lines, on no page.
    fn loose(at: usize, lines: Option<Arc<Lines>>, covers: Arc<[Cover]>) -> Self {
        Self {
            page: 0,
            name: 0,
            at: Some(at),
            lines,
            changed: false,
            covers,
        }
    }
}

impl Walkthrough {
    /// Where what the pages name in `file`, which `names` has, is in its
    /// `diff`, or with none, as it couldn't be read, in what's known without.
    /// It goes through the file's lines, so it's work for another thread than
    /// one that draws.
    ///
    /// A page that names all of the file, or a folder it's in, and something
    /// in it besides has that apart, and by the other name the rest.
    pub(crate) fn find(&self, names: &NamesIn, file: &Changed, diff: Option<&FileDiff>) -> Found {
        let path = file.path().to_string();
        let mut names: Vec<(usize, usize)> = names.each(&path).collect();
        names.sort_unstable();
        let names = names.into_iter();
        let names: Vec<(usize, usize, &Name)> = names
            .map(|(page, at)| (page, at, &self.pages[page].changes[at]))
            .collect();
        let Some(diff) = diff else {
            return Found::unread(&names, file.entries.len());
        };
        let read = File::new(diff, file.outline.as_deref(), &file.entries);
        let mut held: Vec<Held> = Vec::new();
        let mut on_a_page = vec![false; file.entries.len()];
        let mut covered = Lines::default();
        let (mut there, mut unchanged) = (Vec::new(), Vec::new());
        for names in names.chunk_by(|a, b| a.0 == b.0) {
            // What names the least goes first.
            let mut order: Vec<&(usize, usize, &Name)> = names.iter().collect();
            order.sort_by_key(|(_, _, name)| match name.which {
                Which::File => 1,
                Which::Folder => 2,
                _ => 0,
            });
            let mut taken = Lines::default();
            for &&(page, at, name) in &order {
                if let Which::Unchanged { lines, anchor } = &name.which {
                    let now = anchor.place(&diff.new, lines.start).same();
                    unchanged.extend(now.map(|now| (page, at, now.start)));
                    continue;
                }
                let found = read.find(&name.which);
                let changed = !found.is_empty() && read.changed_since(name, &path);
                there.extend((!found.is_empty()).then_some((page, at)));
                for mut found in found {
                    if found.0.is_none() && !taken.is_empty() {
                        let rest = read.every().without(&taken);
                        if rest.is_empty() {
                            continue;
                        }
                        found.1 = Some(rest);
                    }
                    let lines = read.lines(&found);
                    taken = taken.and(&lines);
                    covered = covered.and(&lines);
                    match found.0 {
                        Some(entry) => on_a_page[entry] = true,
                        None => on_a_page.fill(true),
                    }
                    held.push(Held {
                        page,
                        name: at,
                        covers: read.covers(&found),
                        at: found.0,
                        lines: found.1.map(Arc::new),
                        changed,
                    });
                }
            }
        }
        let mut left = Lines::default();
        let (mut rest, mut quiet) = (Vec::new(), Vec::new());
        for (at, all) in read.all.iter().enumerate() {
            let some = all.without(&covered);
            // One without changed lines, as of a file only renamed, is
            // covered once it's named.
            if some.is_empty() && (on_a_page[at] || !all.is_empty()) {
                continue;
            }
            let is = if some.is_empty() {
                None
            } else {
                read.quiet(&some)
            };
            if is.is_none() {
                left = left.and(&some);
            }
            let found = (Some(at), (some != *all).then_some(some));
            let covers = read.covers(&found);
            let of = Held::loose(at, found.1.map(Arc::new), covers);
            match is {
                Some(is) => quiet.push((of, is)),
                None => rest.push(of),
            }
        }
        Found {
            held,
            rest,
            lines: left.len(),
            quiet,
            names: there,
            unchanged,
        }
    }
}

/// What a walkthrough's pages name, by the file or the folder it's in: a diff
/// has many files, and the pages may name many things.
#[derive(Debug, Default)]
pub(crate) struct NamesIn {
    /// Each with its page and its place there.
    files: HashMap<String, Vec<(usize, usize)>>,
    /// By their path with the `/` it ends in.
    folders: HashMap<String, Vec<(usize, usize)>>,
}

impl NamesIn {
    pub(crate) fn new(of: &Walkthrough) -> Self {
        let mut out = Self::default();
        for (page, on) in of.pages.iter().enumerate() {
            for (at, name) in on.changes.iter().enumerate() {
                let paths = match name.which {
                    Which::Folder => &mut out.folders,
                    _ => &mut out.files,
                };
                match paths.get_mut(&name.path) {
                    Some(names) => names.push((page, at)),
                    None => drop(paths.insert(name.path.clone(), vec![(page, at)])),
                }
            }
        }
        out
    }

    /// The names of something in the file at `path`.
    fn each<'a>(&'a self, path: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        let folders = path.match_indices('/');
        let folders = folders.filter_map(|(end, _)| self.folders.get(&path[..=end]));
        let files = self.files.get(path).into_iter();
        files.chain(folders).flatten().copied()
    }

    /// Whether a page names anything in the file at `path`.
    pub(crate) fn has(&self, path: &str) -> bool {
        self.each(path).next().is_some()
    }
}

impl File<'_> {
    /// Whether what `name` names in the file, which is at `path`, is other
    /// code than its page was written on.
    fn changed_since(&self, name: &Name, path: &str) -> bool {
        let now = self.was(&name.which);
        let was = match name.which {
            Which::Folder => (name.each.iter()).find(|(of, _)| of == path).map(|of| of.1),
            _ => Some(name.was),
        };
        was.is_none_or(|was| now.text != was.text && now.change != was.change)
    }
}

impl Found {
    /// Of a file that couldn't be read, which `names` name something in and
    /// so many changes are known of: pages have it whole, or not at all.
    fn unread(names: &[(usize, usize, &Name)], entries: usize) -> Self {
        let all = |of: &&(usize, usize, &Name)| of.2.which.is_whole();
        let mut held: Vec<Held> = Vec::new();
        for &(page, name, _) in names.iter().filter(all) {
            if held.last().is_none_or(|last| last.page != page) {
                held.push(Held {
                    page,
                    name,
                    at: None,
                    lines: None,
                    changed: false,
                    covers: whole(None, entries),
                });
            }
        }
        let rest = if held.is_empty() { entries } else { 0 };
        let loose = |at| Held::loose(at, None, whole(Some(at), entries));
        Self {
            names: names.iter().filter(all).map(|of| (of.0, of.1)).collect(),
            held,
            rest: (0..rest).map(loose).collect(),
            lines: 0,
            quiet: Vec::new(),
            unchanged: Vec::new(),
        }
    }

    /// Where the changes of `file`, the one at `k`, are, as what was
    /// `found` in it says: on none of the pages without.
    pub(in crate::review::groups) fn put(found: Option<&Self>, k: usize, file: &Changed) -> Put {
        let part = |at: Option<usize>, lines: Option<Arc<Lines>>, covers: Arc<[Cover]>| {
            let first = file.entries.first();
            let (entries, at) = match (at, first) {
                (None, Some(first)) if first.what != What::File => {
                    let whole = Entry {
                        what: What::File,
                        id: "file".to_owned(),
                        hash: first.file,
                        ..first.clone()
                    };
                    (Arc::from([whole]), 0)
                }
                (at, _) => (Arc::clone(&file.entries), at.unwrap_or(0)),
            };
            Part {
                file: k,
                entries,
                at,
                lines,
                name: 0,
                changed: false,
                covers,
            }
        };
        let Some(found) = found else {
            let count = file.entries.len();
            let all = (0..count).map(|at| part(Some(at), None, whole(Some(at), count)));
            return Put {
                held: Vec::new(),
                rest: all.collect(),
                left: file.entries.first().map(|entry| entry.lines),
                quiet: Vec::new(),
            };
        };
        let held = found.held.iter().map(|held| {
            let part = Part {
                name: held.name,
                changed: held.changed,
                ..part(held.at, held.lines.clone(), Arc::clone(&held.covers))
            };
            (held.page, part)
        });
        let loose = |of: &Held| part(of.at, of.lines.clone(), Arc::clone(&of.covers));
        let quiet = found.quiet.iter().map(|(of, is)| (loose(of), *is));
        Put {
            held: held.collect(),
            rest: found.rest.iter().map(loose).collect(),
            left: Some(found.lines),
            quiet: quiet.collect(),
        }
    }
}
