//! A change that's more than one run reads ([`split::MOST_LINES`]) is
//! reviewed in pieces: the parts of the overview's map, each after the parts
//! it imports, with the tests, docs and other files that are by their code.
//! Parts next to each other in that order join to fill a piece, and one too
//! large for a piece is cut along its folders. No agent says what they are.
//!
//! Each piece is a diff of its own ([`Subject::piece`]): its own run, its
//! decisions and whether it's ready, kept by its files. The change is ready
//! once every piece is.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::git::{Repo, Snapshot};
use dffy_core::outline::{Group, Uses};
use dffy_core::overview::{self, Arrow, Kind, Link, Overview};

use super::decisions::marks::Marks;
use super::decisions::settle::{Basis, Settled};
use super::decisions::{self, Around, Reads, Sheet, is_read};
use super::findings::Others;
use super::findings::checks::Checked;
use super::kept;
use super::summary::split::{self, MOST_LINES};
use super::summary::{Now, Summary};
use super::took::{Pace, Takes, Took};
use super::walkthrough::Walkthrough;
use super::{Subject, hash};
use crate::plugin::json::Value;

/// How many of a split part's folders its piece is named by.
const NAMED: usize = 3;

/// Some of a change, read and decided on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Piece {
    /// By the parts of the map it's of: `tui · app, overview`, the folders
    /// after the dot being those of a part too large for one piece.
    pub name: String,
    /// By path, ascending.
    pub files: Vec<BString>,
    /// Of each of `files`, the lines that change in it that an agent reads.
    pub lines: Vec<usize>,
    /// The lines of code that change in it, tests and other files aside.
    pub code: usize,
    /// What an agent asked to would read of it.
    pub reads: Reads,
}

/// A piece of the change that was read, as what's kept of it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Earlier {
    /// What it's kept by.
    pub key: String,
    pub files: Vec<BString>,
    /// Whether `files` are all of the piece's, and so it can be kept as it
    /// was: what's kept lists the files it read changes of.
    pub whole: bool,
}

/// The pieces of the change that `overview` has, in the order to read them,
/// the map's `arrows` saying which part imports which and `uses` what code
/// a test or another file uses. None for a change that one run reads.
///
/// A piece read before, of `earlier`, keeps those of its files that are
/// still changed while they fit, so that what's kept of it is still its: a
/// part that grows elsewhere moves only the files of its own piece. New
/// files, and those of pieces that aren't kept, join a piece that has their
/// part while it fits, and what's left is split as on a first read.
pub(crate) fn pieces(
    overview: &Overview,
    arrows: &[Arrow],
    uses: Option<&Uses>,
    earlier: &[Earlier],
) -> Vec<Piece> {
    let files = overview.files();
    let parts = overview.parts();
    let weight = |of: &[usize]| -> usize {
        let read = of.iter().filter(|&&file| is_read(&files[file]));
        read.map(|&file| split::lines(&files[file])).sum()
    };
    let all: Vec<usize> = (0..files.len()).collect();
    if weight(&all) <= MOST_LINES || parts.is_empty() {
        return Vec::new();
    }
    let mut by_part: Vec<Vec<usize>> = parts.iter().map(|part| part.files.clone()).collect();
    let code: HashSet<usize> = by_part.iter().flatten().copied().collect();
    let others: Vec<usize> = all
        .into_iter()
        .filter(|file| !code.contains(file))
        .collect();
    split::put(&mut by_part, &others, files, uses);
    let order = order(parts.len(), arrows);
    let mut rank = vec![0; parts.len()];
    let mut part_of = vec![0; files.len()];
    for (at, &part) in order.iter().enumerate() {
        rank[part] = at;
        for &file in &by_part[part] {
            part_of[file] = part;
        }
    }
    let sizes: Vec<usize> = by_part.iter().map(Vec::len).collect();
    let mut out = kept_whole(earlier, files, weight);
    let placed: HashSet<usize> = out.iter().flatten().copied().collect();
    for &part in &order {
        by_part[part].retain(|file| !placed.contains(file));
        if by_part[part].is_empty() {
            continue;
        }
        let loose = weight(&by_part[part]);
        let home = out.iter_mut().find(|piece| {
            piece.iter().any(|&file| part_of[file] == part) && weight(piece) + loose <= MOST_LINES
        });
        if let Some(piece) = home {
            piece.append(&mut by_part[part]);
        }
    }
    // What's left joins up only between pieces that are kept, so that each
    // piece is still after what it imports.
    let kept: HashSet<usize> = out.iter().flatten().map(|&file| part_of[file]).collect();
    let mut open: Option<Vec<usize>> = None;
    for &part in &order {
        if kept.contains(&part) {
            out.extend(open.take());
        }
        let of = std::mem::take(&mut by_part[part]);
        if of.is_empty() {
            continue;
        }
        if weight(&of) > MOST_LINES {
            out.extend(open.take());
            out.extend(cut(of, &code, (overview, uses)));
            continue;
        }
        if open
            .as_ref()
            .is_some_and(|open| weight(open) + weight(&of) > MOST_LINES)
        {
            out.extend(open.take());
        }
        open.get_or_insert_default().extend(of);
    }
    out.extend(open);
    let first = |piece: &Vec<usize>| piece.iter().map(|&file| rank[part_of[file]]).min();
    out.sort_by_key(first);
    (out.into_iter())
        .map(|mut of| {
            of.sort_unstable();
            let name = name(&of, (&part_of, &rank, &sizes), &code, overview);
            let listed: Vec<overview::File> = of.iter().map(|&file| files[file].clone()).collect();
            let code = listed.iter().filter(|file| file.group == Group::Code);
            Piece {
                name,
                lines: (listed.iter())
                    .map(|file| usize::from(is_read(file)) * split::lines(file))
                    .collect(),
                code: code.map(split::lines).sum(),
                reads: Reads::of(&listed),
                files: listed.into_iter().map(|file| file.path).collect(),
            }
        })
        .collect()
}

/// The files of each of the pieces read before, `earlier`, that can be kept
/// as it was: those of its files still among `files`, no more than `weight`
/// lets a piece be, and none in a piece read since.
fn kept_whole(
    earlier: &[Earlier],
    files: &[overview::File],
    weight: impl Fn(&[usize]) -> usize,
) -> Vec<Vec<usize>> {
    let at: HashMap<&BStr, usize> = (files.iter().enumerate())
        .map(|(at, file)| (file.path.as_bstr(), at))
        .collect();
    let mut placed: HashSet<usize> = HashSet::new();
    let mut out = Vec::new();
    for earlier in earlier.iter().rev().filter(|earlier| earlier.whole) {
        let of: Vec<usize> = (earlier.files.iter())
            .filter_map(|path| at.get(path.as_bstr()).copied())
            .collect();
        let taken = of.iter().any(|file| placed.contains(file));
        if of.is_empty() || taken || weight(&of) > MOST_LINES {
            continue;
        }
        placed.extend(&of);
        out.push(of);
    }
    out
}

/// The name of the piece that has `files`, by the parts they're of in the
/// order to read them, `part_of` and `rank` saying which and where and
/// `sizes` how many files each has. Of a part it has only some of, the
/// folders its code is in follow: `tui · app, overview`.
fn name(
    files: &[usize],
    (part_of, rank, sizes): (&[usize], &[usize], &[usize]),
    code: &HashSet<usize>,
    overview: &Overview,
) -> String {
    let parts = overview.parts();
    let mut of: Vec<usize> = files.iter().map(|&file| part_of[file]).collect();
    of.sort_by_key(|&part| rank[part]);
    of.dedup();
    let named = of.into_iter().map(|part| {
        let name = parts[part].name.as_deref().unwrap_or("other files");
        let ours: Vec<usize> = (files.iter().copied())
            .filter(|&file| part_of[file] == part)
            .collect();
        let path = parts[part].path();
        let folders = folders(&ours, code, overview, path.as_bstr());
        if ours.len() == sizes[part] || folders.is_empty() {
            name.to_owned()
        } else {
            format!("{name} · {folders}")
        }
    });
    named.collect::<Vec<_>>().join(", ")
}

/// The `parts` in the order to read them: each after those it imports, as
/// `arrows` say, and else as the map lists them. Of parts that import each
/// other, the one that waits for the fewest goes first.
fn order(parts: usize, arrows: &[Arrow]) -> Vec<usize> {
    let imports: Vec<(usize, usize)> = (arrows.iter())
        .filter(|arrow| arrow.link != Link::Removed && arrow.from != arrow.to)
        .filter(|arrow| arrow.from < parts && arrow.to < parts)
        .map(|arrow| (arrow.from, arrow.to))
        .collect();
    let mut placed = vec![false; parts];
    let mut out = Vec::with_capacity(parts);
    while out.len() < parts {
        let waits = |part: usize| {
            let unplaced = imports
                .iter()
                .filter(|&&(from, to)| from == part && !placed[to]);
            unplaced.count()
        };
        let left = (0..parts).filter(|&part| !placed[part]);
        let Some(next) = left.min_by_key(|&part| (waits(part), part)) else {
            break;
        };
        placed[next] = true;
        out.push(next);
    }
    out
}

/// `files`, of a part too large for one piece, in as few pieces as hold
/// it: its code cut where the fewest folders are shared, and the rest with
/// the code it's by.
fn cut(
    files: Vec<usize>,
    code: &HashSet<usize>,
    (overview, uses): (&Overview, Option<&Uses>),
) -> Vec<Vec<usize>> {
    let all = overview.files();
    let (mut ours, others): (Vec<usize>, Vec<usize>) =
        files.into_iter().partition(|file| code.contains(file));
    ours.sort_by(|&a, &b| all[a].path.cmp(&all[b].path));
    let lines = |file: usize| usize::from(is_read(&all[file])) * split::lines(&all[file]);
    let sizes: Vec<(usize, usize)> = ours.iter().map(|&file| (0, lines(file))).collect();
    let near = |a: usize, b: usize| {
        let of = |file: usize| split::folders(all[ours[file]].path.as_bstr());
        of(a).zip(of(b)).take_while(|(a, b)| a == b).count()
    };
    let total: usize = sizes.iter().map(|(_, lines)| lines).sum::<usize>()
        + others.iter().map(|&file| lines(file)).sum::<usize>();
    let mut n = total.div_ceil(MOST_LINES);
    let uses_of = uses.map(|uses| split::using(uses, all, ours.iter().copied()));
    loop {
        let n_of = n.min(ours.len()).max(1);
        let ends = split::cuts(&sizes, near, n_of, 0).unwrap_or_else(|| vec![ours.len()]);
        let mut pieces: Vec<Vec<usize>> = Vec::with_capacity(ends.len());
        let mut start = 0;
        for end in ends {
            pieces.push(ours[start..end].to_vec());
            start = end;
        }
        split::put_by(&mut pieces, &others, all, uses_of.as_ref());
        let heavy = |piece: &Vec<usize>| piece.iter().map(|&file| lines(file)).sum::<usize>();
        if n_of == ours.len() || pieces.iter().all(|piece| heavy(piece) <= MOST_LINES) {
            return pieces;
        }
        n += 1;
    }
}

/// The folders of a part at `path` that the code among `files` is in, as
/// many as [`NAMED`]: `app, overview, tree and 2 more`.
fn folders(files: &[usize], code: &HashSet<usize>, overview: &Overview, path: &BStr) -> String {
    let mut names: Vec<String> = Vec::new();
    for &file in files.iter().filter(|file| code.contains(file)) {
        let of = overview.files()[file].path.as_bstr();
        let inside = match of.strip_prefix(path.as_bytes()) {
            Some([b'/', rest @ ..]) if !path.is_empty() => rest,
            // The file beside the folder, as `groups.rs` is `groups/`'s.
            Some(_) if !path.is_empty() => &of[of.rfind_byte(b'/').map_or(0, |at| at + 1)..],
            _ => of,
        };
        let first = inside.split(|&b| b == b'/').next().unwrap_or_default();
        let stem = first.find_byte(b'.').map_or(first, |at| &first[..at]);
        let name = stem.to_str_lossy().into_owned();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(NAMED);
    names.truncate(NAMED);
    let mut out = names.join(", ");
    if more > 0 {
        let _ = write!(out, " and {more} more");
    }
    out
}

/// What the key of a piece has after its change's: which `files` are in it.
fn with(files: &[BString]) -> String {
    let mut sorted: Vec<&BString> = files.iter().collect();
    sorted.sort();
    let mut all = Vec::new();
    for path in sorted {
        all.extend_from_slice(path);
        all.push(0);
    }
    format!(" piece {:016x}", hash(&all))
}

impl Subject {
    /// The piece of it that has `files`, a diff of its own. What's kept of
    /// it is the same while it has the same files, whatever else changes:
    /// after new commits too, also of a diff between two trees, which is
    /// another diff then. Its hashes of what changes in each file say
    /// whether that's still what was read. It's kept with the change, by
    /// the change's lineage, and let go with it. A piece whose files are
    /// mostly another's that was read takes what's kept of that
    /// ([`kept`]).
    pub(crate) fn piece(&self, files: &[BString]) -> Self {
        Self {
            key: format!("{}{}", self.lineage, with(files)),
            change: Some(self.lineage.clone()),
            ..self.clone()
        }
    }

    /// Whether it's the piece of its change that has `files`.
    pub(crate) fn is_piece_with(&self, files: &[BString]) -> bool {
        self.is_piece() && self.key.ends_with(&with(files))
    }

    /// The pieces of it that were read, the last read last. It reads a
    /// file, so it's work for another thread than one that draws.
    pub(crate) fn earlier(&self) -> Vec<Earlier> {
        let Some(dir) = self.store.as_deref() else {
            return Vec::new();
        };
        let file = dir.join(<Summary as kept::Kept>::FILE);
        let read = kept::pieces_of(&file, &self.lineage).unwrap_or_default();
        (read.into_iter())
            .map(|(key, paths)| {
                let files: Vec<BString> = paths.into_iter().map(BString::from).collect();
                let whole = self.piece(&files).key == key;
                Earlier { key, files, whole }
            })
            .collect()
    }

    /// Has what's kept of the piece `from` read before be this piece's,
    /// which has `files`, so that it's found as this one's from now on:
    /// the reading, what the user decided of it, the pages to read it by and
    /// which checks were made. What was dffy's is still. It waits for the files' locks, so it's
    /// work for another thread than one that draws.
    fn take_from(&self, from: &str, files: &[BString]) -> Result<(), String> {
        let Some(dir) = self.store.as_deref() else {
            return Ok(());
        };
        let ours = self.ours.read();
        let paths: Vec<String> = files
            .iter()
            .map(|path| path.to_str_lossy().into_owned())
            .collect();
        let kinds = [
            (<Summary as kept::Kept>::FILE, Some(paths.as_slice())),
            (<Marks as kept::Kept>::FILE, None),
            (<Walkthrough as kept::Kept>::FILE, None),
            (<Checked as kept::Kept>::FILE, None),
        ];
        for (file, piece) in kinds {
            let moved = kept::move_to(&dir.join(file), (from, &self.key), piece)?;
            if let Some([was, now]) = moved.filter(|[was, _]| ours.has(was)) {
                self.ours.replace(Some(&was), &now)?;
            }
        }
        Ok(())
    }

    /// What the runs kept in its repository took for the lines they read,
    /// those of any change, but for runs that stopped before the end;
    /// `None` when none says. It reads a file, so it's work for another
    /// thread than one that draws.
    pub(crate) fn pace(&self) -> Option<Pace> {
        let dir = self.store.as_deref()?;
        let file = dir.join(<Summary as kept::Kept>::FILE);
        let results = kept::results(&file).ok()?;
        let whole = (results.iter()).filter(|r| r.get("partial") != Some(&Value::Bool(true)));
        let took = whole.filter_map(|result| Took::decode(result.get("took")?));
        Pace::of_runs(&took.collect::<Vec<_>>())
    }

    /// What a run of it would let go of what's kept of other changes, as
    /// more would be kept than are; `None` when that's nothing.
    pub(crate) fn dropping(&self) -> Result<Option<Dropping>, String> {
        let results = self.dropping_of::<Summary>()?;
        let mut changes: Vec<&str> = Vec::new();
        for result in &results {
            let of = |key| result.get(key).and_then(Value::as_str);
            let change = of("change").or_else(|| of("key")).unwrap_or_default();
            if !changes.contains(&change) {
                changes.push(change);
            }
        }
        Ok((!changes.is_empty()).then_some(Dropping {
            changes: changes.len(),
        }))
    }
}

/// What's kept of older changes that a run would let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dropping {
    pub changes: usize,
}

/// A piece, with what's kept of it.
#[derive(Debug, Clone)]
pub(crate) struct Made {
    pub piece: Piece,
    pub subject: Subject,
    pub summary: Option<Arc<Summary>>,
    pub marks: Marks,
    /// What's so of its decisions now.
    pub settled: Option<Settled>,
    /// Why what's kept of it couldn't be read.
    pub failed: Option<String>,
    /// None of it was read as it's split now, but some of its files were, in
    /// another piece: it's to be read again.
    pub moved: bool,
    /// What matters most of what dffy is sure of in its files, or finds
    /// worth a look, the most first: [`strongest`].
    pub strongest: Vec<(Strong, usize)>,
    /// What a read of it would take, as earlier runs here say.
    pub takes: Option<Takes>,
}

/// A kind of fact that a piece is told by before it's read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Strong {
    /// What its code can do now: each kind of power, once for each thing
    /// it's done to.
    Powers,
    TestsRemoved,
    /// The files that pin a contract.
    Contract,
    /// The functions no test names.
    Untested,
    /// The tables and columns a migration drops.
    Dropped,
}

/// The most kinds a piece is told by.
const STRONGEST: usize = 4;

/// What matters most of `sure`, each with how many: what it's sure of before
/// what's worth a look, and else in [`Strong`]'s order. At most
/// [`STRONGEST`].
pub(crate) fn strongest(sure: &overview::Sure) -> Vec<(Strong, usize)> {
    let count = |facts: &[overview::Fact], strong: Strong| -> usize {
        let of = |kind: Kind| match strong {
            Strong::Powers => kind.is_power(),
            Strong::TestsRemoved => kind == Kind::TestRemoved,
            Strong::Contract => matches!(
                kind,
                Kind::ContractDescribed | Kind::ContractPinned | Kind::ContractExported
            ),
            Strong::Untested => kind == Kind::Untested,
            Strong::Dropped => kind == Kind::Dropped,
        };
        let places = facts.iter().filter(|fact| of(fact.kind));
        let places = places.flat_map(|fact| fact.places.iter().map(move |seen| (fact.kind, seen)));
        match strong {
            Strong::Powers => {
                let things = places.map(|(kind, seen)| (kind, seen.about.clone()));
                things.collect::<HashSet<_>>().len()
            }
            Strong::Contract => places
                .map(|(_, seen)| &seen.path)
                .collect::<HashSet<_>>()
                .len(),
            _ => places.count(),
        }
    };
    let all = [
        Strong::Powers,
        Strong::TestsRemoved,
        Strong::Contract,
        Strong::Untested,
        Strong::Dropped,
    ];
    let mut out: Vec<(bool, Strong, usize)> = Vec::new();
    for strong in all {
        let (sure, look) = (count(&sure.facts, strong), count(&sure.look, strong));
        if sure + look > 0 {
            out.push((sure == 0, strong, sure + look));
        }
    }
    out.sort();
    out.truncate(STRONGEST);
    out.into_iter().map(|(_, strong, n)| (strong, n)).collect()
}

impl Made {
    /// Whether what was read of it isn't so of it any more: some of its
    /// files changed since, or were read in another piece.
    pub(crate) fn changed_since(&self, sheet: &Sheet) -> bool {
        self.moved || sheet.since.is_some_and(|files| files > 0)
    }
}

impl Made {
    /// What's shown of what's to decide on it, while it's `reading` or not.
    pub(crate) fn sheet(&self, around: &Around, reading: bool) -> Sheet {
        let others = around.others.map(|others| others.only(&self.piece.files));
        let around = Around {
            settled: self.settled.as_ref(),
            others: others.as_ref(),
            ..*around
        };
        let review = self.subject.is_review();
        decisions::sheet(
            self.summary.as_deref(),
            &self.marks,
            (reading, review),
            &around,
        )
    }
}

/// Whether what was read of a piece of `read` files is still of `piece`:
/// those of them it still has are at least three quarters of them, and
/// hold at least three quarters of the lines it has to read. Two pieces
/// never share a file, so no reading is of two of them.
pub(super) fn is_still_of(read: &[BString], piece: &Piece) -> bool {
    let read: HashSet<&BString> = read.iter().collect();
    let has = |path: &&BString| read.contains(path);
    let still = piece.files.iter().filter(has).count();
    let lines = (piece.files.iter().zip(&piece.lines))
        .filter(|(path, _)| has(path))
        .map(|(_, &lines)| lines)
        .sum::<usize>();
    let all = piece.lines.iter().sum::<usize>();
    still > 0 && 4 * still >= 3 * read.len() && 4 * lines >= 3 * all
}

/// `pieces` of the diff `subject`, each with what's kept of it and what's
/// so of that now, in `repo` between `snapshots` whose changes are `now`,
/// its pieces read before being `earlier`, the last read last. A piece with
/// nothing kept of it takes what's kept of the last of those whose files
/// are still mostly its ([`is_still_of`]), and is said to have changed
/// since. It reads files, and may write them, so it's work for another
/// thread than one that draws.
pub(crate) fn kept(
    subject: &Subject,
    (pieces, earlier): (Vec<Piece>, &[Earlier]),
    (repo, snapshots): (&Repo, Option<[Snapshot; 2]>),
    now: &[Now],
) -> Vec<Made> {
    (pieces.into_iter())
        .map(|piece| {
            let subject = subject.piece(&piece.files);
            let files: HashSet<&BString> = piece.files.iter().collect();
            let now: Vec<Now> = (now.iter())
                .filter(|now| files.contains(&now.entry.path))
                .copied()
                .collect();
            let mut kept = subject.kept_summary();
            let mostly = (earlier.iter().rev()).find(|of| is_still_of(&of.files, &piece));
            if let (Ok(None), Some(of)) = (&kept, mostly) {
                kept = (subject.take_from(&of.key, &piece.files))
                    .map_err(|why| format!("what was read of it isn't kept as its: {why}"))
                    .and_then(|()| subject.kept_summary());
            }
            let (summary, failed) = match kept {
                Ok(summary) => (summary.map(Arc::new), None),
                Err(why) => (None, Some(why)),
            };
            let (marks, failed) = match subject.kept_marks() {
                Ok(marks) => (marks, failed),
                Err(why) => (Marks::default(), failed.or(Some(why))),
            };
            let basis = Basis {
                repo,
                snapshots,
                now: &now,
            };
            let settled = summary
                .as_ref()
                .map(|said| Settled::read(&basis, Some(said), &Others::default()));
            let had = |earlier: &Earlier| earlier.files.iter().any(|path| files.contains(path));
            let moved = summary.is_none() && earlier.iter().any(had);
            Made {
                piece,
                subject,
                summary,
                marks,
                settled,
                failed,
                moved,
                strongest: Vec::new(),
                takes: None,
            }
        })
        .collect()
}
