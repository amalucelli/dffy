//! What's plain from a change itself: facts, each a kind and every place it
//! was seen at, so that a person can check each. What can't be told for
//! sure is apart from that.
//!
//! A file's [`Evidence`] is read from its diff alone, and [`Overview`] joins
//! what's read of each: a line that only moved has come in one file and
//! gone in another.
//!
//! Being wrong costs more than leaving one out. What's a fact is in a table
//! of the kinds and languages that were proven, [`proof`].
//!
//! To add a kind:
//! 1. Add it to [`Kind`], where it's to be listed.
//! 2. Say where it is: in [`reader`] for what's plain from a side's syntax,
//!    or [`powers`] for what its code can do, each [`Sign`] with a key
//!    that's the same where it only moved, or in [`Overview::sure`] for what
//!    takes more than the file.
//! 3. Prove it, as [`proof`] says.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher as _};
use std::ops::Range;

use gix::bstr::{BStr, BString, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use super::{LITTLE, Overview, places};
use crate::diff::LineKind;
use crate::git::{FileDiff, Status};
use crate::highlight::{self, MAX_TAGS_BYTES, Registry, TAGS_PARSE_BUDGET, tested};
use crate::navigate::{Manifest, Needed, is_major, kept_out, says_generated};
use crate::outline::{Codebase, Group, Place, Reach, Uses};
use crate::view::Side;

mod builds;
mod cases;
mod contract;
mod powers;
mod proof;
mod reader;

use cases::Case;
pub(super) use powers::has_secret;
use reader::Reader;
pub(super) use reader::line_text;

/// What was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A test is gone, and isn't seen somewhere else or under another name.
    /// That none is seen to be gone doesn't say that none is: a test may
    /// lose its cases, or be written as none that's known.
    TestRemoved,
    /// A test is gone, and others may check the same: new ones, in any
    /// file, or any that the change gives its words to. New ones that are
    /// one to fifty that are gone or fewer don't count.
    TestReplaced,
    /// A test isn't run any more, or is new and isn't.
    TestSkipped,
    /// Only this test runs of those beside it.
    TestFocused,
    /// A test that stays expects something else: [`Seen::about`] is the
    /// assertion that was there, unless it's kept in a file.
    AnswerChanged,
    /// A test that stays checks less.
    AssertionRemoved,
    /// A test is new.
    TestAdded,
    /// A step of what checks the code is gone.
    StepRemoved,
    /// A check may fail now and stop nothing, or isn't run.
    CheckOff,
    /// A linter, a type checker or coverage lets more pass.
    RuleLoosened,
    /// A migration drops a table or a column.
    Dropped,
    /// A migration deletes rows.
    RowsDeleted,
    /// A migration changes a table.
    TableChanged,
    /// A migration adds a table.
    TableAdded,
    // From here to `Timed` is what the code can do: a new one of those goes
    // among them, for `Kind::is_power`.
    /// A key is written out, as whoever gives it out writes those: no
    /// [`Seen`] of any kind has more than the start of it.
    Secret,
    /// Code talks to a host that no other code does: [`Seen::about`] is
    /// the host.
    HostFirst,
    /// Code talks to a host that other code may too, which is the same.
    Host,
    /// Code reads a setting from the environment that no other does:
    /// [`Seen::about`] is its name.
    SettingFirst,
    /// Code reads a setting that other code may too, which is the same.
    Setting,
    /// Code starts a program that no other does: [`Seen::about`] is its
    /// name.
    ProgramFirst,
    /// Code starts a program that other code may too, which is the same.
    Program,
    /// Code starts a program that something else names.
    ProgramBuilt,
    /// Code has a shell run a command.
    Shell,
    /// Code writes a file.
    FileWritten,
    /// Code deletes files.
    FileDeleted,
    /// Code changes who may use a file.
    PermissionChanged,
    /// Code runs text as code.
    TextRun,
    /// Code puts text in a page as HTML.
    HtmlUnescaped,
    /// Code turns off something that keeps it safe, as no other does:
    /// [`Seen::about`] is what that's called.
    SafetyOffFirst,
    /// Code turns off something that other code may too, which is the same.
    SafetyOff,
    /// A secret is made with what others can guess.
    WeakSecret,
    /// SQL is joined from text and something else.
    SqlJoined,
    /// There's a new route that requests come in by: [`Seen::about`] is it.
    RouteAdded,
    /// Code takes connections.
    Listens,
    /// Code sets a cookie.
    CookieSet,
    /// Code goes on beside the rest.
    Background,
    /// Code runs when some time has passed, most often again and again.
    Timed,
    /// Something that other packages could use of a published one is gone.
    PublicRemoved,
    /// A description in a format made for what others send or get changed:
    /// Protocol Buffers', `OpenAPI`'s, GraphQL's schema, a JSON Schema.
    /// Each file is seen once, at the first line that changes.
    ContractDescribed,
    /// JSON that a test reads changed: a test names the file.
    ContractPinned,
    /// What other packages see of one changed, by its language's rules: a
    /// Go package's names that start with a capital, or what a published
    /// Rust crate's root and its public modules, or a published JavaScript
    /// package's entry, declare public.
    ContractExported,
    /// A package is depended on that wasn't: [`Seen::about`] is its name,
    /// with the version asked for.
    DependencyAdded,
    /// A package isn't depended on any more: [`Seen::about`] is its name.
    DependencyRemoved,
    /// Another version of a package is, which may break what uses it:
    /// [`Seen::about`] is its name, with both.
    DependencyMoved,
    /// A new function is another's copy, word for word: [`Seen::about`] is
    /// where that one is.
    Copied,
    /// The same, but for what it calls things.
    CopiedRenamed,
    /// New code that nothing in the repository names.
    Unused,
    /// A function the change adds or changes that no test names, of all
    /// the tests there are. One that a test reaches only through code of its
    /// own file isn't, nor one that may run unnamed. [`Seen::about`] is its
    /// name. Its places are in the order to look at them: those that other
    /// files' changed code uses first, then those that have a new power in
    /// them, then the longest.
    Untested,
    /// An error is thrown away.
    ErrorDropped,
    /// Code that crashes the program, or isn't written yet.
    Crash,
    /// A warning is silenced, outside tests.
    Silenced,
    /// The same, in tests.
    SilencedInTests,
    /// Something left to do: a TODO, a FIXME or an XXX.
    Todo,
    /// What prints or stops a program for who writes it.
    DebugPrint,
    /// Several lines of code commented out.
    CommentedOut,
    /// Existing code that other code relies on does something else, where
    /// no build tells of it.
    ChangedSilently,
    /// A declaration changed or went: [`Seen::text`] is what it was, and
    /// [`Seen::about`] what it is.
    DeclarationChanged,
    /// Code came from another file as it was, which could be a change of
    /// its own: [`Seen::about`] is that file.
    Moved,
}

impl Kind {
    /// Whether it's something the code can do now: a host it talks to, a
    /// program it runs, files it writes, and the like.
    #[must_use]
    pub fn is_power(self) -> bool {
        (Self::Secret..=Self::Timed).contains(&self)
    }
}

/// A place where something was seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// Its file, by the path it has in the change.
    pub path: BString,
    /// The side it's on: the old one for what's gone.
    pub side: Side,
    /// The lines, 0-based.
    pub lines: Range<usize>,
    /// What's on them, on one line, cut at 200 characters.
    pub text: Box<str>,
    /// What else there's to say of it.
    pub about: Option<Box<str>>,
}

/// A kind with every place it was seen at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// What was seen.
    pub kind: Kind,
    /// Where, each once, by path and line. There's one at least.
    pub places: Vec<Seen>,
}

/// What's plain from a change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sure {
    /// Each kind that was seen, once, in their order.
    pub facts: Vec<Fact>,
    /// What's worth a look, and may be nothing. A kind is among both when
    /// it's a fact in some of the languages it was seen in.
    pub look: Vec<Fact>,
    /// The groups of parts that the change could have been a change each
    /// of, as indices in [`Overview::parts`]: no import joins one's with
    /// another's, whichever way. Worth a look: they may go together all
    /// the same. Two groups at least, or none.
    pub apart: Vec<Vec<usize>>,
    /// The files that couldn't be read, as indices in
    /// [`Overview::files`]: the rest says nothing of them.
    pub unread: Vec<usize>,
    /// All the code there is was read for it. Without that it says nothing
    /// of dependencies, copies, code that's of no use, what other packages
    /// could use, and code that changed silently.
    pub whole: bool,
}

impl Sure {
    /// What it says of the files whose paths `keep` takes, `files` being the
    /// change's: each fact with its places in them, and none with no place
    /// there. Which parts could have been a change each is of the change as
    /// a whole, so it says none.
    #[must_use]
    pub fn only(&self, files: &[super::File], keep: impl Fn(&BStr) -> bool) -> Self {
        let of = |facts: &[Fact]| -> Vec<Fact> {
            let kept = facts.iter().map(|fact| Fact {
                kind: fact.kind,
                places: (fact.places.iter())
                    .filter(|seen| keep(seen.path.as_ref()))
                    .cloned()
                    .collect(),
            });
            kept.filter(|fact| !fact.places.is_empty()).collect()
        };
        Self {
            facts: of(&self.facts),
            look: of(&self.look),
            apart: Vec::new(),
            unread: (self.unread.iter().copied())
                .filter(|&file| files.get(file).is_some_and(|f| keep(f.path.as_ref())))
                .collect(),
            whole: self.whole,
        }
    }
}

/// How many lines a part that could be a change of its own has at least.
const LEAST_APART: usize = 50;

/// What's plain from a file's diff.
#[derive(Debug, Default)]
pub struct Evidence {
    /// The file's, by name.
    language: Box<str>,
    /// On either side, by line.
    signs: Vec<Sign>,
    /// The tests that the old side alone has, and the new.
    cases: [Vec<(Case, Seen)>; 2],
    /// The hashes of the words, and the hosts, on the lines of code it adds,
    /// each with how many times it's there.
    added: FxHashMap<u64, u32>,
    /// What each side says it depends on, where it's a manifest.
    manifests: [Option<Listed>; 2],
    /// Where it pins a contract, as a description or a Go package's names.
    contract: Option<Sign>,
    /// Where what it declares public changes, which pins a contract where
    /// it's a published package's entry.
    exports: Option<Sign>,
    /// Where it changes, if it's JSON, which pins a contract where a test
    /// reads it.
    data: Option<Sign>,
    unread: bool,
}

/// The packages that a manifest lists.
#[derive(Debug)]
struct Listed {
    own: Vec<String>,
    /// [`Manifest::caret`].
    caret: bool,
    /// Each with what's on its line.
    needs: Vec<(Needed, Box<str>)>,
}

impl Listed {
    fn of(manifest: Manifest, reader: &Reader) -> Self {
        let needs = manifest.needs.into_iter().map(|of| {
            let text = line_text(reader.text, of.line);
            (of, text)
        });
        Self {
            own: manifest.own,
            caret: manifest.caret,
            needs: needs.collect(),
        }
    }
}

/// Something on a side of a file.
#[derive(Debug)]
struct Sign {
    kind: Kind,
    side: Side,
    lines: Range<usize>,
    text: Box<str>,
    /// What's the same on the other side, if it's there.
    key: u64,
    /// Which of the diff's hunks it's in.
    hunk: usize,
    about: Option<Box<str>>,
}

impl Evidence {
    /// Of `diff`'s file. It parses each side, so it's work for a worker
    /// thread. Of a file that a program wrote, or that's there for a test to
    /// read, only whether it pins a contract is said.
    #[must_use]
    pub fn of(diff: &FileDiff, registry: &Registry) -> Self {
        if diff.change.status == Status::Unmerged || diff.too_large {
            return Self {
                unread: true,
                ..Self::default()
            };
        }
        if diff.binary || diff.hunks.is_empty() {
            return Self::default();
        }
        // What a program wrote or a test reads may pin one too.
        let described = contract::described(diff);
        let mut out = Self::read(diff, registry);
        out.data = described.is_none().then(|| contract::data(diff)).flatten();
        out.contract = described.or_else(|| out.contract.take());
        out
    }

    /// [`Evidence::of`] a file that has lines to read, but for a contract.
    fn read(diff: &FileDiff, registry: &Registry) -> Self {
        let path: &BStr = diff.change.path.as_ref();
        if cases::is_answer(path) {
            return Self::of_answer(diff);
        }
        // A file that was there isn't what only the change says it is. A new
        // one may not be either, which `File::marked` says.
        let mut sides = [&diff.old, &diff.new].into_iter();
        let generated = sides.all(|text| text.is_empty() || says_generated(text.bytes()));
        if kept_out(path) || is_fixture(path) || generated {
            return Self::default();
        }
        let mut out = Self::of_sides(diff, registry);
        // A Go package's are all others see, published or not.
        let exports = contract::exports(diff, &out.language);
        if &*out.language == "go" {
            out.contract = exports;
        } else {
            out.exports = exports;
        }
        out
    }

    /// The same, of a file that's neither generated nor there for a test.
    fn of_sides(diff: &FileDiff, registry: &Registry) -> Self {
        let path: &BStr = diff.change.path.as_ref();
        let paths = [diff.change.old_path(), path];
        let groups = paths.map(|path| Group::of(path, registry));
        let languages = [(paths[0], &diff.old), (paths[1], &diff.new)]
            .map(|(path, text)| registry.detect(path, text.bytes()));
        let names = languages.map(|of| of.map_or("", highlight::Language::name));
        let mut readers =
            [(Side::Old, &diff.old, 0), (Side::New, &diff.new, 1)].map(|(side, text, i)| {
                let of = (paths[i], names[i]);
                Reader::new(side, of, text, changed(diff, side))
            });
        let mut out = Self {
            language: (if diff.new.is_empty() {
                names[0]
            } else {
                names[1]
            })
            .into(),
            ..Self::default()
        };
        let sides = [diff.old.bytes(), diff.new.bytes()];
        let marks = (0..2).any(|side| cases::may_mark(sides[side], names[side]));
        let (groups, mut trees) = marked(groups, marks, sides, languages);
        let tested =
            (0..2).any(|side| cases::may_have(paths[side], sides[side], names[side], groups[side]));
        let mut found = [Vec::new(), Vec::new()];
        // The new side has code that its grammar can't read.
        let mut errors = false;
        for (reader, group) in readers.iter_mut().zip(groups) {
            reader.tests = group == Group::Tests;
            reader.aside = is_aside(reader.path);
            reader.apart = reader.tests || powers::is_apart(reader.path);
            builds::read(reader, reader.path, diff.old.bytes());
            reader.secrets();
        }
        builds::compare_floors(&mut readers, path);
        out.manifests = [0, 1].map(|side| {
            Manifest::of(paths[side], readers[side].text).map(|of| Listed::of(of, &readers[side]))
        });
        for side in 0..2 {
            let reader = &mut readers[side];
            reader.migrates = is_migration(paths[side], reader.text.bytes());
            let Some(language) = languages[side].filter(|_| !reader.text.is_empty()) else {
                continue;
            };
            let tests = tested && language.has_tags();
            let says =
                language.name() != "markdown" && (reader.may_say() || reader.may_have_secrets());
            if !tests && !says {
                continue;
            }
            let text = reader.text.bytes();
            let tree = trees[side].take().unwrap_or_else(|| parse(language, text));
            let Some(tree) = tree else {
                // One side alone would have all it has be new.
                out.unread = true;
                return out;
            };
            errors = tree.root_node().has_error();
            reader.program = is_program(paths[side], text);
            reader.read(&tree);
            if tested && language.has_tags() {
                found[side] = cases::cases(reader, &tree);
            }
        }
        if languages[1].is_some_and(highlight::Language::has_tags) {
            out.added = cases::added_words(&readers[1]);
        }
        let mut left = cases::compare(&mut readers, found);
        if errors {
            // One that's there may not be seen.
            let text = readers[1].text.bytes();
            left[0].retain(|case| !case.is_named_in(&readers[0], text));
        }
        for (side, cases) in left.into_iter().enumerate() {
            let reader = &readers[side];
            let seen = cases.into_iter().map(|case| {
                let seen = Seen {
                    path: path.to_owned(),
                    side: reader.side,
                    lines: case.lines.clone(),
                    text: case.text(reader),
                    about: None,
                };
                (case, seen)
            });
            out.cases[side].extend(seen);
        }
        for mut reader in readers {
            reader.signs.sort_by_key(|sign| sign.lines.start);
            for sign in &mut reader.signs {
                sign.hunk = diff.hunks.partition_point(|hunk| {
                    let start = match sign.side {
                        Side::Old => hunk.old_start,
                        Side::New => hunk.new_start,
                    };
                    start <= sign.lines.start
                });
            }
            out.signs.append(&mut reader.signs);
        }
        out
    }

    /// Of `diff`'s file, which a test's answer is held to.
    fn of_answer(diff: &FileDiff) -> Self {
        let starts = [&diff.old, &diff.new].map(cases::answer_start);
        let sides = [Side::Old, Side::New].map(|side| changed(diff, side));
        let answers = |side: usize| sides[side].iter().find(|&&line| line >= starts[side]);
        // Under another name it's another test's.
        let name = |path: &BStr| path.rsplit(|&b| b == b'/').next().map(<[u8]>::to_vec);
        let there = !diff.old.is_empty()
            && !diff.new.is_empty()
            && name(diff.change.old_path()) == name(diff.change.path.as_ref());
        let line = match (there, answers(1), answers(0)) {
            (false, ..) | (_, None, None) => return Self::default(),
            (_, Some(&line), _) => line,
            (_, None, Some(_)) => starts[1].min(diff.new.len() - 1),
        };
        Self {
            language: proof::ANSWER.into(),
            signs: vec![Sign {
                kind: Kind::AnswerChanged,
                side: Side::New,
                lines: line..line + 1,
                text: line_text(&diff.new, line),
                key: hash(&diff.change.path),
                hunk: 0,
                about: None,
            }],
            ..Self::default()
        }
    }
}

/// The lines of side `side` that `diff` changes, ascending.
fn changed(diff: &FileDiff, side: Side) -> Vec<usize> {
    let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
    let lines = lines.filter_map(|line| match (side, line.kind) {
        (Side::Old, LineKind::Removed) => Some(line.old),
        (Side::New, LineKind::Added) => Some(line.new),
        _ => None,
    });
    lines.collect()
}

/// Whether the file at `path` is there for a test to read: in Go's
/// `testdata`, which the go tool leaves out.
fn is_fixture(path: &BStr) -> bool {
    let folders = path.rsplitn(2, |&b| b == b'/').nth(1).unwrap_or_default();
    folders.split(|&b| b == b'/').any(|of| of == b"testdata")
}

/// Whether the file at `path`, `text`, is SQL that a migration tool runs to
/// change a database, by where the tool keeps it or what it says at its
/// top: golang-migrate's `*.up.sql`, Flyway's `V…__*.sql` and `R__*.sql`,
/// Prisma's `migrations/*/migration.sql`, Diesel's `migrations/*/up.sql`,
/// sqlx's `migrations/<version>_*.sql`, and goose's, dbmate's, sql-migrate's
/// and Liquibase's by their markers.
fn is_migration(path: &BStr, text: &[u8]) -> bool {
    const MARKERS: [&[u8]; 4] = [
        b"-- +goose Up",
        b"-- migrate:up",
        b"-- +migrate Up",
        b"--liquibase formatted sql",
    ];
    let mut parts = path.rsplit(|&b| b == b'/');
    let name = parts.next().unwrap_or_default();
    let (folder, above) = (parts.next(), parts.next());
    let Some(stem) = name.strip_suffix(b".sql") else {
        return false;
    };
    let digit = |of: &[u8]| of.first().is_some_and(u8::is_ascii_digit);
    let flyway = (name.starts_with(b"V") && digit(&stem[1..])) || name.starts_with(b"R__");
    let flyway = flyway && stem.find(b"__").is_some();
    let sqlx = folder == Some(b"migrations") && digit(stem) && stem.contains(&b'_');
    let kept = above == Some(b"migrations") && matches!(name, b"migration.sql" | b"up.sql");
    let head = &text[..text.len().min(4096)];
    let marked = MARKERS.iter().any(|marker| head.find(marker).is_some());
    stem.ends_with(b".up") || flyway || sqlx || kept || marked
}

/// Whether the Rust file at `path` shows how to use a package, or runs only
/// where it's built: Cargo's `examples` and `build.rs`.
fn is_aside(path: &BStr) -> bool {
    let mut parts = path.rsplit(|&b| b == b'/');
    let name = parts.next().unwrap_or_default();
    name.ends_with(b".rs") && (name == b"build.rs" || parts.any(|of| of == b"examples"))
}

/// The syntax tree of `text`, in `language`, when it's read in time.
fn parse(language: &highlight::Language, text: &[u8]) -> Option<tree_sitter::Tree> {
    (text.len() <= MAX_TAGS_BYTES)
        .then(|| highlight::parse_tree(language, text, TAGS_PARSE_BUDGET, None))
        .flatten()
}

/// The trees of a file's sides, the old and the new.
type Trees = [Option<Option<tree_sitter::Tree>>; 2];

/// The sides' `groups`, by their paths, with code that a test framework
/// marks tests on either side ([`tested`]) as tests, as its outline says.
/// The sides, `texts` in `languages`, are read for it when either has the
/// marks' words, by `marks`, and those trees come with it, so that each side
/// is parsed once.
fn marked(
    groups: [Group; 2],
    marks: bool,
    texts: [&[u8]; 2],
    languages: [Option<&highlight::Language>; 2],
) -> ([Group; 2], Trees) {
    let (mut marked, mut trees): (bool, Trees) = (false, [None, None]);
    for side in (0..2).filter(|_| marks && groups.contains(&Group::Code)) {
        let text = texts[side];
        let language = languages[side]
            .filter(|of| of.has_tags() && !text.is_empty() && tested::marks_tests(of.name()));
        let Some(language) = language else {
            continue;
        };
        let tree = parse(language, text);
        marked |=
            (tree.as_ref()).is_some_and(|tree| tested::has_tests(tree, text, language.name()));
        trees[side] = Some(tree);
    }
    let groups = groups.map(|group| match group {
        Group::Code if marked => Group::Tests,
        group => group,
    });
    (groups, trees)
}

/// Whether the file at `path`, `text`, is a program people run in a
/// terminal, which may print as it likes: a script run by the program its
/// first line names, a Go `main` package, or Cargo's `src/main.rs` and
/// `src/bin`.
fn is_program(path: &BStr, text: &[u8]) -> bool {
    let cargo = path.ends_with(b"src/main.rs") || path.find(b"src/bin/").is_some();
    text.starts_with(b"#!") || cargo || text.lines().any(|line| line == b"package main")
}

/// A hash of `text`, its whitespace left out.
fn hash(text: &[u8]) -> u64 {
    let mut hasher = FxHasher::default();
    for &b in text.iter().filter(|b| !b.is_ascii_whitespace()) {
        hasher.write_u8(b);
    }
    hasher.finish()
}

impl Overview {
    /// Takes in what's plain from the file at `path`, one of those listed.
    pub fn witness(&mut self, path: BString, evidence: Evidence) {
        if self.by_path.contains_key(&path) {
            self.evidence.insert(path, evidence);
        }
    }

    /// What's plain from the change, as far as its files are in, by what
    /// `uses`, of the same files, and `codebase`, of the new side, say.
    #[must_use]
    pub fn sure(&self, uses: &Uses, codebase: Option<&Codebase>) -> Sure {
        let mut files: Vec<(&BStr, &Evidence)> = (self.evidence.iter())
            .map(|(path, evidence)| (path.as_bstr(), evidence))
            .collect();
        files.sort_unstable_by_key(|(path, _)| *path);
        let signs = plain(&files).into_iter().map(|(path, sign)| {
            let first = codebase.and_then(|codebase| first(sign, &files, codebase));
            let seen = Seen {
                path: path.to_owned(),
                side: sign.side,
                lines: sign.lines.clone(),
                text: sign.text.clone(),
                about: sign.about.clone(),
            };
            (first.unwrap_or(sign.kind), seen)
        });
        let mut found: Vec<(Kind, Seen)> = signs.collect();
        let kinds = [Kind::TestRemoved, Kind::TestReplaced, Kind::TestAdded];
        for (kind, seen) in kinds.into_iter().zip(tests_left(&files)) {
            found.extend(seen.into_iter().map(|seen| (kind, seen)));
        }
        found.extend(self.worth_a_look(uses, codebase));
        let seen = |path: &BStr, sign: &Sign| Seen {
            path: path.to_owned(),
            side: sign.side,
            lines: sign.lines.clone(),
            text: sign.text.clone(),
            about: None,
        };
        for (path, evidence) in &files {
            found.extend((evidence.contract.iter()).map(|sign| (sign.kind, seen(path, sign))));
        }
        let mut used_elsewhere = FxHashSet::default();
        if let Some(codebase) = codebase {
            found.extend(dependencies(&files, codebase));
            found.extend(self.of_code(uses, codebase, &mut used_elsewhere));
            for (path, evidence) in &files {
                let exports = evidence.exports.as_ref();
                let exported = exports.filter(|_| codebase.is_entry(path));
                let read = evidence.data.as_ref();
                let read = read.filter(|_| codebase.is_read_by_tests(path));
                for sign in exported.into_iter().chain(read) {
                    found.push((sign.kind, seen(path, sign)));
                }
            }
        }
        for (_, seen) in &mut found {
            for text in std::iter::once(&mut seen.text).chain(&mut seen.about) {
                if let Cow::Owned(masked) = powers::masked(text) {
                    *text = masked.into();
                }
            }
        }
        untested_in_order(&mut found, &used_elsewhere);
        let (facts, look) = found.into_iter().partition(|(kind, seen)| {
            let evidence = self.evidence.get(&seen.path);
            proof::is_sure(*kind, evidence.map_or("", |of| &of.language))
        });
        let unread = files.iter().filter(|(_, evidence)| evidence.unread);
        Sure {
            facts: by_kind(facts),
            look: by_kind(look),
            apart: self.apart(),
            unread: unread.map(|(path, _)| self.by_path[*path]).collect(),
            whole: codebase.is_some(),
        }
    }

    /// What changed that may break something: the code that changed
    /// silently and the declarations that changed. And what only moved.
    fn worth_a_look(&self, uses: &Uses, codebase: Option<&Codebase>) -> Vec<(Kind, Seen)> {
        let mut out: Vec<(Kind, Seen)> = Vec::new();
        for of in uses.silent(codebase) {
            if places::is_relied_on(&of) && self.is_code(of.path) {
                out.push((
                    Kind::ChangedSilently,
                    Seen {
                        path: of.path.to_owned(),
                        side: of.place.side,
                        lines: of.place.lines,
                        text: of.id.name.clone(),
                        about: None,
                    },
                ));
            }
        }
        for of in uses.came().into_iter().filter(|of| self.is_code(of.path)) {
            let from = of.from.to_string().into();
            out.push((Kind::Moved, self.definition(of.path, of.place, Some(from))));
        }
        for of in self.breaks(uses).list {
            let first = of.of[0];
            out.push((
                Kind::DeclarationChanged,
                Seen {
                    path: of.path.to_owned(),
                    side: first.place.side,
                    lines: first.place.lines.clone(),
                    text: first.declaration.old.clone(),
                    about: first.declaration.new.clone(),
                },
            ));
        }
        out
    }

    /// [`Sure::apart`].
    fn apart(&self) -> Vec<Vec<usize>> {
        let parts = self.parts();
        let all: usize = parts.iter().map(|part| part.added + part.removed).sum();
        let mut groups: Vec<Vec<usize>> = (0..parts.len())
            .filter(|&i| !parts[i].place.is_empty())
            .map(|i| vec![i])
            .collect();
        for arrow in self.arrows.all(&self.map()) {
            let of = |part: usize| groups.iter().position(|group| group.contains(&part));
            if let (Some(a), Some(b)) = (of(arrow.from), of(arrow.to))
                && a != b
            {
                let joined = groups.swap_remove(a.max(b));
                groups[a.min(b)].extend(joined);
            }
        }
        // Where none of a group's files is seen to import any, nothing says
        // what it has to do with the others.
        let told = |group: &Vec<usize>| {
            let files = group.iter().flat_map(|&part| &parts[part].files);
            let mut paths = files.map(|&file| self.files[file].path.as_bstr());
            let lines = group
                .iter()
                .map(|&part| parts[part].added + parts[part].removed);
            let lines: usize = lines.sum();
            lines >= LEAST_APART.max(all / LITTLE) && paths.any(|path| self.arrows.has_any(path))
        };
        groups.retain(told);
        for group in &mut groups {
            group.sort_unstable();
        }
        groups.sort_unstable();
        if groups.len() > 1 { groups } else { Vec::new() }
    }
}

/// What was `found`, each kind once, in their order. The places of each are
/// by path and line, but for [`Kind::Untested`]'s, which stay as they are.
fn by_kind(found: Vec<(Kind, Seen)>) -> Vec<Fact> {
    let mut kinds: BTreeMap<Kind, Vec<Seen>> = BTreeMap::new();
    for (kind, seen) in found {
        kinds.entry(kind).or_default().push(seen);
    }
    (kinds.into_iter())
        .map(|(kind, mut places)| {
            if kind != Kind::Untested {
                places.sort_by(|a, b| (&a.path, a.lines.start).cmp(&(&b.path, b.lines.start)));
            }
            Fact { kind, places }
        })
        .collect()
}

/// Puts what no test names among `found` in the order to look at it: what
/// other files use, as `used` has them by path and first line, then what has
/// a new power of `found` in it, then the longest.
fn untested_in_order(found: &mut Vec<(Kind, Seen)>, used: &FxHashSet<(BString, usize)>) {
    let all: Vec<(Kind, Seen)> = found
        .extract_if(.., |(kind, _)| *kind == Kind::Untested)
        .collect();
    let powers: Vec<&Seen> = (found.iter())
        .filter(|(kind, seen)| kind.is_power() && seen.side == Side::New)
        .map(|(_, seen)| seen)
        .collect();
    let has_power = |seen: &Seen| {
        (powers.iter()).any(|of| of.path == seen.path && seen.lines.contains(&of.lines.start))
    };
    let mut untested: Vec<(bool, bool, Seen)> = (all.into_iter())
        .map(|(_, seen)| {
            let is_used = used.contains(&(seen.path.clone(), seen.lines.start));
            (is_used, has_power(&seen), seen)
        })
        .collect();
    untested.sort_by(|(used_a, power_a, a), (used_b, power_b, b)| {
        let key = |used: bool, power: bool, seen: &Seen| {
            let at = (seen.path.clone(), seen.lines.start);
            (!used, !power, std::cmp::Reverse(seen.lines.len()), at)
        };
        key(*used_a, *power_a, a).cmp(&key(*used_b, *power_b, b))
    });
    found.extend(
        untested
            .into_iter()
            .map(|(.., seen)| (Kind::Untested, seen)),
    );
}

impl Overview {
    /// A definition of the file at `path`, new or gone.
    fn definition(&self, path: &BStr, place: Place, about: Option<Box<str>>) -> Seen {
        let reading = self.read.get(path);
        let text = reading.and_then(|reading| reading.first.get(&place.lines.start));
        Seen {
            path: path.to_owned(),
            side: place.side,
            lines: place.lines,
            text: text.cloned().unwrap_or_default(),
            about,
        }
    }

    /// What all the code there is, `codebase`, says of the change's, by
    /// what `uses` has of it. Of what no test names, those that other files
    /// use go in `elsewhere`, by path and first line.
    fn of_code(
        &self,
        uses: &Uses,
        codebase: &Codebase,
        elsewhere: &mut FxHashSet<(BString, usize)>,
    ) -> Vec<(Kind, Seen)> {
        let mut out: Vec<(Kind, Seen)> = Vec::new();
        let written = |path: &BStr| {
            let file = self.by_path.get(path).map(|&file| &self.files[file]);
            file.is_some_and(|file| !file.generated)
        };
        for of in uses.copied(codebase).iter().filter(|of| written(of.path)) {
            let kind = if of.exact {
                Kind::Copied
            } else {
                Kind::CopiedRenamed
            };
            let about = format!("{}:{}", of.of, of.lines.start + 1).into();
            out.push((
                kind,
                self.definition(of.path, of.place.clone(), Some(about)),
            ));
        }
        for of in uses.unused(codebase).iter().filter(|of| written(of.path)) {
            out.push((
                Kind::Unused,
                self.definition(of.path, of.place.clone(), None),
            ));
        }
        for of in uses.reached(Some(codebase)) {
            // One that only its own file's code uses is a part of what that
            // does, which is tested by its name. A test's call may be of
            // another by the name and still be of this one.
            let untested = match of.reach {
                Reach::No => true,
                Reach::Through => of.elsewhere,
                Reach::Directly | Reach::Unknown => false,
            } && !codebase.is_named_in_tests(&of.id.name);
            if untested && written(of.path) && self.is_code(of.path) {
                if uses.files_using(of.path, of.item) > 0 {
                    elsewhere.insert((of.path.to_owned(), of.place.lines.start));
                }
                let name = Some(of.id.name.clone());
                let mut seen = self.definition(of.path, of.place, name);
                // Only a new one's first line is kept.
                if seen.text.is_empty() {
                    seen.text.clone_from(&of.id.name);
                }
                out.push((Kind::Untested, seen));
            }
        }
        for (path, reading) in &self.read {
            let path = path.as_bstr();
            for (item, place, declaration) in reading.withdrawn() {
                if codebase.is_published(path) && uses.moved(path, item).is_none() {
                    let mut seen = self.definition(path, place.clone(), None);
                    seen.text = declaration.old.clone();
                    out.push((Kind::PublicRemoved, seen));
                }
            }
        }
        out
    }
}

/// The packages that `files` start or stop depending on, or depend on
/// another version of, each once. One that a manifest of `codebase` that
/// the change leaves alone depends on neither comes nor goes.
fn dependencies(files: &[(&BStr, &Evidence)], codebase: &Codebase) -> Vec<(Kind, Seen)> {
    let listed = |side: usize| {
        let files = files.iter();
        files.filter_map(move |(path, of)| Some((*path, of.manifests[side].as_ref()?)))
    };
    let own: FxHashSet<&str> = (listed(0).chain(listed(1)))
        .flat_map(|(_, of)| of.own.iter().map(String::as_str))
        .collect();
    let needs = |side: usize| {
        let all = listed(side).flat_map(|(path, of)| of.needs.iter().map(move |of| (path, of)));
        all.filter(|(_, (of, _))| !own.contains(&*of.name))
    };
    let changed = |path: &BStr| files.binary_search_by_key(&path, |(path, _)| *path).is_ok();
    let elsewhere = |name: &str| codebase.needs(name, &changed);
    let mut out: Vec<(Kind, Seen)> = Vec::new();
    let mut add = |kind, side, path: &BStr, of: &(Needed, Box<str>), about: Option<String>| {
        let seen = Seen {
            path: path.to_owned(),
            side,
            lines: of.0.line..of.0.line + 1,
            text: of.1.clone(),
            about: about.map(Into::into),
        };
        out.push((kind, seen));
    };
    for (kind, side) in [(Kind::DependencyAdded, 1), (Kind::DependencyRemoved, 0)] {
        let there: FxHashSet<&str> = needs(1 - side).map(|(_, (of, _))| &*of.name).collect();
        let mut seen = there.clone();
        for (path, of) in needs(side) {
            if seen.insert(&of.0.name) && !elsewhere(&of.0.name) {
                let version = of.0.version.as_ref().filter(|_| side == 1);
                let about = match version {
                    Some(version) => format!("{} {version}", of.0.name),
                    None => of.0.name.clone(),
                };
                let side = if side == 1 { Side::New } else { Side::Old };
                add(kind, side, path, of, Some(about));
            }
        }
    }
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    for (path, is) in listed(1) {
        let Some((_, was)) = listed(0).find(|(file, _)| *file == path) else {
            continue;
        };
        // It may be depended on in several versions.
        let versions = |of: &'_ Listed, name: &str| -> Vec<String> {
            let all = of.needs.iter().filter(|(of, _)| of.name == name);
            all.filter_map(|(of, _)| of.version.clone()).collect()
        };
        for of in is.needs.iter().filter(|(of, _)| !own.contains(&*of.name)) {
            let name = &*of.0.name;
            let (olds, news) = (versions(was, name), versions(is, name));
            let Some(new) = of.0.version.as_ref().filter(|new| !olds.contains(new)) else {
                continue;
            };
            let old = olds.iter().find(|old| !news.contains(old));
            if let Some(old) = old.filter(|old| is_major(old, new, is.caret))
                && seen.insert(name)
            {
                let about = format!("{name} {old} {new}");
                add(Kind::DependencyMoved, Side::New, path, of, Some(about));
            }
        }
    }
    out
}

/// The tests of `files` that are gone, those that are but may be others
/// there now, and those that are new: not those that went to another file.
fn tests_left(files: &[(&BStr, &Evidence)]) -> [Vec<Seen>; 3] {
    let all = |side: usize| {
        let files = files.iter().enumerate();
        files.flat_map(move |(file, (_, of))| of.cases[side].iter().map(move |case| (file, case)))
    };
    let cases = [0, 1].map(|side| {
        let cases = all(side).enumerate();
        let cases = cases.map(|(at, (file, (case, _)))| case.placed(at, file));
        cases.collect()
    });
    let (_, [old, new]) = cases::paired(cases);
    let seen = [0, 1].map(|side| all(side).map(|(_, (_, seen))| seen).collect::<Vec<_>>());
    let added = files.iter().flat_map(|(_, of)| of.added.keys());
    let added: FxHashSet<u64> = added.copied().collect();
    let (mut replaced, mut removed): (Vec<Case>, Vec<Case>) =
        (old.into_iter()).partition(|case| case.joined || case.is_made_of(&added));
    // One written anew may share nothing with the one that's gone. Each may
    // be one that's gone, and no more than one in fifty may be wrong.
    if 50 * new.len() > removed.len() {
        replaced.append(&mut removed);
    }
    let told = |cases: Vec<Case>, side: usize| {
        let seen = cases.iter().map(|case| seen[side][case.at].clone());
        seen.collect()
    };
    [told(removed, 0), told(replaced, 0), told(new, 1)]
}

/// What `sign` is when no code of `codebase`, but for what `files` add,
/// does the same.
fn first(sign: &Sign, files: &[(&BStr, &Evidence)], codebase: &Codebase) -> Option<Kind> {
    let (kind, word) = powers::first(sign.kind, sign.about.as_deref()?)?;
    let word = word.as_bytes();
    let added = files.iter().filter_map(|(_, of)| of.added.get(&hash(word)));
    let added: u32 = added.sum();
    (codebase.times(word) == Some(added)).then_some(kind)
}

/// A sign, and the index of the file it's of.
type Of<'a> = (usize, &'a Sign);

/// The signs of `files` that the change brings: those on the side that
/// counts for their kind that aren't on the other too, in any file or
/// where its lines changed. One that's told by its name is there once.
fn plain<'a>(files: &[(&'a BStr, &'a Evidence)]) -> Vec<(&'a BStr, &'a Sign)> {
    let all = files.iter().enumerate();
    let all = all.flat_map(|(file, (_, evidence))| evidence.signs.iter().map(move |of| (file, of)));
    let counts = |sign: &Sign| sign.side == cases::side(sign.kind);
    let (named, all): (Vec<Of>, Vec<Of>) = all.partition(|(_, sign)| powers::is_named(sign.kind));
    let (mut named, there): (Vec<Of>, Vec<Of>) = named.into_iter().partition(|(_, s)| counts(s));
    let mut there: FxHashSet<(Kind, u64)> =
        (there.iter().map(|(_, of)| (of.kind, of.key))).collect();
    named.retain(|(_, sign)| there.insert((sign.kind, sign.key)));
    let (new, old): (Vec<Of>, Vec<Of>) = all.into_iter().partition(|(_, sign)| counts(sign));
    let [old, new] = less([old, new], |_, sign| (sign.kind, sign.key));
    let [_, new] = less([old, new], |file, sign| (sign.kind, file, sign.hunk));
    new.into_iter()
        .chain(named)
        .map(|(file, sign)| (files[file].0, sign))
        .collect()
}

/// What's left of both once each of `old` took one of `new` with the same
/// `key`.
fn less<K: Eq + Hash>(
    [old, mut new]: [Vec<Of<'_>>; 2],
    key: impl Fn(usize, &Sign) -> K,
) -> [Vec<Of<'_>>; 2] {
    let mut there: FxHashMap<K, Vec<Of>> = FxHashMap::default();
    for (file, sign) in old {
        there.entry(key(file, sign)).or_default().push((file, sign));
    }
    new.retain(|(file, sign)| {
        let same = there.get_mut(&key(*file, sign));
        same.and_then(Vec::pop).is_none()
    });
    [there.into_values().flatten().collect(), new]
}

#[cfg(test)]
mod tests;
