//! How much a changed declaration is worth telling of, by its text before
//! and after: one that only says something else of itself isn't, and one
//! that changes what's written or accepted is, as no build finds it.

use super::means::{Param, Signature, closing, split, visibility, word};
use crate::highlight::{DefinitionKind, is_function, is_type};
use crate::outline::{Id, Whole};

/// How much a change to a declaration is worth telling of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Weight {
    /// The code that uses it needs no change.
    Nothing,
    /// It hardly does.
    Slight,
    Plain,
    /// A type got looser: what was found when it's built no longer is.
    Looser,
    /// What's written, read or accepted is another now.
    Format,
}

/// How much the change of `id`, in `language`, from `old` to `new` is
/// worth; `None` for what's removed.
pub(super) fn of(id: &Id, old: &Whole, new: Option<&Whole>, language: &str) -> Weight {
    let field = id.kind == DefinitionKind::Field;
    let was = Pieces::of(old, field, language);
    let Some(new) = new else {
        return if was.notes.is_empty() || language != "go" {
            Weight::Plain
        } else {
            Weight::Format
        };
    };
    let is = Pieces::of(new, field, language);
    let differ = (was.notes.iter().filter(|note| !is.notes.contains(note)))
        .chain(is.notes.iter().filter(|note| !was.notes.contains(note)));
    let mut notes = Weight::Nothing;
    for note in differ {
        notes = if note.format {
            return Weight::Format;
        } else {
            Weight::Slight
        };
    }
    if was.text == is.text {
        // Something else above it, that isn't known.
        let unknown = was.left != is.left;
        return if unknown { Weight::Slight } else { notes };
    }
    let texts = [was.text, is.text];
    let signatures = if is_function(id.kind) {
        texts.map(|text| Signature::of(text, &id.name))
    } else {
        [None, None]
    };
    let loosened = match &signatures {
        [Some(old), Some(new)] => loosens(old, new, language),
        _ if field => is_loose(is.text, language) && !is_loose(was.text, language),
        _ => false,
    };
    if loosened {
        return Weight::Looser;
    }
    let [old_seen, new_seen] = texts.map(|text| visibility(id, text, language));
    if old_seen <= new_seen && shown(was.text, language) == shown(is.text, language) {
        return Weight::Nothing;
    }
    if let [Some(old), Some(new)] = &signatures
        && old_seen <= new_seen
        && only_adds(old, new, language)
    {
        return Weight::Nothing;
    }
    if is_type(id.kind) && gains_a_member(was.text, is.text) {
        // A switch may have to have every one.
        let all = matches!(
            language,
            "csharp" | "java" | "kotlin" | "rust" | "scala" | "swift" | "tsx" | "typescript"
        );
        return if all { Weight::Slight } else { Weight::Nothing };
    }
    if is_same_by_path(was.text, is.text) {
        return Weight::Slight;
    }
    Weight::Plain
}

/// A declaration in its pieces.
struct Pieces<'a> {
    /// What an attribute or a Go field's tag says of it, but for people and
    /// linters.
    notes: Vec<Note>,
    /// The rest.
    text: &'a str,
    /// That, with what else is written above it.
    left: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
struct Note {
    text: String,
    /// It says what's written, read or accepted.
    format: bool,
}

impl<'a> Pieces<'a> {
    fn of(whole: &'a Whole, field: bool, language: &str) -> Self {
        if language == "go" {
            let tagged = tag(&whole.text).filter(|_| field);
            let (text, tag) = tagged.unwrap_or((&whole.text, ""));
            let keys = keys(tag).into_iter().filter(|(key, _)| !is_docs(key));
            return Self {
                notes: keys
                    .map(|(_, text)| Note {
                        text: text.to_owned(),
                        format: true,
                    })
                    .collect(),
                text,
                left: text,
            };
        }
        let (above, left) = attributes(&whole.with_above, language);
        let notes = above.into_iter().filter_map(|text| {
            let name = named(text);
            (!is_prose(&name)).then(|| Note {
                text: without_prose(text),
                format: is_format(&name),
            })
        });
        Self {
            notes: notes.collect(),
            text: attributes(&whole.text, language).1,
            left,
        }
    }
}

/// `text` without what's in its quotes where that's words for people.
fn without_prose(text: &str) -> String {
    let quoted = text.split('"').enumerate();
    quoted
        .filter(|(i, part)| i % 2 == 0 || !part.contains(char::is_whitespace))
        .map(|(_, part)| part)
        .collect()
}

/// Go field `text` without its tag, and what that says.
fn tag(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_end();
    // A comment after it says nothing.
    let start = text.find('`')?;
    let end = start + 1 + text[start + 1..].find('`')?;
    Some((text[..start].trim_end(), &text[start + 1..end]))
}

/// The keys of Go's `tag`, each with all it says. What's kept out of the
/// format is none of it.
fn keys(tag: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut left = tag.trim_start();
    while let Some(at) = left.find(":\"") {
        let mut escaped = false;
        let value = &left[at + 2..];
        let end = value.char_indices().find(|&(_, c)| {
            let ends = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            ends
        });
        let Some((end, _)) = end else { break };
        let all = &left[..=at + 2 + end];
        if &value[..end] != "-" {
            out.push((left[..at].trim(), all));
        }
        left = left[all.len()..].trim_start();
    }
    out
}

/// The attributes that `text`, in `language`, starts with, and the rest of
/// it.
fn attributes<'a>(text: &'a str, language: &str) -> (Vec<&'a str>, &'a str) {
    let (mut out, mut left) = (Vec::new(), text);
    loop {
        let name = match left.as_bytes() {
            [b'#', b'[', ..] => 1,
            [b'[', ..] if language == "csharp" => 0,
            [b'@', ..] => {
                let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
                let after = left[1..].find(|c| !part(c)).unwrap_or(left.len() - 1);
                1 + after
            }
            _ => break,
        };
        let open = left[name..].chars().next();
        let end = match open {
            Some(open @ ('(' | '[')) => closing(&left[name..], open).map(|at| name + at + 1),
            _ => Some(name),
        };
        let Some(end) = end.filter(|&end| end > 0) else {
            break;
        };
        out.push(left[..end].trim());
        left = left[end..].trim_start();
    }
    (out, left)
}

/// What attribute `text` is called, the last of its path.
fn named(text: &str) -> String {
    let text = text.trim_start_matches(['#', '[', '@', '!']);
    let end = text.find(['(', '=', ']', ' ']).unwrap_or(text.len());
    let name = text[..end].rsplit([':', '.']).next().unwrap_or_default();
    name.to_ascii_lowercase()
}

/// Whether what `name` is the key of is for people to read.
fn is_docs(name: &str) -> bool {
    matches!(
        name,
        "comment"
            | "deprecated"
            | "desc"
            | "description"
            | "doc"
            | "docs"
            | "example"
            | "examples"
            | "help"
            | "summary"
            | "title"
            | "usage"
    )
}

/// Whether an attribute called `name` is for people, linters or how it's
/// built, and changes nothing that the code does.
fn is_prose(name: &str) -> bool {
    is_docs(name)
        || matches!(
            name,
            "allow"
                | "apimodelproperty"
                | "apioperation"
                | "apiparam"
                | "apiproperty"
                | "cold"
                | "deny"
                | "expect"
                | "inline"
                | "must_use"
                | "nodiscard"
                | "operation"
                | "override"
                | "schema"
                | "skip"
                | "suppresswarnings"
                | "track_caller"
                | "warn"
        )
}

/// Whether the attribute called `name` says what's written, read or
/// accepted.
fn is_format(name: &str) -> bool {
    const FORMATS: [&str; 26] = [
        "bsonelement",
        "column",
        "datamember",
        "diesel",
        "garde",
        "jsonalias",
        "jsonignore",
        "jsoninclude",
        "jsonname",
        "jsonproperty",
        "jsonpropertyname",
        "jsonrequired",
        "max",
        "min",
        "notblank",
        "notempty",
        "notnull",
        "pattern",
        "prost",
        "required",
        "serde",
        "serialname",
        "serializedname",
        "size",
        "sqlx",
        "validate",
    ];
    FORMATS.contains(&name)
}

/// The words of `text`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// Whether the type `text` takes anything.
fn is_loose(text: &str, language: &str) -> bool {
    let any: &[&str] = match language {
        "go" => &["any"],
        "typescript" | "tsx" => &["any", "object", "unknown"],
        "python" => &["Any", "object"],
        "java" => &["Object"],
        "scala" | "kotlin" | "rust" => &["Any"],
        "csharp" => &["dynamic", "object"],
        "swift" => &["Any", "AnyObject"],
        "php" => &["mixed"],
        "zig" => &["anyopaque", "anytype"],
        // Not C's `void *`, which its code takes as a matter of course.
        _ => return false,
    };
    (language == "go" && text.contains("interface{}")) || words(text).any(|w| any.contains(&w))
}

/// Whether `new` takes or gives anything where `old` didn't.
fn loosens(old: &Signature, new: &Signature, language: &str) -> bool {
    let typed = matches!(language, "php" | "python" | "tsx" | "typescript");
    let looser = |old: &str, new: &str| {
        (is_loose(new, language) && !is_loose(old, language))
            || (typed && new.is_empty() && !old.is_empty())
    };
    let [gave, gives] = [old, new].map(|of| of.gives(language));
    if !gave.is_empty() && looser(gave, gives) {
        return true;
    }
    let [Some(was), Some(is)] = [old, new].map(|of| of.each(language)) else {
        // Types alone.
        let mut pairs = old.takes.iter().zip(&new.takes);
        return old.takes.len() == new.takes.len() && pairs.any(|(o, n)| looser(o, n));
    };
    let same = was.len() == is.len();
    let was: Vec<&Param> = was.iter().flatten().collect();
    (is.iter().flatten().enumerate()).any(|(i, new)| {
        let old =
            (was.iter().find(|old| old.name == new.name)).or_else(|| was.get(i).filter(|_| same));
        old.is_some_and(|old| !old.of.is_empty() && looser(&old.of, &new.of))
    })
}

/// `text` without what says who may use it.
fn shown<'a>(text: &'a str, language: &str) -> &'a str {
    let words: &[&str] = match language {
        "c" => &["static", "extern"],
        "cpp" => &["extern"],
        "javascript" | "typescript" | "tsx" => &["export", "private", "protected", "public"],
        "csharp" | "java" | "kotlin" | "php" | "scala" | "swift" => &[
            "private",
            "fileprivate",
            "protected",
            "internal",
            "public",
            "open",
        ],
        "zig" => &["pub"],
        "rust" => {
            let Some(rest) = text.strip_prefix("pub") else {
                return text;
            };
            let close = rest.starts_with('(').then(|| rest.find(')')).flatten();
            return rest[close.map_or(0, |at| at + 1)..].trim_start();
        }
        _ => return text,
    };
    let mut text = text;
    while let Some((first, rest)) = text.split_once(' ')
        && words.contains(&first)
    {
        text = rest.trim_start();
    }
    text
}

/// Whether what calls `old` can call `new` just so.
fn only_adds(old: &Signature, new: &Signature, language: &str) -> bool {
    let around = |of: &Signature| {
        (
            shown(&format!("{} ", of.before), language)
                .trim()
                .to_owned(),
            of.over.to_owned(),
            of.after.to_owned(),
        )
    };
    if around(old) != around(new) {
        return false;
    }
    let [Some(was), Some(is)] = [old, new].map(|of| of.each(language)) else {
        return false;
    };
    // Where it's passed by its place alone.
    let placed = !matches!(
        language,
        "csharp" | "kotlin" | "php" | "python" | "ruby" | "scala" | "swift"
    );
    is.len() >= was.len()
        && (was.iter().zip(&is).enumerate()).all(|(i, pair)| match pair {
            (None, None) => old.takes[i] == new.takes[i],
            (Some(o), Some(n)) => {
                let written = [old, new].map(|of| of.takes[i]);
                let renamed = placed && o.name != "self" && !o.of.is_empty();
                written[0] == written[1]
                    || (o.name != "self"
                        && !o.optional
                        && (o.name == n.name || renamed)
                        && is_wider(&o.of, &n.of, language))
            }
            _ => false,
        })
        && (is[was.len()..].iter().flatten()).all(|param| param.optional)
}

/// Whether what's of the type `old` is of the type `new` too.
fn is_wider(old: &str, new: &str, language: &str) -> bool {
    match language {
        _ if old == new => true,
        "c" | "cpp" => new.strip_prefix("const ") == Some(old),
        "php" | "python" | "tsx" | "typescript" => {
            let [old, new] = [old, new].map(|of| split(of, '|'));
            old.iter().all(|of| !of.is_empty() && new.contains(of))
        }
        _ => false,
    }
}

/// Whether the union type that `old` declares has more in it by `new`.
fn gains_a_member(old: &str, new: &str) -> bool {
    let members = |text: &str| {
        let (of, members) = text.split_once('=')?;
        let members = split(members, '|').into_iter();
        let members: Vec<String> = (members.filter(|of| !of.is_empty()))
            .map(|of| of.trim_end_matches(';').to_owned())
            .collect();
        Some((of.trim().to_owned(), members))
    };
    let (Some((old_of, old)), Some((new_of, new))) = (members(old), members(new)) else {
        return false;
    };
    old_of == new_of && new.len() > old.len() && old.iter().all(|of| new.contains(of))
}

/// Whether `old` and `new` are the same but for the paths that names are
/// reached by, where one path is the end of the other.
fn is_same_by_path(old: &str, new: &str) -> bool {
    let [old, new] = [old, new].map(pathed);
    let segments = |path: &str| -> Vec<String> {
        let all = path.split(['.', ':']).filter(|s| !s.is_empty());
        let own = all.skip_while(|s| matches!(*s, "crate" | "super" | "self"));
        own.map(str::to_owned).collect()
    };
    old.len() == new.len()
        && (old.iter().zip(&new)).all(|(old, new)| {
            if old == new {
                return true;
            }
            let [old, new] = [old, new].map(|of| segments(of));
            !old.is_empty() && !new.is_empty() && (old.ends_with(&new) || new.ends_with(&old))
        })
}

/// `text` as its names, with the paths to them, and what's between.
fn pathed(text: &str) -> Vec<&str> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut left = text;
    while let Some(first) = left.chars().next() {
        let mut end = first.len_utf8();
        if part(first) {
            loop {
                end += left[end..].find(|c| !part(c)).unwrap_or(left.len() - end);
                let after = &left[end..];
                let between = ["::", "."].into_iter().find(|by| after.starts_with(by));
                match between {
                    Some(by) if after[by.len()..].starts_with(part) => end += by.len(),
                    _ => break,
                }
            }
        }
        if !first.is_whitespace() {
            out.push(&left[..end]);
        }
        left = &left[end..];
    }
    out
}

/// The part of `text` from `name` on, which what declares it and what
/// implements it have in common.
pub(super) fn from_name<'a>(text: &'a str, name: &str) -> &'a str {
    word(text, name).map_or(text, |at| &text[at..])
}
