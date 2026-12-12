//! The text of a declaration before and after a change to it, short enough
//! to list.

use gix::bstr::ByteSlice;

use super::Half;
use crate::highlight::{Body, Shape, holds_value};

/// How long a declaration's text is at most, in characters.
const LONGEST: usize = 200;

/// How much of it there is before its first difference, when that's past
/// [`LONGEST`].
const BEFORE: usize = 40;

/// An item's declaration, changed or removed: all that's before a body, or
/// for what holds a value before that, its attributes left out. Each text
/// is on one line, its whitespace collapsed, and cut to 200 characters,
/// around the first difference where it comes later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// Its item, by its index in [`super::Outline::items`].
    pub item: usize,
    /// What it was. With its attributes when only those changed.
    pub old: Box<str>,
    /// What it is, unless it's removed.
    pub new: Option<Box<str>>,
    /// The code that uses it needs no change: only its attributes changed,
    /// or who may use it, to let more.
    pub slight: bool,
}

/// A declaration with all of its text, before and after.
pub(crate) type Uncut = (Declaration, [Whole; 2]);

/// All of a declaration's text, uncut.
#[derive(Debug, Clone, Default)]
pub(crate) struct Whole {
    pub(crate) text: String,
    /// What's written above it, such as its attributes, and then the text.
    pub(crate) with_above: String,
}

impl Whole {
    fn of(of: (&Half, &Shape)) -> Self {
        Self {
            text: one_line(declared(of, false)),
            with_above: one_line(declared(of, true)),
        }
    }
}

impl Declaration {
    /// Of item `item`, whose definition is `old` and, unless it's removed,
    /// `new`, with all of both texts.
    pub(super) fn new(item: usize, old: (&Half, &Shape), new: Option<(&Half, &Shape)>) -> Uncut {
        let old = Whole::of(old);
        let Some(new) = new.map(Whole::of) else {
            let gone = Self {
                item,
                old: clip(&old.text, 0),
                new: None,
                slight: false,
            };
            return (gone, [old, Whole::default()]);
        };
        let (mut was, mut is) = (&old.text, &new.text);
        let slight = if was == is {
            (was, is) = (&old.with_above, &new.with_above);
            true
        } else {
            let (before, after) = (visibility(was), visibility(is));
            before.1 == after.1 && before.0 <= after.0
        };
        let differs = (was.chars().zip(is.chars()))
            .take_while(|(a, b)| a == b)
            .count();
        let changed = Self {
            item,
            old: clip(was, differs),
            new: Some(clip(is, differs)),
            slight,
        };
        (changed, [old, new])
    }
}

/// The text of the declaration of `s` in `half`, with the attributes above
/// it or without.
fn declared<'a>((half, s): (&Half<'a>, &Shape), attributes: bool) -> &'a [u8] {
    let text = half.text.bytes();
    let start = if attributes { s.leading } else { s.bytes.start };
    let end = match &s.body {
        Body::At(body) => body.start,
        Body::None => s.bytes.end,
        Body::Unmarked => {
            let text = &text[s.bytes.clone()];
            let end = if holds_value(s.kind) {
                value(text)
            } else {
                text.find_byte(b'\n')
            };
            s.bytes.start + end.unwrap_or(text.len())
        }
    };
    let mut text = &text[start..end.max(start)];
    // Those some grammars have in the definition, such as Python's.
    while !attributes
        && text.starts_with(b"@")
        && let Some(line) = text.find_byte(b'\n')
    {
        text = text[line..].trim_start();
    }
    text
}

/// Where the value in declaration `text` starts: at its first `=` that's
/// no other operator's, and not an attribute's argument's.
fn value(text: &[u8]) -> Option<usize> {
    let part = |b: Option<&u8>| b.is_some_and(|b| b"=<>!:".contains(b));
    let mut depth = 0_usize;
    for (at, b) in text.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'=' if depth == 0
                && !part(text.get(at + 1))
                && !part(at.checked_sub(1).map(|before| &text[before])) =>
            {
                return Some(at);
            }
            _ => {}
        }
    }
    memchr::memmem::find(text, b":=")
}

/// `text` without its lines of comments, on one line as code on one line is
/// written.
fn one_line(text: &[u8]) -> String {
    let comment = |line: &&[u8]| {
        let line = line.trim_start();
        [&b"//"[..], b"/*", b"* ", b"*/"]
            .iter()
            .any(|opens| line.starts_with(opens))
    };
    let mut out = String::with_capacity(text.len());
    for line in text.lines().filter(|line| !comment(line)) {
        for word in line.to_str_lossy().split_whitespace() {
            let opened = out.is_empty() || out.ends_with(['(', '[']);
            if word.starts_with([')', ']']) {
                // The comma a list over lines ends with.
                out.truncate(out.trim_end_matches(',').len());
            } else if !opened {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    let ends = [' ', '{', ':', '=', ';', ','];
    out.truncate(out.trim_end_matches(ends).len());
    out
}

/// Who may use what declaration `text` declares, more the greater, and the
/// rest of the text.
fn visibility(text: &str) -> (u8, &str) {
    let word = text.split([' ', '(']).next().unwrap_or_default();
    let end = match (word, text.find(')')) {
        ("pub", Some(close)) if text[word.len()..].starts_with('(') => close + 1,
        _ => word.len(),
    };
    let who = match &text[..end] {
        "private" | "fileprivate" | "pub(self)" => 0,
        "protected" | "internal" => 2,
        "pub(crate)" => 3,
        "pub" | "public" | "export" | "open" => 4,
        _ if word == "pub" => 2,
        _ => return (1, text),
    };
    (who, text[end..].trim_start())
}

/// `text` cut to [`LONGEST`], around character `at` when that's past it.
fn clip(text: &str, at: usize) -> Box<str> {
    let count = text.chars().count();
    if count <= LONGEST {
        return text.into();
    }
    let start = if at + BEFORE < LONGEST {
        0
    } else {
        (at - BEFORE).min(count - LONGEST)
    };
    let cut: String = text.chars().skip(start).take(LONGEST).collect();
    let (before, after) = (
        if start > 0 { "…" } else { "" },
        if start + LONGEST < count { "…" } else { "" },
    );
    format!("{before}{cut}{after}").into()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{GRAMMARS, diff};
    use super::super::{Group, Outline};
    use super::*;

    /// The declarations of `path` that change or go, as their item's name,
    /// their texts and whether the change is slight.
    fn declarations(path: &str, old: &str, new: &str) -> Vec<(String, String, String, bool)> {
        let (outline, found) =
            Outline::with_declarations(&diff(path, old, new), &GRAMMARS).expect("compiles");
        assert_eq!(
            Ok(&outline),
            Outline::of(&diff(path, old, new), &GRAMMARS).as_ref()
        );
        (found.into_iter())
            .map(|(d, _)| {
                let name = outline.items[d.item].id.name.to_string();
                let new = d.new.map_or_else(|| "gone".to_owned(), Into::into);
                (name, d.old.into(), new, d.slight)
            })
            .collect()
    }

    fn one(path: &str, old: &str, new: &str) -> (String, String, bool) {
        let mut found = declarations(path, old, new);
        let (_, old, new, slight) = found.pop().expect("one");
        assert!(found.is_empty(), "{found:?}");
        (old, new, slight)
    }

    #[test]
    fn a_declaration_is_a_line_without_its_body() {
        let old = "impl A {\n    /// Asks.\n    pub fn ask(&mut self, id: u64) -> bool {\n        x()\n    }\n}\n";
        let new = "impl A {\n    /// Asks.\n    pub fn ask(\n        &mut self,\n        id: u64,\n        cwd: Cwd,\n    ) -> bool {\n        x()\n    }\n}\n";
        let (old, new, slight) = one("a.rs", old, new);
        assert_eq!(old, "pub fn ask(&mut self, id: u64) -> bool");
        assert_eq!(new, "pub fn ask(&mut self, id: u64, cwd: Cwd) -> bool");
        assert!(!slight);
    }

    #[test]
    fn each_language_writes_its_own() {
        for (path, old, new, want) in [
            (
                "a.py",
                "def f(a):\n    pass\n",
                "def f(a, b):\n    pass\n",
                "def f(a)",
            ),
            (
                "a.go",
                "package a\n\nfunc (s *S) F(a int) error {\n}\n",
                "package a\n\nfunc (s *S) F() error {\n}\n",
                "func (s *S) F(a int) error",
            ),
            (
                "a.ts",
                "export function f(a: number): void {\n}\n",
                "export function f(a: string): void {\n}\n",
                "export function f(a: number): void",
            ),
            (
                "a.c",
                "static int f(int a)\n{\n}\n",
                "static int f(long a)\n{\n}\n",
                "static int f(int a)",
            ),
            (
                "a.rs",
                "const A: u8 = 1;\n",
                "const A: u16 = 1;\n",
                "const A: u8",
            ),
            (
                "a.rs",
                "struct A {\n    b: u8,\n}\n",
                "struct A {\n    b: u16,\n}\n",
                "b: u8",
            ),
        ] {
            assert_eq!(one(path, old, new).0, want, "{path}");
        }
    }

    #[test]
    fn what_is_removed_has_no_new_text() {
        let found = declarations("a.rs", "fn a(x: u8) {}\n\nfn b() {}\n", "fn b() {}\n");
        assert_eq!(
            found,
            [(
                "a".to_owned(),
                "fn a(x: u8)".to_owned(),
                "gone".to_owned(),
                false
            )]
        );
    }

    /// Nothing that uses it has to change.
    #[test]
    fn only_attributes_or_a_wider_visibility_is_slight() {
        for (old, new, slight) in [
            ("pub(super) fn a() {}\n", "pub(crate) fn a() {}\n", true),
            ("fn a() {}\n", "pub fn a() {}\n", true),
            ("pub fn a() {}\n", "pub(crate) fn a() {}\n", false),
            ("fn a() {}\n", "pub fn a(x: u8) {}\n", false),
            ("#[inline]\nfn a() {}\n", "#[cold]\nfn a() {}\n", true),
        ] {
            assert_eq!(one("a.rs", old, new).2, slight, "{new}");
        }
        let (old, new, _) = one("a.rs", "#[inline]\nfn a() {}\n", "#[cold]\nfn a() {}\n");
        assert_eq!([old, new], ["#[inline] fn a()", "#[cold] fn a()"]);
    }

    /// What differs shows, however far in it is.
    #[test]
    fn a_long_declaration_is_cut_around_its_difference() {
        let long = |last: &str| {
            let names: Vec<String> = (0..60).map(|i| format!("name{i}: u8")).collect();
            format!("fn a({}, {last}) {{}}\n", names.join(", "))
        };
        let (old, new, _) = one("a.rs", &long("x: u16"), &long("x: u32"));
        assert!(old.starts_with('…') && old.ends_with("x: u16)"), "{old}");
        assert!(new.ends_with("x: u32)"), "{new}");
        assert!(old.chars().count() <= LONGEST + 2);
    }

    #[test]
    fn a_test_has_no_declarations() {
        assert_eq!(
            declarations("tests/a.rs", "fn a() {}\n", "fn a(x: u8) {}\n"),
            []
        );
        let inline = |args| format!("#[cfg(test)]\nmod tests {{\n    fn a({args}) {{}}\n}}\n");
        assert_eq!(declarations("a.rs", &inline(""), &inline("x: u8")), []);
        assert_eq!(Group::of("tests/a.rs".into(), &GRAMMARS), Group::Tests);
    }
}
