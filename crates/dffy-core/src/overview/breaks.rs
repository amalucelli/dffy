//! What in a change could break the code that uses it: the declarations it
//! changes and removes, the ones most worth a look first.

use std::cmp::Reverse;
use std::hash::{Hash as _, Hasher as _};

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use super::means::{self, Means};
use super::weigh::{self, Weight};
use super::{File, apart, sure};
use crate::git::FileDiff;
use crate::highlight::{DefinitionKind, Language, Registry, TagsError, is_function, is_type};
use crate::navigate::{kept_out, says_generated, shares_definitions};
use crate::outline::{
    Declaration, Group, Id, Mark, Outline, Place, Unlisted, Uses, is_unchecked, several_words,
};
use crate::view::Side;

/// How many lines of a file a definition the change touches makes worth
/// reading, at most.
const LINES_WORTH: usize = 200;

/// What an overview takes of a file's outline.
#[derive(Debug, Default)]
pub struct Reading {
    /// The file's group, whether it's generated, as its text has it, and
    /// whether that alone says so; `None` for one that isn't read.
    told: Option<(Group, bool, bool)>,
    /// How many definitions the change adds, changes or removes, tests left
    /// out, and how many of them it doesn't add.
    pub(super) changes: usize,
    pub(super) edits: usize,
    /// Why they aren't known.
    unlisted: Option<Unlisted>,
    language: Box<str>,
    declared: Box<[Declared]>,
    /// What its changed declarations mean.
    pub(super) means: FxHashMap<Id, Box<[Means]>>,
    /// What's on the first lines of the new definitions that may be told of
    /// by themselves.
    pub(super) first: FxHashMap<usize, Box<str>>,
}

/// A declaration the change changes or removes, and its item.
#[derive(Debug)]
struct Declared {
    id: Id,
    place: Place,
    declaration: Declaration,
    /// Its language's compiler finds what's gone and still used.
    checked: bool,
    caught: Caught,
    /// It's public, by what it says.
    exposed: bool,
    weight: Weight,
    /// It's what a trait or an interface asks for.
    asked: bool,
    /// For code to call, a hash of its text from its name on, before and
    /// after: the same for those that one change is to.
    same: Option<u64>,
}

impl Reading {
    /// Of `diff`'s file, with its outline, for which it's as much work.
    ///
    /// # Errors
    ///
    /// As [`Outline::of`].
    pub fn of(diff: &FileDiff, registry: &Registry) -> Result<(Outline, Self), TagsError> {
        let (outline, declarations) = Outline::with_declarations(diff, registry)?;
        let path: &BStr = diff.change.path.as_ref();
        // A file that was there isn't what only the change says it is.
        let mut sides = [&diff.old, &diff.new].into_iter();
        let says = !(diff.old.is_empty() && diff.new.is_empty())
            && sides.all(|text| text.is_empty() || says_generated(text.bytes()));
        let generated = says || kept_out(path);
        let marked = says && !kept_out(path) && outline.group == Group::Code;
        let told = Some((apart(outline.group, generated), generated, marked));
        if generated || outline.group != Group::Code {
            let reading = Self {
                told,
                ..Self::default()
            };
            return Ok((outline, reading));
        }
        let language = registry.detect(path, b"").map_or("", Language::reads_as);
        let marks = || {
            let items = outline.items.iter().filter(|item| !item.test);
            items.filter_map(|item| item.mark)
        };
        // What's gone and here anew is another kind of thing, such as a
        // re-export of where it went.
        let anew: FxHashSet<(Option<&str>, &str)> = (outline.items.iter())
            .filter(|item| item.mark == Some(Mark::New))
            .map(|item| (item.id.container.as_deref(), &*item.id.name))
            .collect();
        let means = means::of(diff, &outline, &declarations, language);
        let declared = declarations.into_iter().filter_map(|(declaration, whole)| {
            let item = &outline.items[declaration.item];
            let name = (item.id.container.as_deref(), &*item.id.name);
            if declaration.new.is_none() && anew.contains(&name) {
                return None;
            }
            let [old, new] = &whole;
            let new = declaration.new.is_some().then_some(new);
            let weight = weigh::of(&item.id, old, new, language);
            let parent = item.parent.map(|p| &outline.items[p]);
            let asked = parent.is_some_and(|of| {
                matches!(
                    of.id.kind,
                    DefinitionKind::Trait | DefinitionKind::Interface
                )
            });
            // What a Rust enum has is as public as it is.
            let public = language != "rust"
                || item.id.kind != DefinitionKind::Enumerator
                || parent.is_none_or(|of| {
                    let text = match of.place.side {
                        Side::Old => &diff.old,
                        Side::New => &diff.new,
                    };
                    let line = text.line(of.place.lines.start);
                    line.trim_ascii_start().starts_with(b"pub ")
                });
            Some(Declared {
                id: item.id.clone(),
                place: item.place.clone(),
                checked: is_checked(language),
                caught: match weight {
                    Weight::Looser | Weight::Format => Caught::Never,
                    _ => Caught::of(&declaration, language),
                },
                // What an interface has is as exposed as it is.
                exposed: asked || (public && is_exposed(&item.id, &declaration, language)),
                weight,
                asked,
                same: is_function(item.id.kind).then(|| {
                    let mut hasher = FxHasher::default();
                    for text in [Some(old), new].into_iter().flatten() {
                        weigh::from_name(&text.text, &item.id.name).hash(&mut hasher);
                    }
                    hasher.finish()
                }),
                declaration,
            })
        });
        let reading = Self {
            told,
            changes: marks().count(),
            edits: marks().filter(|&mark| mark != Mark::New).count(),
            unlisted: outline.unlisted,
            language: language.into(),
            declared: declared.collect(),
            means,
            first: (outline.items.iter())
                .filter(|item| item.mark == Some(Mark::New) && (item.long || item.may_stand_out()))
                .map(|item| {
                    let line = item.place.lines.start;
                    (line, sure::line_text(&diff.new, line))
                })
                .collect(),
        };
        Ok((outline, reading))
    }

    /// Says of its `file` what the text tells, and whether that's new.
    pub(super) fn tell(&self, file: &mut File) -> bool {
        let Some(told) = self.told else {
            return false;
        };
        let new = told != (file.group, file.generated, file.marked);
        (file.group, file.generated, file.marked) = told;
        new
    }

    /// The declarations it changes or removes, what breaks nothing too.
    pub(super) fn declarations(&self) -> impl Iterator<Item = &Declaration> {
        self.declared.iter().map(|declared| &declared.declaration)
    }

    /// What it removes that other packages may use, if its own is
    /// published: each by its index among its file's items, where it was and
    /// its declaration.
    pub(super) fn withdrawn(&self) -> impl Iterator<Item = (usize, &Place, &Declaration)> {
        let gone = self.declared.iter().filter(|of| {
            let public = match &*self.language {
                "rust" => of.declaration.old.starts_with("pub "),
                "javascript" | "typescript" | "tsx" => of.declaration.old.starts_with("export "),
                _ => false,
            };
            public && of.removed() && of.exposed
        });
        gone.map(|of| (of.declaration.item, &of.place, &of.declaration))
    }

    /// How many of the file's changed lines are worth reading at most, when
    /// that can be told.
    pub(super) fn worth(&self) -> Option<usize> {
        match self.unlisted {
            None => Some(LINES_WORTH * self.changes.max(1)),
            Some(Unlisted::TooLarge | Unlisted::TimedOut) => Some(LINES_WORTH),
            Some(_) => None,
        }
    }
}

/// Whether code in `language` that uses what isn't there doesn't compile.
fn is_checked(language: &str) -> bool {
    !matches!(
        language,
        "bash" | "elixir" | "javascript" | "lua" | "php" | "python" | "ruby" | "tsx" | "typescript"
    )
}

/// Whether what `id` names, whose `declaration` was in `language`, is for
/// other files to use, as that says it.
fn is_exposed(id: &Id, declaration: &Declaration, language: &str) -> bool {
    let starts = |words: &[&str]| words.iter().any(|word| declaration.old.starts_with(word));
    match language {
        "rust" if declaration.new.is_none() => starts(&["pub "]),
        // The crate it's in compiles.
        "rust" => {
            let always = matches!(id.kind, DefinitionKind::Enumerator | DefinitionKind::Macro);
            always || starts(&["pub "])
        }
        "go" => id.name.starts_with(char::is_uppercase),
        "python" => !id.name.starts_with('_'),
        "c" => !starts(&["static "]),
        "javascript" | "typescript" | "tsx" if id.container.is_none() => starts(&["export"]),
        _ => !starts(&["private", "fileprivate"]),
    }
}

/// Whether a compiler or a type checker finds the code that a changed
/// declaration breaks, the least likely first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Caught {
    /// Nothing does until it runs.
    Never,
    /// What's in the repository. If the package is published, other code
    /// may use it too.
    Inside,
    /// All of it.
    Always,
}

impl Caught {
    /// For what `declaration` was, in `language`.
    fn of(declaration: &Declaration, language: &str) -> Self {
        // In others nothing says what a package publishes.
        let public = match language {
            "rust" => "pub ",
            "typescript" | "tsx" => "export ",
            language if is_unchecked(language) => return Self::Never,
            _ => return Self::Always,
        };
        if declaration.old.starts_with(public) {
            Self::Inside
        } else {
            Self::Always
        }
    }
}

/// Why a declaration that changed or went is listed where it is, the most
/// worth a look first. What code uses it is told by name, from the changed
/// code alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// It's removed, and changed code still uses it. Only said in a language
    /// that runs such code: elsewhere, code that compiles uses another of
    /// its name.
    StillUsed,
    /// What's written, read or accepted changed: how a field is named
    /// outside the program, or what it may hold. No build finds what that
    /// breaks.
    Format,
    /// A type got looser: it takes or gives anything now, so what's wrong
    /// is no longer found before it runs.
    Looser,
    /// It changed or went, and this many other files use it.
    UsedIn(Reverse<usize>),
    /// It's public, though no changed code of another file is seen to use
    /// it.
    Exposed,
    /// It isn't public, and no changed code of another file is seen to use
    /// it, in a language that runs what would break.
    Unseen,
    /// The code that uses it hardly changes: its attributes alone did, a
    /// type is named by another path, or a union type has one more.
    Slight,
}

/// Something that could break: a declaration, or several fields or variants
/// of one type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// Why it's where it is in the list.
    pub why: Why,
    /// Whether a build finds the code it breaks.
    pub caught: Caught,
    /// One, or the fields or variants of one type, in their order.
    pub of: Vec<Broken<'a>>,
    /// Where the same change is made besides: the methods that implement an
    /// interface's, or the methods of a type that's gone and what held it.
    pub also: Vec<Also<'a>>,
}

/// A declaration that changed or was removed along with another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Also<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// The declaration.
    pub broken: Broken<'a>,
}

/// A declaration that changed or was removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken<'a> {
    /// What it declares.
    pub id: &'a Id,
    /// Where its definition is, or was.
    pub place: &'a Place,
    /// Its text, before and after.
    pub declaration: &'a Declaration,
}

/// What in a change could break.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Breaks<'a> {
    /// The most worth a look first.
    pub list: Vec<Break<'a>>,
    /// How many definitions they are.
    pub definitions: usize,
    /// How many more there are that only their own file is seen to use, and
    /// a build checks.
    pub own: usize,
    /// How many definitions the change adds, changes or removes in all,
    /// tests left out.
    pub changes: usize,
}

impl<'a> Breaks<'a> {
    /// Of the files in `read`, by what `uses` says uses what they declare.
    pub(super) fn of(read: &'a FxHashMap<BString, Reading>, uses: &Uses) -> Self {
        let mut out = Self {
            changes: read.values().map(|reading| reading.changes).sum(),
            ..Self::default()
        };
        let mut found: Vec<Found> = Vec::new();
        for (path, reading) in read {
            let path = path.as_bstr();
            found.extend(reading.declared.iter().filter_map(|declared| {
                Some(Found {
                    path,
                    language: &reading.language,
                    why: declared.why(path, uses)?,
                    declared,
                })
            }));
        }
        found.sort_by_key(|of| (of.path, of.declared.declaration.item));
        let with = heads(&found);
        let mut members: FxHashMap<usize, Vec<&Found>> = FxHashMap::default();
        for (of, head) in found.iter().zip(&with) {
            if let Some(head) = head {
                members.entry(*head).or_default().push(of);
            }
        }
        // Where the fields of a type are in the list.
        let mut types: FxHashMap<(&BStr, &str), usize> = FxHashMap::default();
        for (i, of) in found.iter().enumerate().filter(|(i, _)| with[*i].is_none()) {
            let Found { path, declared, .. } = *of;
            let also = members.remove(&i).unwrap_or_default();
            let all = || also.iter().copied().chain([of]);
            let why = all().map(|of| of.why).min().unwrap_or(of.why);
            let caught = all().map(|of| of.declared.caught).min();
            let caught = caught.unwrap_or(declared.caught);
            let own = why == Why::Unseen || (why == Why::Slight && !declared.exposed);
            if own && caught == Caught::Always {
                out.own += 1 + also.len();
                continue;
            }
            out.definitions += 1 + also.len();
            let broken = of.broken();
            let type_of = declared.id.container.as_deref();
            let type_of = type_of.filter(|_| is_field(declared.id.kind));
            if let Some(&at) = type_of.and_then(|of| types.get(&(path, of))) {
                let entry: &mut Break = &mut out.list[at];
                entry.why = entry.why.min(why);
                entry.caught = entry.caught.min(caught);
                entry.of.push(broken);
                continue;
            }
            if let Some(of) = type_of {
                types.insert((path, of), out.list.len());
            }
            out.list.push(Break {
                path,
                why,
                caught,
                of: vec![broken],
                also: (also.into_iter())
                    .map(|of| Also {
                        path: of.path,
                        broken: of.broken(),
                    })
                    .collect(),
            });
        }
        // Of what others use, what no build finds first.
        out.list.sort_by_key(|entry| {
            let found = matches!(entry.why, Why::UsedIn(_)) && entry.caught != Caught::Never;
            (entry.why >= Why::Exposed, found, entry.why)
        });
        // What's declared in one file and defined in another is one, as
        // uses are told by the name alone.
        let mut seen: FxHashSet<(Option<&str>, &str)> = FxHashSet::default();
        out.list.retain(|entry| {
            let id = entry.of[0].id;
            !matches!(entry.why, Why::UsedIn(_))
                || seen.insert((id.container.as_deref(), &*id.name))
        });
        out
    }
}

/// A declaration to list, if it's not another's change.
#[derive(Clone, Copy)]
struct Found<'a> {
    path: &'a BStr,
    language: &'a str,
    why: Why,
    declared: &'a Declared,
}

impl<'a> Found<'a> {
    fn broken(&self) -> Broken<'a> {
        Broken {
            id: &self.declared.id,
            place: &self.declared.place,
            declaration: &self.declared.declaration,
        }
    }
}

/// By each of `found`, the one whose change it's part of, by index: the type
/// that went with what it had and what held it, or the first of the methods
/// that changed alike, an interface's if one's is. `None` for the rest.
fn heads(found: &[Found]) -> Vec<Option<usize>> {
    let mut out = vec![None; found.len()];
    // The types gone, by name; one of two with a name tells nothing.
    let mut gone: FxHashMap<&str, Option<usize>> = FxHashMap::default();
    for (i, Found { declared, .. }) in found.iter().enumerate() {
        if declared.removed() && is_type(declared.id.kind) {
            let one = gone.entry(&declared.id.name).or_insert(Some(i));
            if *one != Some(i) {
                *one = None;
            }
        }
    }
    for (i, of) in found.iter().enumerate() {
        let declared = of.declared;
        if !declared.removed() || is_type(declared.id.kind) || gone.is_empty() {
            continue;
        }
        let type_gone = |name: &str| {
            let head = (*gone.get(name)?)?;
            shares_definitions(of.language, found[head].language).then_some(head)
        };
        let container = declared.id.container.as_deref().and_then(type_gone);
        let text = &declared.declaration.old;
        out[i] = container.or_else(|| weigh::words(text).find_map(type_gone));
    }
    let mut alike: FxHashMap<(&str, u64, &str), Vec<usize>> = FxHashMap::default();
    for (i, of) in found.iter().enumerate().filter(|(i, _)| out[*i].is_none()) {
        if let Some(same) = of.declared.same {
            let key = (&*of.declared.id.name, same, of.language);
            alike.entry(key).or_default().push(i);
        }
    }
    for all in alike.values().filter(|all| all.len() > 1) {
        let declared = |&&i: &&usize| found[i].declared;
        let asked = all.iter().find(|i| declared(i).asked);
        // Of those gone, many are alike that have nothing to do with each
        // other.
        if asked.is_none() && declared(&&all[0]).removed() {
            continue;
        }
        let head = *asked.unwrap_or(&all[0]);
        for &i in all.iter().filter(|&&i| i != head) {
            out[i] = Some(head);
        }
    }
    out
}

/// Whether `kind` is one of a type's parts that are told together.
fn is_field(kind: DefinitionKind) -> bool {
    matches!(kind, DefinitionKind::Field | DefinitionKind::Enumerator)
}

impl Declared {
    fn removed(&self) -> bool {
        self.declaration.new.is_none()
    }

    /// Why it's listed, in the file at `path`; `None` for what's only
    /// somewhere else now.
    fn why(&self, path: &BStr, uses: &Uses) -> Option<Why> {
        let item = self.declaration.item;
        let removed = self.removed();
        if removed && !self.checked && uses.still_used(path, item) {
            return Some(Why::StillUsed);
        }
        if removed && uses.moved(path, item).is_some() {
            return None;
        }
        match self.weight {
            Weight::Format => return Some(Why::Format),
            Weight::Looser => return Some(Why::Looser),
            Weight::Slight => return Some(Why::Slight),
            Weight::Nothing => return None,
            Weight::Plain => {}
        }
        // By name alone, what's gone is used where another has its name, and
        // a field of one word where any other field does.
        let told =
            !(removed && self.checked) && (!is_field(self.id.kind) || several_words(&self.id.name));
        let files = if told {
            uses.files_using(path, item)
        } else {
            0
        };
        Some(match files {
            0 if self.exposed => Why::Exposed,
            0 => Why::Unseen,
            files => Why::UsedIn(Reverse(files)),
        })
    }
}
