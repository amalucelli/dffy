//! Which functions the tests reach: those a test uses, what these use, and
//! so on. It's told by name, as [`Uses`] tells what uses what, so no test
//! is run.
//!
//! The change alone says only that a test reaches a function. Whether none
//! does takes the code it leaves alone, which may be between the two, so
//! [`Codebase`] reads all of a side.
//!
//! What can't be told is said to be so, and never that nothing reaches it:
//! a name that may be another's, code that runs without being named, and
//! what's only seen to run when a test runs the whole program.

use gix::bstr::{BStr, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{At, Codebase, Def, MOST_ALIKE, MOST_READ, Mention, Uses, all, hash, to_u32};
use crate::highlight::{DefinitionKind, is_function};
use crate::navigate::shares_definitions;
use crate::outline::{Facts, Id, Mark, Place};
use crate::view::Side;

/// Whether a test reaches a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    /// A test uses it.
    Directly,
    /// Code that a test reaches uses it.
    Through,
    /// It can't be told.
    Unknown,
    /// None does.
    No,
}

/// A function that the change adds or changes, worth a test of its own, and
/// whether one reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// The item it is, by its index in [`super::Outline::items`].
    pub item: usize,
    /// Which that is.
    pub id: &'a Id,
    /// Where it is, on the new side.
    pub place: Place,
    /// Whether one does.
    pub reach: Reach,
    /// Code of other files uses it, tests left out, as all the code there
    /// is says. False when that isn't read.
    pub elsewhere: bool,
}

/// Whether the tests in a test's file at `path` fail when what they use
/// doesn't work: Cargo's benchmarks, in `benches`, don't.
pub(super) fn checks(path: &BStr) -> bool {
    let mut folders = path.split(|&b| b == b'/');
    !folders.any(|folder| folder == b"benches")
}

/// Whether the file at `path` shows how to use a package, which no test is
/// for: Cargo's `examples`.
pub(super) fn is_example(path: &BStr) -> bool {
    let mut folders = path.split(|&b| b == b'/').rev().skip(1);
    path.ends_with(b".rs") && folders.any(|folder| folder == b"examples")
}

/// The folder of the package that the file at `path` is in, as Cargo lays
/// one out: up to its `src` or its `tests`.
fn package(path: &BStr) -> &[u8] {
    let mut at = 0;
    for segment in path.split_inclusive(|&b| b == b'/') {
        if matches!(segment, b"src/" | b"tests/") {
            return &path[..at];
        }
        at += segment.len();
    }
    path
}

/// Whether the `text` of a test's file runs a program of the package it's
/// in.
pub(super) fn runs_program(text: &[u8]) -> bool {
    let runs = |word: &[u8]| text.find(word).is_some();
    runs(b"CARGO_BIN_EXE_") || runs(b"cargo_bin")
}

/// The [`hash`] of the name `name` of what's in `of`, a type or a module,
/// and its own.
pub(super) fn within(of: &[u8], name: &[u8]) -> u32 {
    hash(&[of, b"::", name].concat())
}

/// What the name that `by` is of is in, as what's `before` it says, in code
/// that's of the type `own`.
pub(super) fn named_in<'a>(
    by: Mention,
    before: &'a [u8],
    own: Option<&'a str>,
) -> Option<&'a [u8]> {
    if by.is(Mention::OWN) {
        return own.map(str::as_bytes);
    }
    let word = last_segment(before.strip_suffix(b"::")?);
    (!matches!(word, b"" | b"crate" | b"self" | b"super")).then_some(word)
}

/// Whether a name with `before` it is reached through `self` or `this`.
pub(super) fn is_own(before: &[u8]) -> bool {
    let value = before.strip_suffix(b".").map(last_segment);
    matches!(value, Some(b"self" | b"this"))
}

/// Whether a name with `before` and `after` it is a Rust closure's, declared
/// there: what's called by it isn't a function of the name.
pub(super) fn is_closure((before, after): (&[u8], &[u8])) -> bool {
    let declared = before.ends_with(b"let ") || before.ends_with(b"let mut ");
    declared && (after.starts_with(b" = |") || after.starts_with(b" = move |"))
}

/// The word `path` ends with.
pub(super) fn last_segment(path: &[u8]) -> &[u8] {
    let start = (path.iter()).rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'));
    &path[start.map_or(0, |at| at + 1)..]
}

/// Methods of Rust's own types: a call of one may be any of theirs. Other
/// languages' have most of these too.
const USUAL: &str = "all any append as_bytes as_mut as_ref as_str bytes chain chars clear clone \
    close cmp collect concat contains contains_key count default drain drop end entry enumerate \
    eq extend filter find first flush fmt fold from get get_mut hash insert into into_iter \
    is_empty is_none is_some iter iter_mut join keys kill last len lines load lock map max min \
    next open parse path peek pop position push push_str read recv remove replace retain rev run \
    send set skip sort spawn split start starts_with status store strip_prefix sum swap take then \
    to_owned to_string trim truncate unwrap update values wait with write zip";

/// By item, how it's reached; one that isn't has none.
pub(super) type How = FxHashMap<At, Reach>;

/// By who uses something, an item or a test, what it uses and whether
/// that's sure.
pub(super) type Edges = FxHashMap<Option<At>, Vec<(At, bool)>>;

/// The items of one name that aren't removed.
struct Named<'a> {
    name: u32,
    items: Vec<(At, &'a Def)>,
    /// Others have it that aren't known of.
    usual: bool,
    /// There's another that the change removes.
    replaced: bool,
    /// There's too much of it to read but where it's said what it's in.
    common: bool,
}

impl Uses {
    /// The functions the change adds or changes that are worth a test of
    /// their own, in order, and whether one reaches them, as `codebase`, of
    /// the new side, says. Without it, what's known from the change alone
    /// is [`Reach::No`] only of what nothing but new code uses.
    ///
    /// What moved is left out, and so are tests, examples, `main`, and
    /// functions of one line.
    #[must_use]
    pub fn reached(&self, codebase: Option<&Codebase>) -> Vec<Reached<'_>> {
        let how = match codebase {
            Some(_) => How::default(),
            None => self.reach(false).0,
        };
        let mut out = Vec::new();
        for (file_id, file) in (0..).zip(&self.files) {
            let Some(file) = file.as_ref().filter(|file| !file.tests) else {
                continue;
            };
            let path: &BStr = file.path.as_ref();
            if is_example(path) {
                continue;
            }
            for (item, def) in file.items.iter().enumerate() {
                let at = (file_id, to_u32(item));
                let Some(id) = (def.id.as_deref()).filter(|_| self.is_worth_a_test(at, def)) else {
                    continue;
                };
                let known = codebase.and_then(|codebase| codebase.known(path, def));
                out.push(Reached {
                    elsewhere: known.is_some_and(|known| known.files > 0),
                    path,
                    item,
                    id,
                    place: Place {
                        side: Side::New,
                        lines: def.lines.0 as usize..def.lines.1 as usize,
                    },
                    reach: match (codebase, known) {
                        (Some(_), known) => known.map_or(Reach::Unknown, |known| known.reach),
                        (None, _) => how.get(&at).copied().unwrap_or(Reach::No),
                    },
                });
            }
        }
        out.sort_unstable_by_key(|of| (of.path, of.item));
        out
    }

    /// Whether item `at`, `def`, a function, is new or changed, and no
    /// test's.
    fn is_worth_a_test(&self, at: At, def: &Def) -> bool {
        def.facts.is(Facts::TESTED)
            && def.mark.is_some()
            && !(def.removed() || def.test || def.is_main())
            && self.other_end(at, def).is_none()
    }

    /// What the tests reach, and what uses what. `whole` says that the files
    /// are all there are.
    pub(super) fn reach(&self, whole: bool) -> (How, Edges) {
        let mut how = How::default();
        let mut edges = Edges::default();
        let usual: FxHashSet<u32> = (USUAL.split_whitespace())
            .map(|word| hash(word.as_bytes()))
            .collect();
        let mut names = self.names.iter().peekable();
        while let Some(&(name, file, item)) = names.next() {
            let mut items = vec![(file, item)];
            while let Some(&(_, file, item)) = names.next_if(|next| next.0 == name) {
                items.push((file, item));
            }
            let defs = items.iter().filter_map(|&at| Some((at, self.def_at(at)?)));
            let (gone, items): (Vec<_>, Vec<_>) = defs.partition(|(_, def)| def.removed());
            for &(at, def) in &items {
                let seen = whole || matches!(def.mark, Some(Mark::New) | None);
                let run = def.is_main() && self.is_run(at);
                if def.facts.is(Facts::UNNAMED) || !seen || run {
                    how.insert(at, Reach::Unknown);
                }
            }
            let mut uses = self.mentions.range(all(name, Mention::ENDS));
            let found = Named {
                name,
                usual: usual.contains(&name),
                replaced: !gone.is_empty(),
                common: items.len() > MOST_ALIKE
                    || uses.nth(MOST_READ / items.len().max(1)).is_some(),
                items,
            };
            self.read_uses(&found, &mut edges, &mut how);
        }
        self.follow(&edges, &mut how);
        (how, edges)
    }

    /// Goes from the tests along `edges`, adding what they lead to to `how`.
    fn follow(&self, edges: &Edges, how: &mut How) {
        let go = |how: &mut How, mut next: Vec<(Option<At>, Reach)>, sure: bool| {
            while let Some((user, reach)) = next.pop() {
                // What a program's `main` leads to is all of it.
                let main = user.and_then(|user| self.def_at(user));
                let main = main.is_some_and(Def::is_main);
                for &(at, known) in edges.get(&user).into_iter().flatten() {
                    let reach = if !known || main || reach == Reach::Unknown {
                        Reach::Unknown
                    } else if user.is_none() {
                        Reach::Directly
                    } else {
                        Reach::Through
                    };
                    let better = how.get(&at).is_none_or(|was| reach < *was);
                    if sure == (reach != Reach::Unknown) && better {
                        how.insert(at, reach);
                        next.push((Some(at), reach));
                    }
                }
            }
        };
        go(how, vec![(None, Reach::Directly)], true);
        // What isn't sure goes on from all that is.
        let mut next: Vec<_> = how.iter().map(|(&at, &reach)| (Some(at), reach)).collect();
        next.push((None, Reach::Directly));
        go(how, next, false);
    }

    /// Whether a test runs the program whose `main` is `at`.
    fn is_run(&self, at: At) -> bool {
        let Some(file) = self.file(at.0) else {
            return false;
        };
        (self.files.iter().flatten()).any(|test| {
            test.checks && test.mentions.runs && file.path.starts_with(package(test.path.as_bstr()))
        })
    }

    /// Adds to `edges` who uses each item of `named`, and to `how` those
    /// that it can't be told of.
    fn read_uses(&self, named: &Named, edges: &mut Edges, how: &mut How) {
        // Those that say what it's in.
        let mut inside: FxHashMap<u32, Vec<At>> = FxHashMap::default();
        for &(at, def) in &named.items {
            let [first, second] = def.within;
            inside.entry(first).or_default().push(at);
            if second != first {
                inside.entry(second).or_default().push(at);
            }
        }
        let mut said: FxHashSet<(u32, Mention)> = FxHashSet::default();
        for (name, items) in &inside {
            for &(_, from, by) in self.mentions.range(all(*name, Mention::ENDS)) {
                let seen: Vec<At> = (items.iter().copied())
                    .filter(|&at| self.sees(from, at))
                    .collect();
                // Overloads are one to who calls them.
                let sure = seen.iter().all(|at| at.0 == seen[0].0);
                if !seen.is_empty() {
                    said.insert((from, by));
                    let meant = seen.into_iter().map(|at| (at, sure)).collect();
                    self.add(named, (from, by), meant, edges, how);
                }
            }
        }
        if named.common {
            for &(at, _) in &named.items {
                how.entry(at).or_insert(Reach::Unknown);
            }
            return;
        }
        for &(_, from, by) in self.mentions.range(all(named.name, Mention::ENDS)) {
            let another_types = by.is(Mention::OF_TYPE) && !by.is(Mention::OWN);
            if !another_types && !by.is(Mention::LOCAL) && !said.contains(&(from, by)) {
                let meant = self.meant(named, (from, by));
                self.add(named, (from, by), meant, edges, how);
            }
        }
    }

    /// Adds to `edges` that `by`, in file `from`, uses those `meant` of
    /// `named`.
    fn add(
        &self,
        named: &Named,
        (from, by): (u32, Mention),
        mut meant: Vec<(At, bool)>,
        edges: &mut Edges,
        how: &mut How,
    ) {
        if by.is(Mention::KEPT) && !named.replaced {
            // Code the change keeps calls nothing that's new.
            let new = |at| (self.def_at(at)).is_some_and(|def| def.mark == Some(Mark::New));
            meant.retain(|&(at, _)| !new(at));
        }
        let user = match by.item().map(|item| (from, item)) {
            _ if self.is_checked(from, by) => None,
            Some(user) => Some(user),
            // Code that runs as its file loads, which an import isn't.
            None => {
                if by.is(Mention::CALLED) && !by.is(Mention::PATH) {
                    for (at, _) in meant {
                        how.entry(at).or_insert(Reach::Unknown);
                    }
                }
                return;
            }
        };
        meant.retain(|&(at, _)| Some(at) != user);
        edges.entry(user).or_default().extend(meant);
    }

    /// Those of `named` that `by`, in file `from`, may mean, where it
    /// doesn't say what they're in, each with whether it does.
    fn meant(&self, named: &Named, (from, by): (u32, Mention)) -> Vec<(At, bool)> {
        let reached = by.is(Mention::REACHED);
        let alone = !by.is(Mention::CALLED | Mention::REACHED | Mention::PATH);
        let (mut meant, mut doubted) = (Vec::new(), Vec::new());
        for &(at, def) in named.items.iter().filter(|(at, _)| self.sees(from, *at)) {
            if self.may_run(at, def, (from, by)) {
                meant.push((at, def));
            } else if alone && def.container.is_none() && at.0 == from {
                // It's passed on, or it's a local.
                doubted.push((at, false));
            }
        }
        if by.is(Mention::PATH) {
            // A module has functions of its own, and isn't this one. Nor is
            // it a type, as far as its name tells.
            let (free, members): (Vec<_>, Vec<_>) =
                (meant.into_iter()).partition(|(_, def)| def.container.is_none());
            meant = free;
            if meant.is_empty() {
                doubted.extend(members.into_iter().map(|(at, _): (At, &Def)| (at, false)));
            }
        } else if !reached && meant.iter().any(|(at, _)| at.0 == from) {
            meant.retain(|(at, _)| at.0 == from);
        }
        // What a test's own helper is called says what it's for.
        let is_code =
            |&(at, def): &(At, &Def)| !(def.test || self.file(at.0).is_some_and(|file| file.tests));
        if reached && meant.iter().any(is_code) {
            meant.retain(is_code);
        }
        let mut sure = true;
        if reached {
            // Any type may have a member of one word.
            let (told, not): (Vec<_>, Vec<_>) = meant.into_iter().partition(|(at, def)| {
                let names_type = |its| self.file_names(from, its);
                at.0 == from || def.several_words || def.container.is_none_or(names_type)
            });
            sure = !named.usual && !told.is_empty();
            if told.is_empty() {
                meant = not;
            } else {
                doubted.extend(not.into_iter().map(|(at, _)| (at, false)));
                meant = told;
            }
        }
        if let Some(&first) = meant.first() {
            sure &= (meant.iter()).all(|&of| of.0 == first.0 || self.is_same(first, of));
        }
        doubted.extend(meant.into_iter().map(|(at, _)| (at, sure)));
        doubted
    }

    /// Whether code in file `from` can name item `at`.
    fn sees(&self, from: u32, at: At) -> bool {
        let (Some(here), Some(there), Some(def)) =
            (self.file(from), self.file(at.0), self.def_at(at))
        else {
            return false;
        };
        let (here, there) = (here.path.as_bstr(), there.path.as_bstr());
        if from == at.0 {
            return true;
        }
        if def.facts.is(Facts::IN_CRATE) {
            return here.starts_with(package(there));
        }
        if !def.facts.is(Facts::IN_MODULE) {
            return true;
        }
        let stem = there.strip_suffix(b".rs").unwrap_or(there);
        let module = match stem.rsplit_once_str("/") {
            Some((folder, b"mod" | b"lib" | b"main")) => folder,
            _ => stem,
        };
        (here.strip_prefix(module)).is_some_and(|rest| rest.starts_with(b"/"))
    }

    /// Whether `by`, in file `file`, is in a test that may fail.
    fn is_checked(&self, file: u32, by: Mention) -> bool {
        let user = by.item().and_then(|item| self.def_at((file, item)));
        user.is_some_and(|user| user.test) || self.file(file).is_some_and(|file| file.checks)
    }

    /// Whether `by`, in file `from`, may run item `at`, `def`, by how it
    /// names it.
    fn may_run(&self, at: At, def: &Def, (from, by): (u32, Mention)) -> bool {
        let (Some(there), Some(here)) = (self.file(at.0), self.file(from)) else {
            return false;
        };
        if !shares_definitions(here.language(), there.language()) {
            return false;
        }
        let function = is_function(def.kind) || def.kind == DefinitionKind::Macro;
        // A name of several words alone is passed on.
        let passed_on = def.several_words && !by.is(Mention::REACHED);
        if function && !by.is(Mention::CALLED) && !passed_on {
            return false;
        }
        if function && def.container.is_some() {
            return by.is(Mention::REACHED | Mention::PATH)
                || self.container_of((from, by)) == def.container;
        }
        self.may_mean(at, def, (from, Mention(by.0 | Mention::CALLED)))
    }
}

impl Def {
    fn is_main(&self) -> bool {
        self.container.is_none() && self.name == hash(b"main")
    }
}

#[cfg(test)]
mod tests;
