//! What all the code of one side says of a change: what relies on what it
//! changes, and what the tests reach, most of which the change leaves
//! alone.
//!
//! Every file is read as if it were new, into a [`Uses`] of its own, and
//! what that tells is kept.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet};

use super::reach::{Edges, How};
use super::{At, Def, Mention, Mentions, Reach, Uses, hash};
use crate::diff::{Options, Text};
use crate::git::{FileChange, Repo, Side, Status};
use crate::highlight::{Language, Registry, is_type};
use crate::navigate::{Manifest, Navigator, is_manifest, kept_out};
use crate::outline::{Facts, Outline};

/// The most files of code, and bytes of them, that a side has for it to be
/// read.
const MOST_FILES: usize = 4000;
const MOST_BYTES: u64 = 32 << 20;

/// A file that isn't code and is larger is data: it names none.
const MOST_TEXT: u64 = 1 << 20;

/// The most threads that read them.
const MOST_THREADS: usize = 8;

/// What's known of one side of a diff, with the code and the tests that the
/// diff leaves alone.
#[derive(Debug)]
pub struct Codebase {
    /// By path, each definition of the file's.
    files: FxHashMap<BString, Box<[Known]>>,
    /// By the [`super::hash`] of a name that it defines nowhere, how many
    /// files have it, tests left out.
    undefined: FxHashMap<u32, usize>,
    pub(super) twins: Twins,
    words: Words,
    /// [`Codebase::words`] has those of every file, and not of code alone.
    whole: bool,
    packages: Vec<Package>,
    /// The packages that each manifest says it depends on.
    needs: FxHashMap<BString, Vec<String>>,
}

/// The functions of no test by what they have in common with their copies,
/// and whether that's every word, each by path and line.
type Twins = FxHashMap<(u64, bool), Vec<(BString, Range<usize>)>>;

/// By the [`super::hash`] of each word, and of each of [`hosts`], how many
/// times it's in code, and in other files.
type Words = FxHashMap<u32, [u32; 2]>;

/// What's known of a definition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Known {
    /// The [`super::hash`] of its name, and the line it starts on.
    name: u32,
    line: u32,
    /// Whether a test reaches it.
    pub(super) reach: Reach,
    /// How many other files use it, and how many definitions do, its own
    /// file's among them. Tests are left out of both, and so is what may
    /// use another instead.
    pub(super) files: usize,
    pub(super) users: usize,
}

impl Codebase {
    /// Of the side of `navigator`, every file of which it reads, on several
    /// threads, and waits for: work for a worker thread. `None` for a side
    /// of over 4,000 files or 32MB of code, or with a file that can't be
    /// read, and once `stop` says so.
    #[must_use]
    pub fn read(
        repo: &Repo,
        navigator: &Navigator,
        registry: &Registry,
        stop: impl Fn() -> bool + Sync,
    ) -> Option<Self> {
        let is_code = |path: &BStr| registry.detect(path, b"").is_some_and(Language::has_tags);
        let files: Vec<(&BStr, &Side)> = (navigator.files_at(b""))
            .filter(|(path, _)| is_code(path))
            .take(MOST_FILES + 1)
            .collect();
        let size = |&(path, side): &(&BStr, &Side)| repo.size(path, side).unwrap_or_default();
        if files.len() > MOST_FILES || files.iter().map(size).sum::<u64>() > MOST_BYTES {
            return None;
        }
        // Text and data may name code too.
        let rest: Vec<(&BStr, &Side)> = (navigator.files_at(b""))
            .filter(|(path, _)| !is_code(path) && !kept_out(path))
            .filter(|of| size(of) <= MOST_TEXT)
            .take(MOST_FILES + 1)
            .collect();
        let readable = rest.len() <= MOST_FILES && rest.iter().map(size).sum::<u64>() <= MOST_BYTES;
        let rest = if readable { &rest[..] } else { &[] };
        let next = AtomicUsize::new(0);
        let read = |repo: &Repo| {
            let mut out = Vec::new();
            let mut words = Words::default();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if stop() {
                    return None;
                }
                if let Some((path, side)) = files.get(at) {
                    out.push(whole_file(repo, path, **side, registry, &mut words)?);
                } else if let Some((path, side)) = rest.get(at - files.len()) {
                    let text = repo.load(path, side).unwrap_or_default();
                    count(&text, &mut words, false);
                } else {
                    break;
                }
            }
            Some((out, words))
        };
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let mut uses = Uses::default();
        let mut words = Words::default();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads.div_ceil(2).min(MOST_THREADS))
                .map(|_| {
                    let (repo, read) = (repo.without_object_cache(), &read);
                    scope.spawn(move || read(&repo))
                })
                .collect();
            for worker in workers {
                let files = worker.join();
                let read = files.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                for (path, outline, mentions) in read.0 {
                    uses.put(path, &outline, mentions);
                }
                for (word, [code, rest]) in read.1 {
                    let of = words.entry(word).or_default();
                    *of = [of[0] + code, of[1] + rest];
                }
            }
            Some(())
        })?;
        let mut out = Self::of(&uses);
        (out.words, out.whole) = (words, readable);
        for (path, side) in navigator
            .files_at(b"")
            .filter(|(path, _)| is_manifest(path))
        {
            let text = Text::new(repo.load(path, side).unwrap_or_default());
            if let Some(manifest) = Manifest::of(path, &text) {
                let names = manifest.needs.into_iter().map(|of| of.name);
                out.needs.insert(path.to_owned(), names.collect());
            }
        }
        out.packages = (navigator.files_at(b""))
            .filter_map(|(path, side)| Package::of(path, side, repo, navigator))
            .collect();
        Some(out)
    }

    /// Of the side whose every file `uses` has, as if it were new.
    pub(crate) fn of(uses: &Uses) -> Self {
        let (how, edges) = uses.reach(true);
        let relied = Relied::of(uses, &edges);
        let files = (0..).zip(&uses.files).filter_map(|(id, file)| {
            let file = file.as_ref()?;
            let known = (0..)
                .zip(&file.items)
                .map(|(i, def)| relied.known((id, i), def, &how));
            Some((file.path.clone(), known.collect()))
        });
        let mut named: FxHashMap<u32, FxHashSet<u32>> = FxHashMap::default();
        let defined: FxHashSet<u32> = uses.names.iter().map(|(name, ..)| *name).collect();
        for &(name, file, by) in &uses.mentions {
            if by.is(Mention::CALLED) && !defined.contains(&name) && !uses.is_tests(file, by) {
                named.entry(name).or_default().insert(file);
            }
        }
        let mut twins = Twins::default();
        for file in uses.files.iter().flatten().filter(|file| !file.tests) {
            for def in file.items.iter().filter(|def| !def.test) {
                let Some(twin) = def.twin else { continue };
                let lines = def.lines.0 as usize..def.lines.1 as usize;
                let alike = twin.alike.map(|alike| (alike, false));
                for key in [Some((twin.exact, true)), alike].into_iter().flatten() {
                    let all = twins.entry(key).or_default();
                    all.push((file.path.clone(), lines.clone()));
                }
            }
        }
        for all in twins.values_mut() {
            all.sort_unstable_by(|a, b| (&a.0, a.1.start).cmp(&(&b.0, b.1.start)));
        }
        Self {
            files: files.collect(),
            undefined: (named.into_iter())
                .map(|(name, files)| (name, files.len()))
                .collect(),
            twins,
            words: Words::default(),
            whole: false,
            packages: Vec::new(),
            needs: FxHashMap::default(),
        }
    }

    /// Whether there's one word alone, in all of the side, with the
    /// [`super::hash`] `name`.
    pub(super) fn is_said_once(&self, name: u32) -> bool {
        let times = self.words.get(&name);
        self.whole && times.is_some_and(|[code, rest]| code + rest == 1)
    }

    /// How many times `word`, or one of [`hosts`], is in the side's code,
    /// its tests and comments among it. `None` where that has none.
    pub(crate) fn times(&self, word: &[u8]) -> Option<u32> {
        self.words.get(&hash(word)).map(|[code, _]| *code)
    }

    /// Whether a package of the side that isn't of one of the manifests
    /// `but` depends on the one called `name`.
    pub(crate) fn needs(&self, name: &str, but: &dyn Fn(&BStr) -> bool) -> bool {
        let others = self.needs.iter().filter(|(path, _)| !but(path.as_ref()));
        others.flat_map(|(_, names)| names).any(|of| of == name)
    }

    /// Whether its package says that no code outside the side may use what's
    /// public in the file at `path`.
    pub(super) fn is_closed(&self, path: &BStr) -> bool {
        self.package(path)
            .is_some_and(|package| !package.publishes(path))
    }

    /// What's known of `def` of the file at `path`.
    pub(super) fn known(&self, path: &BStr, def: &Def) -> Option<Known> {
        let mut known = self.files.get(path)?.iter().copied();
        known.find(|known| (known.name, known.line) == (def.name, def.lines.0))
    }

    /// How many files have the name of `def`, which is removed, and nothing
    /// else has.
    pub(super) fn naming(&self, def: &Def) -> usize {
        self.undefined.get(&def.name).copied().unwrap_or_default()
    }

    /// Whether code outside the side may use what's public in the file at
    /// `path`, as Cargo's and npm's packages say of themselves.
    #[must_use]
    pub fn is_published(&self, path: &BStr) -> bool {
        self.package(path)
            .is_some_and(|package| package.publishes(path))
    }

    /// The package that the file at `path` is in.
    fn package(&self, path: &BStr) -> Option<&Package> {
        let packages = self.packages.iter();
        let around = packages.filter(|package| path.starts_with(&package.folder));
        around.max_by_key(|package| package.folder.len())
    }
}

/// A package of a side.
#[derive(Debug)]
struct Package {
    /// Where it is, with the slash after it, if it's in a folder.
    folder: BString,
    shows: Shows,
}

/// What of a package other packages may use.
#[derive(Debug)]
enum Shows {
    Nothing,
    Everything,
    /// The modules that a Rust library says are public.
    Modules(Vec<BString>),
}

impl Package {
    /// The package that the file at `path` is the manifest of, if it is
    /// one.
    fn of(path: &BStr, side: &Side, repo: &Repo, navigator: &Navigator) -> Option<Self> {
        let cargo = path.strip_suffix(b"Cargo.toml");
        let folder = cargo.or_else(|| path.strip_suffix(b"package.json"))?;
        if !(folder.is_empty() || folder.ends_with(b"/")) {
            return None;
        }
        let text = repo.load(path, side).unwrap_or_default();
        let private = text.lines().any(|line| {
            let line: Vec<u8> = (line.iter().copied()).filter(|b| *b != b' ').collect();
            line.starts_with(b"publish=false") || line.starts_with(b"\"private\":true")
        });
        let lib = [folder, b"src/lib.rs"].concat();
        let shows = if private {
            Shows::Nothing
        } else if cargo.is_none() {
            Shows::Everything
        } else {
            let lib = navigator.files_at(&lib).find(|(path, _)| **path == lib);
            let text = lib.and_then(|(path, side)| repo.load(path, side).ok());
            let modules = text
                .iter()
                .flat_map(|text| text.lines())
                .filter_map(|line| {
                    let name = line.strip_prefix(b"pub mod ")?;
                    let end = name.find_byteset(b" ;{").unwrap_or(name.len());
                    Some(name[..end].into())
                });
            Shows::Modules(modules.collect())
        };
        Some(Self {
            folder: folder.into(),
            shows,
        })
    }

    /// Whether other packages may use what's public in its file at `path`.
    fn publishes(&self, path: &BStr) -> bool {
        match &self.shows {
            Shows::Nothing => false,
            Shows::Everything => true,
            Shows::Modules(modules) => {
                let inside = path[self.folder.len()..].strip_prefix(b"src/");
                inside.is_some_and(|inside| {
                    let end = inside.find_byteset(b"./").unwrap_or(inside.len());
                    &inside[..end] == b"lib" || modules.iter().any(|of| *of == inside[..end])
                })
            }
        }
    }
}

/// The files other than its own, and the definitions, that use something.
type Users = (FxHashSet<u32>, FxHashSet<At>);

/// By item, what uses it.
struct Relied(FxHashMap<At, Users>);

impl Relied {
    /// By what `edges` says uses what of `uses`.
    fn of(uses: &Uses, edges: &Edges) -> Self {
        let mut out: FxHashMap<At, Users> = FxHashMap::default();
        for (by, used) in edges {
            let Some(by) = by else { continue };
            for (at, _) in used.iter().filter(|(_, sure)| *sure) {
                let (files, definitions) = out.entry(*at).or_default();
                definitions.insert(*by);
                if by.0 != at.0 {
                    files.insert(by.0);
                }
            }
        }
        // What runs unnamed is used where its type is.
        for (id, file) in (0..).zip(&uses.files) {
            let Some(file) = file else { continue };
            for (i, def) in (0..).zip(&file.items) {
                let is_its = |of: &Def| is_type(of.kind) && Some(of.name) == def.container;
                if def.facts.is(Facts::UNNAMED)
                    && let Some(its) = (0..).zip(&file.items).find(|(_, of)| is_its(of))
                    && let Some(used) = out.get(&(id, its.0)).cloned()
                {
                    out.insert((id, i), used);
                }
            }
        }
        Self(out)
    }

    fn known(&self, at: At, def: &Def, how: &How) -> Known {
        let used = self.0.get(&at);
        Known {
            name: def.name,
            line: def.lines.0,
            reach: how.get(&at).copied().unwrap_or(Reach::No),
            files: used.map_or(0, |(files, _)| files.len()),
            users: used.map_or(0, |(_, users)| users.len()),
        }
    }
}

/// The file at `path` that `side` has, as if a diff added it; `None` when it
/// can't be read.
fn whole_file(
    repo: &Repo,
    path: &BStr,
    side: Side,
    registry: &Registry,
    words: &mut Words,
) -> Option<(BString, Outline, Mentions)> {
    let change = FileChange {
        path: path.to_owned(),
        status: Status::Added,
        old: None,
        new: Some(side),
        staging: None,
    };
    let diff = repo.file_diff(change, &Options::default()).ok()?;
    let outline = Outline::of(&diff, registry).ok()?;
    let mentions = Mentions::of(&diff, &outline, registry);
    count(diff.new.bytes(), words, true);
    Some((diff.change.path, outline, mentions))
}

/// Adds the words of `text`, which is code or isn't, to `words`.
fn count(text: &[u8], words: &mut Words, code: bool) {
    let is_word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || !b.is_ascii();
    let all = text.split(|b| !is_word(b)).filter(|word| word.len() > 1);
    for word in all.chain(hosts(text)) {
        words.entry(hash(word)).or_default()[usize::from(!code)] += 1;
    }
}

/// The hosts that `text` has an address at, each from its `://` on.
pub(crate) fn hosts(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.find_iter("://").map(|at| {
        let is_part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
        let rest = &text[at + 3..];
        let len = rest.iter().position(|b| !is_part(b)).unwrap_or(rest.len());
        &text[at..at + 3 + len]
    })
}

#[cfg(test)]
pub(super) mod tests;
