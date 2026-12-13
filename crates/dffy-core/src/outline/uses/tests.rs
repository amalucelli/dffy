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
        let outline = Outline::of(&diff, &GRAMMARS).expect("the query compiles");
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
            "fn parse() {}\n\nfn other() {\n    Review;\n}\n",
            "fn parse() -> Review {}\n\nfn other() {\n    Review;\n}\n",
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
    diff.change.status = crate::git::Status::Unmerged;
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
        ("b.py", "", "x = 1\n\n\n@cached\ndef f():\n    pass\n"),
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
    let tsx = "export function Page() {\n  return <Item />;\n}\n";
    assert_eq!(
        uses(
            "Item",
            ("a.tsx", "export function Item() {\n  return 1;\n}\n"),
            ("b.tsx", tsx)
        ),
        ["Page"]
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
        let text = format!("package b\n\nfunc User() {{\n\t{call}\n}}\n");
        assert_eq!(
            !uses("Open", go, ("b/b.go", &text)).is_empty(),
            want,
            "{call}"
        );
    }
    let py = ("p/store.py", "def open():\n    pass\n");
    for (call, want) in [("store.open()", true), ("path.open()", false)] {
        let text = format!("def user():\n    {call}\n");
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
    ]);
    assert!(files.ambiguous("a.rs", "resolve"));
    assert!(!files.ambiguous("a.rs", "A"));
    assert!(!files.ambiguous("c.rs", "Kind"));
    assert!(!files.ambiguous("d.java", "f"));
    assert!(!files.ambiguous("f.cpp", "find"));
}

/// An ambiguous name says how many other changes have it.
#[test]
fn an_ambiguous_name_counts_the_others_that_have_it() {
    let resolve =
        |of: &str| format!("struct {of};\nimpl {of} {{\n    fn resolve(&self) {{}}\n}}\n");
    let files = Files::of(&[
        ("a.rs", "", &resolve("A")),
        ("b.rs", "", &resolve("B")),
        ("c.rs", "", &resolve("C")),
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
    ]);
    assert!(!files.ambiguous("a/one.rs", "One"));
    assert!(files.ambiguous("a.rs", "One"));
    assert!(files.ambiguous("a/one.rs", "Two"));
    assert!(files.ambiguous("a/one.rs", "Three"));
}

#[test]
fn a_new_item_another_file_uses_shows_first() {
    let mut files = Files::of(&[
        REVIEW,
        (
            "src/lib.rs",
            "",
            "fn run() {\n    start(Review::Auto);\n    helper();\n}\n\nfn helper() {}\n",
        ),
    ]);
    assert_eq!(files.first("src/plugin.rs"), ["Review"]);
    assert_eq!(files.first("src/lib.rs"), [""; 0]);
    files.put("src/more.rs", "", "struct Review;\n");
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
        ("src/a.rs", "", "pub fn frob() {}\n"),
        (
            "src/b.rs",
            "",
            "#[cfg(test)]\nmod tests {\n    fn t() {\n        frob();\n    }\n}\n",
        ),
        (
            "tests/b.rs",
            "",
            "fn t() {\n    frob();\n    helper();\n}\n",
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
        ("c/c.go", "", "package c\n\nfunc User() {\n\ta.Open()\n}\n"),
    ]);
    assert_eq!(
        files.moved("a/a.go", "Open").as_deref(),
        Some("b/b.go +3-5")
    );
    assert_eq!(files.first("a/a.go"), ["Open"]);
    files.put("c/c.go", "", "package c\n\nfunc User() {\n\tb.Open()\n}\n");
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
