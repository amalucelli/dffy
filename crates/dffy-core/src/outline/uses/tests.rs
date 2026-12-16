use std::fmt::Write as _;

use super::super::tests::{GRAMMARS, diff};
use super::*;

/// The files of a diff, each with its outline.
#[derive(Default)]
pub(super) struct Files {
    pub(super) uses: Uses,
    outlines: std::collections::BTreeMap<String, Outline>,
}

impl Files {
    pub(super) fn of(files: &[(&str, &str, &str)]) -> Self {
        let mut out = Self::default();
        for &(path, old, new) in files {
            out.put(path, old, new);
        }
        out
    }

    fn put(&mut self, path: &str, old: &str, new: &str) {
        let diff = diff(path, old, new);
        let none = std::time::Duration::MAX;
        let outline = Outline::within(&diff, &GRAMMARS, none, none).expect("the query compiles");
        let mentions = Mentions::of(&diff, &outline, &GRAMMARS);
        self.uses.put(path.into(), &outline, mentions);
        self.outlines.insert(path.to_owned(), outline);
    }

    fn remove(&mut self, path: &str) {
        self.uses.remove(path.into());
        self.outlines.remove(path);
    }

    /// The item called `name` in `path`.
    fn item(&self, path: &str, name: &str) -> usize {
        (self.outlines[path].items.iter())
            .position(|item| &*item.id.name == name)
            .unwrap_or_else(|| panic!("no {name} in {path}"))
    }

    /// Who uses `name` of `path`, each as `path item`.
    fn used_by(&self, path: &str, name: &str) -> Vec<String> {
        self.users(path, self.item(path, name))
    }

    fn users(&self, path: &str, item: usize) -> Vec<String> {
        (self.uses.used_by(path.into(), item).iter())
            .map(|user| {
                let by = user.item.map_or("outside", |i| {
                    &self.outlines[&user.path.to_string()].items[i].id.name
                });
                format!("{} {by}", user.path)
            })
            .collect()
    }

    fn ambiguous(&self, path: &str, name: &str) -> bool {
        (self.uses).is_ambiguous(path.into(), self.item(path, name))
    }

    /// The names that show first in `path`.
    fn first(&self, path: &str) -> Vec<&str> {
        let outline = &self.outlines[path];
        (outline.items.iter())
            .zip(self.uses.shown_first(path.into(), outline))
            .filter(|(_, first)| *first)
            .map(|(item, _)| &*item.id.name)
            .collect()
    }

    /// Where `name` of `path` moved to or from.
    fn moved(&self, path: &str, name: &str) -> Option<String> {
        self.moved_item(path, self.item(path, name))
    }

    fn moved_item(&self, path: &str, item: usize) -> Option<String> {
        let other = self.uses.moved(path.into(), item)?;
        let side = if other.place.side == Side::New {
            '+'
        } else {
            '-'
        };
        let (start, end) = (other.place.lines.start + 1, other.place.lines.end);
        let there = &self.outlines[&other.path.to_string()].items[other.item];
        assert_eq!(there.place, other.place);
        Some(format!("{} {side}{start}-{end}", other.path))
    }

    /// Everything the uses answer.
    fn answers(&self) -> String {
        let mut out = String::new();
        for (path, outline) in &self.outlines {
            let first = self.uses.shown_first(path.as_str().into(), outline);
            for (i, item) in outline.items.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "{path} {:?}: by {:?}, ambiguous {}, still used {}, moved {:?}, first {}",
                    item.id,
                    self.users(path, i),
                    self.uses.is_ambiguous(path.as_str().into(), i),
                    self.uses.still_used(path.as_str().into(), i),
                    self.moved_item(path, i),
                    first[i],
                );
            }
            let _ = writeln!(out, "{:?}", self.uses.digest(path.as_str().into()));
        }
        for of in self.uses.reached(None) {
            let _ = writeln!(out, "{of:?}");
        }
        out
    }
}

/// `enum Review` of this repository's commit 2e5b9f1, and who uses it.
const REVIEW: (&str, &str, &str) = (
    "src/plugin.rs",
    "",
    "pub enum Review {
    Auto,
    Named(String),
}

impl Review {
    fn pick(&self) -> bool {
        matches!(self, Review::Auto)
    }
}

fn setting() -> Review {
    Review::Auto
}
",
);

#[test]
fn an_item_knows_who_uses_it() {
    let files = Files::of(&[
        REVIEW,
        (
            "src/lib.rs",
            "fn run() {\n    a();\n}\n",
            "use plugin::Review;\n\nfn run() {\n    start(Review::Auto, Review::Auto);\n}\n",
        ),
        (
            "src/cli.rs",
            "use crate::plugin::Review;\n\nfn parse() {}\n\nfn other() {\n    Review;\n}\n",
            "use crate::plugin::Review;\n\nfn parse() -> Review {}\n\nfn other() {\n    Review;\n}\n",
        ),
    ]);
    assert_eq!(
        files.used_by("src/plugin.rs", "Review"),
        [
            "src/cli.rs parse",
            "src/lib.rs run",
            "src/lib.rs outside",
            "src/plugin.rs setting",
        ]
    );
    assert_eq!(files.used_by("src/cli.rs", "parse"), [""; 0]);
}

/// Code uses only what its language lets it name: none of a Rust module's
/// private items outside it, nor what another file names alike that it
/// doesn't import, and a macro's call calls no function. The shapes of this
/// repository's `overview/sure/cases.rs` and the files around it.
#[test]
fn code_uses_only_what_its_language_lets_it_name() {
    let cases = (
        "crates/core/src/overview/sure/cases.rs",
        "",
        "pub(super) struct Case;

struct Made;

fn is_test(text: &[u8]) -> bool {
    true
}

fn assert(x: u8) -> Made {
    Made
}

pub(super) fn cases() -> Case {
    assert(1);
    assert!(is_test(b\"\"));
    Case
}
",
    );
    let path = cases.0;
    let files = Files::of(&[
        cases,
        (
            "crates/core/src/overview/sure.rs",
            "",
            "mod cases;\n\nuse cases::Case;\n\nfn tests_left() -> Case {\n    cases::cases()\n}\n",
        ),
        (
            "crates/core/src/navigate.rs",
            "",
            "pub(crate) fn is_test(path: &str) -> bool {\n    true\n}\n",
        ),
        (
            "crates/core/src/outline.rs",
            "",
            "use crate::navigate::is_test;\n\nfn of(path: &str) -> bool {\n    is_test(path)\n}\n",
        ),
        (
            "crates/core/src/outline/tests.rs",
            "",
            "#[test]\nfn works() {\n    assert!(true);\n    assert(1);\n}\n",
        ),
        (
            "crates/core/tests/api.rs",
            "",
            "use core::*;\n\n#[test]\nfn api() {\n    assert(1);\n}\n",
        ),
        (
            "crates/app/src/review/groups.rs",
            "",
            "struct Made;\n\nfn turn_to() -> Made {\n    Made\n}\n",
        ),
        (
            "crates/core/src/overview/sure/cases/tests.rs",
            "",
            "use super::*;\n\nfn made() {\n    let _ = Made;\n}\n",
        ),
        ("crates/graph/src/columns.rs", "", "pub struct Columns;\n"),
        (
            "crates/app/src/page.rs",
            "",
            "use crate::columns::Columns;\n\nmod tests;\n\nfn page() -> Columns {\n    let tests = 1;\n    Columns\n}\n",
        ),
    ]);
    let here = |item: &str| format!("{path} {item}");
    assert_eq!(files.used_by(path, "assert"), [here("cases")]);
    assert_eq!(files.used_by(path, "is_test"), [here("cases")]);
    assert_eq!(
        exactly(&files, path, "Made"),
        [
            "crates/core/src/overview/sure/cases/tests.rs made",
            &here("assert"),
        ]
    );
    // A path from the code's own crate, and a module's name alone.
    assert_eq!(
        files.used_by("crates/graph/src/columns.rs", "Columns"),
        [""; 0]
    );
    assert_eq!(files.used_by("crates/app/src/page.rs", "tests"), [""; 0]);
    assert_eq!(
        files.used_by(path, "Case"),
        [
            "crates/core/src/overview/sure.rs tests_left",
            "crates/core/src/overview/sure.rs outside",
            &here("cases"),
        ]
    );
    assert_eq!(
        files.used_by(path, "cases"),
        ["crates/core/src/overview/sure.rs tests_left"]
    );
    assert_eq!(
        files.used_by("crates/core/src/navigate.rs", "is_test"),
        [
            "crates/core/src/outline.rs of",
            "crates/core/src/outline.rs outside"
        ]
    );
    for name in ["assert", "is_test", "Made", "Case"] {
        assert!(!files.ambiguous(path, name), "{name}");
    }
}

/// Each language's own rules of who sees a name: Go's lowercase names are
/// their package's, a module script's names that it doesn't export are its
/// own, and so are a `private` member and C's `static`.
#[test]
fn each_language_says_who_sees_a_name() {
    let files = Files::of(&[
        ("a/x.go", "", "package a\n\nfunc helper() {}\n"),
        ("a/y.go", "", "package a\n\nfunc Y() {\n\thelper()\n}\n"),
        ("b/z.go", "", "package b\n\nfunc Z() {\n\thelper()\n}\n"),
        (
            "src/a.ts",
            "",
            "export function shown() {}\nfunction hidden() {}\n",
        ),
        (
            "src/b.ts",
            "",
            "import { shown } from './a';\nexport function b() {\n  shown();\n  hidden();\n}\n",
        ),
        (
            "A.java",
            "",
            "class A {\n  private void hidden() {}\n  public void shown() {}\n}\n",
        ),
        (
            "B.java",
            "",
            "class B {\n  void b(A a) {\n    a.hidden();\n    a.shown();\n  }\n}\n",
        ),
        ("a.c", "", "static int hidden(void)\n{\n\treturn 1;\n}\n"),
        ("b.c", "", "int b(void)\n{\n\treturn hidden();\n}\n"),
        ("src/k.ts", "", "export const afterStatusCodes = [1];\n"),
        (
            "src/l.ts",
            "",
            "export function l(options) {\n  options.retry.afterStatusCodes = [2];\n}\n",
        ),
    ]);
    // A member of a value is no module's top.
    assert_eq!(files.used_by("src/k.ts", "afterStatusCodes"), [""; 0]);
    assert_eq!(files.used_by("a/x.go", "helper"), ["a/y.go Y"]);
    assert_eq!(files.used_by("src/a.ts", "hidden"), [""; 0]);
    assert_eq!(
        files.used_by("src/a.ts", "shown"),
        ["src/b.ts b", "src/b.ts outside"]
    );
    assert_eq!(files.used_by("A.java", "hidden"), [""; 0]);
    assert_eq!(files.used_by("A.java", "shown"), ["B.java b"]);
    assert_eq!(files.used_by("a.c", "hidden"), [""; 0]);
}

/// Who uses `name` of `path`, each as `path item`, with a `!` after one
/// that's matched by name.
fn exactly(files: &Files, path: &str, name: &str) -> Vec<String> {
    let item = files.item(path, name);
    (files.uses.used_by(path.into(), item).iter())
        .zip(files.users(path, item))
        .map(|(user, named)| format!("{named}{}", if user.exact { "" } else { "!" }))
        .collect()
}

/// A use that its language's rules pin to one definition is that one's
/// alone: through an import, a path, a type's member or `self`. Another
/// definition of the name doesn't share it then.
#[test]
fn a_use_pinned_to_its_definition_is_exact() {
    let files = Files::of(&[
        (
            "src/cases.rs",
            "",
            "struct Assert;

impl Assert {
    fn of(x: u8) -> Self {
        Self::check();
        Assert
    }

    fn check() {}
}

fn assert() {
    Assert::of(1);
}
",
        ),
        (
            "src/outline.rs",
            "",
            "pub struct Group;\n\nimpl Group {\n    pub fn of(path: &str) -> Self {\n        Group\n    }\n}\n",
        ),
        (
            "src/review.rs",
            "",
            "use crate::outline::Group;\n\nfn kind() {\n    Group::of(\"a\");\n}\n",
        ),
        (
            "src/other.rs",
            "",
            "fn other(x: Thing) {\n    x.of(1);\n}\n",
        ),
        ("src/f.rs", "", "pub fn diff() {}\n"),
        (
            "src/g.rs",
            "use crate::f::diff;\n",
            "use crate::f::diff;\n\nfn g() {\n    let diff = 1;\n    go(diff);\n}\n",
        ),
        (
            "src/page.rs",
            "",
            "pub struct Page {\n    looked: u8,\n}\n\nimpl Page {\n    fn looked(&self) -> u8 {\n        1\n    }\n\n    fn look(&self) -> u8 {\n        self.looked + 1\n    }\n}\n",
        ),
        (
            "src/h.rs",
            "",
            "use crate::diff::Hunk;\n\nfn h() {\n    let diff = |x: u8| x;\n    diff(1);\n}\n",
        ),
    ]);
    // A local's, though the function is imported; a module's in a path; a
    // closure's; a field's.
    assert_eq!(exactly(&files, "src/f.rs", "diff"), [""; 0]);
    assert_eq!(exactly(&files, "src/page.rs", "looked"), [""; 0]);
    assert_eq!(
        exactly(&files, "src/cases.rs", "of"),
        ["src/cases.rs assert"]
    );
    assert_eq!(
        exactly(&files, "src/cases.rs", "check"),
        ["src/cases.rs of"]
    );
    assert_eq!(
        exactly(&files, "src/outline.rs", "of"),
        ["src/review.rs kind"]
    );
    assert_eq!(
        exactly(&files, "src/outline.rs", "Group"),
        ["src/review.rs kind", "src/review.rs outside"]
    );
    for path in ["src/cases.rs", "src/outline.rs"] {
        let of = files.item(path, "of");
        assert_eq!(files.uses.sharing(path.into(), of), 0, "{path}");
    }
}

/// Where the language's rules don't tell, a use is matched by name, and a
/// name others have is shared with those that use may mean.
#[test]
fn a_use_nothing_pins_may_mean_any_it_sees() {
    let resolve =
        |of: &str| format!("pub struct {of};\nimpl {of} {{\n    pub fn resolve(&self) {{}}\n}}\n");
    let files = Files::of(&[
        ("src/a.rs", "", &resolve("A")),
        ("src/b.rs", "", &resolve("B")),
        (
            "src/c.rs",
            "",
            "use crate::a::A;\nuse crate::b::B;\n\nfn c(a: &A, b: &B) {\n    a.resolve();\n}\n",
        ),
        (
            "src/d.rs",
            "",
            "use crate::a::A;\n\nfn d(a: &A) {\n    A::resolve(a);\n}\n",
        ),
    ]);
    assert_eq!(
        exactly(&files, "src/a.rs", "resolve"),
        ["src/c.rs c!", "src/d.rs d"]
    );
    assert_eq!(exactly(&files, "src/b.rs", "resolve"), ["src/c.rs c!"]);
    let sharing = |path: &str| files.uses.sharing(path.into(), files.item(path, "resolve"));
    assert_eq!((sharing("src/a.rs"), sharing("src/b.rs")), (1, 1));
}

/// Each language whose imports go to definition reads pins a use through
/// them: one names the other file's definition, and none of the same name
/// elsewhere.
#[test]
fn an_import_pins_a_use_in_each_language() {
    let open = |path: &'static str, text: &'static str| (path, "", text);
    let files = Files::of(&[
        open("src/a.ts", "export function open() {}\n"),
        open("src/b.ts", "export function open() {}\n"),
        open(
            "src/c.ts",
            "import { open } from './a';\nexport function c() {\n  open();\n}\n",
        ),
        open("lib/index.ts", "export { open } from '../src/b';\n"),
        open(
            "lib/d.ts",
            "import { open } from './index';\nexport function d() {\n  open();\n}\n",
        ),
        open("p/a.py", "def open():\n    pass\n"),
        open("p/b.py", "def open():\n    pass\n"),
        open("p/c.py", "from .a import open\n\ndef c():\n    open()\n"),
        (
            "p/m.py",
            "class C:\n    def __init__(self):\n        pass\n",
            "class C:\n    def __init__(self):\n        self.run = 1\n",
        ),
        open("p/n.py", "import p.m as m\n\ndef n(c: m.C):\n    m.run()\n"),
        open("store/a.go", "package store\n\nfunc Open() {}\n"),
        open("file/a.go", "package file\n\nfunc Open() {}\n"),
        open(
            "cmd/main.go",
            "package main\n\nimport \"example.com/m/store\"\n\nfunc main() {\n\tstore.Open()\n}\n",
        ),
        open(
            "src/a/Store.java",
            "package a;\n\npublic class Store {\n  public static void open() {}\n}\n",
        ),
        open(
            "src/b/Store.java",
            "package b;\n\npublic class Store {\n  public static void open() {}\n}\n",
        ),
        open(
            "src/c/User.java",
            "package c;\n\nimport a.Store;\n\npublic class User {\n  void use() {\n    Store.open();\n  }\n}\n",
        ),
    ]);
    assert_eq!(
        exactly(&files, "src/a.ts", "open"),
        ["src/c.ts c", "src/c.ts outside"]
    );
    assert_eq!(
        exactly(&files, "src/b.ts", "open"),
        ["lib/d.ts d", "lib/d.ts outside"]
    );
    assert_eq!(
        exactly(&files, "p/a.py", "open"),
        ["p/c.py c", "p/c.py outside"]
    );
    assert_eq!(exactly(&files, "p/b.py", "open"), [""; 0]);
    // What a module has is no class's member.
    assert_eq!(exactly(&files, "p/m.py", "run"), [""; 0]);
    assert_eq!(exactly(&files, "store/a.go", "Open"), ["cmd/main.go main"]);
    assert_eq!(exactly(&files, "file/a.go", "Open"), [""; 0]);
    assert_eq!(
        exactly(&files, "src/a/Store.java", "open"),
        ["src/c/User.java use"]
    );
    assert_eq!(exactly(&files, "src/b/Store.java", "open"), [""; 0]);
}

/// A file the diff adds shows first what it gives other files: what they
/// use and what its language exports. What only it can use comes after.
#[test]
fn a_new_files_surface_shows_first() {
    let files = Files::of(&[
        (
            "src/a.rs",
            "",
            "pub struct Shown;\n\nstruct Hidden;\n\npub(crate) fn used() {}\n\nfn helper() -> Hidden {\n    Hidden\n}\n",
        ),
        (
            "src/b.rs",
            "fn b() {}\n",
            "use crate::a::used;\n\nfn b() {\n    used();\n}\n",
        ),
        (
            "src/c.ts",
            "",
            "export function shown() {}\nfunction own() {}\nexport function uses() {\n  own();\n}\n",
        ),
    ]);
    assert_eq!(files.first("src/a.rs"), ["Shown", "used"]);
    assert_eq!(files.first("src/c.ts"), ["shown", "uses"]);
    assert_eq!(files.first("src/b.rs"), [""; 0]);
}

/// What a file of code has for its tests: its tests, by its language's
/// rules, and what only they use. Go's, Python's and a script's tests live
/// in test files of their own, so in a file of code what's named like one
/// isn't.
#[test]
fn a_code_files_tests_are_told_apart() {
    let files = Files::of(&[
        (
            "src/lib.rs",
            "",
            "pub fn code() {}\n\nfn helper() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn it_works() {\n        helper();\n    }\n}\n",
        ),
        ("a/x.go", "", "package a\n\nfunc TestX(t *testing.T) {}\n"),
        (
            "a/x_test.go",
            "",
            "package a\n\nfunc TestY(t *testing.T) {}\n",
        ),
        ("p/a.py", "", "def test_x():\n    pass\n"),
        (
            "src/a.ts",
            "",
            "export function shown() {}\ndescribe('a', () => {\n  it('works', () => {});\n});\n",
        ),
    ]);
    let for_tests = |path: &str, name| files.uses.is_for_tests(path.into(), files.item(path, name));
    for name in ["tests", "it_works", "helper"] {
        assert!(for_tests("src/lib.rs", name), "{name}");
    }
    assert!(!for_tests("src/lib.rs", "code"));
    assert!(!for_tests("a/x.go", "TestX"));
    assert!(!for_tests("a/x_test.go", "TestY"));
    assert!(!for_tests("p/a.py", "test_x"));
    assert!(!for_tests("src/a.ts", "shown"));
}

/// A type listed for its members, which didn't change itself, is for the
/// tests only when they are: not one that only tests name while other code
/// uses its changed field, in any language.
#[test]
fn a_type_listed_for_its_members_goes_with_them() {
    let files = Files::of(&[
        (
            "src/lib.rs",
            "pub struct Said {\n    pub gone: u8,\n}\n\npub struct Kept {\n    pub n: u8,\n}\n",
            "pub struct Said {\n    pub gone: u16,\n}\n\npub struct Kept {\n    pub n: u16,\n}\n",
        ),
        (
            "src/b.rs",
            "fn b() {}\n",
            "fn b() -> u16 {\n    load().gone\n}\n",
        ),
        (
            "tests/api.rs",
            "",
            "use demo::{Kept, Said};\n\nfn said() -> Said {\n    Said::default()\n}\n\nfn kept() -> u16 {\n    Kept::default().n\n}\n",
        ),
        (
            "web/said.ts",
            "export class Said {\n  gone = 1;\n}\n",
            "export class Said {\n  gone = 2;\n}\n",
        ),
        (
            "web/b.ts",
            "",
            "export function b() {\n  return load().gone;\n}\n",
        ),
        (
            "web/said.test.ts",
            "",
            "import { Said } from './said';\nit('says', () => {\n  new Said();\n});\n",
        ),
    ]);
    let for_tests = |path: &str, name| files.uses.is_for_tests(path.into(), files.item(path, name));
    assert!(!for_tests("src/lib.rs", "Said"));
    assert!(!for_tests("src/lib.rs", "gone"));
    assert!(for_tests("src/lib.rs", "Kept"));
    assert!(for_tests("src/lib.rs", "n"));
    assert!(!for_tests("web/said.ts", "Said"));
}

/// A comment or a string may name anything, and one may start lines before
/// the diff does.
#[test]
fn a_name_in_a_comment_or_a_string_is_no_use() {
    let long = "/*\n a\n b\n c\n d\n e\n f\n g\n */\nint x;\n";
    let files = Files::of(&[
        ("a.c", "", "int frob(void)\n{\n\treturn 1;\n}\n"),
        (
            "b.c",
            long,
            &long
                .replace(" g\n", " g frob\n */ int y = \"frob\"; /*\n")
                .replace("x;", "x; // frob"),
        ),
        ("c.c", "", "int c(void)\n{\n\treturn frob();\n}\n"),
    ]);
    assert_eq!(files.used_by("a.c", "frob"), ["c.c c"]);
}

/// Some of its lines won't stay.
#[test]
fn a_conflicted_file_uses_nothing() {
    let mut diff = diff("a.rs", "", "fn a() {\n    frob();\n}\n");
    diff.change.status = Status::Unmerged;
    let outline = Outline::of(&diff, &GRAMMARS).expect("the query compiles");
    let mut files = Files::of(&[("b.rs", "", "fn frob() {}\n")]);
    let mentions = Mentions::of(&diff, &outline, &GRAMMARS);
    files.uses.put("a.rs".into(), &outline, mentions);
    assert_eq!(files.used_by("b.rs", "frob"), [""; 0]);
}

#[test]
fn languages_that_do_not_see_each_other_share_no_names() {
    let files = Files::of(&[
        ("a.go", "", "package p\n\nfunc Frob() {}\n"),
        ("a.py", "", "def f():\n    Frob()\n"),
        ("a.js", "", "export function frob() {}\n"),
        ("b.ts", "", "function g() {\n  frob();\n}\n"),
        ("c.md", "", "Frob and frob.\n"),
    ]);
    assert_eq!(files.used_by("a.go", "Frob"), [""; 0]);
    assert_eq!(files.used_by("a.js", "frob"), ["b.ts g"]);
}

/// Nor does a type's member, wherever it is, use the type, or what's in a
/// type or a module use what's around it.
#[test]
fn an_item_is_not_used_by_itself() {
    let files = Files::of(&[
        (
            "a.rs",
            "",
            "struct Store;

impl Store {
    fn open() -> Store {
        Store
    }
}

fn again(n: u8) {
    again(n - 1)
}
",
        ),
        (
            "b.rs",
            "",
            "impl Store {\n    fn close(self) -> Store {\n        Store\n    }\n}\n",
        ),
    ]);
    assert_eq!(files.used_by("a.rs", "Store"), ["b.rs outside"]);
    assert_eq!(files.used_by("a.rs", "again"), [""; 0]);
}

/// Where several are declared on one line, each is declared there, and
/// what's after it may use it.
#[test]
fn a_name_is_not_used_where_it_is_declared() {
    for (path, new, used) in [
        (
            "a.js",
            "export const alpha = 1, beta = 2, gamma = 3;\n",
            [""; 0].as_slice(),
        ),
        ("a.js", "let alpha, beta;\n", &[]),
        ("a.js", "const alpha = 1; const beta = 2;\n", &[]),
        (
            "a.js",
            "const alpha = 1; function beta() {\n  go();\n}\n",
            &[],
        ),
        ("a.js", "const alpha = 1, beta = alpha;\n", &["alpha"]),
        ("a.go", "package a\n\nvar Alpha, Beta = 1, 2\n", &[]),
        ("a.c", "enum kind { ONE,\n\tALPHA, BETA,\n};\n", &[]),
    ] {
        let old = match path {
            "a.c" => "enum kind { ONE,\n};\n",
            "a.go" => "package a\n",
            _ => "\n",
        };
        let files = Files::of(&[(path, old, new)]);
        let items = &files.outlines[path].items;
        assert!(items.len() >= 2, "{new}: {items:?}");
        let found: Vec<&str> = (items.iter().enumerate())
            .filter(|(i, _)| !files.users(path, *i).is_empty())
            .map(|(_, item)| &*item.id.name)
            .collect();
        assert_eq!(found, used, "{new}");
    }
}

/// A file read before the one that defines what it uses needs no reading
/// again.
#[test]
fn a_definition_that_comes_later_has_its_uses() {
    let mut files = Files::of(&[
        ("a.rs", "", "fn a() {\n    late();\n}\n"),
        ("b.rs", "", "fn b() {}\n"),
    ]);
    files.put("b.rs", "", "fn late() {}\n");
    assert_eq!(files.used_by("b.rs", "late"), ["a.rs a"]);
    files.put("a.rs", "", "fn a() {}\n");
    assert_eq!(files.used_by("b.rs", "late"), [""; 0]);
}

/// The rest of a function that changed has to agree with a declaration that
/// did. It can't be using what's new.
#[test]
fn a_changed_function_uses_a_changed_declaration_on_lines_it_keeps() {
    let user =
        "fn run() {\n    early(1);\n    late();\n    one();\n}\n\nfn kept() {\n    early(2);\n}\n";
    let files = Files::of(&[
        (
            "a.rs",
            "fn early(x: u8) {}\n",
            "fn early(x: u16) {}\n\nfn late() {}\n",
        ),
        ("b.rs", user, &user.replace("one", "two")),
    ]);
    assert_eq!(files.used_by("a.rs", "early"), ["b.rs run"]);
    assert_eq!(files.used_by("a.rs", "late"), [""; 0]);
}

/// The attribute above an item is its.
#[test]
fn a_use_above_an_item_is_the_items() {
    let files = Files::of(&[
        ("a.py", "", "def cached(f):\n    return f\n"),
        (
            "b.py",
            "from a import cached\n",
            "from a import cached\nx = 1\n\n\n@cached\ndef f():\n    pass\n",
        ),
    ]);
    assert_eq!(files.used_by("a.py", "cached"), ["b.py f"]);
}

/// Who in `to`, a file's path and text, uses `name` of `from`.
fn uses(name: &str, from: (&str, &str), to: (&str, &str)) -> Vec<String> {
    let files = Files::of(&[(from.0, "", from.1), (to.0, "", to.1)]);
    let by = (0..files.outlines[from.0].items.len())
        .filter(|&i| &*files.outlines[from.0].items[i].id.name == name)
        .flat_map(|i| files.users(from.0, i));
    by.filter(|by| by.starts_with(to.0))
        .map(|by| by.rsplit(' ').next().unwrap_or_default().to_owned())
        .collect()
}

/// A local or a field may have a function's name. Where a call needs no
/// parentheses, or functions are passed on by name as in C, any mention of
/// one is a use.
#[test]
fn a_function_is_used_where_it_is_called() {
    let of = ("a.rs", "fn diff(x: u8) {}\n");
    for (line, want) in [
        ("diff(1);", true),
        ("crate::a::diff;", true),
        ("xs.map(a::diff);", true),
        ("let diff = 1; go(diff);", false),
        ("let x = Page { diff: 1 };", false),
        ("page.diff(1);", false),
        ("Page::diff(1);", false),
    ] {
        let text = format!("fn user() {{\n    {line}\n}}\n");
        let by = uses("diff", of, ("b.rs", &text));
        assert_eq!(!by.is_empty(), want, "{line}");
    }
    let c = "int user(void)\n{\n\tops.open = frob;\n}\n";
    assert_eq!(
        uses("frob", ("a.c", "int frob(void)\n{\n}\n"), ("b.c", c)),
        ["user"]
    );
    let rb = "def user\n  frob 1\nend\n";
    assert_eq!(
        uses("frob", ("a.rb", "def frob(x)\nend\n"), ("b.rb", rb)),
        ["user"]
    );
    let tsx = "import { Item } from './a';\nexport function Page() {\n  return <Item />;\n}\n";
    assert_eq!(
        uses(
            "Item",
            ("a.tsx", "export function Item() {\n  return 1;\n}\n"),
            ("b.tsx", tsx)
        ),
        ["Page", "outside"]
    );
}

/// Every type has a `get`, so it takes more than the name: the type's, or
/// one of several words.
#[test]
fn a_member_is_used_where_its_type_is_named() {
    let of = (
        "a.rs",
        "struct Store;\nimpl Store {\n    fn get(&self) {}\n    fn get_or_make(&self) {}\n}\n",
    );
    for (line, get, get_or_make) in [
        ("x.get(); x.get_or_make();", false, true),
        ("let x: Store = y; x.get(); x.get_or_make();", true, true),
        ("get(Store); get_or_make(Store);", false, false),
        ("Store.get; Store.get_or_make;", false, false),
    ] {
        let text = format!("fn user() {{\n    {line}\n}}\n");
        let by = |name| !uses(name, of, ("b.rs", &text)).is_empty();
        assert_eq!((by("get"), by("get_or_make")), (get, get_or_make), "{line}");
    }
    let same = "impl Store {\n    fn all(&self) {\n        self.get();\n    }\n}\n";
    assert_eq!(uses("get", of, ("b.rs", same)), ["all"]);
    // Where code names its own type's members bare.
    let java = (
        "A.java",
        "class A {\n  void get() {}\n  void b() {\n    get();\n  }\n}\n",
    );
    assert_eq!(uses("get", java, java), ["b"]);
    let variant = ("a.c", "enum kind {\n\tKIND_A,\n};\n");
    let diff = Files::of(&[
        ("a.c", "enum kind {\n};\n", variant.1),
        ("b.c", "", "int user(void)\n{\n\treturn KIND_A;\n}\n"),
    ]);
    assert_eq!(diff.used_by("a.c", "KIND_A"), ["b.c user"]);
}

/// Through its package or its module, where code names those.
#[test]
fn an_item_is_used_through_what_it_is_in() {
    let go = ("store/a.go", "package store\n\nfunc Open() {}\n");
    for (call, want) in [("store.Open()", true), ("file.Open()", false)] {
        let text = format!(
            "package b\n\nimport \"example.com/m/store\"\n\nfunc User() {{\n\t{call}\n}}\n"
        );
        assert_eq!(
            !uses("Open", go, ("b/b.go", &text)).is_empty(),
            want,
            "{call}"
        );
    }
    let py = ("p/store.py", "def open():\n    pass\n");
    for (call, want) in [("store.open()", true), ("path.open()", false)] {
        let text = format!("import p.store as store\n\n\ndef user():\n    {call}\n");
        assert_eq!(
            !uses("open", py, ("b.py", &text)).is_empty(),
            want,
            "{call}"
        );
    }
}

#[test]
fn a_name_two_items_carry_is_ambiguous() {
    let resolve =
        |of: &str| format!("struct {of};\nimpl {of} {{\n    fn resolve(&self) {{}}\n}}\n");
    let files = Files::of(&[
        ("a.rs", "", &resolve("A")),
        ("b.rs", "", &resolve("B")),
        ("c.rs", "struct Kind;\n", "enum Kind {}\n"),
        (
            "d.java",
            "",
            "class D {\n  void f(int a) {}\n  void f(long a) {}\n}\n",
        ),
        ("e.go", "", "package e\n\nfunc Kind() {}\n"),
        (
            "f.hpp",
            "",
            "class F {\n public:\n  F();\n  int find(int x);\n};\n",
        ),
        ("f.cpp", "", "int F::find(int x) {\n  return x;\n}\n"),
        (
            "u.rs",
            "",
            "fn u(a: A, b: B) -> Kind {\n    a.resolve();\n}\n",
        ),
        (
            "e.java",
            "",
            "class E {\n  void e(D d) {\n    d.f(1);\n  }\n}\n",
        ),
        ("g.cpp", "", "int g(F f) {\n  return f.find(1);\n}\n"),
    ]);
    assert!(files.ambiguous("a.rs", "resolve"));
    assert!(!files.ambiguous("a.rs", "A"));
    assert!(!files.ambiguous("c.rs", "Kind"));
    assert!(!files.ambiguous("d.java", "f"));
    assert!(!files.ambiguous("f.cpp", "find"));
}

/// An ambiguous name says how many other changes with it its uses may mean.
#[test]
fn an_ambiguous_name_counts_the_others_that_have_it() {
    let resolve =
        |of: &str| format!("struct {of};\nimpl {of} {{\n    fn resolve(&self) {{}}\n}}\n");
    let files = Files::of(&[
        ("a.rs", "", &resolve("A")),
        ("b.rs", "", &resolve("B")),
        ("c.rs", "", &resolve("C")),
        (
            "d.rs",
            "",
            "fn d(a: A, b: B, c: C) {\n    a.resolve();\n}\n",
        ),
    ]);
    let sharing = |path: &str, name: &str| files.uses.sharing(path.into(), files.item(path, name));
    assert_eq!(sharing("a.rs", "resolve"), 2);
    assert_eq!(sharing("a.rs", "A"), 0);
}

/// The re-export is another way to the definition, not another of its name.
/// One that renames gives its name to something else.
#[test]
fn a_re_export_does_not_make_its_definition_ambiguous() {
    let files = Files::of(&[
        (
            "a/one.rs",
            "",
            "pub struct One;\npub struct Two;\npub struct Three;\n",
        ),
        ("a.rs", "", "pub use one::One;\npub use one::Two;\n"),
        (
            "lib.rs",
            "",
            "pub use a::One;\npub use other::Four as Three;\n",
        ),
        ("b.rs", "", "struct Two;\n"),
        ("u.rs", "", "fn u(x: One, y: Two, z: Three) {}\n"),
    ]);
    assert!(!files.ambiguous("a/one.rs", "One"));
    assert!(files.ambiguous("a.rs", "One"));
    assert!(files.ambiguous("a/one.rs", "Two"));
    assert!(files.ambiguous("a/one.rs", "Three"));
}

/// Where a use's import leads through re-exports is as the files are now:
/// one taken out after it was asked leads nowhere.
#[test]
fn a_re_export_taken_out_no_longer_leads_to_it() {
    let mut files = Files::of(&[
        ("src/a/one.rs", "", "pub struct One;\n"),
        ("src/a.rs", "", "pub use one::One;\n"),
        ("src/u.rs", "", "use crate::a::One;\n\nfn u(x: One) {}\n"),
    ]);
    let exact = |files: &Files| {
        let item = files.item("src/a/one.rs", "One");
        let users = files.uses.used_by("src/a/one.rs".into(), item);
        users.iter().map(|user| user.exact).collect::<Vec<_>>()
    };
    assert_eq!(exact(&files), [true, true]);
    files.put("src/a.rs", "", "pub struct Other;\n");
    assert_eq!(exact(&files), [false, false]);
    files.put("src/a.rs", "", "pub use one::One;\n");
    assert_eq!(exact(&files), [true, true]);
}

/// Unless it's ambiguous: here a glob import's, which may be another's.
#[test]
fn a_new_item_another_file_uses_shows_first() {
    let mut files = Files::of(&[
        (REVIEW.0, "\n", REVIEW.2),
        (
            "src/lib.rs",
            "",
            "use crate::plugin::*;\nuse crate::more::*;\n\nfn run() {\n    start(Review::Auto);\n    helper();\n}\n\nfn helper() {}\n",
        ),
    ]);
    assert_eq!(files.first("src/plugin.rs"), ["Review"]);
    assert_eq!(files.first("src/lib.rs"), [""; 0]);
    files.put("src/more.rs", "", "pub struct Review;\n");
    assert_eq!(files.first("src/plugin.rs"), [""; 0]);
    files.remove("src/more.rs");
    files.remove("src/lib.rs");
    assert_eq!(files.first("src/plugin.rs"), [""; 0]);
}

/// Tests use most of what's new. What's only for tests, others of them
/// may.
#[test]
fn a_test_does_not_show_what_it_uses() {
    let files = Files::of(&[
        ("src/a.rs", "\n", "pub fn frob() {}\n"),
        (
            "src/b.rs",
            "",
            "#[cfg(test)]\nmod tests {\n    fn t() {\n        crate::a::frob();\n    }\n}\n",
        ),
        (
            "tests/b.rs",
            "",
            "use lib::*;\n\nfn t() {\n    frob();\n    common::helper();\n}\n",
        ),
        ("tests/common.rs", "", "pub fn helper() {}\n"),
    ]);
    assert_eq!(files.first("src/a.rs"), [""; 0]);
    assert_eq!(
        files.used_by("src/a.rs", "frob"),
        ["src/b.rs t", "tests/b.rs t"]
    );
    assert_eq!(files.first("tests/common.rs"), ["helper"]);
}

/// Something still calls what's gone, unless it's another of the name.
#[test]
fn added_code_may_still_use_a_removed_item() {
    let mut files = Files::of(&[
        ("a.rs", "fn gone() {}\nfn unused() {}\n", "\n"),
        ("b.rs", "", "fn b() {\n    gone();\n}\n"),
    ]);
    let still =
        |files: &Files, name| (files.uses).still_used("a.rs".into(), files.item("a.rs", name));
    assert!(still(&files, "gone"));
    assert!(!still(&files, "unused"));
    files.put("c.rs", "", "fn gone(x: u8) {}\n");
    assert!(!still(&files, "gone"));
}

/// Nothing has to change on the line that calls it, but the function it's in
/// does. What moved is called where it is now.
#[test]
fn a_changed_function_may_still_use_a_removed_item_on_lines_it_keeps() {
    let user =
        "fn bar() {\n    gone();\n    long();\n    first();\n}\n\nfn kept() {\n    other();\n}\n";
    let files = Files::of(&[
        (
            "a.rs",
            &format!("fn gone() {{}}\nfn other() {{}}\n{LONG}"),
            "\n",
        ),
        ("b.rs", user, &user.replace("first", "second")),
        ("c.rs", "\n", LONG),
    ]);
    let still = |name| (files.uses).still_used("a.rs".into(), files.item("a.rs", name));
    assert_eq!(files.used_by("a.rs", "gone"), ["b.rs bar"]);
    assert_eq!(
        ["gone", "other", "long"].map(still),
        [true, false, false],
        "gone, other, long"
    );
}

/// A type with two methods, which are any type's that's `named` so.
fn text_type(named: &str) -> String {
    format!(
        "struct {named}(String);

impl {named} {{
    fn is_empty(&self) -> bool {{
        self.0.is_empty()
    }}

    fn default() -> Self {{
        Self(String::new())
    }}
}}
"
    )
}

/// Another type's method is none of a removed one's, whatever its text. A
/// call is of the type its file names.
#[test]
fn a_removed_method_is_not_another_types() {
    let (text, zed) = (text_type("Text"), text_type("Zed"));
    for (user, still) in [
        (
            "fn b(text: &Text) {\n    text.is_empty();\n    Text::default();\n}\n",
            [true, true],
        ),
        (
            "fn b(zed: &Zed) {\n    zed.is_empty();\n    Zed::default();\n}\n",
            [false, false],
        ),
        ("fn b() {\n    a().is_empty();\n}\n", [true, false]),
    ] {
        let files = Files::of(&[
            ("b.rs", "", user),
            ("text.rs", &text, "\n"),
            ("zed.rs", "", &zed),
        ]);
        let methods = ["is_empty", "default"];
        let is = |name| (files.uses).still_used("text.rs".into(), files.item("text.rs", name));
        assert_eq!(methods.map(is), still, "{user}");
        assert_eq!(
            methods.map(|name| files.moved("text.rs", name)),
            [None, None]
        );
        assert_eq!(files.first("text.rs"), ["Text", "is_empty", "default"]);
    }
}

/// Of two that may be meant, neither is said to be.
#[test]
fn a_use_of_one_of_two_removed_items_is_of_the_one_it_seems_to_mean() {
    let files = Files::of(&[
        (
            "text.rs",
            &format!("{}fn gone() {{}}\n", text_type("Text")),
            "\n",
        ),
        (
            "zed.rs",
            &format!("{}fn gone() {{}}\n", text_type("Zed")),
            "\n",
        ),
        (
            "b.rs",
            "",
            "fn b(text: &Text) {\n    text.is_empty();\n    gone();\n}\n",
        ),
    ]);
    let still = |path: &str, name| (files.uses).still_used(path.into(), files.item(path, name));
    assert!(still("text.rs", "is_empty"));
    assert!(!still("zed.rs", "is_empty"));
    assert!(!still("text.rs", "gone"));
}

/// Its type has one in another file now.
#[test]
fn a_method_its_type_still_has_is_not_removed_from_under_its_uses() {
    let files = Files::of(&[
        (
            "a.rs",
            &text_type("Text"),
            "fn b(text: &Text) {\n    text.is_empty();\n}\n",
        ),
        (
            "text.rs",
            "",
            "struct Text;\nimpl Text {\n    fn is_empty(&self) -> bool {\n        true\n    }\n}\n",
        ),
    ]);
    assert_eq!(files.used_by("a.rs", "is_empty"), ["a.rs b"]);
    assert!(!(files.uses).still_used("a.rs".into(), files.item("a.rs", "is_empty")));
}

#[test]
fn what_moved_and_is_still_used_where_it_was_shows_first() {
    let open = "\nfunc Open() {\n\tone()\n}\n";
    let mut files = Files::of(&[
        ("a/a.go", &format!("package a\n{open}"), "package a\n"),
        ("b/b.go", "package b\n", &format!("package b\n{open}")),
        (
            "c/c.go",
            "",
            "package c\n\nimport \"m/a\"\n\nfunc User() {\n\ta.Open()\n}\n",
        ),
    ]);
    assert_eq!(
        files.moved("a/a.go", "Open").as_deref(),
        Some("b/b.go +3-5")
    );
    assert_eq!(files.first("a/a.go"), ["Open"]);
    files.put(
        "c/c.go",
        "",
        "package c\n\nimport \"m/b\"\n\nfunc User() {\n\tb.Open()\n}\n",
    );
    assert_eq!(files.first("a/a.go"), [""; 0]);
}

/// What uses a name that half the diff has and calls isn't looked for, and
/// that's said.
#[test]
fn the_uses_of_a_common_name_are_not_read() {
    let files = |n: usize| {
        let (mut types, mut calls) = (String::new(), String::new());
        for i in 0..n {
            let _ = write!(types, "struct T{i};\nimpl T{i} {{\n    fn new() {{}}\n}}\n");
            let _ = write!(calls, "fn f{i}() {{\n    T{i}::new();\n}}\n");
        }
        Files::of(&[("a.rs", "", &types), ("b.rs", "", &calls)])
    };
    let common =
        |files: &Files, name| (files.uses).is_common("a.rs".into(), files.item("a.rs", name));
    let some = files(200);
    assert!(!common(&some, "new"));
    assert_eq!(some.used_by("a.rs", "new").len(), 200);
    let many = files(400);
    assert!(common(&many, "new"));
    assert_eq!(many.used_by("a.rs", "new"), [""; 0]);
    assert!(!common(&many, "T7"));
    assert_eq!(many.used_by("a.rs", "T7"), ["b.rs f7"]);
}

pub(super) const LONG: &str = "fn long() {\n    one();\n    two();\n}\n";

#[test]
fn code_that_moved_knows_where() {
    let files = Files::of(&[
        ("a.rs", &format!("{LONG}fn short() {{}}\n"), "\n"),
        (
            "b.rs",
            "\n",
            "fn short() {}\n\nfn caller() {\n    long();\n}\n",
        ),
        ("c.rs", "\n", &LONG.replace("    ", "\t")),
    ]);
    assert_eq!(files.moved("a.rs", "long").as_deref(), Some("c.rs +1-4"));
    assert_eq!(files.moved("c.rs", "long").as_deref(), Some("a.rs -1-4"));
    assert_eq!(files.moved("a.rs", "short"), None);
    assert_eq!(files.first("a.rs"), ["short"]);
    assert_eq!(files.first("c.rs"), [""; 0]);
    assert!(!files.ambiguous("a.rs", "long"));
}

/// Within a file, with the type it's in, and one on a line long enough.
#[test]
fn code_moves_within_a_file() {
    let method = "    void run() { names.stream().map(this::get).forEach(this::put); }\n";
    let inner = format!("  class In {{\n{method}  }}\n");
    let old = format!("class A {{\n{inner}}}\nclass B {{\n}}\n");
    let new = format!("class A {{\n}}\nclass B {{\n{inner}}}\n");
    let files = Files::of(&[("a.java", &old, &new)]);
    let moved: Vec<_> = (0..files.outlines["a.java"].items.len())
        .filter(|&i| &*files.outlines["a.java"].items[i].id.name == "run")
        .filter_map(|i| files.moved_item("a.java", i))
        .collect();
    assert_eq!(moved, ["a.java +5-5", "a.java -3-3"]);
}

#[test]
fn code_does_not_move_to_another_type() {
    let method = "    fn long(&self) -> Vec<String> { self.names.iter().cloned().collect() }\n";
    let rest = "    fn one() {}\n    fn two() {}\n";
    let old = format!("impl A {{\n{method}{rest}}}\nimpl B {{\n{rest}}}\n");
    let new = format!("impl A {{\n{rest}}}\nimpl B {{\n{rest}{method}}}\n");
    let files = Files::of(&[("a.rs", &old, &new)]);
    let moved = (0..files.outlines["a.rs"].items.len()).find_map(|i| files.moved_item("a.rs", i));
    assert_eq!(moved, None);
}

/// One copy is where it went, in its own file or the first by path, and the
/// others are new.
#[test]
fn a_move_has_one_end() {
    let files = Files::of(&[
        ("a.rs", "\n", LONG),
        ("b.rs", LONG, &format!("mod b {{\n{LONG}}}\n")),
        ("c.rs", "\n", LONG),
        ("d.rs", LONG, "\n"),
    ]);
    assert_eq!(files.moved("d.rs", "long").as_deref(), Some("a.rs +1-4"));
    assert_eq!(files.moved("a.rs", "long").as_deref(), Some("d.rs -1-4"));
    assert_eq!(files.moved("c.rs", "long"), None);
}

const PATHS: [&str; 5] = ["a.rs", "b.rs", "c.py", "d.js", "tests/t.rs"];

const TEXTS: [&str; 7] = [
    "",
    REVIEW.2,
    LONG,
    "fn caller() {\n    long();\n    Review::Auto;\n}\nstruct Review;\n",
    "def long(a):\n    return Review\n\n\ndef Review():\n    return long(1)\n",
    "class Review {\n  long() {\n    return this.other();\n  }\n}\nfunction other() {\n  return Review;\n}\n",
    "fn long() {}\nfn caller() {}\n",
];

proptest::proptest! {
    /// Files that come in any order, change and go answer as if they'd come
    /// once, as they are.
    #[test]
    fn what_changed_on_the_way_does_not_tell(
        steps in proptest::collection::vec(
            (0..PATHS.len(), 0..=TEXTS.len(), 0..TEXTS.len()),
            1..12,
        ),
    ) {
        let mut files = Files::default();
        let mut now = std::collections::BTreeMap::new();
        for (path, old, new) in steps {
            let path = PATHS[path];
            if let Some(old) = TEXTS.get(old) {
                files.put(path, old, TEXTS[new]);
                now.insert(path, (*old, TEXTS[new]));
            } else {
                files.remove(path);
                now.remove(path);
            }
        }
        let now: Vec<_> = now.into_iter().map(|(path, (old, new))| (path, old, new)).collect();
        proptest::prop_assert_eq!(files.answers(), Files::of(&now).answers());
    }
}

/// Ruby and Elixir code names a method with its `?`, `!` or `=`.
#[test]
fn a_methods_whole_name_is_what_uses_it() {
    let files = Files::of(&[
        (
            "a.rb",
            "",
            "class P\n  def save\n    a\n  end\n\n  def save!\n    b\n  end\n\n  def open?\n    c\n  end\n\n  def its_name=(x)\n    d\n  end\nend\n",
        ),
        (
            "b.rb",
            "",
            "def one(p)\n  P.save!\nend\n\ndef two(p)\n  P.open? ? 1 : 2\nend\n\ndef three(p)\n  p.its_name = 1\nend\n\ndef four(p)\n  p.its_name == 1\nend\n",
        ),
    ]);
    assert_eq!(files.used_by("a.rb", "save"), Vec::<String>::new());
    assert_eq!(files.used_by("a.rb", "save!"), ["b.rb one"]);
    assert_eq!(files.used_by("a.rb", "open?"), ["b.rb two"]);
    assert_eq!(files.used_by("a.rb", "its_name="), ["b.rb three"]);
}

/// A prototype in a header and the function it declares are one to those
/// who use it.
#[test]
fn a_prototype_makes_its_function_no_more_ambiguous() {
    let files = Files::of(&[
        ("a.h", "int f(int a);\n", "int f(long a);\n"),
        (
            "a.c",
            "int f(int a)\n{\n\treturn a;\n}\n",
            "int f(long a)\n{\n\treturn a;\n}\n",
        ),
        ("b.c", "", "int g(void)\n{\n\treturn f(1);\n}\n"),
    ]);
    for path in ["a.h", "a.c"] {
        assert_eq!(files.used_by(path, "f"), ["b.c g"], "{path}");
        assert!(!files.ambiguous(path, "f"), "{path}");
    }
}

/// What has the same text as many others can't be told to be one of them.
#[test]
fn one_of_many_alike_did_not_move() {
    let alike = |n: usize| "function f(a) {\n  return a + 1;\n}\n".repeat(n);
    let files = Files::of(&[("a.js", &alike(1), ""), ("b.js", "", &alike(1))]);
    assert_eq!(files.moved("a.js", "f").as_deref(), Some("b.js +1-3"));
    let files = Files::of(&[("a.js", &alike(50), ""), ("b.js", "", &alike(50))]);
    assert_eq!(files.moved("a.js", "f"), None);
}

/// Names are read in time that grows with the code, however long its lines
/// are.
#[test]
fn a_long_lines_names_are_read() {
    for (path, word) in [("a.go", "a["), ("a.js", "a<"), ("a.js", "`x`+")] {
        let new = format!("f(\n{}\n)\n", word.repeat(50_000));
        let diff = diff(path, "", &new);
        let outline = Outline::of(&diff, &GRAMMARS).expect("the query compiles");
        let started = std::time::Instant::now();
        drop(Mentions::of(&diff, &outline, &GRAMMARS));
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{word}: {took:?}");
    }
}
