//! Which files of a change each of its readers reads. A change that's too
//! large for one is read by several side by side, so that it takes no longer
//! than a small one: each has about as much to do, in folders that are near
//! each other, with the tests and the docs that are by it. What a reader has
//! to do is the code its prompt holds, which it reads at once, and the files
//! it opens, each of which takes it another turn. No reader is given more
//! code than its prompt holds: what doesn't fit goes to another.

use std::collections::HashMap;

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::outline::Uses;
use dffy_core::overview::{File, Overview, State};

use crate::review::groups::decisions::is_read;

/// About how many lines of code that changed one reads.
const LINES: usize = 2_500;

/// How many more the readers may come to, for a change not to have one more
/// for a few lines.
const SPARE: usize = 1_000;

/// How many readers there are at most.
const MOST: usize = 12;

/// The most lines to read that one run has its readers read: past it, a
/// change is read in pieces ([`crate::review::groups::pieces`]).
pub(in crate::review::groups) const MOST_LINES: usize = MOST * LINES + SPARE;

/// What a file that its reader opens weighs besides its code, in bytes of a
/// prompt: about 200 lines. A file that was there before is opened to see
/// what's around its changes, and one that no prompt holds to read them.
const OPEN: usize = 8 << 10;

/// About how many bytes of a prompt a changed line takes, for a file that
/// isn't in one.
const LINE_BYTES: usize = 40;

/// How many there are of a change of this many lines in so many files of
/// code.
pub(in crate::review::groups) fn readers(lines: usize, files: usize) -> usize {
    let most = MOST.min(files).max(1);
    lines.saturating_sub(SPARE).div_ceil(LINES).clamp(1, most)
}

/// The lines that change in `file`, which tell how long it takes to read.
pub(in crate::review::groups) fn lines(file: &File) -> usize {
    file.added + file.removed
}

/// Who reads what. The files are by their index in [`Overview::files`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::review::groups) struct Split {
    /// What each reader is given, ascending.
    pub readers: Vec<Vec<usize>>,
    /// The code that they have no room for.
    pub left: Vec<usize>,
}

/// What a reader has of a file of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::review::groups) enum Code {
    /// What changes in it, in this many bytes of a prompt.
    Sent(usize),
    /// Nothing in a prompt: it's to open it.
    Open,
    /// Only its name, as a binary file or one that may hold secrets.
    Named,
}

/// Splits those files of `overview` that are `wanted`, which `uses` says
/// what of each other uses. A prompt holds `room` bytes of code, and `code`
/// says what a reader has of each file. When [`MOST`] readers have no room
/// for all of the code, `risk` says which to read first: the least, the
/// first.
pub(in crate::review::groups) fn split(
    (overview, uses): (&Overview, Option<&Uses>),
    wanted: impl Fn(usize) -> bool,
    risk: impl Fn(usize) -> usize,
    (room, code): (usize, impl Fn(usize) -> Code),
) -> Split {
    let files = overview.files();
    let wanted = (0..files.len()).filter(|&file| wanted(file));
    let (mut read, others): (Vec<usize>, Vec<usize>) =
        wanted.partition(|&at| is_read(&files[at]) && code(at) != Code::Named);
    let part = |file: usize| {
        let part = overview.part_of(files[file].path.as_bstr());
        part.unwrap_or(usize::MAX)
    };
    // Cut into pieces, this has each part in as few as it can, and each
    // folder of it.
    read.sort_by_cached_key(|&file| (part(file), &files[file].path));
    // By file: the bytes of a prompt its code takes, and what it all takes.
    let size = |file: usize| {
        let sent = match code(file) {
            Code::Sent(bytes) => Some(bytes).filter(|bytes| *bytes <= room),
            Code::Open | Code::Named => None,
        };
        let opened = sent.is_none() || files[file].state == State::Changed;
        let bytes = sent.unwrap_or_else(|| LINE_BYTES * lines(&files[file]));
        (sent.unwrap_or(0), bytes + usize::from(opened) * OPEN)
    };
    let mut left = leave(&mut read, |file| size(file).1, MOST * room, risk);
    let sizes: Vec<(usize, usize)> = read.iter().map(|&file| size(file)).collect();
    let near = |a: usize, b: usize| {
        let (a, b) = (read[a], read[b]);
        let of = |file: usize| folders(files[file].path.as_bstr());
        let shared = of(a).zip(of(b)).take_while(|(a, b)| a == b).count();
        2 * shared + usize::from(part(a) == part(b))
    };
    let most = MOST.min(read.len()).max(1);
    let total = read.iter().map(|&file| lines(&files[file])).sum();
    let bytes: usize = sizes.iter().map(|(bytes, _)| bytes).sum();
    let mut n = readers(total, read.len()).max(bytes.div_ceil(room.max(1)));
    let ends = loop {
        n = n.min(most);
        match cuts(&sizes, near, n, room) {
            Some(ends) => break ends,
            None if n < most => n += 1,
            None => break fill(&sizes, room),
        }
    };
    let mut readers = Vec::new();
    let mut start = 0;
    for end in ends {
        let piece = read[start..end].iter().copied();
        if readers.len() < most {
            readers.push(piece.collect());
        } else {
            left.extend(piece);
        }
        start = end;
    }
    left.sort_unstable();
    put(&mut readers, &others, files, uses);
    for reader in &mut readers {
        reader.sort_unstable();
    }
    Split { readers, left }
}

/// Takes the code out of `read` that readers have no room for, as `work`
/// says what each file takes of the `room` they all have, what `risk` puts
/// last first, and gives it.
fn leave(
    read: &mut Vec<usize>,
    work: impl Fn(usize) -> usize,
    mut room: usize,
    risk: impl Fn(usize) -> usize,
) -> Vec<usize> {
    let total: usize = read.iter().map(|&file| work(file)).sum();
    if total <= room {
        return Vec::new();
    }
    let mut riskiest = read.clone();
    riskiest.sort_by_cached_key(|&file| risk(file));
    let mut left = Vec::new();
    for file in riskiest {
        match room.checked_sub(work(file)) {
            Some(rest) => room = rest,
            None => left.push(file),
        }
    }
    left.sort_unstable();
    read.retain(|file| left.binary_search(file).is_err());
    left
}

/// Where each of `n` pieces of the files of `sizes` ends, each with about as
/// much work and none with more bytes than `room`; `None` when they don't
/// fit so. `near` is how near two files are: of those about where a piece is
/// to end, it's cut between the least near.
pub(in crate::review::groups) fn cuts(
    sizes: &[(usize, usize)],
    near: impl Fn(usize, usize) -> usize,
    n: usize,
    room: usize,
) -> Option<Vec<usize>> {
    let (mut bytes, mut work) = (vec![0], vec![0]);
    for &(of, takes) in sizes {
        bytes.push(bytes[bytes.len() - 1] + of);
        work.push(work[work.len() - 1] + takes);
    }
    let len = sizes.len();
    let mut out = Vec::with_capacity(n);
    let mut start = 0;
    // Each cut is near where it would be of equal pieces, so the last piece
    // isn't left with what the others were short of.
    let share = work[len] / n;
    let slack = share / 8;
    for k in 1..n {
        let after = n - k;
        let target = share * k;
        let fits = |end: &usize| {
            bytes[*end] - bytes[start] <= room && bytes[len] - bytes[*end] <= after * room
        };
        // A file at least for each of those after.
        let ends = (start + 1..=len - after).filter(fits);
        start = ends.min_by_key(|&end| {
            let off = work[end].abs_diff(target);
            if off <= slack {
                (0, near(end - 1, end), off)
            } else {
                (1, 0, off)
            }
        })?;
        out.push(start);
    }
    (bytes[len] - bytes[start] <= room).then_some(())?;
    out.push(len);
    Some(out)
}

/// Where each piece of the files of `sizes` ends when each takes as many as
/// fit in `room` bytes, for when [`cuts`] finds no way.
fn fill(sizes: &[(usize, usize)], room: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut taken = 0;
    for (end, &(bytes, _)) in sizes.iter().enumerate() {
        if taken + bytes > room && end > out.last().copied().unwrap_or(0) {
            out.push(end);
            taken = 0;
        }
        taken += bytes;
    }
    out.push(sizes.len());
    out
}

/// Gives each of `others`, which aren't code to read, to the reader whose
/// code it's by: the one with most of the code whose definitions it uses,
/// as `uses` says, and else the one with code in the same folder or the
/// nearest around it.
pub(in crate::review::groups) fn put(
    readers: &mut [Vec<usize>],
    others: &[usize],
    files: &[File],
    uses: Option<&Uses>,
) {
    if others.is_empty() {
        return;
    }
    let code: Vec<usize> = readers.iter().flatten().copied().collect();
    let uses_of = uses.map(|uses| using(uses, files, code.into_iter()));
    put_by(readers, others, files, uses_of.as_ref());
}

/// [`put`], with what [`using`] says of the code `readers` have.
pub(in crate::review::groups) fn put_by(
    readers: &mut [Vec<usize>],
    others: &[usize],
    files: &[File],
    uses_of: Option<&HashMap<usize, Vec<usize>>>,
) {
    let mut near: HashMap<&[u8], usize> = HashMap::new();
    let mut of: HashMap<usize, usize> = HashMap::new();
    for (reader, code) in readers.iter().enumerate() {
        for &file in code {
            of.insert(file, reader);
            for folder in around(files[file].path.as_bstr()) {
                near.entry(folder).or_insert(reader);
            }
        }
    }
    for &file in others {
        let its = uses_of.and_then(|of| of.get(&file));
        let votes = its.into_iter().flatten().filter_map(|code| of.get(code));
        let mut counted: HashMap<usize, usize> = HashMap::new();
        for &reader in votes {
            *counted.entry(reader).or_default() += 1;
        }
        let most = counted
            .into_iter()
            .max_by_key(|&(reader, n)| (n, std::cmp::Reverse(reader)));
        let path = files[file].path.as_bstr();
        let folder = around(path).find(|folder| near.contains_key(folder));
        let reader = most
            .map(|(reader, _)| reader)
            .or_else(|| folder.map(|folder| near[folder]));
        readers[reader.unwrap_or(0)].push(file);
    }
}

/// By file of `files`, the files of `code` whose definitions its changed
/// lines use, once for each it uses.
pub(in crate::review::groups) fn using(
    uses: &Uses,
    files: &[File],
    code: impl Iterator<Item = usize>,
) -> HashMap<usize, Vec<usize>> {
    let at: HashMap<&BStr, usize> = (files.iter().enumerate())
        .map(|(i, file)| (file.path.as_bstr(), i))
        .collect();
    let mut out: HashMap<usize, Vec<usize>> = HashMap::new();
    for file in code {
        let path = files[file].path.as_bstr();
        // An item that's there has a digest.
        let items = (0..).take_while(|&item| uses.item_digest(path, item).is_some());
        for item in items {
            for user in uses.used_by(path, item) {
                if let Some(&by) = at.get(user.path).filter(|&&by| by != file) {
                    out.entry(by).or_default().push(file);
                }
            }
        }
    }
    out
}

/// The folders that the file at `path` is in, the one around all first.
pub(in crate::review::groups) fn folders(path: &BStr) -> impl Iterator<Item = &[u8]> {
    let path: &[u8] = path.as_bytes();
    let folder = path.rfind_byte(b'/').map_or(&b""[..], |at| &path[..at]);
    folder.split(|&b| b == b'/')
}

/// The paths of those folders, the one it's right in first.
fn around(path: &BStr) -> impl Iterator<Item = &[u8]> {
    let path: &[u8] = path.as_bytes();
    let cut = |of: &[u8]| of.rfind_byte(b'/');
    std::iter::successors(cut(path), move |&at| cut(&path[..at]))
        .map(move |at| &path[..at])
        .chain([&b""[..]])
}
