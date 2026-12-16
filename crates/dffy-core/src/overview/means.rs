//! What a changed declaration means for the code that uses it, as far as
//! its text before and after plainly says. Where it doesn't, as for a
//! parameter that may only be called something else now, there's nothing.

use gix::bstr::ByteSlice;
use rustc_hash::FxHashMap;

use crate::diff::LineKind;
use crate::git::FileDiff;
use crate::highlight::{DefinitionKind, is_function};
use crate::outline::{Id, Item, Mark, Outline, Uncut};
use crate::view::Side;

/// What a change to a declaration means for the code that uses it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Means {
    /// Callers pass it this too.
    Takes {
        /// What it calls it.
        name: Box<str>,
        /// It has a default, so they needn't.
        optional: bool,
    },
    /// Callers don't pass it this any more.
    Drops(Box<str>),
    /// Callers pass it the same in another order.
    Reordered,
    /// It gives something else: types as they're written, `None` for
    /// nothing.
    Returns {
        /// What it gave.
        old: Option<Box<str>>,
        /// What it gives.
        new: Option<Box<str>>,
    },
    /// Callers wait for it, or don't any more.
    Async(bool),
    /// It says when it fails, or doesn't any more.
    Fallible(bool),
    /// It may give nothing, or always gives something.
    Optional(bool),
    /// More code may use it, or less.
    Wider(bool),
    /// The type has this field or variant too.
    Gains(Box<str>),
    /// The type doesn't have this field or variant any more.
    Loses(Box<str>),
    /// It has another value, as both are written.
    Value {
        /// What it was.
        old: Box<str>,
        /// What it is.
        new: Box<str>,
    },
}

/// How long a value or a type is at most to be said, in bytes.
const LONGEST: usize = 60;

/// What the change of `diff`, whose outline is `outline` and which changes
/// these `declarations`, means for the code that uses them: by item, of a
/// file in `language`.
pub(super) fn of(
    diff: &FileDiff,
    outline: &Outline,
    declarations: &[Uncut],
    language: &str,
) -> FxHashMap<Id, Box<[Means]>> {
    let mut out: FxHashMap<Id, Vec<Means>> = FxHashMap::default();
    for (declaration, _) in declarations {
        let id = &outline.items[declaration.item].id;
        if let Some(new) = &declaration.new {
            let means = declared(id, [&declaration.old, new], language);
            out.entry(id.clone()).or_default().extend(means);
        }
    }
    let members = || {
        outline.items.iter().filter_map(|item| {
            let member = matches!(
                item.id.kind,
                DefinitionKind::Field | DefinitionKind::Enumerator
            );
            let parent = &outline.items[item.parent.filter(|_| member)?];
            let means = match item.mark? {
                Mark::New => Means::Gains(item.id.name.clone()),
                Mark::Removed => Means::Loses(item.id.name.clone()),
                _ => return None,
            };
            (!matches!(parent.mark, Some(Mark::New | Mark::Removed)))
                .then_some((item, &parent.id, means))
        })
    };
    for (_, parent, means) in members() {
        out.entry(parent.clone()).or_default().push(means);
    }
    // What a field's change means is all that its type's does.
    for (item, parent, _) in members() {
        let means = out.get(parent).cloned().unwrap_or_default();
        out.insert(item.id.clone(), means);
    }
    for item in &outline.items {
        if let Some(value) = value(diff, item) {
            out.entry(item.id.clone()).or_default().push(value);
        }
    }
    out.retain(|_, means| !means.is_empty());
    (out.into_iter())
        .map(|(id, means)| (id, means.into()))
        .collect()
}

/// What `item` holding another value means, where that's all there is to it
/// and each is on one line.
fn value(diff: &FileDiff, item: &Item) -> Option<Means> {
    let holds = matches!(
        item.id.kind,
        DefinitionKind::Constant | DefinitionKind::Static | DefinitionKind::Variable
    );
    let lines = &item.place.lines;
    if !holds
        || item.mark != Some(Mark::Changed)
        || item.place.side != Side::New
        || lines.len() != 1
    {
        return None;
    }
    let parts = |line: &[u8]| {
        let line = line.to_str().ok()?.trim().trim_end_matches([';', ',']);
        let at = line.find(" = ")?;
        Some((line[..at].to_owned(), line[at + 3..].trim().to_owned()))
    };
    let hunk = diff.hunks.iter().find(|hunk| {
        let mut lines = hunk.lines.iter();
        lines.any(|line| line.kind == LineKind::Added && line.new == item.place.lines.start)
    })?;
    let (what, new) = parts(diff.new.line(lines.start))?;
    let removed = hunk.lines.iter().filter(|l| l.kind == LineKind::Removed);
    let mut was = removed
        .filter_map(|line| parts(diff.old.line(line.old)))
        .filter(|(of, _)| *of == what);
    let (_, old) = was.next()?;
    let one = was.next().is_none() && old != new && old.len().max(new.len()) <= LONGEST;
    // What goes on past the line isn't all there.
    let whole = [&old, &new].iter().all(|value| balanced(value));
    (one && whole).then(|| Means::Value {
        old: old.into(),
        new: new.into(),
    })
}

/// Whether every bracket and quote in `text` is closed.
fn balanced(text: &str) -> bool {
    let count = |c: char| text.matches(c).count();
    [('(', ')'), ('[', ']'), ('{', '}')]
        .iter()
        .all(|&(open, close)| count(open) == count(close))
        && count('"').is_multiple_of(2)
}

/// What the declaration of `id` in `language` being the second of these and
/// not the first means.
fn declared(id: &Id, texts: [&str; 2], language: &str) -> Vec<Means> {
    // What's cut doesn't say all of it.
    if texts.iter().any(|text| text.contains('…')) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let [Some(old), Some(new)] = texts.map(|text| visibility(id, text, language))
        && old != new
    {
        out.push(Means::Wider(old < new));
    }
    if !is_function(id.kind) {
        return out;
    }
    let [Some(old), Some(new)] = texts.map(|text| Signature::of(text, &id.name)) else {
        return out;
    };
    if let [Some(old), Some(new)] = [&old, &new].map(|of| of.params(language)) {
        out.extend(passed(&old, &new));
    }
    let both = [&old, &new];
    let now = |[old, new]: [bool; 2]| (old != new).then_some(new);
    out.extend(now(both.map(|of| of.is_async(language))).map(Means::Async));
    let fallible = now(both.map(|of| of.is_fallible(language)));
    let optional = now(both.map(|of| of.is_optional(language)));
    out.extend(fallible.map(Means::Fallible));
    out.extend(optional.map(Means::Optional));
    if fallible.is_none()
        && optional.is_none()
        && let [Some(old), Some(new)] = [&old, &new].map(|of| of.returns(language))
        && old != new
        && old.len().max(new.len()) <= LONGEST
    {
        let said = |text: &str| (!text.is_empty()).then(|| text.into());
        out.push(Means::Returns {
            old: said(old),
            new: said(new),
        });
    }
    out
}

/// What callers pass otherwise, `old` before and `new` now.
fn passed(old: &[Param], new: &[Param]) -> Vec<Means> {
    let has = |all: &[Param], name: &str| all.iter().any(|param| param.name == name);
    let is_own = |param: &&Param| param.name == "self";
    // A function that became a method is called another way altogether.
    if old.iter().any(|p| is_own(&p)) != new.iter().any(|p| is_own(&p)) {
        return Vec::new();
    }
    let added: Vec<&Param> = new.iter().filter(|p| !has(old, &p.name)).collect();
    let removed: Vec<&Param> = old.iter().filter(|p| !has(new, &p.name)).collect();
    if !added.is_empty() && !removed.is_empty() {
        // One may be what the other was called.
        let renamed = added.iter().any(|a| {
            removed
                .iter()
                .any(|b| a.of.is_empty() || b.of.is_empty() || a.of == b.of)
        });
        if renamed {
            return Vec::new();
        }
    }
    let mut out: Vec<Means> = (added.iter())
        .map(|param| Means::Takes {
            name: param.name.as_str().into(),
            optional: param.optional,
        })
        .collect();
    out.extend((removed.iter()).map(|param| Means::Drops(param.name.as_str().into())));
    let order = |all: &[Param], other: &[Param]| -> Vec<String> {
        let kept = all.iter().filter(|p| has(other, &p.name));
        kept.map(|p| p.name.clone()).collect()
    };
    if order(old, new) != order(new, old) {
        out.push(Means::Reordered);
    }
    out
}

/// Who may use what `text` declares in `language`, more the greater; `None`
/// when that can't be told.
pub(super) fn visibility(id: &Id, text: &str, language: &str) -> Option<u8> {
    let name = word(text, &id.name)?;
    let before: Vec<&str> = text[..name].split_whitespace().collect();
    let has = |word: &str| before.contains(&word);
    let least = |words: &[(&str, u8)], other: u8| {
        let found = words.iter().find(|(word, _)| has(word));
        Some(found.map_or(other, |(_, who)| *who))
    };
    match language {
        // Past its attributes.
        "rust" => match before.iter().rfind(|word| word.starts_with("pub")) {
            Some(&"pub") => Some(3),
            Some(&"pub(crate)") => Some(2),
            Some(&"pub(self)") => Some(0),
            Some(word) if word.starts_with("pub(") => Some(1),
            _ => Some(0),
        },
        "c" => least(&[("static", 0)], 1),
        "java" => least(&[("private", 0), ("protected", 2), ("public", 3)], 1),
        "swift" => {
            let words = [
                ("private", 0),
                ("fileprivate", 1),
                ("public", 3),
                ("open", 4),
            ];
            least(&words, 2)
        }
        "csharp" => least(
            &[
                ("private", 0),
                ("protected", 1),
                ("internal", 2),
                ("public", 3),
            ],
            0,
        ),
        "php" => least(&[("private", 0), ("protected", 1)], 2),
        "javascript" | "typescript" | "tsx" => match id.container {
            Some(_) => least(&[("private", 0), ("protected", 1)], 2),
            None => least(&[("export", 1)], 0),
        },
        "zig" => least(&[("pub", 1)], 0),
        _ => None,
    }
}

/// Where `name` starts in `text` as a word of its own.
pub(super) fn word(text: &str, name: &str) -> Option<usize> {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut found = text.match_indices(name).map(|(at, _)| at);
    found.find(|&at| {
        let (before, after) = (&text[..at], &text[at + name.len()..]);
        !part(before.chars().next_back()) && !part(after.chars().next())
    })
}

/// A function's declaration, in its pieces.
pub(super) struct Signature<'a> {
    /// All that's before its name.
    pub(super) before: &'a str,
    /// What it's generic over, as it's written.
    pub(super) over: &'a str,
    /// What it takes, each as it's written.
    pub(super) takes: Vec<&'a str>,
    /// All that's after that.
    pub(super) after: &'a str,
}

/// Something a function takes.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Param {
    pub(super) name: String,
    /// Its type, empty when it isn't said.
    pub(super) of: String,
    pub(super) optional: bool,
}

impl<'a> Signature<'a> {
    /// Of the function `name`, declared by `text`.
    pub(super) fn of(text: &'a str, name: &str) -> Option<Self> {
        let at = word(text, name)?;
        let after = &text[at + name.len()..];
        // What it's generic over.
        let skip = match after.chars().next()? {
            open @ ('<' | '[') => closing(after, open)? + 1,
            _ => 0,
        };
        let (over, after) = (&after[..skip], after[skip..].trim_start());
        let close = after.starts_with('(').then(|| closing(after, '('))??;
        Some(Self {
            before: text[..at].trim(),
            over,
            takes: split(&after[1..close], ','),
            after: after[close + 1..].trim(),
        })
    }

    /// What callers pass it in `language`; `None` when that can't be told.
    fn params(&self, language: &str) -> Option<Vec<Param>> {
        Some(self.each(language)?.into_iter().flatten().collect())
    }

    /// Each of what it takes in `language`, `None` for what stands for no
    /// parameter; `None` when one can't be told.
    pub(super) fn each(&self, language: &str) -> Option<Vec<Option<Param>>> {
        if language == "go" {
            return Some(go_params(&self.takes)?.into_iter().map(Some).collect());
        }
        let stands_for_none = |takes: &str| match language {
            "python" => matches!(takes, "*" | "/"),
            "c" | "cpp" => takes == "void",
            _ => false,
        };
        (self.takes.iter())
            .map(|takes| {
                if stands_for_none(takes) {
                    return Some(None);
                }
                Param::of(takes, language).map(Some)
            })
            .collect()
    }

    /// The words before its name.
    fn says(&self, word: &str) -> bool {
        self.before.split_whitespace().any(|of| of == word)
    }

    /// The words after what it takes, before what it gives.
    fn then(&self, word: &str) -> bool {
        let after = self.after.split("->").next().unwrap_or_default();
        after.split_whitespace().any(|of| of == word)
    }

    fn is_async(&self, language: &str) -> bool {
        match language {
            "swift" => self.then("async"),
            _ => self.says("async"),
        }
    }

    fn is_fallible(&self, language: &str) -> bool {
        let gives = self.gives(language);
        match language {
            "rust" => is_generic(gives, "Result"),
            "go" => {
                let all = gives.trim_matches(['(', ')']);
                let last = all.rsplit(',').next().unwrap_or_default();
                last.split_whitespace().next_back() == Some("error")
            }
            "java" | "swift" => self.then("throws"),
            "zig" => gives.contains('!'),
            _ => false,
        }
    }

    fn is_optional(&self, language: &str) -> bool {
        let gives = self.gives(language);
        let any = |words: &[&str]| split(gives, '|').iter().any(|of| words.contains(of));
        match language {
            "rust" => is_generic(gives, "Option"),
            "java" => is_generic(gives, "Optional"),
            "cpp" => is_generic(gives, "optional"),
            "typescript" | "tsx" => any(&["null", "undefined"]),
            "python" => any(&["None"]) && gives != "None" || is_generic(gives, "Optional"),
            "swift" | "csharp" => gives.ends_with('?'),
            "zig" => gives.starts_with('?'),
            "php" => gives.starts_with('?') || any(&["null"]),
            _ => false,
        }
    }

    /// What it gives, as it's written; empty for nothing, or when it isn't
    /// said.
    pub(super) fn gives(&self, language: &str) -> &str {
        match language {
            "rust" | "python" | "swift" => {
                let gives = self.after.split_once("->").map_or("", |(_, gives)| gives);
                // Rust's conditions, over what it's generic over.
                gives.split(" where ").next().unwrap_or_default().trim()
            }
            "typescript" | "tsx" | "php" => self.after.strip_prefix(':').unwrap_or_default().trim(),
            "go" | "zig" => self.after,
            "c" | "cpp" | "java" | "csharp" => {
                const NOT_IT: [&str; 18] = [
                    "public",
                    "private",
                    "protected",
                    "internal",
                    "static",
                    "final",
                    "abstract",
                    "virtual",
                    "override",
                    "sealed",
                    "inline",
                    "extern",
                    "async",
                    "synchronized",
                    "default",
                    "constexpr",
                    "explicit",
                    "partial",
                ];
                let mut gives = self.before;
                while let Some((word, rest)) = gives.split_once(' ')
                    && NOT_IT.contains(&word)
                {
                    gives = rest.trim_start();
                }
                if NOT_IT.contains(&gives) { "" } else { gives }
            }
            _ => "",
        }
    }

    /// [`Signature::gives`], `None` when it isn't known to be all it says.
    fn returns(&self, language: &str) -> Option<&str> {
        let gives = self.gives(language);
        let says_nothing = matches!(language, "rust" | "go" | "swift" | "zig");
        (says_nothing || !gives.is_empty()).then_some(gives)
    }
}

/// Whether `text` is the type `name`, of anything, in any module.
fn is_generic(text: &str, name: &str) -> bool {
    let base = text.split(['<', '[']).next().unwrap_or_default().trim();
    base.rsplit([':', '.']).next() == Some(name)
}

/// What Go's `takes` are called, which may share a type: `a, b int`.
fn go_params(takes: &[&str]) -> Option<Vec<Param>> {
    let words = |text: &str| text.split_whitespace().count();
    // Types alone have no names.
    if !takes.is_empty() && takes.iter().all(|text| words(text) < 2) {
        return None;
    }
    let mut of = "";
    let mut out: Vec<Param> = Vec::new();
    for text in takes.iter().rev() {
        let (name, its) = text.split_once(' ').unwrap_or((text, of));
        of = its;
        out.push(Param {
            name: name.to_owned(),
            of: of.to_owned(),
            optional: of.starts_with("..."),
        });
    }
    out.reverse();
    Some(out)
}

impl Param {
    /// The one that `text` is in `language`; `None` when that can't be
    /// told.
    fn of(text: &str, language: &str) -> Option<Self> {
        let (text, default) = match split(text, '=')[..] {
            [text] => (text, false),
            [text, ..] => (text.trim_end_matches(':'), true),
            [] => return None,
        };
        let (name, of) = match split_once(text, ':') {
            Some((name, of)) => (name.trim(), of.trim()),
            None => (text, ""),
        };
        // As many as there are, or none.
        let many = match language {
            "python" => text.starts_with('*'),
            "typescript" | "tsx" | "javascript" => text.starts_with("..."),
            "java" | "php" => text.contains("..."),
            _ => false,
        };
        let mut optional = default || many;
        let (name, of) = match language {
            "rust" => {
                let own = text.trim_start_matches('&').split(':').next()?;
                if own.split_whitespace().next_back() == Some("self") {
                    ("self", "")
                } else {
                    (name.strip_prefix("mut ").unwrap_or(name), of)
                }
            }
            "zig" => (name.split_whitespace().next_back()?, of),
            "typescript" | "tsx" | "javascript" => {
                let name = name.trim_start_matches("...");
                optional |= name.ends_with('?');
                let name = name.trim_end_matches('?');
                let name = name.split_whitespace().next_back()?;
                // What's taken apart has no name of its own.
                (
                    if text.starts_with(['{', '[']) {
                        "{}"
                    } else {
                        name
                    },
                    of,
                )
            }
            "python" => match name.trim_start_matches('*') {
                "self" | "cls" => ("self", ""),
                name => (name, of),
            },
            "swift" => {
                let mut words = name.split_whitespace();
                match (words.next()?, words.next()) {
                    ("_", Some(name)) => (name, of),
                    (label, _) => (label, of),
                }
            }
            "c" | "cpp" | "java" | "csharp" | "php" => {
                let text = text.split('[').next().unwrap_or(text).trim_end();
                let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                let of = text.trim_end_matches(part);
                let name = &text[of.len()..];
                // A type alone, or a pointer to a function.
                if name.is_empty() || (of.trim().is_empty() && language != "php") {
                    return None;
                }
                (name, of.trim())
            }
            "ruby" | "lua" => (name.trim_start_matches(['*', '&']), ""),
            _ => return None,
        };
        Some(Self {
            name: name.to_owned(),
            of: of.to_owned(),
            optional,
        })
    }
}

/// Which bracket `open` is, and the one that closes it.
fn closed_by(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '<' => Some('>'),
        _ => None,
    }
}

/// Where the bracket `open` that `text` starts with is closed.
pub(super) fn closing(text: &str, open: char) -> Option<usize> {
    debug_assert!(text.starts_with(open));
    let mut end = None;
    outside(text, |at, c, depth| {
        if depth == 0 && Some(c) == closed_by(open) && end.is_none() {
            end = Some(at);
        }
    });
    end
}

/// The pieces of `text` between its `by`s that are in no brackets, trimmed,
/// but for a last one that's empty.
pub(super) fn split(text: &str, by: char) -> Vec<&str> {
    let mut ends = Vec::new();
    outside(text, |at, c, depth| {
        let next = text[at + c.len_utf8()..].chars().next();
        let before = text[..at].chars().next_back();
        // Another operator that has it.
        let other =
            by == '=' && (next == Some('=') || matches!(before, Some('=' | '!' | '<' | '>')));
        if depth == 0 && c == by && !other {
            ends.push(at);
        }
    });
    let mut out = Vec::with_capacity(ends.len() + 1);
    let mut start = 0;
    for end in ends {
        out.push(text[start..end].trim());
        start = end + by.len_utf8();
    }
    let last = text[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

/// `text` before and after its first `by` that's in no brackets and no
/// part of a `::`.
fn split_once(text: &str, by: char) -> Option<(&str, &str)> {
    let mut found = None;
    outside(text, |at, c, depth| {
        let path = text[at + c.len_utf8()..].starts_with(by) || text[..at].ends_with(by);
        if depth == 0 && c == by && !path && found.is_none() {
            found = Some(at);
        }
    });
    found.map(|at| (&text[..at], &text[at + by.len_utf8()..]))
}

/// Gives `each` every character of `text` that's in no quotes, with where it
/// is and how many brackets it's in. A bracket that opens is in one less
/// than what's in it, and so is the one that closes it.
fn outside(text: &str, mut each: impl FnMut(usize, char, usize)) {
    let mut open: Vec<char> = Vec::new();
    let mut quote = None;
    let mut last = ' ';
    for (at, c) in text.char_indices() {
        match quote {
            Some(end) => {
                if c == end && last != '\\' {
                    quote = None;
                }
            }
            None if c == '"' || c == '`' => quote = Some(c),
            None => {
                // `<` may compare, and `>` may be an arrow's.
                let opens = c != '<' || last.is_alphanumeric() || at == 0;
                let closes = open.last().copied().and_then(closed_by) == Some(c)
                    && !(c == '>' && matches!(last, '-' | '='));
                if closes {
                    open.pop();
                }
                each(at, c, open.len());
                if !closes && opens && closed_by(c).is_some() {
                    open.push(c);
                }
            }
        }
        last = c;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::super::{Reading, weigh};
    use super::*;
    use crate::diff::{Options, Text, hunks};
    use crate::git::{FileChange, Status};
    use crate::highlight::Registry;
    use crate::outline::Whole;

    static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

    fn diff(path: &str, old: &str, new: &str) -> FileDiff {
        let [old, new] = [old, new].map(|text| Text::new(text.as_bytes().to_vec()));
        FileDiff {
            change: FileChange {
                path: path.into(),
                status: Status::Modified,
                old: None,
                new: None,
                staging: None,
            },
            hunks: hunks(&old, &new, &Options::default()),
            old,
            new,
            binary: false,
            too_large: false,
            note: None,
        }
    }

    /// What the change of a file means, by the names of what it's to, in
    /// order.
    fn means(path: &str, old: &str, new: &str) -> Vec<(String, Vec<Means>)> {
        let (_, reading) = Reading::of(&diff(path, old, new), &GRAMMARS).expect("compiles");
        let mut out: Vec<(String, Vec<Means>)> = (reading.means.into_iter())
            .map(|(id, means)| (id.name.to_string(), means.into()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// What one function's change from `old` to `new` means.
    fn one(path: &str, old: &str, new: &str) -> Vec<Means> {
        let mut found = means(path, old, new);
        assert!(found.len() <= 1, "{path}: {found:?}");
        found.pop().map(|(_, means)| means).unwrap_or_default()
    }

    fn takes(name: &str) -> Means {
        Means::Takes {
            name: name.into(),
            optional: false,
        }
    }

    fn may_take(name: &str) -> Means {
        Means::Takes {
            name: name.into(),
            optional: true,
        }
    }

    fn returns(old: &str, new: &str) -> Means {
        let said = |text: &str| (!text.is_empty()).then(|| text.into());
        Means::Returns {
            old: said(old),
            new: said(new),
        }
    }

    #[test]
    fn callers_pass_something_else() {
        let drops = |name: &str| Means::Drops(name.into());
        for (path, old, new, want) in [
            (
                "a.rs",
                "fn f(a: u8) {}",
                "fn f(a: u8, keys: &[u8]) {}",
                vec![takes("keys")],
            ),
            (
                "a.rs",
                "fn f(a: u8, b: u8) {}",
                "fn f(b: u8) {}",
                vec![drops("a")],
            ),
            (
                "a.rs",
                "fn f<T: Into<u8>>(a: Vec<(u8, T)>, mut b: u8) {}",
                "fn f<T: Into<u8>>(mut b: u8, a: Vec<(u8, T)>) {}",
                vec![Means::Reordered],
            ),
            (
                "a.rs",
                "fn f(on: bool, at: u8) {}",
                "fn f(to: To, at: u8) {}",
                vec![takes("to"), drops("on")],
            ),
            (
                "a.rs",
                "impl A {\n    fn f(&mut self, a: u8) {}\n}",
                "impl A {\n    fn f(&self, a: u8, b: u8) {}\n}",
                vec![takes("b")],
            ),
            (
                "a.py",
                "def f(a, *, b: int = 1):\n    pass",
                "def f(a, *, b: int = 1, c=(1, 2), d):\n    pass",
                vec![may_take("c"), takes("d")],
            ),
            (
                "a.ts",
                "function f(a: number) {}",
                "function f(a: number, b?: Map<string, number>, c = 1) {}",
                vec![may_take("b"), may_take("c")],
            ),
            (
                "a.ts",
                "function f({ a }: X) {}",
                "function f({ a, b }: X, c: Y) {}",
                vec![takes("c")],
            ),
            (
                "a.go",
                "package a\n\nfunc (s *S) F(a, b int) {}",
                "package a\n\nfunc (s *S) F(ctx context.Context, a, b int) {}",
                vec![takes("ctx")],
            ),
            (
                "a.c",
                "int f(void)\n{\n}",
                "int f(char *argv[], int n)\n{\n}",
                vec![takes("argv"), takes("n")],
            ),
            (
                "A.java",
                "class A {\n    int f(int a) { return 1; }\n}",
                "class A {\n    int f(int a, List<String> b) { return 1; }\n}",
                vec![takes("b")],
            ),
            (
                "a.swift",
                "func f(a: Int) {}",
                "func f(a: Int, with b: Int) {}",
                vec![takes("with")],
            ),
            (
                "a.php",
                "<?php\nfunction f(int $a) {}",
                "<?php\nfunction f(int $a, $b) {}",
                vec![takes("$b")],
            ),
            (
                "a.zig",
                "fn f(a: u8) void {}",
                "fn f(a: u8, b: u8) void {}",
                vec![takes("b")],
            ),
        ] {
            let (old, new) = (format!("{old}\n"), format!("{new}\n"));
            assert_eq!(one(path, &old, &new), want, "{path}: {new}");
        }
    }

    #[test]
    fn a_function_gives_something_else() {
        use Means::{Async, Fallible, Optional};
        for (path, old, new, want) in [
            (
                "a.rs",
                "fn f() -> u8 {}",
                "fn f() -> u16 {}",
                vec![returns("u8", "u16")],
            ),
            (
                "a.rs",
                "fn f() {}",
                "fn f() -> bool {}",
                vec![returns("", "bool")],
            ),
            (
                "a.rs",
                "fn f() -> u8 {}",
                "async fn f() -> u8 {}",
                vec![Async(true)],
            ),
            (
                "a.rs",
                "fn f() -> u8 {}",
                "fn f() -> io::Result<u8> {}",
                vec![Fallible(true)],
            ),
            (
                "a.rs",
                "fn f() -> Option<u8> {}",
                "fn f() -> Result<u8, E> {}",
                vec![Fallible(true), Optional(false)],
            ),
            (
                "a.rs",
                "async fn f() -> u8 {}",
                "fn f() -> u16 {}",
                vec![Async(false), returns("u8", "u16")],
            ),
            (
                "a.go",
                "package a\n\nfunc F() int {}",
                "package a\n\nfunc F() (int, error) {}",
                vec![Fallible(true)],
            ),
            (
                "a.ts",
                "function f(): X {}",
                "function f(): X | null {}",
                vec![Optional(true)],
            ),
            (
                "a.py",
                "def f() -> int:\n    pass",
                "async def f() -> int | None:\n    pass",
                vec![Async(true), Optional(true)],
            ),
            (
                "a.c",
                "static int f(int a)\n{\n}",
                "static long f(int a)\n{\n}",
                vec![returns("int", "long")],
            ),
            (
                "a.swift",
                "func f() -> Int {}",
                "func f() async throws -> Int {}",
                vec![Async(true), Fallible(true)],
            ),
            (
                "a.zig",
                "fn f() void {}",
                "fn f() !void {}",
                vec![Fallible(true)],
            ),
        ] {
            let (old, new) = (format!("{old}\n"), format!("{new}\n"));
            assert_eq!(one(path, &old, &new), want, "{path}: {new}");
        }
    }

    #[test]
    fn more_or_less_code_may_use_it() {
        for (path, old, new, wider) in [
            ("a.rs", "pub(super) fn f() {}", "pub(crate) fn f() {}", true),
            ("a.rs", "pub struct A;", "struct A;", false),
            ("a.ts", "function f() {}", "export function f() {}", true),
            (
                "a.c",
                "int f(int a)\n{\n}",
                "static int f(int a)\n{\n}",
                false,
            ),
            ("a.zig", "fn f() void {}", "pub fn f() void {}", true),
        ] {
            let (old, new) = (format!("{old}\n"), format!("{new}\n"));
            assert_eq!(
                one(path, &old, &new),
                [Means::Wider(wider)],
                "{path}: {new}"
            );
        }
    }

    /// Of a type, what it gains and loses; a member says the same.
    #[test]
    fn a_type_gains_and_loses() {
        let all = vec![Means::Loses("a".into()), Means::Gains("c".into())];
        let found = means(
            "a.rs",
            "struct A {\n    a: u8,\n    b: u8,\n}\n",
            "struct A {\n    b: u8,\n    c: u8,\n}\n",
        );
        let named = |name: &str| {
            found
                .iter()
                .find(|(of, _)| of == name)
                .map(|(_, m)| m.clone())
        };
        for name in ["A", "a", "c"] {
            assert_eq!(named(name), Some(all.clone()), "{name}");
        }
        let found = means(
            "a.rs",
            "enum A {\n    B,\n}\n",
            "enum A {\n    B,\n    C(u8),\n}\n",
        );
        assert_eq!(found[0], ("A".to_owned(), vec![Means::Gains("C".into())]));
        assert_eq!(
            means("a.rs", "\n", "struct A {\n    a: u8,\n}\n"),
            [],
            "all new"
        );
    }

    #[test]
    fn a_constant_has_another_value() {
        let value = |old: &str, new: &str| Means::Value {
            old: old.into(),
            new: new.into(),
        };
        for (path, old, new, want) in [
            (
                "a.rs",
                "const A: u8 = 1;",
                "const A: u8 = 2;",
                vec![value("1", "2")],
            ),
            ("a.py", "A = 'x'", "A = 'y'", vec![value("'x'", "'y'")]),
            (
                "a.go",
                "package a\n\nconst A = 1",
                "package a\n\nconst A = 2",
                vec![value("1", "2")],
            ),
            (
                "a.rs",
                "const A: [u8; 1] = [\n    1,\n];",
                "const A: [u8; 1] = [\n    2,\n];",
                vec![],
            ),
            ("a.py", "A = [1,\n  2]", "A = [3,\n  2]", vec![]),
        ] {
            let (old, new) = (format!("{old}\n"), format!("{new}\n"));
            assert_eq!(one(path, &old, &new), want, "{path}: {new}");
        }
    }

    proptest::proptest! {
        /// However a declaration is written, it's read to an end.
        #[test]
        fn any_declaration_is_read(
            old in "(pub |static )?f[<(]?([a-zé$&*:<>()\\[\\]{}\"'`=,.! -]|->){0,30}",
            new in "(pub |static )?f[(]([a-zé$&*:<>()\\[\\]{}\"'`=,.! -]|->){0,30}",
        ) {
            let id = Id {
                container: None,
                kind: DefinitionKind::Function,
                name: "f".into(),
                nth: 0,
            };
            let languages = [
                "rust", "go", "python", "typescript", "tsx", "javascript", "c", "cpp", "java",
                "csharp", "swift", "php", "zig", "ruby", "lua", "bash",
            ];
            let [field, whole] = [
                Id { kind: DefinitionKind::Field, ..id.clone() },
                Id { kind: DefinitionKind::Type, ..id.clone() },
            ];
            let uncut = [&old, &new].map(|text| Whole {
                text: text.clone(),
                with_above: format!("@a{text}"),
            });
            for language in languages {
                for id in [&id, &field, &whole] {
                    weigh::of(id, &uncut[0], Some(&uncut[1]), language);
                    weigh::of(id, &uncut[0], None, language);
                }
                declared(&id, [&old, &new], language);
                proptest::prop_assert_eq!(declared(&id, [&new, &new], language), []);
            }
        }
    }

    /// Where the two don't plainly say it, nothing is.
    #[test]
    fn what_isnt_plain_is_nothing() {
        let long =
            |last: &str| format!("fn f({}, {last}: u8) {{}}", "a_parameter: u8, ".repeat(20));
        let (one_long, other_long) = (long("x"), long("y"));
        for (path, old, new) in [
            // Called something else.
            ("a.rs", "fn f(a: u8) {}", "fn f(b: u8) {}"),
            ("a.py", "def f(a):\n    pass", "def f(b):\n    pass"),
            // Its body.
            ("a.rs", "fn f(a: u8) { 1; }", "fn f(a: u8) { 2; }"),
            // A type alone says no name.
            ("a.h", "int f(int);", "int f(int, char);"),
            ("a.py", "def f():\n    pass", "def f() -> int:\n    pass"),
            ("a.rs", "fn f(a: u8) {}", "fn f(a: u16) {}"),
            ("a.rs", &one_long, &other_long),
            // Removed.
            ("a.rs", "fn f(a: u8) {}", "fn g() {}"),
        ] {
            let (old, new) = (format!("{old}\n"), format!("{new}\n"));
            assert_eq!(means(path, &old, &new), [], "{path}: {new}");
        }
    }
}
