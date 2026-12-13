//! Which changed code uses which, across a diff's files, and which moved
//! between them.
//!
//! Each file's [`Mentions`] are read on their own, from its diff, as its
//! [`Outline`] is. [`Uses`] joins them by name when it's asked. So files
//! come in any order, one read again takes the place of what it was, and a
//! name that some file defines later is found in those read before.
//!
//! Names are matched, not resolved, as go to definition's are. What tells
//! one name's uses from another's is how the code writes them and what else
//! it names, so a use that says too little isn't counted ([`Uses::is_use`]).

use std::collections::BTreeSet;
use std::hash::{Hash as _, Hasher as _};
use std::ops::RangeInclusive;

use gix::bstr::{BStr, BString};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use super::digest::{changed_lines, digest, item_digests};
use super::{Facts, Group, Id, Item, Mark, Outline, Place, Unlisted, is_header};
use crate::diff::LineKind;
use crate::git::FileDiff;
use crate::highlight::{DefinitionKind, Language, Registry, Twin, is_function, is_type};
use crate::navigate::{Comments, calls, each_name, shares_definitions};
use crate::view::Side;

mod codebase;
mod copied;
mod reach;
mod silent;

pub use codebase::Codebase;
pub(crate) use codebase::hosts;
pub use copied::{Came, Copied, Unused};
pub use reach::{Reach, Reached};
pub(crate) use silent::is_unchecked;
pub use silent::{Risk, Silent, Silently};

/// How code uses a name where it's written, and which item's code that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Mention(u32);

impl Mention {
    /// It's a call on a line that isn't added: the change keeps it.
    const KEPT: u32 = 1;
    /// It's called, or named by a path, as a function is.
    const CALLED: u32 = 1 << 1;
    /// After a path's `::`.
    const PATH: u32 = 1 << 2;
    /// Through a value or a type: after `.`, `->` or a type's `::`.
    const REACHED: u32 = 1 << 3;
    /// After a type's `::`.
    const OF_TYPE: u32 = 1 << 4;
    /// Through the value or the type that the code it's in is of.
    const OWN: u32 = 1 << 5;
    /// It's the name of the item it's in.
    const SAME: u32 = 1 << 6;
    /// The item it's in declares a local called so.
    const LOCAL: u32 = 1 << 7;
    /// The bits saying how.
    const HOW: u32 = 8;
    /// The item standing for the lines outside every item.
    const OUTSIDE: u32 = u32::MAX >> Self::HOW;

    /// The use of a name by `item` on a line `kept` or added, with `before`
    /// it and `after` it there, in `language`.
    fn new(
        (item, kept): (Option<usize>, bool),
        (before, after): (&[u8], &[u8]),
        language: &str,
    ) -> Self {
        let mut how = if kept { Self::KEPT } else { 0 };
        if let Some(path) = before.strip_suffix(b"::") {
            let word = reach::last_segment(path);
            let of_type = word.first().is_some_and(u8::is_ascii_uppercase);
            how |= match word {
                b"Self" => Self::CALLED | Self::REACHED | Self::OF_TYPE | Self::OWN,
                _ if of_type => Self::CALLED | Self::REACHED | Self::OF_TYPE,
                _ => Self::CALLED | Self::PATH,
            };
        } else if before.ends_with(b"->") || (before.ends_with(b".") && !before.ends_with(b"..")) {
            how |= Self::REACHED;
            if reach::is_own(before) {
                how |= Self::OWN;
            }
        }
        // A decorator, and JSX.
        let applied = before.ends_with(b"@")
            || (before.ends_with(b"<") && matches!(language, "javascript" | "tsx"));
        if applied || needs_no_call(language) || calls(before, after) {
            how |= Self::CALLED;
        }
        Self(item.map_or(Self::OUTSIDE, to_u32) << Self::HOW | how)
    }

    /// The first and the last that order can have.
    const ENDS: [Self; 2] = [Self(0), Self(u32::MAX)];

    fn item(self) -> Option<u32> {
        Some(self.0 >> Self::HOW).filter(|&item| item != Self::OUTSIDE)
    }

    fn is(self, how: u32) -> bool {
        self.0 & how != 0
    }
}

/// Whether code in `language` often uses a function without its
/// parentheses: to call it, or in C to pass it on.
fn needs_no_call(language: &str) -> bool {
    matches!(language, "bash" | "c" | "cpp" | "elixir" | "ruby" | "scala")
}

/// Whether code in `language` may reach what's no type's member with the
/// `.` it reaches members with, through a module or a package.
fn reaches_all(language: &str) -> bool {
    !matches!(language, "c" | "cpp" | "php" | "rust")
}

/// The names that a file's added lines use, and those its changed functions
/// call on the lines they keep, with digests of what it changes.
#[derive(Debug, Default)]
pub struct Mentions {
    /// `None` for a language whose definitions aren't known, and for a file
    /// with conflicts.
    language: Option<Language>,
    /// Each name's [`hash`] with how it's used, sorted, once each. One said
    /// to be a type's or a module's is there with that too
    /// ([`reach::within`]).
    names: Box<[(u32, Mention)]>,
    /// Its tests run the program they're of.
    runs: bool,
    /// Of the file's changed lines; `None` for a file that can't be read.
    digest: Option<u64>,
    /// [`item_digests`] of the outline's.
    digests: Box<[u64]>,
}

impl Mentions {
    /// The mentions in `diff`'s file, whose outline is `outline`, of the
    /// same diff. It parses nothing, but reads through the new side: work
    /// for a worker thread.
    #[must_use]
    pub fn of(diff: &FileDiff, outline: &Outline, registry: &Registry) -> Self {
        let (path, text) = if diff.new.is_empty() {
            (diff.change.old_path(), &diff.old)
        } else {
            (diff.change.path.as_ref(), &diff.new)
        };
        let language = (registry.detect(path, text.bytes()))
            .filter(|lang| lang.has_tags() && outline.unlisted != Some(Unlisted::Conflicted));
        Self {
            names: language.map_or_else(Box::default, |lang| names(diff, outline, lang)),
            runs: outline.group == Group::Tests && reach::runs_program(diff.new.bytes()),
            digest: Some(digest(diff, changed_lines(diff))),
            digests: item_digests(diff, &outline.items).into(),
            language: language.cloned(),
        }
    }
}

/// [`Mentions::names`] of `diff`'s file, in `lang`: of its code alone, where
/// it embeds that in other text.
fn names(diff: &FileDiff, outline: &Outline, lang: &Language) -> Box<[(u32, Mention)]> {
    let (text, language) = (&diff.new, lang.reads_as());
    let code = lang.code(text.bytes());
    let mut owners = Owners::new(outline);
    // The line's owner may be another of the items it declares.
    let mut declared: FxHashSet<(usize, &[u8])> = (outline.items.iter())
        .filter(|item| item.place.side == Side::New)
        .map(|item| (item.named, named(item).as_bytes()))
        .collect();
    let mut comments = Comments::new(language);
    let mut out = Vec::new();
    let mut locals: FxHashSet<(Option<usize>, u32)> = FxHashSet::default();
    let mut read = 0;
    for (line, kept) in lines(diff, outline) {
        if !code.contains(&text.offset(line)) {
            continue;
        }
        comments.skip(&text.bytes()[text.offset(read)..text.offset(line)]);
        read = line + 1;
        let bytes = text.line(line);
        let Some(code) = comments.line(bytes.strip_suffix(b"\n").unwrap_or(bytes)) else {
            continue;
        };
        let item = owners.of(line);
        let own = item.map(|i| named(&outline.items[i]).as_bytes());
        each_name(code, language, |word, at| {
            let word = &code[at..at + word.len() + mark_after(code, at + word.len(), language)];
            if declared.remove(&(line, word)) {
                return;
            }
            let after = &code[at + word.len()..];
            // Past which what opens after a name is no type's arguments:
            // each name on a line reads on from itself.
            let around @ (before, after) = (&code[..at], &after[..after.len().min(1024)]);
            if !kept || calls(before, after) {
                let mut by = Mention::new((item, kept), around, language);
                if own == Some(word) {
                    by.0 |= Mention::SAME;
                }
                if reach::is_closure(around) {
                    locals.insert((item, hash(word)));
                }
                let bare = !by.is(Mention::REACHED | Mention::PATH);
                if bare && !locals.is_empty() && locals.contains(&(item, hash(word))) {
                    by.0 |= Mention::LOCAL;
                }
                out.push((hash(word), by));
                let its = item.and_then(|i| outline.items[i].id.container.as_deref());
                if let Some(of) = reach::named_in(by, before, its) {
                    out.push((reach::within(of, word), by));
                }
                if language == "ruby" && assigns(around) {
                    out.push((hash(&[word, b"="].concat()), by));
                }
            }
        });
    }
    out.sort_unstable();
    // A line kept adds nothing to the same on one added.
    out.dedup_by(|b, a| a.0 == b.0 && a.1.0 | Mention::KEPT == b.1.0 | Mention::KEPT);
    out.into()
}

/// How long what ends a name at `at` of `code` beyond its word is: the `?`
/// or the `!` of a method's in Ruby and Elixir.
fn mark_after(code: &[u8], at: usize, language: &str) -> usize {
    let marked = matches!(language, "elixir" | "ruby")
        && matches!(code.get(at), Some(b'?' | b'!'))
        && !matches!(code.get(at + 1), Some(b'=' | b'~'));
    usize::from(marked)
}

/// Whether Ruby code with `before` a name and `after` it assigns through
/// it, which calls the method it names with `=`.
fn assigns((before, after): (&[u8], &[u8])) -> bool {
    let value = after.trim_ascii_start().strip_prefix(b"=");
    before.ends_with(b".") && value.is_some_and(|v| !matches!(v.first(), Some(b'=' | b'~' | b'>')))
}

/// The lines of `diff`'s new side read for names, in order, each with
/// whether the change keeps it: those added, and the rest of the functions
/// that changed.
fn lines(diff: &FileDiff, outline: &Outline) -> Vec<(usize, bool)> {
    let changed = outline.items.iter().filter(|item| {
        let kept = matches!(
            item.mark,
            Some(Mark::DeclarationChanged | Mark::BodyOnly | Mark::Changed)
        );
        kept && is_function(item.id.kind)
    });
    let mut lines: Vec<_> = (diff.hunks.iter().flat_map(|h| &h.lines))
        .filter(|l| l.kind == LineKind::Added)
        .map(|l| (l.new, false))
        .collect();
    // Many may be on the same lines.
    let mut places: Vec<_> = changed.map(|item| item.place.lines.clone()).collect();
    places.sort_unstable_by_key(|place| place.start);
    let mut read = 0;
    for place in places {
        lines.extend((place.start.max(read)..place.end).map(|line| (line, true)));
        read = read.max(place.end);
    }
    lines.sort_unstable();
    lines.dedup_by_key(|&mut (line, _)| line);
    lines
}

/// Which item each line of a new side is, asked of ever later lines.
struct Owners<'a> {
    items: &'a [Item],
    /// The marked items of the side, as they start, an outer one first.
    starts: Vec<usize>,
    /// The next of those to start.
    next: usize,
    /// Those that started and may not have ended.
    open: Vec<usize>,
    /// The side's lines outside every item left.
    outside: std::iter::Peekable<std::slice::Iter<'a, Place>>,
}

impl<'a> Owners<'a> {
    fn new(outline: &'a Outline) -> Self {
        let items = &outline.items;
        let mut starts: Vec<usize> = (0..items.len())
            .filter(|&i| items[i].place.side == Side::New && items[i].mark.is_some())
            .collect();
        starts.sort_by_key(|&i| {
            let lines = &items[i].place.lines;
            (lines.start, std::cmp::Reverse(lines.end))
        });
        // Of those on the same lines, as names one statement declares are,
        // the last is the innermost.
        starts.reverse();
        starts.dedup_by_key(|i| &items[*i].place.lines);
        starts.reverse();
        Self {
            items,
            starts,
            next: 0,
            open: Vec::new(),
            outside: outline.outside.iter().peekable(),
        }
    }

    /// The innermost item on added line `line`, or the one it's an
    /// attribute of.
    fn of(&mut self, line: usize) -> Option<usize> {
        let lines = |i: usize| &self.items[i].place.lines;
        while let Some(&i) = (self.starts.get(self.next)).filter(|&&i| lines(i).start <= line) {
            self.open.push(i);
            self.next += 1;
        }
        self.open.retain(|&i| lines(i).end > line);
        if let Some(&i) = self.open.last() {
            return Some(i);
        }
        let past = |place: &&Place| place.side == Side::Old || place.lines.end <= line;
        while self.outside.next_if(past).is_some() {}
        if (self.outside.peek()).is_some_and(|place| place.lines.contains(&line)) {
            return None;
        }
        self.starts.get(self.next).copied()
    }
}

/// The name code uses `item` by: a JavaScript private member's is without
/// its `#`.
fn named(item: &Item) -> &str {
    item.id.name.strip_prefix('#').unwrap_or(&item.id.name)
}

/// Whether `name` is of several words, as few names of the libraries code
/// uses are.
pub(crate) fn several_words(name: &str) -> bool {
    let name = name.trim_matches('_').as_bytes();
    let hump = |w: &[u8]| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase();
    name.contains(&b'_') || name.windows(2).any(hump)
}

/// What a name is found by. Two names may share one, as a few of the
/// hundreds of thousands in a Linux release do: one's uses are then the
/// other's too.
fn hash(name: &[u8]) -> u32 {
    let mut hasher = FxHasher::default();
    hasher.write(name);
    let [a, b, c, d, ..] = hasher.finish().to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Changed code that uses an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct User<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// The item it is, by its index in [`Outline::items`]; `None` for the
    /// file's lines outside every item.
    pub item: Option<usize>,
}

/// The other end of a move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// The item it is, by its index in [`Outline::items`].
    pub item: usize,
    /// Where it is.
    pub place: Place,
}

/// What the files of a diff use of each other's changes, and what moved
/// between them, as far as they're in: every answer is of the files put in
/// so far. A file is named by its path in the diff, and an item by its index
/// in [`Outline::items`] of the outline put in last; of one that isn't in,
/// there's nothing to say.
#[derive(Debug, Default)]
pub struct Uses {
    ids: FxHashMap<BString, u32>,
    /// By id. A file taken out leaves its place to its path.
    files: Vec<Option<File>>,
    /// The names used, by their [`hash`].
    mentions: BTreeSet<(u32, u32, Mention)>,
    /// The items, by the [`hash`] of their names.
    names: BTreeSet<(u32, u32, u32)>,
    /// Those that may have moved, by [`Def::moves`].
    texts: BTreeSet<(u64, u32, u32)>,
}

/// An item: its file's id, and its index there.
type At = (u32, u32);

/// What's kept of a file.
#[derive(Debug)]
struct File {
    path: BString,
    mentions: Mentions,
    items: Box<[Def]>,
    /// The [`hash`]es of the file's name, without its extension, and of its
    /// folder's: what its items may be reached through.
    within: [u32; 2],
    tests: bool,
    /// Its tests fail when what they use doesn't work, as benchmarks and
    /// fixtures don't.
    checks: bool,
    /// It's a C or a C++ header.
    header: bool,
}

/// What's kept of an item.
#[derive(Debug)]
struct Def {
    /// [`hash`]es.
    name: u32,
    container: Option<u32>,
    /// A hash of its text, kind and container, when another item with the
    /// same is it, moved.
    moves: Option<u64>,
    lines: (u32, u32),
    parent: Option<u32>,
    kind: DefinitionKind,
    mark: Option<Mark>,
    test: bool,
    facts: Facts,
    /// [`reach::within`] of the type it's a member of, or else of its file
    /// and of its folder.
    within: [u32; 2],
    several_words: bool,
    /// It's a re-export by the name what it exports has.
    reexports: bool,
    /// [`Item::id`], of what [`Uses::reached`] or [`Uses::silent`] may name.
    id: Option<Box<Id>>,
    twin: Option<Twin>,
    /// Its one of [`Mentions::digests`].
    digest: u64,
}

impl Def {
    /// What's kept of `item`, which has `digest`, of a file called, and in a
    /// folder called, `within`.
    fn new(item: &Item, digest: u64, within: [&[u8]; 2]) -> Self {
        let one_side = matches!(item.mark, Some(Mark::New | Mark::Removed));
        let what = || {
            let mut hasher = FxHasher::default();
            (item.hash, item.id.kind, &item.id.container).hash(&mut hasher);
            hasher.finish()
        };
        Self {
            name: hash(named(item).as_bytes()),
            container: item.id.container.as_deref().map(|c| hash(c.as_bytes())),
            moves: (one_side && item.long).then(what),
            lines: (to_u32(item.place.lines.start), to_u32(item.place.lines.end)),
            parent: item.parent.map(to_u32),
            kind: item.id.kind,
            mark: item.mark,
            test: item.test,
            facts: item.facts,
            within: match item.id.container.as_deref() {
                Some(of) => [of.as_bytes(); 2],
                None => within,
            }
            .map(|of| reach::within(of, named(item).as_bytes())),
            several_words: several_words(named(item)),
            reexports: item.id.kind == DefinitionKind::Reexport && !item.renames,
            id: (item.facts.is(Facts::TESTED | Facts::EDITED) || item.mark == Some(Mark::Removed))
                .then(|| Box::new(item.id.clone())),
            twin: item.twin,
            digest,
        }
    }

    fn removed(&self) -> bool {
        self.mark == Some(Mark::Removed)
    }
}

impl File {
    fn new(path: BString, outline: &Outline, mentions: Mentions) -> Self {
        let mut parts = path.rsplit(|&b| b == b'/');
        let name = parts.next().unwrap_or_default();
        let stem = name.split(|&b| b == b'.').next().unwrap_or_default();
        let within = [stem, parts.next().unwrap_or_default()];
        let tests = outline.group == Group::Tests;
        let digests = mentions.digests.iter().copied();
        let items = outline
            .items
            .iter()
            .zip(digests.chain(std::iter::repeat(0)));
        Self {
            header: is_header(path.as_ref()),
            items: items
                .map(|(item, digest)| Def::new(item, digest, within))
                .collect(),
            mentions,
            within: within.map(hash),
            tests,
            checks: tests && reach::checks(path.as_ref()),
            path,
        }
    }

    fn language(&self) -> &str {
        self.mentions
            .language
            .as_ref()
            .map_or("", Language::reads_as)
    }
}

/// Every item or use of file `file` found by `key`.
fn of_file<K: Copy, T>(key: K, file: u32, [first, last]: [T; 2]) -> RangeInclusive<(K, u32, T)> {
    (key, file, first)..=(key, file, last)
}

/// Every one of any file.
fn all<K: Copy, T>(key: K, [first, last]: [T; 2]) -> RangeInclusive<(K, u32, T)> {
    (key, 0, first)..=(key, u32::MAX, last)
}

const ITEMS: [u32; 2] = [0, u32::MAX];

/// Past this many items with one text, none says where it moved, and past
/// this many others with one name, it's ambiguous and not still used: each
/// would be told from all the others anew.
pub const MOST_ALIKE: usize = 64;

/// How many uses of a name are read at most, over all the items that have
/// it: each asks whether every one is its own.
const MOST_READ: usize = 1 << 16;

impl Uses {
    /// Takes in the file at `path`, in place of what it was before.
    pub fn put(&mut self, path: BString, outline: &Outline, mentions: Mentions) {
        self.remove(path.as_ref());
        let next = to_u32(self.files.len());
        let id = *self.ids.entry(path.clone()).or_insert(next);
        if id == next {
            self.files.push(None);
        }
        let file = File::new(path, outline, mentions);
        (self.mentions).extend(file.mentions.names.iter().map(|&(name, by)| (name, id, by)));
        for (i, def) in (0..).zip(&file.items) {
            self.names.insert((def.name, id, i));
            self.texts.extend(def.moves.map(|text| (text, id, i)));
        }
        self.files[id as usize] = Some(file);
    }

    /// Takes out the file at `path`.
    pub fn remove(&mut self, path: &BStr) {
        let Some(&id) = self.ids.get(path) else {
            return;
        };
        let Some(file) = self.files[id as usize].take() else {
            return;
        };
        for &(name, by) in &file.mentions.names {
            self.mentions.remove(&(name, id, by));
        }
        for (i, def) in (0..).zip(&file.items) {
            self.names.remove(&(def.name, id, i));
            if let Some(text) = def.moves {
                self.texts.remove(&(text, id, i));
            }
        }
    }

    /// The changed code that uses item `item` of `path`, each once: other
    /// files' by path, then its own file's. Nothing is said to use itself
    /// or what it's in, nor a type its members. None for a name that
    /// [`Uses::is_common`].
    #[must_use]
    pub fn used_by(&self, path: &BStr, item: usize) -> Vec<User<'_>> {
        let Some((at, def)) = self.def(path, item) else {
            return Vec::new();
        };
        let mut users: Vec<_> = (self.users(at, def))
            .filter_map(|(file, by)| {
                let path: &BStr = self.file(file)?.path.as_ref();
                // Those outside every item last.
                Some((file == at.0, path, by.item().is_none(), by.item()))
            })
            .collect();
        users.sort_unstable();
        users.dedup();
        (users.into_iter())
            .map(|(_, path, _, item)| User {
                path,
                item: item.map(|i| i as usize),
            })
            .collect()
    }

    /// A hash of the changes of the file at `path`, for telling later
    /// whether they're still as they were. `None` for one that isn't in, or
    /// couldn't be read.
    #[must_use]
    pub fn digest(&self, path: &BStr) -> Option<u64> {
        self.file(*self.ids.get(path)?)?.mentions.digest
    }

    /// [`super::item_digests`]' of item `item` of `path`.
    #[must_use]
    pub fn item_digest(&self, path: &BStr, item: usize) -> Option<u64> {
        let file = self.file(*self.ids.get(path)?)?;
        Some(file.items.get(item)?.digest)
    }

    /// How many files other than its own have changed code that uses item
    /// `item` of `path`, tests left out. None for a name that's ambiguous
    /// or too common.
    #[must_use]
    pub fn files_using(&self, path: &BStr, item: usize) -> usize {
        let Some((at, def)) = self
            .def(path, item)
            .filter(|&(at, def)| !self.ambiguous(at, def))
        else {
            return 0;
        };
        let mut files: Vec<u32> = (self.users(at, def))
            .filter(|&(file, by)| file != at.0 && !self.is_tests(file, by))
            .map(|(file, _)| file)
            .collect();
        files.dedup();
        files.len()
    }

    /// Whether the name of item `item` of `path` is too common in the
    /// changed code for its uses to be read: [`Uses::used_by`] lists none
    /// then, and [`Uses::still_used`] says no.
    #[must_use]
    pub fn is_common(&self, path: &BStr, item: usize) -> bool {
        (self.def(path, item)).is_some_and(|(_, def)| self.common(def.name))
    }

    /// Whether what uses item `item` of `path` may use another item of the
    /// diff instead, with the same name: not an overload of it, nor what it
    /// was or is now. An item removed isn't what added code uses, so it
    /// makes a name ambiguous only for others removed, and a re-export only
    /// for other re-exports, as it's a definition's other name.
    #[must_use]
    pub fn is_ambiguous(&self, path: &BStr, item: usize) -> bool {
        (self.def(path, item)).is_some_and(|(at, def)| self.ambiguous(at, def))
    }

    /// How many other items of the diff have the name of item `item` of
    /// `path` and may be what uses of it mean, as [`Uses::is_ambiguous`]
    /// tells: none where it isn't ambiguous. Past [`MOST_ALIKE`] others with
    /// the name none are told apart, and it's one more than that.
    #[must_use]
    pub fn sharing(&self, path: &BStr, item: usize) -> usize {
        let shared = |(at, def)| self.shared(at, def, usize::MAX);
        self.def(path, item).map_or(0, shared)
    }

    /// Whether changed code still uses item `item` of `path`, which is
    /// removed: one of [`Uses::used_by`] doesn't seem to mean another item
    /// with its name.
    #[must_use]
    pub fn still_used(&self, path: &BStr, item: usize) -> bool {
        (self.def(path, item)).is_some_and(|(at, def)| def.removed() && self.outlived(at, def))
    }

    /// Where item `item` of `path`, new or removed, moved from or to: the
    /// item removed or new with its text, layout aside, its kind and its
    /// container. Each has one other end, in its own file if it can. None of
    /// many with one text has.
    #[must_use]
    pub fn moved(&self, path: &BStr, item: usize) -> Option<Moved<'_>> {
        let (at, def) = self.def(path, item)?;
        let end = self.other_end(at, def)?;
        let def = self.def_at(end)?;
        Some(Moved {
            path: self.file(end.0)?.path.as_ref(),
            item: end.1 as usize,
            place: Place {
                side: if def.removed() { Side::Old } else { Side::New },
                lines: def.lines.0 as usize..def.lines.1 as usize,
            },
        })
    }

    /// [`Outline::shown_first`] of `path`'s `outline` with what's known of
    /// its uses: a new item that another file uses shows too, unless the
    /// name is ambiguous or only tests of other code use it, and one that
    /// moved doesn't, unless it's removed and still used.
    #[must_use]
    pub fn shown_first(&self, path: &BStr, outline: &Outline) -> Vec<bool> {
        outline.first(|i, item| match (item.mark, self.def(path, i)) {
            (Some(Mark::New), Some((at, def))) => {
                let tests = self.file(at.0).is_some_and(|file| file.tests);
                !self.ambiguous(at, def)
                    && self.other_end(at, def).is_none()
                    && self
                        .users(at, def)
                        .any(|(file, by)| file != at.0 && (tests || !self.is_tests(file, by)))
            }
            (Some(Mark::Removed), Some((at, def))) => {
                self.other_end(at, def).is_none() || self.outlived(at, def)
            }
            (mark, _) => matches!(mark, Some(Mark::DeclarationChanged | Mark::Removed)),
        })
    }

    /// Whether `by`, in file `file`, is in a test.
    fn is_tests(&self, file: u32, by: Mention) -> bool {
        let user = by.item().and_then(|item| self.def_at((file, item)));
        user.is_some_and(|user| user.test) || self.file(file).is_some_and(|f| f.tests)
    }

    fn file(&self, id: u32) -> Option<&File> {
        self.files.get(id as usize)?.as_ref()
    }

    fn def_at(&self, (file, item): At) -> Option<&Def> {
        self.file(file)?.items.get(item as usize)
    }

    fn def(&self, path: &BStr, item: usize) -> Option<(At, &Def)> {
        let at = (*self.ids.get(path)?, to_u32(item));
        Some((at, self.def_at(at)?))
    }

    /// Whether more of the changed code has `name` than is read for each of
    /// the items that do.
    fn common(&self, name: u32) -> bool {
        // Past this many, each is asked of a handful of uses.
        let items = self.names.range(all(name, ITEMS)).take(1 << 10).count();
        let mut uses = self.mentions.range(all(name, Mention::ENDS));
        uses.nth(MOST_READ / items.max(1)).is_some()
    }

    /// The uses of item `at`, `def`, each with its file; none of a common
    /// name's.
    fn users(&self, at: At, def: &Def) -> impl Iterator<Item = (u32, Mention)> {
        let read = if self.common(def.name) { 0 } else { usize::MAX };
        (self.mentions.range(all(def.name, Mention::ENDS)))
            .take(read)
            .map(|&(_, file, by)| (file, by))
            .filter(move |&by| self.is_use(at, def, by))
    }

    /// Whether `by`, in file `from`, which has the name of item `at`,
    /// `def`, uses it. A call on a line the change keeps does only if the
    /// change is to the item's declaration, which the call has to agree
    /// with, or removes the item.
    fn is_use(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> bool {
        let breaks = matches!(def.mark, Some(Mark::DeclarationChanged | Mark::Removed));
        (breaks || !by.is(Mention::KEPT))
            && !by.is(Mention::SAME)
            && !self.is_its_own(at, def, (from, by))
            && self.may_mean(at, def, (from, by))
    }

    /// Whether `by` is in item `at`, `def`, or around it, or is the type's
    /// that it is.
    fn is_its_own(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> bool {
        match by.item().map(|item| (from, item)) {
            Some(user) => {
                (is_type(def.kind) && self.container_of((from, by)) == Some(def.name))
                    || self.is_in(user, at)
                    || self.is_in(at, user)
            }
            // An `impl` of it, a list of what's exported.
            None => from == at.0,
        }
    }

    /// Whether `by`, in file `from`, names item `at`, `def`, as code names
    /// what it is.
    ///
    /// - A function is called or named by a path. Any word may be a local's
    ///   or a field's name.
    /// - What's a type's is reached through a value or the type, other than
    ///   from the type's other members. Any type may have a member of one
    ///   word, so the file's changed code names the type too.
    /// - What's no type's isn't, but in some languages through what it's
    ///   in, which is named too unless it's of several words.
    fn may_mean(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> bool {
        let (Some(there), Some(here)) = (self.file(at.0), self.file(from)) else {
            return false;
        };
        if !shares_definitions(here.language(), there.language()) {
            return false;
        }
        let function = is_function(def.kind) || def.kind == DefinitionKind::Macro;
        if function && !by.is(Mention::CALLED) {
            return false;
        }
        let Some(its) = def.container else {
            let named = |name| self.file_names(from, name);
            return !by.is(Mention::REACHED)
                || (reaches_all(here.language())
                    && (def.several_words || there.within.into_iter().any(named)));
        };
        if self.container_of((from, by)) == Some(its) {
            return true;
        }
        // Code may name these without their type: C's enumerators, a type
        // it imports.
        let bare = is_type(def.kind) || def.kind == DefinitionKind::Enumerator;
        (bare || by.is(Mention::REACHED | Mention::PATH))
            && (def.several_words || from == at.0 || self.file_names(from, its))
    }

    /// Whether removed item `at`, `def`, has a use that doesn't seem to mean
    /// another item with its name: one that has it now, or one removed that
    /// isn't an overload of it or its type's.
    fn outlived(&self, at: At, def: &Def) -> bool {
        let mut others: Vec<_> = self.others(at, def).take(MOST_ALIKE + 1).collect();
        if others.len() > MOST_ALIKE {
            return false;
        }
        others.retain(|&(other, of)| {
            let its = def.container.is_some() && def.container == of.container;
            !(of.removed() && (its || self.is_same((at, def), (other, of))))
        });
        (self.users(at, def)).any(|by| {
            let instead = |&other: &(At, &Def)| self.means_instead(other, def, by);
            !others.iter().any(instead)
        })
    }

    /// Whether `by`, which uses `def`, removed, seems to mean item `at`,
    /// `other`, which has its name. The one its type has now is meant. For
    /// another type's to be, the code is in the type's file or names the
    /// type, and isn't the removed one's type's.
    fn means_instead(&self, (at, other): (At, &Def), def: &Def, by: (u32, Mention)) -> bool {
        match other.container {
            None => self.is_its_own(at, other, by) || self.may_mean(at, other, by),
            its if its == def.container => true,
            Some(its) => {
                let user = self.container_of(by);
                self.may_mean(at, other, by)
                    && (user.is_none() || user != def.container)
                    && (user == Some(its) || by.0 == at.0 || self.file_names(by.0, its))
            }
        }
    }

    /// The type that the item `by` is in is a member of.
    fn container_of(&self, (from, by): (u32, Mention)) -> Option<u32> {
        self.def_at((from, by.item()?))?.container
    }

    /// Whether the changed code of file `file` has `name`.
    fn file_names(&self, file: u32, name: u32) -> bool {
        let mut found = self.mentions.range(of_file(name, file, Mention::ENDS));
        found.next().is_some()
    }

    /// Whether item `inner` is item `outer` or in it.
    fn is_in(&self, inner: At, outer: At) -> bool {
        let up = |item: &u32| self.def_at((inner.0, *item))?.parent;
        inner.0 == outer.0 && std::iter::successors(Some(inner.1), up).any(|item| item == outer.1)
    }

    /// The other items with the name of item `at`, `def`, that its language
    /// sees.
    fn others(&self, at: At, def: &Def) -> impl Iterator<Item = (At, &Def)> {
        let language = |file| self.file(file).map_or("", File::language);
        let own = language(at.0);
        (self.names.range(all(def.name, ITEMS)))
            .map(|&(_, file, item)| (file, item))
            .filter(move |&other| other != at && shares_definitions(own, language(other.0)))
            .filter_map(|other| Some((other, self.def_at(other)?)))
    }

    fn ambiguous(&self, at: At, def: &Def) -> bool {
        self.shared(at, def, 1) > 0
    }

    /// How many of the others that make item `at`, `def`, ambiguous there
    /// are, counted up to `most`. A name more than [`MOST_ALIKE`] others
    /// have counts as many more than that.
    fn shared(&self, at: At, def: &Def, most: usize) -> usize {
        let end = self.other_end(at, def);
        let others = (self.others(at, def))
            .filter(|(_, of)| !of.reexports || def.kind == DefinitionKind::Reexport);
        let mut out = 0;
        for (n, (other, of)) in others.enumerate() {
            // The rest aren't asked of a name this common.
            if n == MOST_ALIKE {
                return MOST_ALIKE + 1;
            }
            let another = !self.is_same((at, def), (other, of))
                && Some(other) != end
                && (def.removed() || !of.removed());
            out += usize::from(another);
            if out == most {
                break;
            }
        }
        out
    }

    /// Whether `other`, `of`, which has the name of item `at`, `def`, is
    /// the same to who uses it: an overload, or what declares it or that it
    /// declares.
    fn is_same(&self, (at, def): (At, &Def), (other, of): (At, &Def)) -> bool {
        let cpp = |file| self.file(file).is_some_and(|f| f.language() == "cpp");
        let header = |file| self.file(file).is_some_and(|f| f.header);
        // A C++ member is declared in one file and defined in another, as a
        // C function or variable is.
        let declared = match def.container {
            Some(_) => cpp(at.0) && cpp(other.0),
            None => def.kind == of.kind && header(at.0) != header(other.0),
        };
        def.container == of.container && (other.0 == at.0 || declared)
    }

    /// The other end of the move that item `at`, `def`, is an end of.
    fn other_end(&self, at: At, def: &Def) -> Option<At> {
        let same = self.texts.range(all(def.moves?, ITEMS));
        same.clone().nth(1)?;
        if same.clone().nth(MOST_ALIKE).is_some() {
            return None;
        }
        let mut ends: Vec<(&BStr, At, bool)> = same
            .filter_map(|&(_, file, item)| {
                let removed = self.def_at((file, item))?.removed();
                Some((self.file(file)?.path.as_ref(), (file, item), removed))
            })
            .collect();
        ends.sort_unstable();
        let (removed, mut new): (Vec<_>, Vec<_>) =
            (ends.into_iter()).partition(|&(.., removed)| removed);
        let mut pairs = Vec::new();
        let mut pair = |from: At, to: usize, new: &mut Vec<(&BStr, At, bool)>| {
            pairs.push((from, new.remove(to).1));
        };
        // Within files first.
        let mut left = Vec::new();
        for (path, from, _) in removed {
            match new.iter().position(|&(to, ..)| to == path) {
                Some(to) => pair(from, to, &mut new),
                None => left.push(from),
            }
        }
        for from in left.into_iter().take(new.len()) {
            pair(from, 0, &mut new);
        }
        (pairs.into_iter()).find_map(|(from, to)| match at {
            _ if from == at => Some(to),
            _ if to == at => Some(from),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests;
