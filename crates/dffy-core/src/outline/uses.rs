//! Which changed code uses which, across a diff's files, and which moved
//! between them.
//!
//! Each file's [`Mentions`] are read on their own, from its diff, as its
//! [`Outline`] is. [`Uses`] joins them by name when it's asked. So files
//! come in any order, one read again takes the place of what it was, and a
//! name that some file defines later is found in those read before.
//!
//! A use is told first by its language's rules: code that can't name an
//! item doesn't use it ([`Seen`]), and one its file's imports, paths or
//! scope pin to an item is that one's ([`Scope`]). What these leave open is
//! matched by name, as go to definition's names are: how the code writes a
//! use and what else it names tell one name's uses from another's, so one
//! that says too little isn't counted ([`Uses::takes`]).

use std::collections::BTreeSet;
use std::hash::{Hash as _, Hasher as _};
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, PoisonError};

use gix::bstr::{BStr, BString};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use super::digest::{changed_lines, digest, item_digests};
use super::{Facts, Group, Id, Item, Mark, Outline, Place, Seen, Unlisted, is_header};
use crate::diff::LineKind;
use crate::git::{FileDiff, Status};
use crate::highlight::{DefinitionKind, Language, Registry, Twin, is_function, is_type};
use crate::navigate::{Comments, calls, each_name, shares_definitions};
use crate::view::Side;
use scope::{Otherwise, Path, Pin, Scope, key};

mod codebase;
mod copied;
mod reach;
mod scope;
mod silent;

pub use codebase::Codebase;
pub(crate) use codebase::hosts;
pub use copied::{Came, Copied, Unused};
pub use reach::{Reach, Reached};
pub(crate) use silent::is_unchecked;
pub use silent::{Risk, Silent, Silently};

/// How code uses a name where it's written, what its file's [`Scope`] pins
/// it to, and which item's code that is: its bits saying how, the number of
/// its pin past those, and its item past that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Mention(u64);

impl Mention {
    /// It's a call on a line that isn't added: the change keeps it.
    const KEPT: u64 = 1;
    /// It's called, or named by a path, as a function is.
    const CALLED: u64 = 1 << 1;
    /// After a path's `::`.
    const PATH: u64 = 1 << 2;
    /// Through a value or a type: after `.`, `->` or a type's `::`.
    const REACHED: u64 = 1 << 3;
    /// After a type's `::`.
    const OF_TYPE: u64 = 1 << 4;
    /// Through the value or the type that the code it's in is of.
    const OWN: u64 = 1 << 5;
    /// It's the name of the item it's in.
    const SAME: u64 = 1 << 6;
    /// The item it's in declares a local called so.
    const LOCAL: u64 = 1 << 7;
    /// It calls a Rust macro, `name!`, which is no function.
    const MACRO: u64 = 1 << 8;
    /// A path goes on past it: `name::`.
    const SCOPES: u64 = 1 << 9;
    /// Where its pin's number starts, from 1, and its item's.
    const PIN: u32 = 16;
    const ITEM: u32 = 32;
    /// The item standing for the lines outside every item.
    const OUTSIDE: u32 = u32::MAX;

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
        Self(u64::from(item.map_or(Self::OUTSIDE, to_u32)) << Self::ITEM | how)
    }

    /// The first and the last that order can have.
    const ENDS: [Self; 2] = [Self(0), Self(u64::MAX)];

    fn item(self) -> Option<u32> {
        u32::try_from(self.0 >> Self::ITEM)
            .ok()
            .filter(|&item| item != Self::OUTSIDE)
    }

    /// The number of its pin among its file's, from 1.
    fn pin(self) -> Option<usize> {
        let n = (self.0 >> Self::PIN) & u64::from(u16::MAX);
        usize::try_from(n).ok().filter(|&n| n > 0)
    }

    fn is(self, how: u64) -> bool {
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
    /// What its code names things by.
    scope: Scope,
    /// The diff adds it.
    added: bool,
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
        let mut scope = language.map(|lang| scope::Reading::of(path, text.bytes(), lang.name()));
        Self {
            names: (language.zip(scope.as_mut())).map_or_else(Box::default, |(lang, scope)| {
                names(diff, outline, lang.name(), scope)
            }),
            runs: outline.group == Group::Tests && reach::runs_program(diff.new.bytes()),
            digest: Some(digest(diff, changed_lines(diff))),
            digests: item_digests(diff, &outline.items).into(),
            language: language.cloned(),
            scope: scope.map(scope::Reading::finish).unwrap_or_default(),
            added: diff.change.status == Status::Added
                || (diff.old.is_empty() && !diff.new.is_empty()),
        }
    }
}

/// [`Mentions::names`] of `diff`'s file, in `language`, each with its pin in
/// `scope`.
fn names(
    diff: &FileDiff,
    outline: &Outline,
    language: &str,
    scope: &mut scope::Reading,
) -> Box<[(u32, Mention)]> {
    let text = &diff.new;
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
        comments.skip(&text.bytes()[text.offset(read)..text.offset(line)]);
        read = line + 1;
        let bytes = text.line(line);
        let Some(code) = comments.line(bytes.strip_suffix(b"\n").unwrap_or(bytes)) else {
            continue;
        };
        let item = owners.of(line);
        let own = item.map(|i| named(&outline.items[i]).as_bytes());
        let owner = item.map(|i| &outline.items[i]);
        let in_module = owner.filter(|of| of.id.kind == DefinitionKind::Module);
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
                let bang = after.strip_prefix(b"!");
                if language == "rust" && bang.is_some_and(|rest| !rest.starts_with(b"=")) {
                    by.0 |= Mention::MACRO;
                }
                if after.starts_with(b"::") && !after.starts_with(b"::<") {
                    by.0 |= Mention::SCOPES;
                }
                let site = scope::Site {
                    word,
                    before,
                    container: owner.and_then(|of| of.id.container.as_deref()),
                    within: owner.map_or(&[][..], |of| &*of.within),
                    module: in_module.map(|of| &*of.id.name),
                };
                if let Some(pin) = scope.pin(&site) {
                    by.0 |= u64::from(pin) << Mention::PIN;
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
    /// Its language's rules say what it uses is the item, by an import, a
    /// path or what's in its scope: it isn't matched by name.
    pub exact: bool,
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
    /// By the [`hash`] of a name, how many of [`Uses::names`] and of
    /// [`Uses::mentions`] have it: what [`Uses::common`] asks of every item.
    counts: FxHashMap<u32, [u32; 2]>,
    /// Those that may have moved, by [`Def::moves`].
    texts: BTreeSet<(u64, u32, u32)>,
    /// The files, by the [`key`] of each of [`Scope::homes`].
    homes: BTreeSet<(u64, u32)>,
    /// What files give on under another name, by the [`key`] of that name,
    /// with the file and the index of the alias in its [`Scope::aliases`].
    aliases: BTreeSet<(u64, u32, u32)>,
    /// By a file and the number of one of its pins, what [`Uses::through_aliases`]
    /// says of the pin's paths, once asked. Which these are hangs on every
    /// file's aliases and homes, so a file put in or taken out empties it.
    followed: Mutex<FxHashMap<(u32, usize), Arc<Followed>>>,
}

/// The whole names a pin's paths come to through the files' re-exports, and
/// whether a name none of them is is known not to be what it's of.
#[derive(Debug)]
struct Followed {
    /// The [`key`]s of the names, in the order they're followed.
    keys: Box<[u64]>,
    known: bool,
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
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
    /// The [`key`]s of its whole names, as its file's homes have it.
    keys: Box<[u64]>,
    seen: Seen,
    exported: bool,
    /// The [`key`] of its inline modules' names, in Rust.
    module: u64,
    rust: bool,
}

impl Def {
    /// What's kept of `item`, which has `digest`, of a file called, and in a
    /// folder called, `within`, whose naming is `scope`.
    fn new(item: &Item, digest: u64, within: [&[u8]; 2], scope: &Scope) -> Self {
        let mut tail: Vec<u32> = (item.within.iter()).map(|n| hash(n.as_bytes())).collect();
        let module = key(&tail);
        let container = item.id.container.as_deref();
        if let Some(of) = container.filter(|of| item.within.last().map(|n| &**n) != Some(*of)) {
            tail.push(hash(of.as_bytes()));
        }
        tail.push(hash(named(item).as_bytes()));
        let default = (container.is_none() && scope.default == Some(hash(named(item).as_bytes())))
            .then(|| hash(b"default"));
        let mut keys = Vec::new();
        for home in &scope.homes {
            keys.push(key(&[&home[..], &tail].concat()));
            if let Some(default) = default {
                keys.push(key(&[&home[..], &[default]].concat()));
            }
        }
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
            keys: keys.into(),
            seen: item.seen,
            exported: item.exported,
            module,
            rust: scope.rust,
        }
    }

    fn removed(&self) -> bool {
        self.mark == Some(Mark::Removed)
    }

    /// Whether it may be what `by` names, as Rust says: a macro's call
    /// (`name!`) calls only a macro, a module is named only in a path, a
    /// path goes on past no value, and a closure the code declares is what
    /// it calls by the closure's name.
    fn is_named_so(&self, by: Mention) -> bool {
        let module = self.kind == DefinitionKind::Module && self.rust;
        let value = is_function(self.kind)
            || matches!(
                self.kind,
                DefinitionKind::Constant
                    | DefinitionKind::Static
                    | DefinitionKind::Variable
                    | DefinitionKind::Field
            );
        let shadowed = by.is(Mention::LOCAL) && is_function(self.kind) && self.container.is_none();
        (!by.is(Mention::MACRO) || self.kind == DefinitionKind::Macro)
            && (!module || by.is(Mention::SCOPES | Mention::PATH))
            && !(self.rust && value && by.is(Mention::SCOPES))
            && !shadowed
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
                .map(|(item, digest)| Def::new(item, digest, within, &mentions.scope))
                .collect(),
            mentions,
            within: within.map(hash),
            tests,
            checks: tests && reach::checks(path.as_ref()),
            path,
        }
    }

    fn language(&self) -> &str {
        self.mentions.language.as_ref().map_or("", Language::name)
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

/// Which of a name's [`Uses::counts`].
const NAMES: usize = 0;
const USES: usize = 1;

/// How many re-exports a whole name is followed through, one after another
/// and in all.
const HOPS: usize = 4;
const MOST_FOLLOWED: usize = 64;

/// What a use's pin says of a definition with its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// It's the definition.
    Yes,
    /// It isn't.
    No,
    /// It may be: matched by name.
    Maybe,
}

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
        self.forget_followed();
        let next = to_u32(self.files.len());
        let id = *self.ids.entry(path.clone()).or_insert(next);
        if id == next {
            self.files.push(None);
        }
        let file = File::new(path, outline, mentions);
        for &(name, by) in &file.mentions.names {
            if self.mentions.insert((name, id, by)) {
                self.count(name, USES, true);
            }
        }
        for (i, def) in (0..).zip(&file.items) {
            if self.names.insert((def.name, id, i)) {
                self.count(def.name, NAMES, true);
            }
            self.texts.extend(def.moves.map(|text| (text, id, i)));
        }
        let scope = &file.mentions.scope;
        self.homes
            .extend(scope.homes.iter().map(|home| (key(home), id)));
        for (i, (from, _)) in (0..).zip(&scope.aliases) {
            self.aliases.insert((key(from), id, i));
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
        self.forget_followed();
        for &(name, by) in &file.mentions.names {
            if self.mentions.remove(&(name, id, by)) {
                self.count(name, USES, false);
            }
        }
        for (i, def) in (0..).zip(&file.items) {
            if self.names.remove(&(def.name, id, i)) {
                self.count(def.name, NAMES, false);
            }
            if let Some(text) = def.moves {
                self.texts.remove(&(text, id, i));
            }
        }
        let scope = &file.mentions.scope;
        for home in &scope.homes {
            self.homes.remove(&(key(home), id));
        }
        for (i, (from, _)) in (0..).zip(&scope.aliases) {
            self.aliases.remove(&(key(from), id, i));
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
        let mut users: Vec<_> = (self.taken(at, def))
            .filter_map(|(file, by, exact)| {
                let path: &BStr = self.file(file)?.path.as_ref();
                // Those outside every item last.
                Some((file == at.0, path, by.item().is_none(), by.item(), !exact))
            })
            .collect();
        // Of one that uses it several ways, the exact one stays.
        users.sort_unstable();
        users.dedup_by_key(|&mut (own, path, outside, item, _)| (own, path, outside, item));
        (users.into_iter())
            .map(|(_, path, _, item, unsure)| User {
                path,
                item: item.map(|i| i as usize),
                exact: !unsure,
            })
            .collect()
    }

    /// Whether item `item` of `path`, in a file of code, is there for its
    /// tests: a test, or what only tests use, as [`Uses::used_by`] tells. A
    /// type listed for its members, as it didn't change itself, is when
    /// they all are.
    #[must_use]
    pub fn is_for_tests(&self, path: &BStr, item: usize) -> bool {
        let Some((at, def)) = self.def(path, item) else {
            return false;
        };
        let Some(file) = self.file(at.0).filter(|file| !file.tests) else {
            return false;
        };
        if def.test {
            return true;
        }
        if def.mark.is_none() {
            let mut members = (file.items.iter().enumerate())
                .filter(|(_, member)| member.parent == Some(at.1))
                .peekable();
            return members.peek().is_some() && members.all(|(i, _)| self.is_for_tests(path, i));
        }
        let mut users = self.users(at, def).peekable();
        users.peek().is_some() && users.all(|(file, by)| self.is_tests(file, by))
    }

    /// Whether the diff adds the file at `path`, whose [`Uses::shown_first`]
    /// is then what it gives other files.
    #[must_use]
    pub fn is_added(&self, path: &BStr) -> bool {
        (self.ids.get(path).and_then(|&id| self.file(id))).is_some_and(|file| file.mentions.added)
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
    ///
    /// Of a file the diff adds, what it gives other files shows: what they
    /// use, and what its language exports ([`Uses::exports`]). The rest is
    /// what only it uses.
    #[must_use]
    pub fn shown_first(&self, path: &BStr, outline: &Outline) -> Vec<bool> {
        let added = self.is_added(path);
        outline.first(|i, item| match (item.mark, self.def(path, i)) {
            (Some(Mark::New), Some((at, def))) => {
                let tests = self.file(at.0).is_some_and(|file| file.tests);
                let moved = self.other_end(at, def).is_some();
                let used = || {
                    !self.ambiguous(at, def)
                        && self
                            .users(at, def)
                            .any(|(file, by)| file != at.0 && (tests || !self.is_tests(file, by)))
                };
                !moved && ((added && self.exports(at, def)) || used())
            }
            (Some(Mark::Removed), Some((at, def))) => {
                self.other_end(at, def).is_none() || self.outlived(at, def)
            }
            (mark, _) => matches!(mark, Some(Mark::DeclarationChanged | Mark::Removed)),
        })
    }

    /// Whether item `at`, `def`, is one its language gives other files, and
    /// so is each type or module it's in: what runs unnamed, as a trait's
    /// method in an `impl`, isn't given for itself.
    fn exports(&self, at: At, def: &Def) -> bool {
        let up = |item: &u32| self.def_at((at.0, *item))?.parent;
        def.exported
            && !def.facts.is(Facts::UNNAMED)
            && std::iter::successors(def.parent, up)
                .all(|item| self.def_at((at.0, item)).is_some_and(|of| of.exported))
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
        let [items, uses] = self.counts.get(&name).copied().unwrap_or_default();
        // Past this many, each is asked of a handful of uses.
        let items = (items as usize).min(1 << 10);
        uses as usize > MOST_READ / items.max(1)
    }

    fn forget_followed(&mut self) {
        (self.followed.get_mut())
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Counts one more, or one fewer when not `up`, of [`Uses::counts`]'
    /// `which` for `name`.
    fn count(&mut self, name: u32, which: usize, up: bool) {
        let counts = self.counts.entry(name).or_default();
        if up {
            counts[which] += 1;
        } else {
            counts[which] -= 1;
            if *counts == [0, 0] {
                self.counts.remove(&name);
            }
        }
    }

    /// The uses of item `at`, `def`, each with its file; none of a common
    /// name's.
    fn users(&self, at: At, def: &Def) -> impl Iterator<Item = (u32, Mention)> {
        self.taken(at, def).map(|(file, by, _)| (file, by))
    }

    /// [`Uses::users`], each with whether its language's rules say it's of
    /// the item, which isn't then matched by name.
    fn taken(&self, at: At, def: &Def) -> impl Iterator<Item = (u32, Mention, bool)> {
        let read = if self.common(def.name) { 0 } else { usize::MAX };
        (self.mentions.range(all(def.name, Mention::ENDS)))
            .take(read)
            .filter_map(move |&(_, file, by)| Some((file, by, self.takes(at, def, (file, by))?)))
    }

    /// Whether `by`, in file `from`, which has the name of item `at`,
    /// `def`, uses it, and if so whether its language's rules say it does:
    /// `None` when it doesn't. A call on a line the change keeps does only
    /// if the change is to the item's declaration, which the call has to
    /// agree with, or removes the item.
    ///
    /// Code that can't name the item doesn't use it, nor does a use its
    /// file's imports, paths or scope pin to another. One they pin to
    /// nothing in particular is matched by name ([`Uses::may_mean`]).
    fn takes(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> Option<bool> {
        let breaks = matches!(def.mark, Some(Mark::DeclarationChanged | Mark::Removed));
        let plain = (breaks || !by.is(Mention::KEPT))
            && !by.is(Mention::SAME)
            && !self.is_its_own(at, def, (from, by))
            && self.can_name(from, at, def)
            && def.is_named_so(by);
        if !plain {
            return None;
        }
        match self.verdict(at, def, (from, by)) {
            Verdict::No => None,
            Verdict::Yes => Some(!self.pinned_elsewhere(at, def, (from, by))),
            Verdict::Maybe => (!self.pinned_elsewhere(at, def, (from, by))
                && self.may_mean(at, def, (from, by)))
            .then_some(false),
        }
    }

    /// Whether code of file `from` may name item `at`, `def`, as its
    /// language says who sees it.
    fn can_name(&self, from: u32, at: At, def: &Def) -> bool {
        if from == at.0 || def.seen == Seen::Anywhere {
            return true;
        }
        let (Some(here), Some(there)) = (self.file(from), self.file(at.0)) else {
            return false;
        };
        let (mine, its) = (&here.mentions.scope, &there.mentions.scope);
        match def.seen {
            Seen::Anywhere => true,
            Seen::File => false,
            Seen::Package => mine.package.is_none() || mine.package == its.package,
            Seen::Crate => {
                mine.package.is_none() || its.package.is_none() || mine.package == its.package
            }
            // Outside Cargo's layout, what module a file is isn't known.
            Seen::Module | Seen::Parent => match (&mine.module, &its.module) {
                (Some(user), Some(own)) => {
                    let up = usize::from(def.seen == Seen::Parent);
                    user.starts_with(&own[..own.len().saturating_sub(up).max(1)])
                }
                _ => true,
            },
        }
    }

    /// What the pin of `by`, in file `from`, says of item `at`, `def`.
    fn verdict(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> Verdict {
        let (Some(here), Some(there)) = (self.file(from), self.file(at.0)) else {
            return Verdict::No;
        };
        let pins = &here.mentions.scope.pins;
        let Some((n, pin)) = by.pin().and_then(|n| Some((n, pins.get(n - 1)?))) else {
            return Verdict::Maybe;
        };
        let (mine, its) = (&here.mentions.scope.package, &there.mentions.scope.package);
        let same_package = mine.is_some() && mine == its;
        // A local may have a value's name, and a closure a function's, but
        // nothing a type's.
        let called = by.is(Mention::CALLED) && !by.is(Mention::LOCAL);
        match pin {
            Pin::Outside => Verdict::No,
            Pin::Member if def.container.is_none() => Verdict::No,
            Pin::Member => Verdict::Maybe,
            Pin::Here { module } => {
                let home = if here.language() == "go" {
                    same_package
                } else {
                    from == at.0
                };
                let rust = here.language() == "rust";
                if !home || (rust && (def.container.is_some() || def.module != *module)) {
                    return Verdict::No;
                }
                if def.container.is_none()
                    && (is_type(def.kind) || (is_function(def.kind) && called))
                {
                    Verdict::Yes
                } else {
                    Verdict::Maybe
                }
            }
            Pin::Named {
                paths,
                otherwise,
                foreign,
                in_module,
            } => {
                if (*foreign && same_package) || (*in_module && def.container.is_some()) {
                    return Verdict::No;
                }
                // A local may have an imported function's name, in code
                // that isn't the import's, and a field a method's.
                let alone = !by.is(Mention::PATH) && by.item().is_some();
                let shadowed = alone && is_function(def.kind) && !called;
                let followed = self.followed((from, n), paths);
                if followed.keys.iter().any(|key| def.keys.contains(key)) {
                    return if shadowed {
                        Verdict::Maybe
                    } else {
                        Verdict::Yes
                    };
                }
                let known = followed.known;
                let crate_of = there.mentions.scope.module.as_ref().map(|module| module[0]);
                let elsewhere = || {
                    let its = |path: &Path| crate_of.is_some_and(|of| path.first() != Some(&of));
                    paths.iter().all(|path| its(path) && !self.is_aliased(path))
                };
                match otherwise {
                    Otherwise::ByName => Verdict::Maybe,
                    Otherwise::NotIfKnown if !known => Verdict::Maybe,
                    Otherwise::NotInOtherCrate if !elsewhere() => Verdict::Maybe,
                    Otherwise::NotIfKnown | Otherwise::Not | Otherwise::NotInOtherCrate => {
                        Verdict::No
                    }
                }
            }
        }
    }

    /// [`Followed`] of the pin `paths`, file `pin.0`'s number `pin.1`: the
    /// paths in turn, sharing [`MOST_FOLLOWED`].
    fn followed(&self, pin: (u32, usize), paths: &[Path]) -> Arc<Followed> {
        let all = || self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(followed) = all().get(&pin) {
            return Arc::clone(followed);
        }
        let (mut keys, mut known, mut budget) = (Vec::new(), true, MOST_FOLLOWED);
        for path in paths {
            known &= self.through_aliases(path, HOPS, &mut budget, &mut keys);
        }
        let out = Arc::new(Followed {
            keys: keys.into(),
            known,
        });
        all().insert(pin, Arc::clone(&out));
        out
    }

    /// Adds the [`key`]s of whole name `path` and of those the files'
    /// re-exports make of it, `hops` deep, to `keys`; and says whether each
    /// way ends at a file of the diff, which says its own names. `budget` is
    /// how many re-exports are followed at most.
    fn through_aliases(
        &self,
        path: &[u32],
        hops: usize,
        budget: &mut usize,
        keys: &mut Vec<u64>,
    ) -> bool {
        keys.push(key(path));
        let (mut went, mut known) = (false, true);
        for at in (1..=path.len()).rev().filter(|_| hops > 0) {
            for from in [
                key(&path[..at]),
                key(&[&path[..at], &[scope::star()]].concat()),
            ] {
                for &(_, file, i) in self
                    .aliases
                    .range((from, 0, 0)..=(from, u32::MAX, u32::MAX))
                {
                    if *budget == 0 {
                        return false;
                    }
                    *budget -= 1;
                    let aliases = self.file(file).map(|f| &f.mentions.scope.aliases);
                    let Some((_, to)) = aliases.and_then(|all| all.get(i as usize)) else {
                        continue;
                    };
                    went = true;
                    let next = [&to[..], &path[at..]].concat();
                    known &= self.through_aliases(&next, hops - 1, budget, keys);
                }
            }
        }
        if !went {
            let home = key(&path[..1.min(path.len())]);
            known = self
                .homes
                .range((home, 0)..=(home, u32::MAX))
                .next()
                .is_some();
        }
        known
    }

    /// Whether a file of the diff gives on what whole name `path` or one it
    /// starts with is, under that name.
    fn is_aliased(&self, path: &[u32]) -> bool {
        (1..=path.len()).any(|at| {
            [
                key(&path[..at]),
                key(&[&path[..at], &[scope::star()]].concat()),
            ]
            .into_iter()
            .any(|from| {
                (self
                    .aliases
                    .range((from, 0, 0)..=(from, u32::MAX, u32::MAX)))
                .next()
                .is_some()
            })
        })
    }

    /// Whether the pin of `by`, in file `from`, which has the name of item
    /// `at`, `def`, says it's another item of the name.
    fn pinned_elsewhere(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> bool {
        if by.pin().is_none() {
            return false;
        }
        // A re-export is its definition's other name.
        let reexport = |of: &Def| of.kind == DefinitionKind::Reexport;
        (self.others(at, def).take(MOST_ALIKE + 1)).any(|(other, of)| {
            !self.is_same((at, def), (other, of))
                && (!reexport(of) || reexport(def))
                && self.can_name(from, other, of)
                && of.is_named_so(by)
                && self.verdict(other, of, (from, by)) == Verdict::Yes
        })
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
    /// are, counted up to `most`: those that a use of it its language's
    /// rules don't tell may mean instead. A name more than [`MOST_ALIKE`]
    /// others have counts as many more than that.
    fn shared(&self, at: At, def: &Def, most: usize) -> usize {
        let end = self.other_end(at, def);
        // A common name's uses aren't read: any of the others may be meant.
        let common = self.common(def.name);
        let unsure: Vec<(u32, Mention)> = (self.taken(at, def))
            .filter(|&(.., exact)| !exact)
            .map(|(file, by, _)| (file, by))
            .collect();
        if unsure.is_empty() && !common {
            return 0;
        }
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
                && (def.removed() || !of.removed())
                && (common || unsure.iter().any(|&by| self.takes(other, of, by).is_some()));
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
