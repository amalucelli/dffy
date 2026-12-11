//! Which files of a change each of its readers reads. A change that's too
//! large for one is read by several side by side, so that it takes no longer
//! than a small one: each has about as many lines of code, in folders that
//! are near each other, with the tests and the docs that are by it.

use std::collections::HashMap;

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::outline::Group;
use dffy_core::overview::{File, Overview};

use crate::review::groups::decisions::is_read;

/// About how many lines of code that changed one reads.
const LINES: usize = 2_500;

/// How many more the readers may come to, for a change not to have one more
/// for a few lines.
const SPARE: usize = 1_000;

/// How many readers there are at most, and about how many lines each reads
/// when that's too few of them for [`LINES`].
const MOST: usize = 12;
const MOST_LINES: usize = 5_000;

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

/// Splits those files of `overview` that are `wanted`. When [`MOST`] readers
/// have no room for all of the code, `risk` says which to read first: the
/// least, the first.
pub(in crate::review::groups) fn split(
    overview: &Overview,
    wanted: impl Fn(usize) -> bool,
    risk: impl Fn(usize) -> usize,
) -> Split {
    let files = overview.files();
    let wanted = (0..files.len()).filter(|&file| wanted(file));
    let (mut code, others): (Vec<usize>, Vec<usize>) = wanted.partition(|&at| is_read(&files[at]));
    let part = |file: usize| {
        let part = overview.part_of(files[file].path.as_bstr());
        part.unwrap_or(usize::MAX)
    };
    // Cut into pieces, this has each part in as few as it can, and each
    // folder of it.
    code.sort_by_cached_key(|&file| (part(file), &files[file].path));
    let left = leave(&mut code, files, risk);
    let total = code.iter().map(|&file| lines(&files[file])).sum();
    let mut readers = Vec::new();
    let mut start = 0;
    let near = |a: usize, b: usize| {
        let of = |file: usize| folders(files[file].path.as_bstr());
        let shared = of(a).zip(of(b)).take_while(|(a, b)| a == b).count();
        2 * shared + usize::from(part(a) == part(b))
    };
    let n = self::readers(total, code.len());
    for end in cuts(&code, files, near, n) {
        readers.push(code[start..end].to_vec());
        start = end;
    }
    put(&mut readers, others, files);
    for reader in &mut readers {
        reader.sort_unstable();
    }
    Split { readers, left }
}

/// Takes the code out of `code` that its readers have no room for, what
/// `risk` puts last first, and gives it.
fn leave(code: &mut Vec<usize>, files: &[File], risk: impl Fn(usize) -> usize) -> Vec<usize> {
    let mut room = MOST * MOST_LINES + SPARE;
    let total: usize = code.iter().map(|&file| lines(&files[file])).sum();
    if total <= room {
        return Vec::new();
    }
    let mut riskiest = code.clone();
    riskiest.sort_by_cached_key(|&file| risk(file));
    let mut left = Vec::new();
    for file in riskiest {
        match room.checked_sub(lines(&files[file])) {
            Some(rest) => room = rest,
            None => left.push(file),
        }
    }
    left.sort_unstable();
    code.retain(|file| left.binary_search(file).is_err());
    left
}

/// Where each of `n` pieces of `code` ends, each with about as many lines.
/// `near` is how near two files are: of those about where a piece is to end,
/// it's cut between the least near.
fn cuts(
    code: &[usize],
    files: &[File],
    near: impl Fn(usize, usize) -> usize,
    n: usize,
) -> Vec<usize> {
    let mut before = vec![0];
    for &file in code {
        before.push(before[before.len() - 1] + lines(&files[file]));
    }
    let mut out = Vec::with_capacity(n);
    let mut start = 0;
    for k in 1..n {
        let lines = (before[code.len()] - before[start]) / (n - k + 1);
        let (target, slack) = (before[start] + lines, lines / 3);
        // A file at least for each of those after.
        let ends = start + 1..=code.len() - (n - k);
        let cut = ends.min_by_key(|&end| {
            let off = before[end].abs_diff(target);
            if off <= slack {
                (0, near(code[end - 1], code[end]), off)
            } else {
                (1, 0, off)
            }
        });
        start = cut.unwrap_or(start);
        out.push(start);
    }
    out.push(code.len());
    out
}

/// Gives each of `others`, which aren't code to read, to the reader whose
/// code it's by: the one with code in the same folder or the nearest around
/// it, and of several, a test to the one with the code that it's named for.
fn put(readers: &mut [Vec<usize>], others: Vec<usize>, files: &[File]) {
    let mut near: HashMap<&[u8], usize> = HashMap::new();
    let mut named: HashMap<(&[u8], &[u8]), usize> = HashMap::new();
    for (reader, code) in readers.iter().enumerate() {
        for &file in code {
            let path = files[file].path.as_bstr();
            for folder in around(path) {
                near.entry(folder).or_insert(reader);
                named.entry((folder, stem(path))).or_insert(reader);
            }
        }
    }
    for file in others {
        let path = files[file].path.as_bstr();
        let folder = around(path).find(|folder| near.contains_key(folder));
        let reader = folder.map(|folder| match files[file].group {
            Group::Tests => *(named.get(&(folder, stem(path)))).unwrap_or_else(|| &near[folder]),
            _ => near[folder],
        });
        readers[reader.unwrap_or(0)].push(file);
    }
}

/// The folders that the file at `path` is in, the one around all first.
fn folders(path: &BStr) -> impl Iterator<Item = &[u8]> {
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

/// What the file at `path` is called, or of a test, what it tests.
fn stem(path: &BStr) -> &[u8] {
    let path: &[u8] = path.as_bytes();
    let name = path.rfind_byte(b'/').map_or(path, |at| &path[at + 1..]);
    let name = name.find_byte(b'.').map_or(name, |at| &name[..at]);
    let name = name.strip_prefix(b"test_").unwrap_or(name);
    let ends: [&[u8]; 4] = [b"_test", b"_tests", b"_spec", b"Test"];
    let end = ends.iter().find_map(|end| name.strip_suffix(*end));
    end.unwrap_or(name)
}
