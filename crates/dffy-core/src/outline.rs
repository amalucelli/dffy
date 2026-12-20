//! What a file's changes do to its definitions: which are new, which are
//! gone, and whether a change is to a declaration or to a body alone. A
//! host lists a diff by it, so a reader sees what changed before reading
//! the lines.
//!
//! An [`Outline`] is one file's, made from its diff alone, so a host runs it
//! on its worker threads and drops the diff and its texts after. A
//! definition is the same one on both sides when its container, kind and
//! name are, by its text first where several share them.
//!
//! What the files' changes use of each other's, and what moved between
//! them, is [`Uses`]'.
//!
//! A mark claims only what the syntax trees show. "Body only" is said of a
//! function alone, whose body the grammar marks: a change among a type's
//! members that none of them explains is the type's.

use std::cmp::Reverse;
use std::hash::{Hash, Hasher as _};
use std::ops::Range;
use std::time::{Duration, Instant};

use gix::bstr::{BStr, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::diff::{Hunk, LineKind, Text};
use crate::git::{FileDiff, Status};
use crate::highlight::{
    self, Body, DefinitionKind, Language, Registry, Shape, Shapes, Skipped, TAGS_PARSE_BUDGET,
    TagsError, TextHash, Twin, holds_value, is_function, is_type, shapes, tested,
};
use crate::navigate::{is_keyword, is_test, reexports};
use crate::view::Side;

mod declaration;
pub(crate) mod digest;
mod seen;
mod uses;

pub use declaration::Declaration;
pub(crate) use declaration::{Uncut, Whole};
pub use digest::{changed_lines, digest, item_digests};
pub(crate) use seen::Seen;
pub use uses::{
    Came, Codebase, Copied, MOST_ALIKE, Mentions, Moved, Reach, Reached, Risk, Silent, Silently,
    Unused, User, Uses,
};
pub(crate) use uses::{hosts, is_unchecked, several_words};

/// What a file is for, by which a host keeps the code apart from the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Code that isn't a test's.
    Code,
    /// Tests, their fixtures and benchmarks, whatever their language.
    Tests,
    /// Text for people to read.
    Docs,
    /// Configuration, data and files of no known language.
    Other,
}

impl Group {
    /// The group of the file at `path`, by its name and its folders: it
    /// needs no content, so it's known as soon as the file is listed. A
    /// script whose name doesn't say so is [`Group::Other`]. Code whose
    /// content shows it's tests is tests all the same, which its
    /// [`Outline::group`] and [`Group::of_diff`] say.
    #[must_use]
    pub fn of(path: &BStr, registry: &Registry) -> Self {
        if is_test(path) {
            return Self::Tests;
        }
        match registry.detect(path, b"").map(Language::name) {
            Some("markdown") => Self::Docs,
            Some("json" | "toml" | "xml" | "yaml") => Self::Other,
            Some(_) => Self::Code,
            None if is_docs(path) => Self::Docs,
            None => Self::Other,
        }
    }

    /// Whether the file at `path` is code by its path that its content may
    /// show to be tests: what [`Group::of_diff`] reads.
    #[must_use]
    pub fn may_be_tests(path: &BStr, registry: &Registry) -> bool {
        let language = registry.detect(path, b"");
        Self::of(path, registry) == Self::Code
            && language.is_some_and(|of| of.has_tags() && tested::marks_tests(of.name()))
    }

    /// [`Outline::group`] of `diff`'s file, without the rest of its
    /// outline. It parses the sides that may say so, which is work for a
    /// worker thread.
    #[must_use]
    pub fn of_diff(diff: &FileDiff, registry: &Registry) -> Self {
        let path: &BStr = diff.change.path.as_ref();
        let group = Self::of(path, registry);
        let unread = diff.binary
            || diff.too_large
            || diff.hunks.is_empty()
            || diff.change.status == Status::Unmerged;
        if group != Self::Code || unread {
            return group;
        }
        let tests = |path: &BStr, text: &Text| {
            let language = (registry.detect(path, text.bytes()))
                .filter(|of| of.has_tags() && tested::marks_tests(of.name()));
            let (Some(language), true) =
                (language, text.bytes().len() <= highlight::MAX_TAGS_BYTES)
            else {
                return false;
            };
            let tree = highlight::parse_tree(language, text.bytes(), TAGS_PARSE_BUDGET, None);
            tree.is_some_and(|tree| tested::has_tests(&tree, text.bytes(), language.name()))
        };
        let sides = [(diff.change.old_path(), &diff.old), (path, &diff.new)];
        let marked = sides
            .iter()
            .any(|&(path, text)| !text.is_empty() && tests(path, text));
        if marked { Self::Tests } else { group }
    }
}

/// Whether the file at `path`, of no known language, is documentation, by
/// its format's extension.
fn is_docs(path: &BStr) -> bool {
    const EXTENSIONS: &[&[u8]] = &[b"adoc", b"asciidoc", b"org", b"rst"];
    let name = path.rsplit(|&b| b == b'/').next().unwrap_or(path);
    let extension = name.rsplit_once_str(".").map_or(&b""[..], |(_, of)| of);
    EXTENSIONS.contains(&extension)
}

/// How a definition changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    /// Only on the new side.
    New,
    /// Its declaration did: what's before its body, or for a field, a
    /// variant, a constant or a variable all but its value, with its
    /// attributes. Layout alone doesn't count.
    DeclarationChanged,
    /// Only on the old side.
    Removed,
    /// Its body did and nothing else. Only a function's or a method's.
    BodyOnly,
    /// It did, and no more is known: the grammar marks no body, or it's a
    /// comment above it, a value, or a type's lines that no listed member
    /// has. Or it moved in its file.
    Changed,
}

/// Names an item within its file, the same after edits that keep the
/// definition. Unique in the file's outline.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Id {
    /// For a member, the type it's in, as [`highlight::Definition::container`].
    pub container: Option<Box<str>>,
    /// What it defines.
    pub kind: DefinitionKind,
    /// What it's called.
    pub name: Box<str>,
    /// Its place, from 0, among the file's definitions with the three above
    /// in common: the old side's in order, then the new ones.
    ///
    /// Where several share them, which is which is told by the lines the
    /// diff keeps, then by their text. One rewritten whole may trade places
    /// with another, and a new one above another new one takes its number.
    pub nth: u32,
}

/// Lines of one side of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The side they're on.
    pub side: Side,
    /// The lines, 0-based.
    pub lines: Range<usize>,
}

/// A definition the diff changes, or a type listed for the members under
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
pub struct Item {
    /// Which definition.
    pub id: Id,
    /// How it changed. `None` for a type that didn't itself, only members
    /// of it.
    pub mark: Option<Mark>,
    /// Where it is, without the comments above it: on the new side, or for
    /// a removed one on the old.
    pub place: Place,
    /// It's a test in a file of other code.
    pub test: bool,
    /// It's a test, or a module of tests or in one, in any file, by its
    /// attributes or its module: code never names it.
    pub marked_test: bool,
    /// The type it's a member of, or the changed module it's in, by its
    /// index in [`Outline::items`], which is before its own.
    pub parent: Option<usize>,
    /// A hash of its text and the comments and attributes directly above
    /// it, whitespace left out: the text on its one side, or on both when
    /// it's on both. Of a name declared among others, its own part of the
    /// text. The same wherever and whenever the same text is.
    pub hash: u64,
    /// Its text is long enough, at 3 lines or 40 bytes that aren't
    /// whitespace, for equal text elsewhere to be it, moved.
    pub long: bool,
    /// Of a new function, the lines of its body that say nothing of how it's
    /// called: those inside its brackets, after a Python docstring. `None`
    /// where the grammar marks no body, and for one that has no such line.
    pub body: Option<Range<usize>>,
    /// The line its name is on.
    named: usize,
    /// It's a re-export that gives what it exports another name.
    renames: bool,
    /// Of a new function.
    twin: Option<Twin>,
    facts: Facts,
    /// Where code may name it from.
    seen: Seen,
    /// The language has it given to other files: Rust's `pub`, a script's
    /// export, Go's capitals.
    exported: bool,
    /// The modules and the types it's in, the outermost first, by name.
    within: Box<[Box<str>]>,
}

impl Item {
    /// Whether [`Uses::copied`] or [`Uses::unused`] may give it.
    pub(crate) fn may_stand_out(&self) -> bool {
        self.twin.is_some() || self.facts.is(Facts::HIDDEN | Facts::SHOWN)
    }
}

/// Where fewer than one in this many lines of an item changed, it's mostly
/// kept.
const LEAST_KEPT: usize = 8;

/// What else [`Uses`] asks of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Facts(u8);

impl Facts {
    /// It's a function worth a test of its own.
    const TESTED: u8 = 1;
    /// It may run where nothing names it: a trait asks for it, or it's what
    /// a language calls by itself.
    const UNNAMED: u8 = 1 << 1;
    /// Only code in its module, and in those in that, can name it.
    const IN_MODULE: u8 = 1 << 2;
    /// Only code in its crate can.
    const IN_CRATE: u8 = 1 << 3;
    /// It was there before, and code of it other than its declaration
    /// changed.
    const EDITED: u8 = 1 << 4;
    /// So little of it did that it mostly does what it did.
    const MOSTLY_KEPT: u8 = 1 << 5;
    /// Something has to name it for it to be of use, and only code in its
    /// package can.
    const HIDDEN: u8 = 1 << 6;
    /// The same, but that code outside its package can if that's published.
    const SHOWN: u8 = 1 << 7;

    fn is(self, what: u8) -> bool {
        self.0 & what != 0
    }

    /// Of `s`, on the side `half`.
    fn of(s: &Shape, half: &Half) -> Self {
        let mut facts = 0;
        let function = is_function(s.kind);
        if function && is_more_than_a_line(s, half.text) {
            facts |= Self::TESTED;
        }
        if function && (s.implements || is_called_unnamed(&s.name)) {
            facts |= Self::UNNAMED;
        }
        // How Rust says who sees it.
        let line = half.text.line(s.named).trim_ascii_start();
        if line.starts_with(b"pub(") {
            facts |= Self::IN_CRATE;
        } else if !s.implements && (line.starts_with(b"fn ") || line.starts_with(b"const fn ")) {
            facts |= Self::IN_MODULE;
        }
        Self(facts | Self::named_by(s, half))
    }

    /// Who has to name `s`, on the side `half`, for it to be of use, where
    /// that's plain from its declaration: not where something may run it
    /// without naming it.
    fn named_by(s: &Shape, half: &Half) -> u8 {
        let named = is_function(s.kind) || is_type(s.kind) || s.kind == DefinitionKind::Constant;
        let called = matches!(&*s.name, "main" | "init" | "_") || is_called_unnamed(&s.name);
        if !named || s.shared || s.test || s.implements || called {
            return 0;
        }
        let text = half.text.bytes();
        let line = half.text.line(s.named).trim_ascii_start();
        let above = &text[s.leading..half.text.offset(s.named).max(s.leading)];
        let marked = |opens: &[u8]| {
            above
                .lines()
                .any(|line| line.trim_start().starts_with(opens))
        };
        let top = s.container.is_none();
        let hidden = match &*half.language {
            "rust" => {
                // Others than these may have it run.
                let plain = [
                    &b"allow"[..],
                    b"expect",
                    b"inline",
                    b"must_use",
                    b"cfg(",
                    b"cold",
                ];
                let only = above
                    .lines()
                    .filter_map(|line| line.trim_start().strip_prefix(b"#["));
                let only = || {
                    only.clone()
                        .all(|of| plain.iter().any(|is| of.starts_with(is)))
                };
                if is_function(s.kind) && !only() {
                    return 0;
                }
                if line.starts_with(b"pub ") {
                    return Self::SHOWN;
                }
                true
            }
            "go" => s.name.starts_with(|c: char| c.is_lowercase()),
            "python" => {
                top && s.name.starts_with('_') && !s.name.starts_with("__") && !marked(b"@")
            }
            "javascript" | "typescript" | "tsx" => {
                let own = text[s.bytes.start..].starts_with(b"export");
                s.name.starts_with('#') || (top && !own && !marked(b"@") && !marked(b"export"))
            }
            "java" | "kotlin" | "csharp" | "swift" | "php" | "scala" => {
                let before = line
                    .find(s.name.as_bytes())
                    .map_or(&b""[..], |at| &line[..at]);
                let mut words = before.split(u8::is_ascii_whitespace);
                let serial = ["readObject", "writeObject", "readResolve", "writeReplace"];
                words.any(|word| word == b"private" || word == b"fileprivate")
                    && !(marked(b"@") || marked(b"[") || marked(b"#["))
                    && !serial.contains(&&*s.name)
            }
            // C's macros make names of parts of others.
            _ => false,
        };
        if hidden { Self::HIDDEN } else { 0 }
    }
}

/// Whether `line` says what code does: it's no comment, as any language
/// writes one, nor punctuation alone.
fn is_code(line: &[u8]) -> bool {
    const COMMENTS: [&[u8]; 6] = [b"//", b"/*", b"* ", b"*/", b"# ", b"--"];
    let line = line.trim_ascii_start();
    last_word(line).is_some() && !COMMENTS.iter().any(|opens| line.starts_with(opens))
}

/// Whether the function `s`, of the file `text`, has more than a line of
/// code to run, if any.
fn is_more_than_a_line(s: &Shape, text: &Text) -> bool {
    let body = match &s.body {
        Body::None => return false,
        Body::At(body) => body.clone(),
        Body::Unmarked => {
            let first = text.offset(s.lines.start + 1).min(s.bytes.end);
            first..s.bytes.end
        }
    };
    let lines = text.bytes()[body].lines();
    lines.filter(|line| last_word(line).is_some()).count() > 1
}

/// [`Item::body`] of `s`, marked `mark` on the side `half`.
fn new_body(mark: Option<Mark>, s: &Shape, half: &Half) -> Option<Range<usize>> {
    let new = mark == Some(Mark::New) && is_function(s.kind);
    let Body::At(body) = (new.then_some(&s.body))? else {
        return None;
    };
    let text = half.text;
    let line_at = |at: usize| {
        let lines = s.lines.clone();
        lines.rev().find(|&line| text.offset(line) <= at)
    };
    let (first, last) = (line_at(body.start)?, line_at(body.end.checked_sub(1)?)?);
    let inside = &text.bytes()[body.clone()];
    // Python's has neither, so a line that looks like one is code.
    let bracketed = &*half.language != "python";
    let word = |of: &[u8], word: &[u8]| {
        of.strip_prefix(word)
            .is_some_and(|rest| !rest.first().is_some_and(is_word))
    };
    let opens = bracketed && (inside.starts_with(b"{") || word(inside, b"do"));
    let before = &text.bytes()[text.offset(first)..body.start];
    let mut start = first + usize::from(opens || !before.trim_ascii().is_empty());
    let closes = text.line(last).trim_ascii_start();
    let ends = bracketed && (closes.starts_with(b"}") || word(closes, b"end"));
    let end = last + usize::from(!ends);
    if !bracketed {
        start = past_docstring(text, start..end);
    }
    (start < end).then_some(start..end)
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "what an iterator over bytes passes"
)]
fn is_word(b: &u8) -> bool {
    b.is_ascii_alphanumeric() || *b == b'_'
}

/// The first of `lines`, a Python function's body, after the string it
/// starts with, if it does.
fn past_docstring(text: &Text, lines: Range<usize>) -> usize {
    let Some(first) = lines.clone().next().map(|line| text.line(line)) else {
        return lines.start;
    };
    let first = first.trim_ascii_start();
    let string = first.trim_start_with(|c| "rRuU".contains(c));
    let quote = match string.first() {
        Some(quote @ (b'"' | b'\'')) => *quote,
        _ => return lines.start,
    };
    if !string.starts_with(&[quote; 3]) {
        return lines.start + 1;
    }
    let closes = |line: &[u8]| line.find([quote; 3]).is_some();
    if closes(&string[3..]) {
        return lines.start + 1;
    }
    let mut rest = lines.start + 1..lines.end;
    let last = rest.find(|&line| closes(text.line(line)));
    last.map_or(lines.end, |last| last + 1)
}

/// Whether a method called `name` is one that a language or its library
/// calls by itself: a constructor, or how a value prints or compares.
fn is_called_unnamed(name: &str) -> bool {
    (name.starts_with("__") && name.ends_with("__"))
        || matches!(
            name,
            "constructor"
                | "initialize"
                | "toString"
                | "equals"
                | "hashCode"
                | "compareTo"
                | "init"
                | "String"
                | "Error"
        )
}

/// Why a file's definitions aren't listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unlisted {
    /// It has conflicts: the new side may hold their markers.
    Conflicted,
    /// Its language isn't one whose definitions are known.
    NoLanguage,
    /// It's binary.
    Binary,
    /// A side is larger than [`highlight::MAX_TAGS_BYTES`].
    TooLarge,
    /// Reading a side, or comparing the two, took too long.
    TimedOut,
}

/// The definitions a file's diff changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    /// What the file is for: [`Group::of`] its path, but code that a test
    /// framework marks tests on either side of is [`Group::Tests`]
    /// ([`highlight::tested`]).
    pub group: Group,
    /// Each with its members right after it, and otherwise in the file's
    /// order, a removed one where it was.
    pub items: Vec<Item>,
    /// The changed lines that are none of the items' or the comments' and
    /// attributes' directly above them, as they come in the diff; blank
    /// ones aren't counted.
    pub outside: Vec<Place>,
    /// Why there are no items, when it's not that no definition changed.
    pub unlisted: Option<Unlisted>,
    /// Whether the old and the new side have code their grammar can't
    /// parse, so that a definition there may be missing. Macros do it to
    /// both sides; to the new side alone, it's likely code being written.
    pub parse_errors: [bool; 2],
    /// [`text_of`] its diff.
    text: u64,
}

/// A hash of the text of both sides of `diff`.
fn text_of(diff: &FileDiff) -> u64 {
    let mut hash = FxHasher::default();
    for text in [&diff.old, &diff.new] {
        hash.write(text.bytes());
        hash.write_usize(text.bytes().len());
    }
    hash.finish()
}

/// A comparison of a file's two sides that takes longer than this is
/// abandoned.
const COMPARE_BUDGET: Duration = TAGS_PARSE_BUDGET;

impl Outline {
    /// The outline of a file for `group` that can't be read, `why` so.
    #[must_use]
    pub fn unread(group: Group, why: Unlisted) -> Self {
        Self {
            group,
            items: Vec::new(),
            outside: Vec::new(),
            unlisted: Some(why),
            parse_errors: [false; 2],
            text: 0,
        }
    }

    /// Whether `diff` has the text that this is the outline of. The file may
    /// be read again for another diff and have changed on disk between the
    /// two: the lines here then say nothing of it.
    #[must_use]
    pub fn is_of(&self, diff: &FileDiff) -> bool {
        self.text == text_of(diff)
    }

    /// The outline of `diff`'s file. It parses each side that has text, so
    /// it's work for a worker thread.
    ///
    /// # Errors
    ///
    /// When the language's definitions query doesn't compile.
    pub fn of(diff: &FileDiff, registry: &Registry) -> Result<Self, TagsError> {
        Self::within(diff, registry, TAGS_PARSE_BUDGET, COMPARE_BUDGET)
    }

    /// [`Outline::of`] with each side's read abandoned after `read` and
    /// their comparison after `compare`, as [`Unlisted::TimedOut`].
    /// [`Duration::MAX`] is no deadline.
    ///
    /// # Errors
    ///
    /// As [`Outline::of`].
    pub fn within(
        diff: &FileDiff,
        registry: &Registry,
        read: Duration,
        compare: Duration,
    ) -> Result<Self, TagsError> {
        Self::read(diff, registry, read, compare, None)
    }

    /// [`Outline::of`], with the declarations it changes and removes, in
    /// the order of their items, each with all of its text. None of tests:
    /// no code breaks by one.
    ///
    /// # Errors
    ///
    /// As [`Outline::of`].
    pub(crate) fn with_declarations(
        diff: &FileDiff,
        registry: &Registry,
    ) -> Result<(Self, Vec<Uncut>), TagsError> {
        let mut declarations = Vec::new();
        let (read, compare) = (TAGS_PARSE_BUDGET, COMPARE_BUDGET);
        let outline = Self::read(diff, registry, read, compare, Some(&mut declarations))?;
        Ok((outline, declarations))
    }

    /// [`Outline::within`], with the declarations added to `declarations`.
    fn read(
        diff: &FileDiff,
        registry: &Registry,
        read: Duration,
        compare: Duration,
        declarations: Option<&mut Vec<Uncut>>,
    ) -> Result<Self, TagsError> {
        let mut outline = Self {
            group: Group::of(diff.change.path.as_ref(), registry),
            items: Vec::new(),
            outside: Vec::new(),
            unlisted: None,
            parse_errors: [false; 2],
            text: text_of(diff),
        };
        outline.unlisted = if diff.change.status == Status::Unmerged {
            Some(Unlisted::Conflicted)
        } else if diff.binary {
            Some(Unlisted::Binary)
        } else {
            diff.too_large.then_some(Unlisted::TooLarge)
        };
        if outline.unlisted.is_some() {
            return Ok(outline);
        }
        if diff.hunks.is_empty() {
            return Ok(outline);
        }
        match Half::both(diff, registry, read)? {
            Ok([old, new]) => {
                outline.parse_errors = [&old, &new].map(|half| !half.errors.is_empty());
                if outline.group == Group::Code && (old.tests || new.tests) {
                    outline.group = Group::Tests;
                }
                let until = Instant::now().checked_add(compare);
                match Listing::of(&old, &new, &diff.hunks, outline.group, until, declarations) {
                    Some((items, outside)) => {
                        (outline.items, outline.outside) = (items, outside);
                    }
                    None => outline.unlisted = Some(Unlisted::TimedOut),
                }
            }
            Err(why) => outline.unlisted = Some(why),
        }
        Ok(outline)
    }

    /// Which of [`Outline::items`] a host shows before its "N more", by
    /// index: changed declarations and removals, tests left out, and the
    /// types they're members of.
    #[must_use]
    pub fn shown_first(&self) -> Vec<bool> {
        self.first(|_, item| matches!(item.mark, Some(Mark::DeclarationChanged | Mark::Removed)))
    }

    /// Those of the items that `is` takes, tests left out, and the types
    /// they're members of.
    fn first(&self, is: impl Fn(usize, &Item) -> bool) -> Vec<bool> {
        let mut shown = vec![false; self.items.len()];
        for (i, item) in self.items.iter().enumerate() {
            let mut at = (!item.test && is(i, item)).then_some(i);
            while let Some(i) = at {
                shown[i] = true;
                at = self.items[i].parent;
            }
        }
        shown
    }
}

/// One side of a file, with its definitions.
struct Half<'a> {
    side: Side,
    /// The file's path on this side.
    path: &'a BStr,
    text: &'a Text,
    language: Box<str>,
    shapes: Vec<Shape>,
    /// [`Shapes::errors`].
    errors: Vec<Range<usize>>,
    /// The other side is in another language, which may define otherwise.
    mixed: bool,
    /// [`Shapes::tests`].
    tests: bool,
    /// The lines the diff changes, ascending.
    changed: Vec<usize>,
    /// By line, the same one on the other side, for a line the diff keeps.
    kept: Vec<Option<usize>>,
}

impl<'a> Half<'a> {
    /// The old and the new half of `diff`'s file.
    fn both(
        diff: &'a FileDiff,
        registry: &Registry,
        budget: Duration,
    ) -> Result<Result<[Self; 2], Unlisted>, TagsError> {
        let half = |side, path: &'a BStr, text: &'a Text| Self {
            side,
            path,
            text,
            language: "".into(),
            shapes: Vec::new(),
            errors: Vec::new(),
            mixed: false,
            tests: false,
            changed: Vec::new(),
            kept: vec![None; text.len()],
        };
        let paths = [diff.change.old_path(), diff.change.path.as_ref()];
        let mut halves = [
            half(Side::Old, paths[0], &diff.old),
            half(Side::New, paths[1], &diff.new),
        ];
        let language = |text: &Text, path: &BStr| {
            (registry.detect(path, text.bytes())).filter(|lang| lang.has_tags())
        };
        let mut langs = [None; 2];
        for ((half, path), lang) in halves.iter().zip(paths).zip(&mut langs) {
            *lang = language(half.text, path);
            if lang.is_none() && !half.text.is_empty() {
                return Ok(Err(Unlisted::NoLanguage));
            }
        }
        if (halves.iter()).any(|half| half.text.bytes().len() > highlight::MAX_TAGS_BYTES) {
            return Ok(Err(Unlisted::TooLarge));
        }
        let mixed = matches!(langs, [Some(old), Some(new)] if old != new);
        for line in diff.hunks.iter().flat_map(|h| &h.lines) {
            let [old, new] = &mut halves;
            match line.kind {
                LineKind::Removed => old.changed.push(line.old),
                LineKind::Added => new.changed.push(line.new),
                LineKind::Context => {}
            }
        }
        for ((half, path), lang) in halves.iter_mut().zip(paths).zip(langs) {
            let Some(lang) = lang.filter(|_| !half.text.is_empty()) else {
                continue;
            };
            half.language = lang.name().into();
            // Only what's new is told the copies of.
            let anew = |lines: &Range<usize>| half.side == Side::New && half.has_all(lines);
            let found = shapes(lang, half.text.bytes(), lists(path, lang), &anew, budget)?;
            let Shapes {
                definitions: shapes,
                errors,
                tests,
            } = match found {
                Some(Ok(found)) => found,
                Some(Err(Skipped::TooLarge)) => return Ok(Err(Unlisted::TooLarge)),
                Some(Err(Skipped::TimedOut)) => return Ok(Err(Unlisted::TimedOut)),
                None => return Ok(Err(Unlisted::NoLanguage)),
            };
            (half.shapes, half.errors, half.mixed, half.tests) = (shapes, errors, mixed, tests);
        }
        let [old, new] = &mut halves;
        let mut keep = |o: usize, n: usize| {
            if o < old.kept.len() && n < new.kept.len() {
                (old.kept[o], new.kept[n]) = (Some(n), Some(o));
            }
        };
        // Past the last line of each side read.
        let (mut o, mut n) = (0, 0);
        for hunk in &diff.hunks {
            while o < hunk.old_start {
                keep(o, n);
                (o, n) = (o + 1, n + 1);
            }
            for line in hunk.lines.iter().filter(|l| l.kind == LineKind::Context) {
                keep(line.old, line.new);
            }
            (o, n) = (hunk.old_start + hunk.old_len, hunk.new_start + hunk.new_len);
        }
        while o < diff.old.len() && n < diff.new.len() {
            keep(o, n);
            (o, n) = (o + 1, n + 1);
        }
        Ok(Ok(halves))
    }

    /// Whether the diff has the first and the last of `lines`.
    fn has_all(&self, lines: &Range<usize>) -> bool {
        let has = |line: usize| self.changed.binary_search(&line).is_ok();
        has(lines.start) && has(lines.end - 1)
    }

    /// Whether the diff changes any of `lines`.
    fn changes(&self, lines: Range<usize>) -> bool {
        let next = self.changed.partition_point(|&l| l < lines.start);
        self.changed.get(next).is_some_and(|l| lines.contains(l))
    }

    /// Whether the diff changes `s`, or what's above it.
    fn touches(&self, s: &Shape) -> bool {
        self.changes(s.first_line..s.lines.end)
    }

    /// Whether line `line` is in code that may be read wrong, so that what
    /// it defines is missing, or isn't what it seems.
    fn misreads(&self, line: usize) -> bool {
        let after = self.errors.partition_point(|lines| lines.start <= line);
        self.mixed || (self.errors[..after].last()).is_some_and(|lines| line < lines.end)
    }

    /// The text of definition `i`.
    fn definition(&self, i: usize) -> &'a [u8] {
        &self.text.bytes()[self.shapes[i].bytes.clone()]
    }

    /// The text of `s` with what's above it.
    fn whole(&self, s: &Shape) -> &'a [u8] {
        &self.text.bytes()[s.leading..s.bytes.end]
    }

    /// Whether the diff changes a line that's `s`'s alone.
    fn changes_own(&self, s: &Shape) -> bool {
        let bytes = self.text.bytes();
        let last = s.lines.end - 1;
        let before = &bytes[self.text.offset(s.first_line)..s.leading];
        let after = &bytes[s.bytes.end..self.text.offset(last + 1).max(s.bytes.end)];
        let first = s.first_line + usize::from(!before.trim_ascii().is_empty());
        self.changes(first..last + usize::from(last_word(after).is_none()))
    }

    /// Whether the diff changes a line right above `s` that's no other
    /// definition's: it may be the start of it, where the grammar can't
    /// tell (an `asmlinkage` on a line of its own).
    fn changes_above(&self, s: &Shape) -> bool {
        s.first_line.checked_sub(1).is_some_and(|above| {
            self.changes(above..s.first_line)
                && last_word(self.text.line(above)).is_some()
                && self.on_line(above, |_, s| !s.holds).is_none()
        })
    }

    /// What's written after `s` on its last line, up to the next
    /// definition.
    fn after(&self, s: &Shape) -> &'a [u8] {
        let line = self.text.offset(s.lines.end).max(s.bytes.end);
        let next = (self.shapes).partition_point(|next| next.bytes.start < s.bytes.end);
        let end =
            (self.shapes.get(next)).map_or(line, |next| next.leading.clamp(s.bytes.end, line));
        self.text.bytes()[s.bytes.end..end].trim_ascii()
    }

    /// The lines of `group`, of its definitions in order, each run with the
    /// innermost one it's in.
    fn lines_of(&self, group: &[usize]) -> Vec<(Range<usize>, usize)> {
        let mut out = Vec::new();
        let mut next = 0;
        let mut give = |upto: usize, i: usize, next: &mut usize| {
            if upto > *next {
                out.push((*next..upto, i));
                *next = upto;
            }
        };
        let mut open: Vec<usize> = Vec::new();
        for &i in group {
            let start = self.shapes[i].lines.start;
            while let Some(last) = open.pop_if(|last| self.shapes[*last].lines.end <= start) {
                give(self.shapes[last].lines.end, last, &mut next);
            }
            if let Some(&last) = open.last() {
                give(start, last, &mut next);
            }
            next = next.max(start);
            open.push(i);
        }
        while let Some(last) = open.pop() {
            give(self.shapes[last].lines.end, last, &mut next);
        }
        out
    }

    /// Whether `s`, which isn't among the definitions of the side `other`,
    /// whose `names` these are, came or went. Where code may be read wrong,
    /// only one whose name's line changed did, or that's another there.
    fn differs(&self, s: &Shape, other: &Half, names: &FxHashSet<(usize, &str)>) -> bool {
        match self.kept.get(s.named).copied().flatten() {
            Some(line) if self.misreads(s.named) || other.misreads(line) => {
                self.touches(s) && names.contains(&(line, s.name.as_str()))
            }
            _ => true,
        }
    }

    /// The line each definition's name is on, with the name.
    fn names(&self) -> FxHashSet<(usize, &str)> {
        (self.shapes.iter())
            .map(|s| (s.named, s.name.as_str()))
            .collect()
    }

    /// The innermost definition on line `line` that `is` takes.
    fn on_line(&self, line: usize, is: impl Fn(usize, &Shape) -> bool) -> Option<usize> {
        // Those starting on the line, then the last to start above it and
        // those around that.
        let after = self.shapes.partition_point(|s| s.first_line <= line);
        for last in (0..after).rev() {
            let mut at = Some(last);
            while let Some(i) = at {
                let s = &self.shapes[i];
                if line < s.lines.end && is(i, s) {
                    return Some(i);
                }
                at = s.around;
            }
            if self.shapes[last].first_line < line {
                break;
            }
        }
        None
    }

    /// The types that aren't members themselves, by name.
    fn types(&self) -> FxHashMap<&str, usize> {
        let mut types = FxHashMap::default();
        for (i, s) in self.shapes.iter().enumerate() {
            if is_type_like(s) && s.container.is_none() {
                types.entry(s.name.as_str()).or_insert(i);
            }
        }
        types
    }

    /// The type of `types` that definition `i` is a member of, or the
    /// module it's in that `listed` takes.
    fn parent(
        &self,
        i: usize,
        types: &FxHashMap<&str, usize>,
        listed: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let around = || std::iter::successors(self.shapes[i].around, |&a| self.shapes[a].around);
        let named = self.shapes[i].container.as_deref().and_then(|container| {
            around()
                .find(|&a| is_type_like(&self.shapes[a]) && self.shapes[a].name == container)
                .or_else(|| types.get(container).copied())
        });
        named.filter(|&p| p != i).or_else(|| {
            around().find(|&a| match self.shapes[a].kind {
                DefinitionKind::Module => listed(a),
                _ => is_type_like(&self.shapes[a]),
            })
        })
    }

    /// By definition, where code may name it from.
    fn sights(&self) -> Vec<Seen> {
        let sides = seen::Sides::of(self);
        let mut out = Vec::with_capacity(self.shapes.len());
        for i in 0..self.shapes.len() {
            let seen = seen::seen(self, &sides, &out, i);
            out.push(seen);
        }
        out
    }

    /// The names of the modules and the types definition `i` is in, the
    /// outermost first. Rust's types are no part of a path but for their
    /// members, which [`Id::container`] names.
    fn enclosing(&self, i: usize) -> Box<[Box<str>]> {
        let around = std::iter::successors(self.shapes[i].around, |&a| self.shapes[a].around);
        let rust = &*self.language == "rust";
        let mut out: Vec<Box<str>> = around
            .filter(|&a| {
                let kind = self.shapes[a].kind;
                kind == DefinitionKind::Module || (!rust && is_type(kind) && self.shapes[a].holds)
            })
            .map(|a| self.shapes[a].name.as_str().into())
            .collect();
        out.reverse();
        out.into()
    }

    /// By definition, a hash of the names of the types it's in, and one of
    /// those of its modules.
    fn within(&self) -> Vec<[u64; 2]> {
        let mut out: Vec<[u64; 2]> = Vec::with_capacity(self.shapes.len());
        for s in &self.shapes {
            let within = s.around.map_or([0; 2], |a| {
                let (around, mut within) = (&self.shapes[a], out[a]);
                let of = if around.kind == DefinitionKind::Module {
                    Some(1)
                } else {
                    is_type_like(around).then_some(0)
                };
                if let Some(of) = of {
                    let mut hasher = FxHasher::default();
                    (within[of], &around.name).hash(&mut hasher);
                    within[of] = hasher.finish();
                }
                within
            });
            out.push(within);
        }
        out
    }
}

/// Which definitions of the file at `path`, in `lang`, are listed, by their
/// kind, their name and whether they only declare: declarations where
/// others include them, and none by a keyword's name, which is code the C
/// grammar misread.
fn lists(path: &BStr, lang: &Language) -> impl Fn(DefinitionKind, &str, bool) -> bool {
    let (reexports, header) = (reexports(path), is_header(path));
    let c = matches!(lang.name(), "c" | "cpp");
    let language = lang.name().to_owned();
    move |kind, name, declares| {
        (reexports || kind != DefinitionKind::Reexport)
            && (header || !declares)
            && !(c && is_keyword(name, &language))
    }
}

/// Whether `path` is a C or a C++ header's.
fn is_header(path: &BStr) -> bool {
    [&b".h"[..], b".hh", b".hpp", b".hxx", b".h++"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// Whether `s` is a type, or a function that makes one.
fn is_type_like(s: &Shape) -> bool {
    s.holds && s.kind != DefinitionKind::Module
}

/// Which definitions of the two sides are the same one.
struct Pairs {
    /// By old definition, the new one, and the other way around.
    new: Vec<Option<usize>>,
    old: Vec<Option<usize>>,
    /// [`Id::nth`] of each old and each new definition.
    old_nth: Vec<u32>,
    new_nth: Vec<u32>,
}

impl Pairs {
    /// `None` once `until` comes.
    fn new(old: &Half, new: &Half, until: Option<Instant>) -> Option<Self> {
        let mut pairs = Self {
            new: vec![None; old.shapes.len()],
            old: vec![None; new.shapes.len()],
            old_nth: vec![0; old.shapes.len()],
            new_nth: vec![0; new.shapes.len()],
        };
        // Of those with a name, only ones in types of one name pair.
        let (old_within, new_within) = (old.within(), new.within());
        let groups = grouped(old, new, |half, i| {
            let within = if half.side == Side::Old {
                &old_within
            } else {
                &new_within
            };
            within[i][0]
        });
        for (olds, news) in groups.values() {
            if let (&[o], &[n]) = (&olds[..], &news[..]) {
                pairs.pair(o, n);
            } else if !olds.is_empty() && !news.is_empty() {
                pairs.by_lines(old, new, (olds, news));
                // One the diff leaves alone is none of those it changes.
                let olds: Vec<usize> = (olds.iter().copied())
                    .filter(|&o| old.touches(&old.shapes[o]))
                    .collect();
                let news: Vec<usize> = (news.iter().copied())
                    .filter(|&n| new.touches(&new.shapes[n]))
                    .collect();
                let sides = (&olds[..], &news[..]);
                let module = |i: usize| old_within[i][1];
                let its_module = |i: usize| new_within[i][1];
                pairs.by(
                    sides,
                    until,
                    |o| (module(o), old.definition(o)),
                    |n| (its_module(n), new.definition(n)),
                )?;
                pairs.by(
                    sides,
                    until,
                    |o| (module(o), old.shapes[o].declaration),
                    |n| (its_module(n), new.shapes[n].declaration),
                )?;
                pairs.by(sides, until, module, its_module)?;
            }
        }
        for (olds, news) in grouped(old, new, |_, _| ()).values() {
            for (nth, &o) in (0..).zip(olds) {
                pairs.old_nth[o] = nth;
            }
            let first = u32::try_from(olds.len()).unwrap_or(u32::MAX);
            let mut added = first..;
            for &n in news {
                pairs.new_nth[n] = match pairs.old[n] {
                    Some(o) => pairs.old_nth[o],
                    None => added.next().unwrap_or(u32::MAX),
                };
            }
        }
        Some(pairs)
    }

    /// Pairs those of `olds` and `news` that share lines the diff keeps:
    /// first those with their names on one, then those with the most.
    fn by_lines(&mut self, old: &Half, new: &Half, (olds, news): (&[usize], &[usize])) {
        let theirs = new.lines_of(news);
        let mut at = 0;
        let mut shared: FxHashMap<(usize, usize), (bool, usize)> = FxHashMap::default();
        for (lines, o) in old.lines_of(olds) {
            for line in lines {
                let Some(kept) = old.kept.get(line).copied().flatten() else {
                    continue;
                };
                while theirs.get(at).is_some_and(|(lines, _)| lines.end <= kept) {
                    at += 1;
                }
                let Some(&(_, n)) = theirs.get(at).filter(|(lines, _)| lines.start <= kept) else {
                    continue;
                };
                let (named, count) = shared.entry((o, n)).or_default();
                *named |= line == old.shapes[o].named && kept == new.shapes[n].named;
                *count += usize::from(last_word(old.text.line(line)).is_some());
            }
        }
        let mut shared: Vec<_> = shared.into_iter().collect();
        shared.sort_unstable_by_key(|&(pair, (named, count))| (!named, Reverse(count), pair));
        for ((o, n), (named, count)) in shared {
            if (named || count > 0) && self.new[o].is_none() && self.old[n].is_none() {
                self.pair(o, n);
            }
        }
    }

    /// Pairs those of `olds` and `news` left that have the same key, in
    /// order; `None` once `until` comes.
    fn by<K: Eq + Hash>(
        &mut self,
        (olds, news): (&[usize], &[usize]),
        until: Option<Instant>,
        old_key: impl Fn(usize) -> K,
        new_key: impl Fn(usize) -> K,
    ) -> Option<()> {
        let mut left: FxHashMap<K, Vec<usize>> = FxHashMap::default();
        for &n in news.iter().rev().filter(|&&n| self.old[n].is_none()) {
            in_time(until)?;
            left.entry(new_key(n)).or_default().push(n);
        }
        for &o in olds {
            in_time(until)?;
            if self.new[o].is_none()
                && let Some(n) = left.get_mut(&old_key(o)).and_then(Vec::pop)
            {
                self.pair(o, n);
            }
        }
        Some(())
    }

    fn pair(&mut self, o: usize, n: usize) {
        self.new[o] = Some(n);
        self.old[n] = Some(o);
    }
}

/// `None` once `until` comes.
fn in_time(until: Option<Instant>) -> Option<()> {
    until
        .is_none_or(|until| Instant::now() < until)
        .then_some(())
}

/// Definitions of one name, kind and container, and the `more` of each:
/// those of the old side and those of the new.
type Groups<'a, K> =
    FxHashMap<(Option<&'a str>, DefinitionKind, &'a str, K), (Vec<usize>, Vec<usize>)>;

fn grouped<'a, K: Eq + Hash>(
    old: &'a Half,
    new: &'a Half,
    more: impl Fn(&Half, usize) -> K,
) -> Groups<'a, K> {
    let mut groups: Groups<K> = FxHashMap::default();
    for half in [old, new] {
        for (i, s) in half.shapes.iter().enumerate() {
            let key = (s.container.as_deref(), s.kind, &*s.name, more(half, i));
            let (olds, news) = groups.entry(key).or_default();
            if half.side == Side::Old { olds } else { news }.push(i);
        }
    }
    groups
}

/// Deciding what's listed of a file's two sides.
struct Listing<'a> {
    old: &'a Half<'a>,
    new: &'a Half<'a>,
    pairs: Pairs,
    /// By new definition.
    marks: Vec<Option<Mark>>,
    /// By old definition.
    removed: Vec<bool>,
    /// When it's abandoned: each step says `None` then. `None` for never.
    until: Option<Instant>,
}

/// A definition on a side, by index.
type At = (Side, usize);

impl<'a> Listing<'a> {
    /// [`Outline::items`] and [`Outline::outside`] of the sides `old` and
    /// `new`, between which are `hunks`, of a file in `group`; `None` once
    /// `until` comes. The declarations it changes and removes go to
    /// `declarations`.
    fn of(
        old: &'a Half<'a>,
        new: &'a Half<'a>,
        hunks: &[Hunk],
        group: Group,
        until: Option<Instant>,
        declarations: Option<&mut Vec<Uncut>>,
    ) -> Option<(Vec<Item>, Vec<Place>)> {
        in_time(until)?;
        let mut listing = Self {
            old,
            new,
            pairs: Pairs::new(old, new, until)?,
            marks: vec![None; new.shapes.len()],
            removed: vec![false; old.shapes.len()],
            until,
        };
        listing.mark()?;
        listing.mark_types(hunks)?;
        let listed = listing.listed()?;
        let outside = listing.outside(&listed, hunks);
        let declarations = declarations.filter(|_| group != Group::Tests);
        Some((listing.items(&listed, hunks, group, declarations)?, outside))
    }

    /// Whether `o` and `n`, one definition on both sides, are the same
    /// text: of one beside others in a statement, its part.
    fn same(&self, o: &Shape, n: &Shape) -> bool {
        match (o.own, n.own) {
            (Some(o_own), Some(n_own)) if o.shared || n.shared => o_own == n_own,
            _ => self.old.whole(o) == self.new.whole(n),
        }
    }

    /// Which facts the code of `o` being that of `n` now makes, comments
    /// aside.
    fn edits(&self, o: &Shape, n: &Shape) -> u8 {
        let text = |half: &Half<'a>, s: &Shape| &half.text.bytes()[s.bytes.clone()];
        let changes = |half: &Half, s: &Shape| {
            let first = half.changed.partition_point(|&line| line < s.lines.start);
            let lines = half.changed[first..].iter();
            let lines = lines.take_while(|line| s.lines.contains(line));
            lines.filter(|&&line| is_code(half.text.line(line))).count()
        };
        if text(self.old, o) == text(self.new, n) {
            return 0;
        }
        match changes(self.old, o) + changes(self.new, n) {
            0 => 0,
            lines if lines * LEAST_KEPT < o.lines.len() + n.lines.len() => {
                Facts::EDITED | Facts::MOSTLY_KEPT
            }
            _ => Facts::EDITED,
        }
    }

    fn shape(&self, (side, i): At) -> &'a Shape {
        match side {
            Side::Old => &self.old.shapes[i],
            Side::New => &self.new.shapes[i],
        }
    }

    fn mark_of(&self, (side, i): At) -> Option<Mark> {
        match side {
            Side::Old => self.removed[i].then_some(Mark::Removed),
            Side::New => self.marks[i],
        }
    }

    /// Marks every definition but the types and modules on both sides,
    /// whose changes depend on these.
    fn mark(&mut self) -> Option<()> {
        let names = self.new.names();
        for (i, o) in self.old.shapes.iter().enumerate() {
            self.removed[i] = self.pairs.new[i].is_none() && self.old.differs(o, self.new, &names);
        }
        let names = self.old.names();
        let mut moved = vec![false; self.marks.len()];
        for (i, n) in self.new.shapes.iter().enumerate() {
            let Some(o) = self.pairs.old[i].map(|o| &self.old.shapes[o]) else {
                if self.new.differs(n, self.old, &names) {
                    self.marks[i] = Some(Mark::New);
                }
                continue;
            };
            if !self.old.touches(o) && !self.new.touches(n) {
                continue;
            }
            in_time(self.until)?;
            if self.same(o, n) {
                // It moved when the diff both removes and adds lines of it.
                // One alone is a line like a closing brace, which the diff
                // may give to it or to a neighbor. Beside others, it's
                // their change.
                moved[i] =
                    !o.shared && !n.shared && self.old.changes_own(o) && self.new.changes_own(n);
                if moved[i] && n.around.is_none_or(|a| !moved[a]) {
                    self.marks[i] = Some(Mark::Changed);
                }
            } else if !n.holds {
                self.marks[i] = self.judge(o, n);
            }
        }
        Some(())
    }

    /// How a definition that holds no others changed, its text not being
    /// the same.
    fn judge(&self, o: &Shape, n: &Shape) -> Option<Mark> {
        if n.kind == DefinitionKind::Reexport {
            // A statement may re-export many names: the rest of it isn't
            // this one's.
            return (o.original != n.original).then_some(Mark::Changed);
        }
        if !is_function(n.kind) {
            let declared = holds_value(n.kind) && o.declaration != n.declaration;
            return Some(if declared {
                Mark::DeclarationChanged
            } else {
                Mark::Changed
            });
        }
        let outside_body = |half: &Half<'a>, s: &Shape, body: &Range<usize>| {
            let bytes = half.text.bytes();
            (
                &bytes[s.leading..body.start],
                &bytes[body.end..s.bytes.end],
                half.after(s),
            )
        };
        Some(match (&o.body, &n.body) {
            (Body::At(_), Body::At(_)) | (Body::None, Body::None)
                if o.declaration != n.declaration =>
            {
                Mark::DeclarationChanged
            }
            (Body::At(a), Body::At(b))
                if !self.old.changes_above(o)
                    && !self.new.changes_above(n)
                    && outside_body(self.old, o, a) == outside_body(self.new, n, b) =>
            {
                Mark::BodyOnly
            }
            _ => Mark::Changed,
        })
    }

    /// The changed lines of `hunks`, each on its side.
    fn changed<'h>(&self, hunks: &'h [Hunk]) -> impl Iterator<Item = (&'a Half<'a>, usize)> + 'h
    where
        'a: 'h,
    {
        let (old, new) = (self.old, self.new);
        (hunks.iter().flat_map(|h| &h.lines)).filter_map(move |line| match line.kind {
            LineKind::Removed => Some((old, line.old)),
            LineKind::Added => Some((new, line.new)),
            LineKind::Context => None,
        })
    }

    /// The new definition that definition `i` of `side` is, if it's on the
    /// new side.
    fn now(&self, side: Side, i: usize) -> Option<usize> {
        match side {
            Side::New => Some(i),
            Side::Old => self.pairs.new[i],
        }
    }

    /// The type or the module on both sides that changed line `at` of
    /// `half` is the own line of, by its new definition.
    fn owner(&self, half: &Half, at: usize) -> Option<usize> {
        let marked = |i: usize| match self.now(half.side, i) {
            Some(n) => self.marks[n].is_some(),
            None => self.removed[i],
        };
        // The one that holds all the line says: a comment after a field is
        // the type's.
        let line = half.text.line(at);
        let start = line.iter().position(|b| !b.is_ascii_whitespace())?;
        let start = half.text.offset(at) + start;
        let end = half.text.offset(at) + last_word(line)? + 1;
        if half.on_line(at, |i, _| marked(i)).is_some() {
            return None;
        }
        let i = half.on_line(at, |_, s| s.leading <= start && end <= s.bytes.end)?;
        (self.now(half.side, i)).filter(|_| half.shapes[i].holds)
    }

    /// Marks the types and modules on both sides, by their own lines of
    /// those `hunks` change.
    fn mark_types(&mut self, hunks: &[Hunk]) -> Option<()> {
        let mut own = vec![false; self.marks.len()];
        for (half, at) in self.changed(hunks) {
            in_time(self.until)?;
            if let Some(n) = self.owner(half, at) {
                own[n] = true;
            }
        }
        // Those with something listed inside them.
        let mut inside = vec![false; self.marks.len()];
        for (i, &removed) in self.removed.iter().enumerate() {
            if removed {
                in_time(self.until)?;
                let mut around = std::iter::successors(self.old.shapes[i].around, |&a| {
                    self.old.shapes[a].around
                });
                if let Some(n) = around.find_map(|a| self.pairs.new[a]) {
                    inside[n] = true;
                }
            }
        }
        for (i, n) in self.new.shapes.iter().enumerate().rev() {
            if self.marks[i].is_none()
                && n.holds
                && let Some(o) = self.pairs.old[i].map(|o| &self.old.shapes[o])
                && (self.old.touches(o) || self.new.touches(n))
                && !self.same(o, n)
            {
                in_time(self.until)?;
                let declared = !matches!(
                    (&o.body, &n.body),
                    (Body::Unmarked, _) | (_, Body::Unmarked)
                ) && o.declaration != n.declaration;
                if declared {
                    self.marks[i] = Some(Mark::DeclarationChanged);
                } else if own[i] || !inside[i] {
                    self.marks[i] = Some(Mark::Changed);
                }
            }
            if let Some(a) = n.around
                && (self.marks[i].is_some() || inside[i])
            {
                inside[a] = true;
            }
        }
        Some(())
    }

    /// The definitions to list, each with its parent: those marked, and the
    /// types these are members of.
    fn listed(&self) -> Option<FxHashMap<At, Option<At>>> {
        let (old_types, new_types) = (self.old.types(), self.new.types());
        let parent = |(side, i): At| match side {
            Side::New => {
                let marked = |a: usize| self.marks[a].is_some();
                Some((Side::New, self.new.parent(i, &new_types, marked)?))
            }
            Side::Old => {
                let marked = |a: usize| match self.pairs.new[a] {
                    Some(n) => self.marks[n].is_some(),
                    None => self.removed[a],
                };
                let p = self.old.parent(i, &old_types, marked)?;
                match self.pairs.new[p] {
                    Some(n) => Some((Side::New, n)),
                    None => self.removed[p].then_some((Side::Old, p)),
                }
            }
        };
        let marked = (0..self.marks.len()).map(|i| (Side::New, i));
        let removed = (0..self.removed.len()).map(|i| (Side::Old, i));
        let mut listed: FxHashMap<At, Option<At>> = FxHashMap::default();
        for at in marked.chain(removed) {
            let Some(mark) = self.mark_of(at) else {
                continue;
            };
            in_time(self.until)?;
            let p = parent(at);
            let field = matches!(
                self.shape(at).kind,
                DefinitionKind::Field | DefinitionKind::Enumerator
            );
            // A new type says its fields are, and so does one removed.
            let said = matches!(mark, Mark::New | Mark::Removed)
                && p.is_some_and(|p| self.mark_of(p) == Some(mark));
            if field && said {
                continue;
            }
            listed.insert(at, p);
            // Only a type is one's parent by name, and no type that has
            // members is itself one by name: this ends.
            let mut above = p;
            while let Some(p) = above {
                if listed.contains_key(&p) {
                    break;
                }
                above = parent(p);
                listed.insert(p, above);
            }
        }
        Some(listed)
    }

    /// The changed lines of `hunks` on none of those `listed`.
    fn outside(&self, listed: &FxHashMap<At, Option<At>>, hunks: &[Hunk]) -> Vec<Place> {
        // By side and line, how many of those marked start less how many
        // ended, and the same of the types listed for their members.
        let steps = |half: &Half| vec![[0i32; 2]; half.text.len() + 1];
        let (mut old, mut new) = (steps(self.old), steps(self.new));
        let mut cover = |(side, i): At, kind: usize| {
            let s = self.shape((side, i));
            let steps = if side == Side::Old {
                &mut old
            } else {
                &mut new
            };
            steps[s.first_line][kind] += 1;
            steps[s.lines.end][kind] -= 1;
        };
        for &at in listed.keys() {
            let kind = usize::from(self.mark_of(at).is_none());
            cover(at, kind);
            if let (Side::New, i) = at
                && let Some(o) = self.pairs.old[i]
            {
                cover((Side::Old, o), kind);
            }
        }
        for steps in [&mut old, &mut new] {
            let mut on = [0; 2];
            for step in steps {
                on = [on[0] + step[0], on[1] + step[1]];
                *step = on;
            }
        }
        let mut outside: Vec<Place> = Vec::new();
        // The last place's side and the line after it, past blank ones.
        let mut next = None;
        for (half, at) in self.changed(hunks) {
            let line = half.text.line(at);
            if line.trim_ascii().is_empty() {
                next = next
                    .filter(|&n| n == (half.side, at))
                    .map(|_| (half.side, at + 1));
                continue;
            }
            let [marked, types] = (if half.side == Side::Old { &old } else { &new })[at];
            // A closing brace says nothing a type's members don't.
            if marked > 0 || (types > 0 && last_word(line).is_none()) {
                continue;
            }
            match outside.last_mut() {
                Some(last) if next == Some((half.side, at)) => last.lines.end = at + 1,
                _ => outside.push(Place {
                    side: half.side,
                    lines: at..at + 1,
                }),
            }
            next = Some((half.side, at + 1));
        }
        outside
    }

    /// Those `listed` as items, of `hunks`' file in `group`.
    fn items(
        &self,
        listed: &FxHashMap<At, Option<At>>,
        hunks: &[Hunk],
        group: Group,
        mut declarations: Option<&mut Vec<Uncut>>,
    ) -> Option<Vec<Item>> {
        let mut order: Vec<At> = listed.keys().copied().collect();
        order.sort_by_key(|&at| {
            let s = self.shape(at);
            let line = match at.0 {
                Side::New => s.lines.start,
                Side::Old => new_line(hunks, s.lines.start),
            };
            (
                line,
                at.0 == Side::New,
                s.bytes.start,
                Reverse(s.bytes.end),
                at.1,
            )
        });
        let mut members: FxHashMap<Option<At>, Vec<At>> = FxHashMap::default();
        for &at in order.iter().rev() {
            members.entry(listed[&at]).or_default().push(at);
        }
        let sights = [self.old.sights(), self.new.sights()];
        let mut items: Vec<Item> = Vec::with_capacity(order.len());
        // The next ones last, each with its parent's index.
        let mut left: Vec<(At, Option<usize>)> = Vec::new();
        let mut push = |left: &mut Vec<_>, parent: Option<At>, index: Option<usize>| {
            let members = members.remove(&parent).unwrap_or_default();
            left.extend(members.into_iter().map(|at| (at, index)));
        };
        push(&mut left, None, None);
        while let Some((at, parent)) = left.pop() {
            push(&mut left, Some(at), Some(items.len()));
            let (s, mark) = (self.shape(at), self.mark_of(at));
            let (nth, was) = match at.0 {
                Side::New => (self.pairs.new_nth[at.1], self.pairs.old[at.1]),
                Side::Old => (self.pairs.old_nth[at.1], Some(at.1)),
            };
            in_time(self.until)?;
            let mut hash = TextHash::new();
            let add = |hash: &mut TextHash, half: &Half, s: &Shape| match s.own {
                Some(own) if s.shared => hash.add_hash(own),
                _ => hash.add(half.whole(s)),
            };
            if let Some(was) = was {
                add(&mut hash, self.old, &self.old.shapes[was]);
            }
            if at.0 == Side::New {
                if was.is_some() {
                    hash.part();
                }
                add(&mut hash, self.new, s);
            }
            let half = match at.0 {
                Side::Old => self.old,
                Side::New => self.new,
            };
            let printed = (half.definition(at.1).iter()).filter(|b| !b.is_ascii_whitespace());
            if let Some(out) = declarations.as_deref_mut()
                && matches!(mark, Some(Mark::DeclarationChanged | Mark::Removed))
                && !s.test
                && let Some(was) = was
            {
                let old = (self.old, &self.old.shapes[was]);
                let new = (at.0 == Side::New).then_some((self.new, s));
                out.push(Declaration::new(items.len(), old, new));
            }
            let seen = sights[usize::from(at.0 == Side::New)][at.1];
            items.push(Item {
                id: Id {
                    container: s.container.as_deref().map(Box::from),
                    kind: s.kind,
                    name: s.name.as_str().into(),
                    nth,
                },
                mark,
                place: Place {
                    side: at.0,
                    lines: s.lines.clone(),
                },
                test: group == Group::Code && s.test,
                marked_test: s.test,
                parent,
                hash: hash.0,
                // Of a statement with other names, its own part is little.
                long: !s.shared && (s.lines.len() >= 3 || printed.take(40).count() == 40),
                body: new_body(mark, s, half),
                named: s.named,
                renames: s.original.is_some(),
                twin: s.twin,
                facts: match was.map(|was| &self.old.shapes[was]) {
                    Some(old) if at.0 == Side::New => {
                        Facts(Facts::of(s, half).0 | self.edits(old, s))
                    }
                    _ => Facts::of(s, half),
                },
                seen,
                exported: seen::exports(half, s, seen),
                within: half.enclosing(at.1),
            });
        }
        Some(items)
    }
}

/// Where the last letter or digit of `text` is, if it's more than braces
/// and other punctuation.
fn last_word(text: &[u8]) -> Option<usize> {
    (text.iter()).rposition(|b| b.is_ascii_alphanumeric() || !b.is_ascii())
}

/// Where old line `line` is on the new side, or would be.
fn new_line(hunks: &[Hunk], line: usize) -> usize {
    let after = hunks.partition_point(|h| h.old_start <= line);
    let Some(hunk) = after.checked_sub(1).map(|i| &hunks[i]) else {
        return line;
    };
    let end = hunk.old_start + hunk.old_len;
    if line >= end {
        return hunk.new_start + hunk.new_len + (line - end);
    }
    let first = hunk.lines.partition_point(|l| l.old < line);
    (hunk.lines[first..].iter())
        .find(|l| l.kind != LineKind::Added)
        .map_or(hunk.new_start, |l| l.new)
}

#[cfg(test)]
pub(crate) mod tests;
