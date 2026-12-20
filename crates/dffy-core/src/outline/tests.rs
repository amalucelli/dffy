use std::fmt::Write as _;
use std::sync::LazyLock;

use super::*;
use crate::diff::{Options, hunks};
use crate::git::{FileChange, Mode, Side as GitSide, Status};

pub(crate) static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

/// The diff of `path` from `old` to `new`, as a rename when `from` isn't
/// `path`.
pub(crate) fn renamed(from: &str, path: &str, old: &str, new: &str) -> FileDiff {
    let side = Some(GitSide::Worktree {
        mode: Mode::File,
        id: None,
    });
    let text = |s: &str| Text::new(s.as_bytes().to_vec());
    let (old, new) = (text(old), text(new));
    FileDiff {
        change: FileChange {
            path: path.into(),
            status: if from == path {
                Status::Modified
            } else {
                Status::Renamed {
                    from: from.into(),
                    similarity: 80,
                }
            },
            old: side,
            new: side,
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

pub(crate) fn diff(path: &str, old: &str, new: &str) -> FileDiff {
    renamed(path, path, old, new)
}

fn outline(path: &str, old: &str, new: &str) -> Outline {
    Outline::within(
        &diff(path, old, new),
        &GRAMMARS,
        Duration::MAX,
        Duration::MAX,
    )
    .expect("the query compiles")
}

/// Each item as `mark kind name side lines`, `*` before those that show
/// first, with its parent's name and then what's outside every definition.
fn show(outline: &Outline) -> String {
    let place = |p: &Place| {
        let side = if p.side == Side::New { '+' } else { '-' };
        format!("{side}{}-{}", p.lines.start + 1, p.lines.end)
    };
    let mut out = String::new();
    for (item, first) in outline.items.iter().zip(outline.shown_first()) {
        let mark = match item.mark {
            Some(Mark::New) => "new",
            Some(Mark::DeclarationChanged) => "declaration",
            Some(Mark::Removed) => "removed",
            Some(Mark::BodyOnly) => "body",
            Some(Mark::Changed) => "changed",
            None => "-",
        };
        let _ = write!(
            out,
            "{} {mark} {} {} {}",
            if first { '*' } else { ' ' },
            item.id.kind.name(),
            item.id.name,
            place(&item.place)
        );
        if item.id.nth > 0 {
            let _ = write!(out, " #{}", item.id.nth);
        }
        if item.test {
            out.push_str(" test");
        }
        if let Some(parent) = item.parent {
            let _ = write!(out, " in {}", outline.items[parent].id.name);
        }
        out.push('\n');
    }
    if !outline.outside.is_empty() {
        let places: Vec<_> = outline.outside.iter().map(place).collect();
        let _ = writeln!(out, "  outside {}", places.join(" "));
    }
    out
}

fn shown(path: &str, old: &str, new: &str) -> String {
    show(&outline(path, old, new))
}

/// A new enum with methods, its variants left to it, a function whose
/// return type changed, one whose body did and one that's gone.
#[test]
fn a_rust_file_lists_what_changed_and_how() {
    let old = r"use std::path::Path;

/// Reads the flags.
fn early_flags(args: &[String]) -> Option<String> {
    args.first().cloned()
}

fn parse(args: &[String]) -> usize {
    args.len()
}

fn review_name(name: &str) -> String {
    name.to_owned()
}

fn same() {}
";
    let new = r"use std::ffi::OsStr;
use std::path::Path;

/// Which review.
#[derive(Debug)]
enum Review {
    Auto,
    Named(String),
}

impl Review {
    fn resolve(&self) -> bool {
        true
    }
}

/// Reads the flags.
fn early_flags(args: &[String]) -> Option<Review> {
    args.first().map(Review::Named)
}

fn parse(args: &[String]) -> usize {
    args.len() + 1
}

fn same() {}
";
    assert_eq!(
        shown("src/cli.rs", old, new),
        "  new enum Review +6-9
  new method resolve +12-14 in Review
* declaration function early_flags +18-20
  body function parse +22-24
* removed function review_name -12-14
  outside +1-1 +11-11 +15-15
"
    );
}

/// A constructor has a row of its own wherever one can be written, and the
/// class it's in isn't said to have changed itself.
#[test]
fn a_changed_constructor_has_a_row() {
    let cases = [
        (
            "a.cpp",
            "class P {\n public:\n  P(int x) { a = x; }\n  ~P();\n  int a;\n};\n",
            "class P {\n public:\n  P(int x, int y) { a = x; }\n  ~P();\n  int a;\n};\n",
            "* - class P +1-6\n* declaration method P +3-3 in P\n",
        ),
        (
            "a.cs",
            "class P {\n  public P(int x) {\n    a = x;\n  }\n}\n",
            "class P {\n  public P(int x, int y) {\n    a = x;\n  }\n}\n",
            "* - class P +1-5\n* declaration method P +2-4 in P\n",
        ),
        (
            "A.java",
            "class P {\n  P(int x) {\n    a = x;\n  }\n}\n",
            "class P {\n  P(int x, int y) {\n    a = x;\n  }\n}\n",
            "* - class P +1-5\n* declaration method P +2-4 in P\n",
        ),
        (
            "a.js",
            "class P {\n  constructor(x) {\n    this.x = x;\n  }\n}\n",
            "class P {\n  constructor(x, y) {\n    this.x = x;\n  }\n}\n",
            "* - class P +1-5\n* declaration method constructor +2-4 in P\n",
        ),
        (
            "a.ts",
            "export abstract class P {\n  constructor(x: number) {\n    f(x);\n  }\n}\n",
            "export abstract class P {\n  constructor(x: string) {\n    f(x);\n  }\n}\n",
            "* - class P +1-5\n* declaration method constructor +2-4 in P\n",
        ),
        (
            "a.php",
            "<?php\nclass P {\n  function __construct($x) {\n    f($x);\n  }\n}\n",
            "<?php\nclass P {\n  function __construct($x, $y) {\n    f($x);\n  }\n}\n",
            "* - class P +2-6\n* declaration method __construct +3-5 in P\n",
        ),
        (
            "a.swift",
            "class P {\n  init(x: Int) {\n    f(x)\n  }\n}\n",
            "class P {\n  init(x: String) {\n    f(x)\n  }\n}\n",
            "* - class P +1-5\n* declaration method init +2-4 in P\n",
        ),
        (
            "a.kt",
            "class P {\n  constructor(x: Int) {\n    f(x)\n  }\n}\n",
            "class P {\n  constructor(x: String) {\n    f(x)\n  }\n}\n",
            "  - class P +1-5\n  changed method constructor +2-4 in P\n",
        ),
        (
            "a.go",
            "package p\n\nfunc init() {\n\tf()\n}\n",
            "package p\n\nfunc init() {\n\tg()\n}\n",
            "  body function init +3-5\n",
        ),
    ];
    for (path, old, new, want) in cases {
        assert_eq!(shown(path, old, new), want, "{path}");
    }
}

/// `#private` members, and what a C++ class only declares: a private
/// method, its constructor, an operator.
#[test]
fn private_and_declared_members_have_rows() {
    assert_eq!(
        shown(
            "a.js",
            "class P {\n  #x = 1;\n  #run() {\n    a();\n  }\n}\n",
            "class P {\n  #x = 2;\n  #run() {\n    b();\n  }\n}\n",
        ),
        "  - class P +1-6\n  changed field #x +2-2 in P\n  body method #run +3-5 in P\n"
    );
    assert_eq!(
        shown(
            "a.ts",
            "class P {\n  #x = 1;\n  #run(): void {\n    a();\n  }\n}\n",
            "class P {\n  #x = 2;\n  #run(): void {\n    b();\n  }\n}\n",
        ),
        "  - class P +1-6\n  changed field #x +2-2 in P\n  body method #run +3-5 in P\n"
    );
    assert_eq!(
        shown(
            "a.hpp",
            "class P {\n  P(int x);\n  int *find(int x);\n  bool operator==(const P &o);\n  int (*call)(int);\n};\n",
            "class P {\n  P(long x);\n  int *find(long x);\n  bool operator==(const P o);\n  int (*call)(long);\n};\n",
        ),
        "* - class P +1-6
* declaration method P +2-2 in P
* declaration method find +3-3 in P
* declaration method operator== +4-4 in P
* declaration field call +5-5 in P
"
    );
    assert_eq!(
        shown(
            "a.cpp",
            "P::P(int x) : a(x) {\n}\nP::~P() {\n  f();\n}\n",
            "P::P(int x) : a(x + 1) {\n}\nP::~P() {\n  g();\n}\n",
        ),
        "  body method P +1-2\n  body method ~P +3-5\n"
    );
}

/// A change to what no query lists is never said to be a body's alone: in
/// a type it's the type's, and at the top it's outside.
#[test]
fn a_change_to_an_unlisted_member_is_its_types() {
    assert_eq!(
        shown(
            "A.java",
            "class P {\n  static {\n    f();\n  }\n  void g() {\n    a();\n  }\n}\n",
            "class P {\n  static {\n    h();\n  }\n  void g() {\n    b();\n  }\n}\n",
        ),
        "  changed class P +1-8\n  body method g +5-7 in P\n"
    );
    assert_eq!(
        shown(
            "a.cs",
            "class P {\n  public int this[int i] => i;\n}\n",
            "class P {\n  public int this[long i] => i;\n}\n",
        ),
        "  changed class P +1-3\n"
    );
    // Kotlin's grammar puts a property's accessors after it.
    assert_eq!(
        shown(
            "a.kt",
            "class P {\n  val a: Int\n    get() = 1\n}\n",
            "class P {\n  val a: Int\n    get() = 2\n}\n",
        ),
        "  changed class P +1-4\n"
    );
    assert_eq!(
        shown(
            "a.zig",
            "test \"x\" {\n    f();\n}\n",
            "test \"x\" {\n    g();\n}\n",
        ),
        "  outside -2-2 +2-2\n"
    );
}

/// What's in a test module, or is marked a test, isn't shown first.
#[test]
fn tests_inside_a_source_file_are_told_apart() {
    let old = "fn f() {}

#[test]
fn alone() {
    f();
}

#[cfg(test)]
mod tests {
    use super::f;

    fn helper(x: i32) {}

    #[test]
    fn works() {
        f();
    }

    #[test]
    fn gone() {}
}
";
    let new = "fn f() {}

#[test]
fn alone() {
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper(x: i64) {}

    #[test]
    fn works() {
        f()
    }
}
";
    let want = "  body function alone +4-6 test
  changed module tests +9-18 test
  declaration function helper +12-12 test in tests
  body function works +15-17 test in tests
  removed function gone -20-20 test in tests
";
    assert_eq!(shown("src/lib.rs", old, new), want);
    let in_tests = outline("tests/lib.rs", old, new);
    assert!(!in_tests.items.iter().any(|item| item.test));
    // Of any file, what its attributes or its module make tests.
    for outline in [outline("src/lib.rs", old, new), in_tests] {
        let tests = outline.items.iter().filter(|item| item.marked_test);
        let names: Vec<&str> = tests.map(|item| &*item.id.name).collect();
        assert_eq!(names, ["alone", "tests", "helper", "works", "gone"]);
    }
}

/// The body of a new function is the lines that its signature and its end
/// leave, in each language; nothing on a line with either is, and neither
/// is anything in a language whose grammar marks no body.
#[test]
fn a_new_functions_body_is_whats_inside() {
    let body = |path: &str, new: &str| -> Vec<String> {
        let outline = outline(path, "", new);
        let functions = outline
            .items
            .iter()
            .filter(|item| is_function(item.id.kind));
        let body = |item: &Item| match &item.body {
            Some(lines) => format!("{} {}-{}", item.id.name, lines.start + 1, lines.end),
            None => format!("{} none", item.id.name),
        };
        functions.map(body).collect()
    };
    let rust = "/// Says it.\nfn one(\n    a: u8,\n) -> u8\nwhere\n    u8: Copy,\n{\n    a;\n    a\n}\n\nfn two() {}\n\nfn three() { a(); }\n";
    assert_eq!(body("a.rs", rust), ["one 8-9", "two none", "three none"]);
    for (path, new) in [
        (
            "a.go",
            "package a\n\nfunc One(a int) int {\n\ta++\n\treturn a\n}\n",
        ),
        ("a.c", "int\nOne(int a)\n{\n  a++;\n  return a;\n}\n"),
        (
            "a.ts",
            "\nexport const One = (a: number) => {\n  a++;\n  return a;\n}\n",
        ),
        (
            "a.java",
            "class A {\n  int One(int a) {\n    a++;\n    return a;\n  }\n}\n",
        ),
        ("a.py", "\ndef One(a):\n    a += 1\n    return a\n"),
        ("a.rb", "\ndef One(a)\n  a += 1\n  a\nend\n"),
    ] {
        let line = new
            .lines()
            .position(|line| line.contains("a +") || line.contains("a++"));
        let line = line.expect("its first") + 1;
        assert_eq!(
            body(path, new),
            [format!("One {line}-{}", line + 1)],
            "{path}"
        );
    }
    let python = "def one(a):\n    \"\"\"Says it.\n\n    Twice.\n    \"\"\"\n    a += 1\n    return a\n\n\ndef two():\n    'Says it.'\n\n\ndef three():\n    r'''It's one.'''\n    pass\n";
    assert_eq!(body("a.py", python), ["one 6-7", "two none", "three 16-16"]);
    // Names that start as a bracket of another language does.
    let python = "def one():\n    download()\n    end = 1\n\n\ndef two():\n    do_work()\n\n\ndef three():\n    return {\n        1: 2,\n    }\n";
    assert_eq!(body("a.py", python), ["one 2-3", "two 7-7", "three 11-13"]);
    let ruby = "def one\n  download\n  a\nend\n";
    assert_eq!(body("a.rb", ruby), ["one 2-3"]);
    let edited = outline("a.rs", "fn f() {\n    1;\n}\n", "fn f() {\n    2;\n}\n");
    assert_eq!(edited.items[0].body, None, "it isn't new");
}

/// Two definitions of one name, kind and type: the one whose text is the
/// same is the same, and each keeps an id of its own when the other goes.
#[test]
fn methods_of_one_name_are_told_apart() {
    let old = "struct P;
impl A for P {
    fn fmt(&self) {
        one();
    }
}
impl B for P {
    fn fmt(&self) {
        two();
    }
}
";
    let first_gone = "struct P;
impl B for P {
    fn fmt(&self) {
        two();
    }
}
";
    assert_eq!(
        shown("a.rs", old, first_gone),
        "* - struct P +1-1
* removed method fmt -3-5 in P
  outside -2-2 -6-6
"
    );
    let another = "struct P;
impl C for P {
    fn fmt(&self) {
        three();
    }
}
impl A for P {
    fn fmt(&self) {
        one();
    }
}
impl B for P {
    fn fmt(&self) {
        four();
    }
}
";
    let outline = outline("a.rs", old, another);
    assert_eq!(
        show(&outline),
        "  - struct P +1-1
  new method fmt +3-5 #2 in P
  body method fmt +13-15 #1 in P
  outside +2-2 +6-6
"
    );
}

/// Those of one name are the ones whose lines the diff keeps, whatever
/// their text has become.
#[test]
fn definitions_of_one_name_are_told_apart_by_their_lines() {
    let either = |one: &str, two: &str| {
        format!(
            "#ifdef A\nint ok(void)\n{{\n\treturn {one};\n}}\n#else\nint ok(void)\n{{\n\treturn {two};\n}}\n#endif\n"
        )
    };
    assert_eq!(
        shown("k.c", &either("a()", "b()"), &either("b()", "a()")),
        "  body function ok +2-5\n  body function ok +7-10 #1\n"
    );
    assert_eq!(
        shown("k.c", &either("1", "0"), &either("0", "0")),
        "  body function ok +2-5\n"
    );
    let old = "class P {
  void f(int a) {
    one();
  }
  void f(String a) {
    two();
  }
}
";
    let new = "class P {
  void f(long a) {
    zero();
  }
  void f(int a) {
    uno();
  }
  void f(String a) {
    dos();
  }
}
";
    assert_eq!(
        shown("P.java", old, new),
        "  - class P +1-11
  new method f +2-4 #2 in P
  body method f +5-7 in P
  body method f +8-10 #1 in P
"
    );
}

/// An item keeps its id as the new side goes on changing.
#[test]
fn an_id_stays_on_its_definition() {
    let part = |of: &str, body: &str| {
        format!("impl {of} for P {{\n    fn fmt(&self) {{\n        {body}();\n    }}\n}}\n")
    };
    let old = ["struct P;\n", &part("A", "a"), &part("B", "b")].concat();
    let added = [
        "struct P;\n",
        &part("A", "a"),
        &part("C", "c"),
        &part("B", "b"),
    ]
    .concat();
    let edited = [
        "struct P;\n",
        &part("A", "a"),
        &part("C", "c"),
        &part("B", "bb"),
    ]
    .concat();
    let new_c = "  - struct P +1-1\n  new method fmt +8-10 #2 in P\n";
    assert!(shown("a.rs", &old, &added).starts_with(new_c));
    assert_eq!(
        shown("a.rs", &old, &edited),
        format!("{new_c}  body method fmt +13-15 #1 in P\n  outside +7-7 +11-11\n")
    );
}

/// What's written before a definition on its line is its too.
#[test]
fn what_comes_before_a_definition_on_its_line_is_its_declaration() {
    for (path, old, new) in [
        (
            "a.rb",
            "class P\n  def f\n    one\n  end\nend\n",
            "class P\n  private def f\n    two\n  end\nend\n",
        ),
        (
            "a.cpp",
            "extern \"C\" int f() {\n  return 1;\n}\n",
            "int f() {\n  return 2;\n}\n",
        ),
        (
            "a.c",
            "asmlinkage __visible void f(void)\n{\n\tone();\n}\n",
            "void f(void)\n{\n\ttwo();\n}\n",
        ),
    ] {
        let shown = shown(path, old, new);
        assert!(shown.contains("* declaration"), "{path}: {shown}");
    }
    assert_eq!(
        shown(
            "a.c",
            "asmlinkage __visible\nvoid f(void)\n{\n\tone();\n}\n",
            "void f(void)\n{\n\ttwo();\n}\n",
        ),
        "  changed function f +1-4\n  outside -1-1\n"
    );
}

/// Code that doesn't parse while it's being written hides definitions
/// after it, which are neither gone nor new; and the outline says so.
#[test]
fn unfinished_code_takes_nothing_away() {
    for (path, open, whole) in [
        (
            "a.go",
            "\tif x {\n",
            "package p\n\nfunc A() {\n\tone()\n}\n\nfunc B() {\n\ttwo()\n}\n\ntype T struct {\n\tX int\n}\n",
        ),
        (
            "a.c",
            "\tif (x) {\n",
            "int A(void)\n{\n\tone();\n}\n\nint B(void)\n{\n\ttwo();\n}\n\nstruct T {\n\tint x;\n};\n",
        ),
        (
            "a.ts",
            "  if (x) {\n",
            "function A() {\n  one();\n}\n\nfunction B() {\n  two();\n}\n\nclass T {\n  f() {}\n}\n",
        ),
        (
            "a.rs",
            "    if x {\n",
            "fn a() {\n    one();\n}\n\nfn b() {\n    two();\n}\n\nstruct T {\n    x: u8,\n}\n",
        ),
        (
            "a.java",
            "    if (x) {\n",
            "class P {\n  void a() {\n    one();\n  }\n\n  void b() {\n    two();\n  }\n}\n",
        ),
    ] {
        let one = whole.find("one").expect("a body");
        let at = whole[..one].rfind('\n').expect("a line") + 1;
        let broken = [&whole[..at], open, &whole[at..]].concat();
        for (old, new, errors) in [
            (whole, &*broken, [false, true]),
            (&broken, whole, [true, false]),
        ] {
            let outline = outline(path, old, new);
            let shown = show(&outline);
            assert_eq!(outline.parse_errors, errors, "{path}: {shown}");
            assert!(
                !shown.contains("removed") && !shown.contains("new "),
                "{path}: {shown}"
            );
        }
        // Nor does one of them edited meanwhile.
        let edited = broken.replace("two", "three");
        let shown = shown(path, whole, &edited);
        assert!(!shown.contains("removed"), "{path}: {shown}");
    }
}

/// A module's relative import re-exports only in a package's
/// `__init__.py`.
#[test]
fn a_python_import_is_no_definition() {
    let (old, new) = ("x = 1\n", "from .util import helper\nx = 1\n");
    assert_eq!(shown("p/a.py", old, new), "  outside +1-1\n");
    assert_eq!(
        shown("p/__init__.py", old, new),
        "  new reexport helper +1-1\n"
    );
}

/// An edit on a line says nothing of the other definitions there.
#[test]
fn definitions_on_one_line_change_alone() {
    for (path, old, new, name) in [
        (
            "a.kt",
            "data class P(val a: Int, val b: Int)\n",
            "data class P(val a: Int, val b: Long)\n",
            "field b",
        ),
        (
            "A.java",
            "record P(int a, int b) {}\n",
            "record P(int a, long b) {}\n",
            "field b",
        ),
        (
            "a.js",
            "function a(){x()}function b(){y()}\n",
            "function a(){x()}function b(){z()}\n",
            "function b",
        ),
        (
            "a.rs",
            "impl P { fn a() { x() } fn b() { y() } }\n",
            "impl P { fn a() { x() } fn b() { z() } }\n",
            "method b",
        ),
    ] {
        let shown = shown(path, old, new);
        assert!(shown.contains(name), "{path}: {shown}");
        assert!(!shown.contains(" a "), "{path}: {shown}");
    }
}

/// A type comes right before its members, wherever they are.
#[test]
fn a_type_comes_before_its_members() {
    let old = "impl P {
    fn gone() {}
}

fn f() {
    one();
}

struct P;

impl P {
    fn g() {
        one();
    }
}
";
    let new = "fn f() {
    two();
}

struct P;

impl P {
    fn g() {
        two();
    }
}
";
    assert_eq!(
        shown("a.rs", old, new),
        "  body function f +1-3
* - struct P +5-5
* removed method gone -2-2 in P
  body method g +8-10 in P
  outside -1-1 -3-3
"
    );
}

/// A comment that's all a function holds isn't its declaration.
#[test]
fn a_comment_alone_in_a_function_is_not_its_declaration() {
    for (path, old, new) in [
        ("a.rb", "def f\n  # one\nend\n", "def f\n  # two\nend\n"),
        (
            "a.lua",
            "function f()\n  -- one\nend\n",
            "function f()\n  -- two\nend\n",
        ),
    ] {
        assert_eq!(shown(path, old, new), "  changed function f +1-3\n");
    }
}

/// A file of each language, with several definitions of one name in some.
const FIXTURES: &[(&str, &str)] = &[
    (
        "k.c",
        "#ifdef A\nint ok(void)\n{\n\treturn 1;\n}\n#else\nint ok(void)\n{\n\treturn 0;\n}\n#endif\n\n/* Both. */\nstruct p {\n\tint a, *b;\n};\n\nstatic int f(int x)\n{\n\treturn ok();\n}\n",
    ),
    (
        "a.rs",
        "use a::b;\n\n/// P.\nstruct P {\n    /// A.\n    a: u8,\n    b: u8,\n}\n\nimpl A for P {\n    fn fmt(&self) {\n        one();\n    }\n}\n\nimpl B for P {\n    fn fmt(&self) {\n        two();\n    }\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn fmt() {}\n}\n",
    ),
    (
        "a.cpp",
        include_str!("../highlight/tags/fixtures/fixture.cpp"),
    ),
    (
        "a.cs",
        include_str!("../highlight/tags/fixtures/fixture.cs"),
    ),
    (
        "a.ex",
        include_str!("../highlight/tags/fixtures/fixture.ex"),
    ),
    (
        "a.go",
        include_str!("../highlight/tags/fixtures/fixture.go"),
    ),
    (
        "A.java",
        include_str!("../highlight/tags/fixtures/fixture.java"),
    ),
    (
        "a.js",
        include_str!("../highlight/tags/fixtures/fixture.js"),
    ),
    (
        "a.kt",
        include_str!("../highlight/tags/fixtures/fixture.kt"),
    ),
    (
        "a.lua",
        include_str!("../highlight/tags/fixtures/fixture.lua"),
    ),
    (
        "a.php",
        include_str!("../highlight/tags/fixtures/fixture.php"),
    ),
    (
        "a.py",
        include_str!("../highlight/tags/fixtures/fixture.py"),
    ),
    (
        "a.rb",
        include_str!("../highlight/tags/fixtures/fixture.rb"),
    ),
    (
        "a.scala",
        include_str!("../highlight/tags/fixtures/fixture.scala"),
    ),
    (
        "a.sh",
        include_str!("../highlight/tags/fixtures/fixture.sh"),
    ),
    (
        "a.swift",
        include_str!("../highlight/tags/fixtures/fixture.swift"),
    ),
    (
        "a.ts",
        include_str!("../highlight/tags/fixtures/fixture.ts"),
    ),
    (
        "a.zig",
        include_str!("../highlight/tags/fixtures/fixture.zig"),
    ),
];

/// `text` with one of a few edits, at places `a` and `b` of it.
fn edited(text: &str, (edit, a, b): (u8, usize, usize)) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return "x\n".to_owned();
    }
    let (a, b) = (a % lines.len(), b % lines.len());
    match edit {
        0 => drop(lines.remove(a)),
        1 => lines.insert(a, lines[b]),
        2 => lines.swap(a, b),
        3 => lines[a] = "  changed(1);",
        4 => lines.insert(a, "if (x) {"),
        5 => lines.insert(a, "}"),
        6 => drop(lines.drain(a.min(b)..a.max(b))),
        _ => lines.rotate_left(a),
    }
    lines.iter().flat_map(|line| [line, "\n"]).collect()
}

/// Every changed line is an item's or outside, ids tell items apart, a
/// parent comes before its members, and the names used can be read.
fn check(path: &str, old: &str, new: &str) {
    let diff = diff(path, old, new);
    let outline = Outline::within(&diff, &GRAMMARS, Duration::MAX, Duration::MAX)
        .expect("the query compiles");
    drop(Mentions::of(&diff, &outline, &GRAMMARS));
    let what = format!("{path}:\n{old}---\n{new}---\n{}", show(&outline));
    let ids: FxHashSet<&Id> = outline.items.iter().map(|item| &item.id).collect();
    assert_eq!(ids.len(), outline.items.len(), "{what}");
    for (i, item) in outline.items.iter().enumerate() {
        assert!(item.parent.is_none_or(|p| p < i), "{what}");
    }
    for (side, text, kind) in [
        (Side::Old, &diff.old, LineKind::Removed),
        (Side::New, &diff.new, LineKind::Added),
    ] {
        let lang = (GRAMMARS.detect(path.as_bytes(), text.bytes())).expect("a language");
        let found = shapes(
            lang,
            text.bytes(),
            lists(path.into(), lang),
            &|_| false,
            Duration::MAX,
        )
        .expect("compiles")
        .expect("a tags query")
        .expect("parsed");
        let changed: Vec<usize> = (diff.hunks.iter().flat_map(|h| &h.lines))
            .filter(|line| line.kind == kind)
            .map(|line| {
                if side == Side::Old {
                    line.old
                } else {
                    line.new
                }
            })
            .collect();
        // Each with its item: by its place, or on the old side, whose
        // order the ids have, by its id.
        let mut met: FxHashMap<Id, u32> = FxHashMap::default();
        let mut found: Vec<(Shape, Option<&Item>)> = (found.definitions.into_iter())
            .map(|s| {
                let mut id = Id {
                    container: s.container.as_deref().map(Box::from),
                    kind: s.kind,
                    name: s.name.as_str().into(),
                    nth: 0,
                };
                let nth = met.entry(id.clone()).or_default();
                let place = Place {
                    side,
                    lines: s.lines.clone(),
                };
                let item = outline.items.iter().find(|item| match side {
                    Side::Old => {
                        item.id
                            == Id {
                                nth: *nth,
                                ..id.clone()
                            }
                    }
                    Side::New => {
                        id.nth = item.id.nth;
                        item.place == place && item.id == id
                    }
                });
                *nth += 1;
                (s, item)
            })
            .collect();
        found.retain(|(_, item)| {
            item.is_some_and(|item| side == Side::New || item.mark != Some(Mark::New))
        });
        for &line in &changed {
            if text.line(line).trim_ascii().is_empty() {
                continue;
            }
            let says = last_word(text.line(line)).is_some();
            let outside = (outline.outside.iter())
                .any(|place| place.side == side && place.lines.contains(&line));
            let listed = (found.iter())
                .filter(|(s, _)| (s.first_line..s.lines.end).contains(&line))
                .filter_map(|(_, item)| *item)
                .any(|item| item.mark.is_some() || !says);
            assert!(outside || listed, "{side:?} line {}: {what}", line + 1);
        }
    }
}

proptest::proptest! {
    #[test]
    fn every_changed_line_is_accounted_for(
        fixture in 0..FIXTURES.len(),
        edits in proptest::collection::vec((0..8_u8, 0..200_usize, 0..200_usize), 1..5),
    ) {
        let (path, old) = FIXTURES[fixture];
        let mut new = old.to_owned();
        for edit in edits {
            new = edited(&new, edit);
        }
        check(path, old, &new);
    }
}

/// Modules nested thousands deep are read in time that grows with the
/// file.
#[test]
fn deep_nesting_is_read() {
    let deep = |body: &str| {
        let (open, close) = ("mod a {\n".repeat(6_000), "}\n".repeat(6_000));
        [&open, body, &close].concat()
    };
    let outline = outline("a.rs", &deep("fn f() {}\n"), &deep("fn g() {}\n"));
    assert_eq!(outline.items.len(), 2, "{:?}", outline.unlisted);
}

/// Their grammars mark no body, so nothing is said of what changed.
#[test]
fn a_kotlin_or_elixir_function_only_changed() {
    assert_eq!(
        shown(
            "a.kt",
            "fun f(x: Int): Int {\n  return x\n}\n",
            "fun f(x: Int): Int {\n  return 1\n}\n",
        ),
        "  changed function f +1-3\n"
    );
    assert_eq!(
        shown(
            "a.ex",
            "defmodule A do\n  def f(x) do\n    x\n  end\nend\n",
            "defmodule A do\n  def f(x, y) do\n    x\n  end\nend\n",
        ),
        "  changed method f +2-4\n"
    );
}

/// A renamed file's definitions are matched with those at its old path.
#[test]
fn a_renamed_files_definitions_are_matched() {
    let outline = Outline::of(
        &renamed(
            "old/a.js",
            "new/a.ts",
            "function f(x) {\n  return x;\n}\n",
            "function f(x: number) {\n  return x;\n}\n",
        ),
        &GRAMMARS,
    )
    .expect("the query compiles");
    assert_eq!(show(&outline), "* declaration function f +1-3\n");
}

#[test]
fn a_file_says_why_it_has_no_items() {
    let unlisted = |diff: &FileDiff| {
        let outline = Outline::of(diff, &GRAMMARS).expect("the query compiles");
        assert!(outline.items.is_empty() && outline.outside.is_empty());
        outline.unlisted
    };
    assert_eq!(
        unlisted(&diff("a.css", "a {}\n", "b {}\n")),
        Some(Unlisted::NoLanguage)
    );
    let long = "int f(void) { return 1; }\n".repeat(21_000);
    // Only one side being too large says it too: the other's definitions
    // would all look new.
    assert_eq!(
        unlisted(&diff("a.c", "int f(void) { return 1; }\n", &long)),
        Some(Unlisted::TooLarge)
    );
    let mut binary = diff("a.c", "", "");
    binary.binary = true;
    assert_eq!(unlisted(&binary), Some(Unlisted::Binary));
    let mut conflicted = diff(
        "a.c",
        "int f(void) {}\n",
        "<<<<<<< HEAD\nint f(int a) {}\n=======\nint f(long a) {}\n>>>>>>> b\n",
    );
    conflicted.change.status = Status::Unmerged;
    assert_eq!(unlisted(&conflicted), Some(Unlisted::Conflicted));
    let slow = "int f(void) { return 1; }\n".repeat(4_000);
    let within = |diff: &FileDiff| {
        Outline::within(diff, &GRAMMARS, Duration::ZERO, Duration::MAX).expect("the query compiles")
    };
    let timed_out = within(&diff("a.c", &slow, "\n"));
    assert_eq!(timed_out.unlisted, Some(Unlisted::TimedOut));
    let unparsed = within(&diff("a.c", &slow, &long));
    assert_eq!(unparsed.unlisted, Some(Unlisted::TooLarge));
    assert_eq!(unlisted(&diff("a.c", "int a;\n", "int a;\n")), None);
}

/// The files of this repository's commit 2e5b9f1: 11 of code, and the rest
/// in three groups.
#[test]
fn a_files_group_is_known_from_its_path() {
    let of = |path: &str| Group::of(path.into(), &GRAMMARS);
    for path in [
        "crates/dffy-core/src/cache.rs",
        "crates/dffy/src/cli.rs",
        "crates/dffy/src/config.rs",
        "crates/dffy/src/docs.rs",
        "crates/dffy/src/doctor.rs",
        "crates/dffy/src/json.rs",
        "crates/dffy/src/lib.rs",
        "crates/dffy/src/plugin/mod.rs",
        "crates/dffy/src/review/session.rs",
        "crates/dffy/src/tui/app.rs",
        "crates/dffy/src/tui/mod.rs",
    ] {
        assert_eq!(of(path), Group::Code, "{path}");
    }
    for path in [
        "crates/dffy/src/plugin/tests.rs",
        "crates/dffy/src/review/session/tests.rs",
        "crates/dffy/tests/cli.rs",
        "crates/dffy/tests/common/mod.rs",
        "crates/dffy/tests/compare.rs",
        "crates/dffy/tests/mcp.rs",
        "crates/dffy/tests/plugins.rs",
        "crates/dffy/tests/tui.rs",
        "plugins/agent/tests/fixtures/README.md",
    ] {
        assert_eq!(of(path), Group::Tests, "{path}");
    }
    for path in [
        "CHANGELOG.md",
        "README.md",
        "docs/config.md",
        "docs/install.md",
        "docs/plugins.md",
        "docs/troubleshooting.md",
        "docs/usage.md",
        "docs/viewer.md",
        "Documentation/admin-guide/acpi.rst",
    ] {
        assert_eq!(of(path), Group::Docs, "{path}");
    }
    for path in [
        "crates/dffy/src/snapshots/dffy__config__tests__defaults.snap",
        "Cargo.lock",
        "package.json",
        // Its format says nothing, and neither does a name.
        "LICENSE",
        "requirements.txt",
        "docs/Makefile.template",
        // Only its `#!` line would say it's code.
        "bin/release",
    ] {
        assert_eq!(of(path), Group::Other, "{path}");
    }
}

/// Where a language's test tool says which code is a test by what's written
/// on it, a file with a test is tests whatever its name, on either side. A
/// mark in a comment or a string is none, and a language whose tests live
/// in its code's files keeps them in its code.
#[test]
fn a_file_whose_code_marks_tests_is_tests() {
    let tests = [
        (
            "App.Tests/FooTests.cs",
            "public class FooTests {\n    [Fact]\n    public void A() { Assert.True(b); }\n}\n",
        ),
        (
            "App.Tests/BarTests.cs",
            "public class BarTests {\n    [Xunit.FactAttribute(Skip = \"x\")]\n    public void A() {}\n}\n",
        ),
        (
            "App.Tests/Nunit.cs",
            "namespace A;\npublic class B {\n    [TestCase(1)]\n    public void A(int a) {}\n}\n",
        ),
        (
            "App.Tests/Issue.cs",
            "#if !NET20\nusing System;\n#if DNXCORE50\nusing Xunit;\n#else\nusing NUnit.Framework;\n#endif\n\nnamespace A.Tests.Issues\n{\n    [TestFixture]\n    public class Issue : TestFixtureBase\n    {\n        [Test]\n        public void Test()\n        {\n        }\n    }\n}\n#endif\n",
        ),
        (
            "App.Tests/Inner.cs",
            "namespace A\n{\n    public class Inner : Base\n    {\n#if !NET20\n        public class Model\n        {\n            public int A { get; set; }\n        }\n#endif\n\n#if !PORTABLE\n        [Test]\n        public void Test()\n        {\n        }\n#endif\n    }\n}\n",
        ),
        (
            "App.Tests/MsTest.cs",
            "[TestClass]\npublic class B {\n    [TestMethod]\n    public void A() {}\n}\n",
        ),
        (
            "AppTests/FooTests.swift",
            "import XCTest\n\nfinal class FooTests: XCTestCase {\n    func helper() {}\n}\n",
        ),
        (
            "AppTests/Bar.swift",
            "import Testing\n\n@Test func a() {\n    #expect(b)\n}\n",
        ),
        (
            "AppTests/Suite.swift",
            "@Suite struct Checks {\n    let a = 1\n}\n",
        ),
        (
            "src/integration/FooIT.java",
            "class FooIT {\n  @org.junit.jupiter.api.Test\n  void a() {}\n}\n",
        ),
        (
            "src/integration/Foo.kt",
            "class Foo {\n  @Test\n  fun a() {}\n}\n",
        ),
        (
            "app/Checks.php",
            "<?php\nclass Checks extends \\PHPUnit\\Framework\\TestCase {\n  public function a() {}\n}\n",
        ),
        (
            "src/Checks.scala",
            "class Checks extends AnyFunSuite {\n  test(\"a\") {}\n}\n",
        ),
        (
            "lib/checks.ex",
            "defmodule Checks do\n  use ExUnit.Case, async: true\n\n  def a, do: 1\nend\n",
        ),
    ];
    let code = [
        (
            "App/Foo.cs",
            "public class Foo {\n    // [Fact]\n    [TestInitialize]\n    public void A() { B(\"[Fact]\"); }\n}\n",
        ),
        (
            "App/Foo.swift",
            "final class Foo: BaseTestCase {\n    func testA() {}\n}\n",
        ),
        (
            "src/main/Foo.java",
            "class Foo {\n  @Override\n  public String toString() { return \"@Test\"; }\n}\n",
        ),
        ("app/Model.php", "<?php\nclass Model extends Base {\n}\n"),
        ("src/lib.rs", "#[test]\nfn a() {}\n"),
    ];
    are_tests(&tests, &code);
}

/// The group of `path`'s file from `old` to `new`, as its outline says it
/// and as [`Group::of_diff`] does.
fn group_of(path: &str, old: &str, new: &str) -> Group {
    let diff = diff(path, old, new);
    let outline = Outline::of(&diff, &GRAMMARS).expect("outlines");
    assert_eq!(Group::of_diff(&diff, &GRAMMARS), outline.group, "{path}");
    outline.group
}

/// That `tests` are tests, added or deleted, and `code` is code.
fn are_tests(tests: &[(&str, &str)], code: &[(&str, &str)]) {
    for &(path, text) in tests {
        assert_eq!(group_of(path, "", text), Group::Tests, "{path}");
        assert_eq!(group_of(path, text, ""), Group::Tests, "{path}, deleted");
    }
    for &(path, text) in code {
        assert_eq!(group_of(path, "", text), Group::Code, "{path}");
    }
}

/// Where a test file imports its framework, a file that imports a test
/// framework's own module is tests: in Python, beside a function the
/// framework runs. A module of another name, or a framework's own that's
/// no test's, is none.
#[test]
fn a_file_that_imports_a_test_framework_is_tests() {
    let tests = [
        (
            "AppTests/Helper.swift",
            "import XCTest\n\nfinal class Helper: BaseTestCase {\n    func testA() {}\n}\n",
        ),
        (
            "AppTests/Fixture.swift",
            "@testable import App\nimport Testing\n\nstruct Fixture {\n    let a = 1\n}\n",
        ),
        (
            "src/integration/Rules.java",
            "import static org.junit.Assert.assertEquals;\n\nclass Rules {\n  void a() {}\n}\n",
        ),
        (
            "src/integration/Checks.kt",
            "import kotlin.test.assertEquals\n\nfun a() {}\n",
        ),
        (
            "src/Fixture.scala",
            "import munit.FunSuite\n\nobject Fixture {\n  def a = 1\n}\n",
        ),
        (
            "lib/checks.py",
            "import pytest\n\n\ndef test_a():\n    assert b()\n",
        ),
        (
            "lib/cases.py",
            "from unittest import TestCase\n\n\nclass A(TestCase):\n    def test_a(self):\n        pass\n",
        ),
        (
            "src/sum.check.ts",
            "import { it, expect } from 'vitest';\n\nit('a', () => {});\n",
        ),
        (
            "lib/checks.rb",
            "require \"minitest/autorun\"\n\nclass A < Minitest::Test\nend\n",
        ),
        ("src/sum.cc", "#include <gtest/gtest.h>\n\nTEST(A, B) {}\n"),
    ];
    let code = [
        ("App/Run.swift", "import Foundation\n\nfunc testA() {}\n"),
        // A plugin of pytest's, which has no test of its own.
        ("lib/plugin.py", "import pytest\n\n\ndef run():\n    pass\n"),
        (
            "vitest.config.ts",
            "import { defineConfig } from 'vitest/config';\n\nexport default defineConfig({});\n",
        ),
    ];
    are_tests(&tests, &code);
}

/// The comments and attributes directly above a definition are its, and
/// those after a blank line nobody's. Attributes are the declaration's.
#[test]
fn comments_and_attributes_above_a_definition_are_its() {
    let old = "//! A file.

/// One.
fn one() {}

#[inline]
fn two() {}

// Nobody's.

fn three() {}
";
    let new = "//! The file.

/// The first.
fn one() {}

#[cold]
fn two() {}

// Still nobody's.

fn three() {}
";
    assert_eq!(
        shown("a.rs", old, new),
        "  changed function one +4-4
* declaration function two +7-7
  outside -1-1 +1-1 -9-9 +9-9
"
    );
    assert_eq!(
        shown(
            "a.py",
            "# One.\n@cached\ndef f():\n    pass\n",
            "# Two.\n@cached(1)\ndef f():\n    pass\n"
        ),
        "* declaration function f +3-4\n"
    );
    assert_eq!(
        shown(
            "a.ts",
            "function f() {\n  return 1;\n}\n",
            "export function f() {\n  return 1;\n}\n"
        ),
        "* declaration function f +1-3\n"
    );
}

/// A closing line the diff gives to a neighbor doesn't list the neighbor.
#[test]
fn an_addition_that_shares_a_line_lists_only_itself() {
    let old = "fn a() {
    f();
}
";
    let new = "fn a() {
    f();
}

fn b() {
    f();
}
";
    let mut diff = diff("a.rs", old, new);
    // The same change with `a`'s last lines as the added ones.
    let added: Vec<usize> = vec![2, 3, 4, 5];
    let hunk = &mut diff.hunks[0];
    hunk.lines.clear();
    for new in 0..7 {
        let is_added = added.contains(&new);
        hunk.lines.push(crate::diff::Line {
            kind: if is_added {
                LineKind::Added
            } else {
                LineKind::Context
            },
            old: if new < 6 { new.min(2) } else { 2 },
            new,
            emphasis: Vec::new(),
            unchanged: crate::diff::Unchanged::No,
            block_start: false,
            paired: false,
        });
    }
    let outline = Outline::of(&diff, &GRAMMARS).expect("the query compiles");
    assert_eq!(show(&outline), "  new function b +5-7\n  outside +3-3\n");
}

/// A function that moved within its file changed no declaration and no
/// body.
#[test]
fn a_function_moved_within_its_file_only_changed() {
    let a = "fn a() {\n    one();\n    two();\n    three();\n}\n\n";
    let b = "fn b() {\n    four();\n    five();\n    six();\n}\n\n";
    let c = "fn c() {}\n";
    let shown = shown("a.rs", &[a, b, c].concat(), &[b, c, a].concat());
    assert_eq!(shown, "  changed function a +8-12\n");
}

/// Layout alone doesn't change a declaration.
#[test]
fn a_rewrapped_declaration_only_changed() {
    assert_eq!(
        shown(
            "a.c",
            "int f(int a, int b)\n{\n\treturn a;\n}\n",
            "int f(int a,\n      int b)\n{\n\treturn a;\n}\n",
        ),
        "  changed function f +1-5\n"
    );
}

/// A type is listed for its members, as changed only by lines no member
/// has, and members that aren't inside it are under it too.
#[test]
fn members_are_under_their_type() {
    assert_eq!(
        shown(
            "a.go",
            "package p\n\ntype T struct {\n\tA int\n\tB int\n}\n\nfunc (t *T) F() int {\n\treturn 1\n}\n",
            "package p\n\ntype T struct {\n\tA int\n\tC int\n}\n\nfunc (t *T) F() int {\n\treturn 2\n}\n",
        ),
        "* - struct T +3-6
* removed field B -5-5 in T
  new field C +5-5 in T
  body method F +8-10 in T
"
    );
    assert_eq!(
        shown(
            "a.rs",
            "pub struct P {\n    a: u8,\n    // one\n}\n",
            "pub struct P {\n    a: u8,\n    // two\n}\n",
        ),
        "  changed struct P +1-4\n"
    );
    assert_eq!(
        shown(
            "a.rs",
            "struct P {\n    a: u8,\n}\n",
            "pub struct P {\n    a: u8,\n}\n"
        ),
        "* declaration struct P +1-3\n"
    );
}

/// A trait's method and a type alias are all declaration.
#[test]
fn what_has_no_body_is_all_declaration() {
    assert_eq!(
        shown(
            "a.rs",
            "type A = u8;\ntrait T {\n    fn f(&self);\n}\n",
            "type A = u16;\ntrait T {\n    fn f(&mut self);\n}\n",
        ),
        "* declaration type A +1-1\n* - trait T +2-4\n* declaration method f +3-3 in T\n"
    );
}

/// What a field, a property or a variant is, its type included, is its
/// declaration.
#[test]
fn a_changed_field_or_variant_is_a_declaration() {
    assert_eq!(
        shown(
            "a.rs",
            "struct P {\n    /// One.\n    a: u8,\n    #[x]\n    b: u8,\n    /// C.\n    c: u8,\n}\nenum E {\n    A(u8),\n}\n",
            "struct P {\n    /// One.\n    a: u16,\n    #[y]\n    b: u8,\n    /// Other.\n    c: u8,\n}\nenum E {\n    A(u16),\n}\n",
        ),
        "* - struct P +1-8
* declaration field a +3-3 in P
* declaration field b +5-5 in P
  changed field c +7-7 in P
* - enum E +9-11
* declaration enumerator A +10-10 in E
"
    );
    let cases = [
        (
            "a.c",
            "struct p {\n\tint a;\n};\n",
            "struct p {\n\tlong a;\n};\n",
            "field a",
        ),
        (
            "a.ts",
            "interface P {\n  a: string;\n}\n",
            "interface P {\n  a?: string;\n}\n",
            "field a",
        ),
        (
            "a.kt",
            "class P {\n  var a: Int = 1\n}\n",
            "class P {\n  var a: Long = 1\n}\n",
            "field a",
        ),
        (
            "a.cs",
            "class P {\n  public int A { get; set; }\n}\n",
            "class P {\n  internal int A { get; set; }\n}\n",
            "field A",
        ),
        (
            "a.py",
            "class P:\n    a: int = 1\n",
            "class P:\n    a: str = 1\n",
            "field a",
        ),
    ];
    for (path, old, new, name) in cases {
        let shown = shown(path, old, new);
        assert!(
            shown.contains(&format!("* declaration {name}")),
            "{path}: {shown}"
        );
    }
}

/// An initializer, a default, an accessor or a variant's number isn't.
#[test]
fn a_fields_value_alone_only_changed() {
    let cases = [
        (
            "a.js",
            "class P {\n  a = 1;\n}\n",
            "class P {\n  a = 2;\n}\n",
            "field a",
        ),
        (
            "a.ts",
            "class P {\n  a: number;\n}\n",
            "class P {\n  a: number = 1;\n}\n",
            "field a",
        ),
        (
            "a.kt",
            "class P(val a: Int = 1) {\n  val b: Int = 1\n}\n",
            "class P(val a: Int = 2) {\n  val b: Int = 2\n}\n",
            "field b",
        ),
        (
            "a.cs",
            "class P {\n  public int A { get; set; }\n}\n",
            "class P {\n  public int A { get; private set; } = 1;\n}\n",
            "field A",
        ),
        (
            "a.swift",
            "class P {\n  var a: Int { 1 }\n}\n",
            "class P {\n  var a: Int { 2 }\n}\n",
            "field a",
        ),
        (
            "A.java",
            "enum E {\n  A(1)\n}\n",
            "enum E {\n  A(2)\n}\n",
            "enumerator A",
        ),
        (
            "a.rs",
            "enum E {\n    A = 1,\n}\n",
            "enum E {\n    A = 2,\n}\n",
            "enumerator A",
        ),
        (
            "a.ex",
            "defmodule P do\n  defstruct [:a, b: 1]\nend\n",
            "defmodule P do\n  defstruct [:a, b: 2]\nend\n",
            "field b",
        ),
    ];
    for (path, old, new, name) in cases {
        let shown = shown(path, old, new);
        assert!(
            shown.contains(&format!("  changed {name}")),
            "{path}: {shown}"
        );
        assert!(!shown.contains("declaration"), "{path}: {shown}");
    }
}

/// A constant's or a variable's type is its declaration, and its value
/// isn't.
#[test]
fn a_constants_type_is_its_declaration() {
    let cases = [
        (
            "a.rs",
            "const A: u8 = 1;\n",
            "const A: u16 = 1;\n",
            "const A: u8 = 2;\n",
        ),
        (
            "a.rs",
            "static A: u8 = 1;\n",
            "static A: u16 = 1;\n",
            "static A: u8 = 2;\n",
        ),
        (
            "a.go",
            "package p\n\nvar A int = 1\n",
            "package p\n\nvar A uint = 1\n",
            "package p\n\nvar A int = 2\n",
        ),
        (
            "a.ts",
            "const A: number = 1;\n",
            "const A: any = 1;\n",
            "const A: number = 2;\n",
        ),
        ("a.py", "A: int = 1\n", "A: str = 1\n", "A: int = 2\n"),
        (
            "a.zig",
            "const A: u8 = 1;\n",
            "const A: u16 = 1;\n",
            "const A: u8 = 2;\n",
        ),
        (
            "a.cpp",
            "const int A = 1;\n",
            "const long A = 1;\n",
            "const int A = 2;\n",
        ),
    ];
    for (path, old, ty, value) in cases {
        let of = |new| outline(path, old, new).items[0].mark;
        assert_eq!(of(ty), Some(Mark::DeclarationChanged), "{path}");
        assert_eq!(of(value), Some(Mark::Changed), "{path}");
    }
}

/// A name added beside another is no change to it.
#[test]
fn a_name_added_beside_another_is_new_alone() {
    for (path, old, new, name) in [
        (
            "a.c",
            "struct p {\n\tint a, *b;\n};\n",
            "struct p {\n\tint a, *b, c;\n};\n",
            "field c",
        ),
        (
            "a.js",
            "const a = 1;\n",
            "const a = 1, b = 2;\n",
            "constant b",
        ),
        (
            "a.go",
            "package p\n\nvar a, b int\n",
            "package p\n\nvar a, b, c int\n",
            "variable c",
        ),
    ] {
        let outline = outline(path, old, new);
        let marked = (outline.items.iter()).filter(|item| item.mark.is_some());
        assert_eq!(marked.count(), 1, "{path}: {}", show(&outline));
        assert!(show(&outline).contains(&format!("  new {name}")), "{path}");
    }
}

/// The kernel's definition macros, and a function whose attribute the
/// grammar can't parse.
#[test]
fn kernel_definitions_are_listed() {
    let old = "SYSCALL_DEFINE1(close, int, fd)
{
	return 0;
}
static __printf(1, 2) int note(const char *f, ...)
{
	return 0;
}
static DEFINE_MUTEX(lock);
";
    let new = "SYSCALL_DEFINE1(close, int, fd)
{
	return 1;
}
static __printf(1, 2) int note(const char *f, ...)
{
	return 1;
}
static DEFINE_SPINLOCK(lock);
";
    assert_eq!(
        shown("a.c", old, new),
        "  body function sys_close +1-4
  body function note +5-8
  changed variable lock +9-9
"
    );
}

/// The hash tells one text from another, layout aside, and for what's on
/// both sides either of them.
#[test]
fn an_items_hash_is_its_texts() {
    let hash = |old: &str, new: &str| outline("a.rs", old, new).items[0].hash;
    let f = "/// F.\nfn f() {\n    one();\n}\n";
    let added = hash("\n", f);
    assert_eq!(added, hash(f, "\n"));
    assert_eq!(added, hash("\n", &f.replace("    ", "\t\t")));
    assert_ne!(added, hash("\n", &f.replace("F.", "G.")));
    let edited = hash(f, &f.replace("one", "two"));
    assert_ne!(added, edited);
    assert_ne!(edited, hash(f, &f.replace("one", "three")));
    assert_ne!(
        edited,
        hash(&f.replace("one", "three"), &f.replace("one", "two"))
    );
    // FNV-1a's of `///F.fnf(){one();}`.
    assert_eq!(added, 0x2d68_2af8_38a7_05c1);
}

/// Removed code is listed where it was.
#[test]
fn a_removed_definition_is_where_it_was() {
    assert_eq!(
        shown(
            "a.py",
            "def a():\n    pass\n\n\ndef b():\n    pass\n\n\ndef c():\n    x()\n",
            "def new():\n    pass\n\n\ndef a():\n    pass\n\n\ndef c():\n    y()\n",
        ),
        "  new function new +1-2\n* removed function b -5-6\n  body function c +9-10\n"
    );
}

/// A name declared among others in one statement is its own part of it: a
/// change to another's value is none to it.
#[test]
fn a_name_among_others_changes_by_its_own_part() {
    let (one, two) = ("const a = 1, b = 2;\n", "const a = 1, b = 3;\n");
    assert_eq!(shown("a.js", one, two), "  changed constant b +1-1\n");
    let functions = |g: &str| format!("const f = () => 1, g = () => {g};\n");
    assert_eq!(
        shown("a.js", &functions("1"), &functions("2")),
        "  changed function g +1-1\n"
    );
    // What's before the names is every one's.
    assert_eq!(
        shown("a.js", one, "let a = 1, b = 2;\n"),
        "* removed constant a -1-1
* removed constant b -1-1
  new variable a +1-1
  new variable b +1-1
"
    );
    assert_eq!(
        shown(
            "a.go",
            "package p\n\nvar a, b int\n",
            "package p\n\nvar a, b uint\n"
        ),
        "* declaration variable a +3-3\n* declaration variable b +3-3\n"
    );
}

/// Thousands of names in one statement are read in time that grows with
/// it, and deep nesting and long lines within the time there is.
#[test]
fn many_names_in_one_statement_are_read() {
    let list = |name: &dyn Fn(usize) -> String, between: &str| {
        (0..4_000).map(name).collect::<Vec<_>>().join(between)
    };
    for (path, old, new) in [
        (
            "a.ts",
            format!("const {};\n", list(&|i| format!("a{i} = 1"), ",")),
            format!("const {};\n", list(&|i| format!("a{i} = 2"), ",")),
        ),
        (
            "a.ts",
            format!("const {};\n", list(&|i| format!("a{i} = () => 1"), ",")),
            format!("const {};\n", list(&|i| format!("a{i} = () => 2"), ",")),
        ),
        (
            "a.go",
            format!("package p\nvar {} int\n", list(&|i| format!("a{i}"), ", ")),
            format!("package p\nvar {} uint\n", list(&|i| format!("a{i}"), ", ")),
        ),
        (
            "a.c",
            format!(
                "struct p {{ int {}; }};\n",
                list(&|i| format!("a{i}"), ", ")
            ),
            format!(
                "struct p {{ long {}; }};\n",
                list(&|i| format!("a{i}"), ", ")
            ),
        ),
        (
            "a.rb",
            format!(
                "class P\n  attr_reader {}\nend\n",
                list(&|i| format!(":a{i}"), ", ")
            ),
            format!(
                "class P\n  attr_writer {}\nend\n",
                list(&|i| format!(":a{i}"), ", ")
            ),
        ),
        (
            "a.py",
            format!("{} = f()\n", list(&|i| format!("a{i}"), ", ")),
            format!("{} = g()\n", list(&|i| format!("a{i}"), ", ")),
        ),
    ] {
        let outline = outline(path, &old, &new);
        if outline.unlisted.is_none() {
            assert!(outline.items.len() >= 4_000, "{path}");
        } else {
            assert_eq!(outline.unlisted, Some(Unlisted::TimedOut), "{path}");
        }
        let diff = diff(path, &old, &new);
        drop(Mentions::of(&diff, &outline, &GRAMMARS));
    }
}

/// The time there is to read a side, and then to compare them, isn't the
/// parse's alone.
#[test]
fn comparing_the_sides_may_run_out_of_time() {
    let diff = diff("a.rs", "fn a() {}\n", "fn b() {}\n");
    let outline = Outline::within(&diff, &GRAMMARS, Duration::MAX, Duration::ZERO)
        .expect("the query compiles");
    assert_eq!(outline.unlisted, Some(Unlisted::TimedOut));
    assert!(outline.items.is_empty() && outline.outside.is_empty());
}

/// An overload and what `declare` declares are declarations of their own.
#[test]
fn a_typescript_declaration_without_a_body_has_a_row() {
    let file = |overload: &str, body: &str| {
        format!(
            "export function f(a: {overload}): void;\nexport function f(a: any): void {{\n  {body}();\n}}\n"
        )
    };
    assert_eq!(
        shown("a.ts", &file("string", "x"), &file("number", "y")),
        "* declaration function f +1-1\n  body function f +2-4 #1\n"
    );
    assert_eq!(
        shown(
            "a.ts",
            &file("string", "x"),
            &file("string", "x").replacen("export function f(a: string): void;\n", "", 1)
        ),
        "* removed function f -1-1\n"
    );
    for class in ["class P", "abstract class P"] {
        let file = |overload: &str| {
            format!(
                "{class} {{\n  m(a: {overload}): void;\n  m(a: any) {{\n    x();\n  }}\n  constructor(a: {overload});\n  constructor(a: any) {{}}\n}}\n"
            )
        };
        assert_eq!(
            shown("a.ts", &file("string"), &file("number")),
            "* - class P +1-8\n* declaration method m +2-2 in P\n* declaration method constructor +6-6 in P\n"
        );
    }
    assert_eq!(
        shown(
            "a.d.ts",
            "declare function f(a: string): void;\nexport declare const a: string;\ndeclare class P {\n  m(): void;\n}\ndeclare module \"q\" {\n  export function g(): void;\n}\n",
            "declare function f(a: number): void;\nexport declare const a: number;\ndeclare class P {\n  m(): string;\n}\ndeclare module \"q\" {\n  export function g(): string;\n}\n",
        ),
        "* declaration function f +1-1
* declaration constant a +2-2
* - class P +3-5
* declaration method m +4-4 in P
* declaration function g +7-7
"
    );
}

/// A Zig function that makes a type has the type's members, and its body is
/// never said to be all that changed.
#[test]
fn a_zig_types_function_holds_its_members() {
    let file = |f: &str, rest: &str| {
        format!(
            "pub fn List(comptime T: type) type {{\n    return struct {{\n        items: []T,\n        pub fn {f}(self: *@This()) void {{\n            {rest};\n        }}\n        const Node = struct {{\n            fn g() void {{}}\n        }};\n    }};\n}}\n"
        )
    };
    assert_eq!(
        shown("a.zig", &file("push", "x()"), &file("push", "y()")),
        "  - function List +1-11\n  body method push +4-6 in List\n"
    );
    assert_eq!(
        shown("a.zig", &file("push", "x()"), &file("pop", "x()")),
        "* - function List +1-11
* removed method push -4-6 in List
  new method pop +4-6 in List
"
    );
    let choose = |b: &str| {
        format!("fn Choose(comptime a: bool) type {{\n    return if (a) u8 else {b};\n}}\n")
    };
    assert_eq!(
        shown("a.zig", &choose("u16"), &choose("u32")),
        "  changed function Choose +1-3\n"
    );
    assert_eq!(
        shown(
            "a.zig",
            &choose("u16"),
            &choose("u16").replace("a: bool", "a: u8")
        ),
        "* declaration function Choose +1-3\n"
    );
    assert_eq!(
        shown(
            "a.zig",
            "fn f() u8 {\n    return 1;\n}\n",
            "fn f() u8 {\n    return 2;\n}\n"
        ),
        "  body function f +1-3\n"
    );
}

/// What's no longer a definition, in code that parses, is gone, though its
/// own lines stay.
#[test]
fn a_definition_that_goes_away_where_it_is_is_removed() {
    let f = "fn f() {\n    one();\n}\n";
    for (path, old, new) in [
        ("a.rs", f.to_owned(), format!("/*\n{f}*/\n")),
        // Code elsewhere in the file that its grammar doesn't parse.
        (
            "a.rs",
            format!("fn x() {{ a b c }}\n\n{f}"),
            format!("fn x() {{ a b c }}\n\n/*\n{f}*/\n"),
        ),
        (
            "a.py",
            "def f():\n    one()\n".to_owned(),
            "\"\"\"\ndef f():\n    one()\n\"\"\"\n".to_owned(),
        ),
        (
            "a.rb",
            "def f\n  one\nend\n".to_owned(),
            "__END__\ndef f\n  one\nend\n".to_owned(),
        ),
    ] {
        let removed = shown(path, &old, &new);
        assert!(
            removed.contains("* removed function f"),
            "{path}: {removed}"
        );
        let back = shown(path, &new, &old);
        assert!(back.contains("  new function f"), "{path}: {back}");
    }
    let of = |name: &str| format!("impl {name} {{\n    fn f() {{\n        one();\n    }}\n}}\n");
    assert_eq!(
        shown("a.rs", &of("S"), &of("T")),
        "* removed method f -2-4\n  new method f +2-4\n  outside -1-1 +1-1\n"
    );
}

/// A Ruby or an Elixir method's name is all of what's written, so none is
/// taken for another.
#[test]
fn a_methods_whole_name_tells_it_apart() {
    let file = |names: &[&str]| {
        let defs = (names.iter()).map(|name| format!("  def {name}(x) = \"{name}\"\n"));
        format!("class P\n{}end\n", defs.collect::<String>())
    };
    assert_eq!(
        shown(
            "a.rb",
            &file(&["x", "x?", "save", "save!", "==", "!"]),
            &file(&["x", "save!"])
        ),
        "* - class P +1-4
* removed method x? -3-3 in P
* removed method save -4-4 in P
* removed method == -6-6 in P
* removed method ! -7-7 in P
"
    );
    assert_eq!(
        shown(
            "a.rb",
            "def x\n  one\nend\n\ndef x=(y)\n  two\nend\n",
            "def x=(y)\n  two\nend\n"
        ),
        "* removed function x -1-3\n"
    );
    assert_eq!(
        shown(
            "a.ex",
            "defmodule P do\n  def get(x), do: x\n  def get!(x), do: x\nend\n",
            "defmodule P do\n  def get!(x), do: x\nend\n",
        ),
        "* removed method get -2-2\n"
    );
}

/// No keyword names a C definition: past an `#ifdef` that splits an `if`,
/// the grammar may read the rest as code at file scope. A macro doesn't
/// either, that makes a function or is above one.
#[test]
fn a_misread_c_function_is_not_listed_by_what_it_is_not() {
    assert_eq!(
        shown(
            "a.c",
            "else if (a) {\n\treturn 1;\n}\n",
            "else if (a) {\n\treturn 2;\n}\n",
        ),
        "  outside -2-2 +2-2\n"
    );
    assert_eq!(
        shown(
            "a.c",
            "BTF_SET_START(ids)\nBTF_ID(func, x)\nBTF_SET_END(ids)\n\nstatic int f(int a)\n{\n\treturn 1;\n}\n\nint BPF_PROG(test1, int a)\n{\n\treturn 1;\n}\n",
            "BTF_SET_START(ids)\nBTF_ID(func, x)\nBTF_SET_END(ids)\n\nstatic int f(int a)\n{\n\treturn 2;\n}\n\nint BPF_PROG(test1, int a)\n{\n\treturn 2;\n}\n",
        ),
        "  body function f +1-8\n  body function test1 +10-13\n"
    );
    assert_eq!(
        shown(
            "a.cc",
            "TEST_F(Suite, Works) {\n  f(1);\n}\n\nclass AB {\n  AB(T) {\n    f(1);\n  }\n};\n",
            "TEST_F(Suite, Works) {\n  f(2);\n}\n\nclass AB {\n  AB(T) {\n    f(2);\n  }\n};\n",
        ),
        "  body function Works +1-3\n  - class AB +5-9\n  body method AB +6-8 in AB\n"
    );
}

/// What a header declares for the files that include it, what an `extern`
/// block does, and what a module exports without a name.
#[test]
fn what_callers_see_declared_has_a_row() {
    let old = "int f(int a);\nextern int a, *b;\nint (*call)(int);\nextern int c __read_mostly;\nDECLARE_WAIT(x);\n";
    let new = "int f(long a);\nextern int a, **b;\nint (*call)(long);\nextern long c __read_mostly;\nDECLARE_WAIT(y);\n";
    assert_eq!(
        shown("a.h", old, new),
        "* declaration function f +1-1
* declaration variable b +2-2
  outside -3-5 +3-5
"
    );
    // Any other file's are in no header, so only it sees them.
    assert_eq!(shown("a.c", old, new), "  outside -1-5 +1-5\n");
    assert_eq!(
        shown(
            "a.rs",
            "extern \"C\" {\n    fn f(a: u8);\n    static A: u8;\n}\n",
            "extern \"C\" {\n    fn f(a: u16);\n    static A: u16;\n}\n",
        ),
        "* declaration function f +2-2\n* declaration static A +3-3\n"
    );
    for (old, new, want) in [
        (
            "export default function () {\n  a();\n}\n",
            "export default function (x) {\n  a();\n}\n",
            "* declaration function default +1-3\n",
        ),
        (
            "export default () => {\n  a();\n};\n",
            "export default () => {\n  b();\n};\n",
            "  body function default +1-3\n",
        ),
        (
            "module.exports = function () {\n  a();\n};\n",
            "module.exports = function () {\n  b();\n};\n",
            "  body function exports +1-3\n",
        ),
        (
            "export default connect(a);\n",
            "export default connect(b);\n",
            "  changed constant default +1-1\n",
        ),
        (
            "export default {\n  f() {\n    a();\n  },\n  g: () => {\n    a();\n  },\n  h: 1,\n};\n",
            "export default {\n  f() {\n    b();\n  },\n  g: () => {\n    b();\n  },\n  h: 2,\n};\n",
            "  body method f +2-4\n  body method g +5-7\n  outside -8-8 +8-8\n",
        ),
        (
            "module.exports = {\n  f() {\n    a();\n  },\n};\n",
            "module.exports = {\n  f(x) {\n    a();\n  },\n};\n",
            "* declaration method f +2-4\n",
        ),
    ] {
        assert_eq!(shown("a.js", old, new), want, "{old}");
        assert_eq!(shown("a.ts", old, new), want, "{old}");
    }
}

/// Types of one name in different ones are different types.
#[test]
fn a_type_in_another_is_not_one_in_a_third() {
    let class = |name: &str| format!("class {name}:\n    class Meta:\n        a = 1\n\n");
    let shown = shown(
        "a.py",
        &[class("A"), class("B")].concat(),
        &[class("B"), class("C")].concat(),
    );
    assert_eq!(
        shown,
        "* removed class A -1-3
* removed class Meta -2-3 in A
  changed class B +1-3
  new class C +5-7
  new class Meta +6-7 #2 in C
"
    );
}

/// A byte order mark and a comment among parameters are no part of a
/// declaration.
#[test]
fn a_mark_or_a_comment_is_no_declaration() {
    let f = "fn f(a: u8) {\n    one();\n}\n";
    assert_eq!(
        shown("a.rs", f, &format!("\u{feff}{f}")),
        "  outside -1-1 +1-1\n"
    );
    for (path, old, new) in [
        (
            "a.rs",
            "fn f(\n    a: u8, // one\n) {\n}\n",
            "fn f(\n    a: u8, // two\n) {\n}\n",
        ),
        (
            "a.c",
            "int f(int a /* one */)\n{\n}\n",
            "int f(int a /* two */)\n{\n}\n",
        ),
        (
            "a.ts",
            "const a: { b: string /* one */ } = c;\n",
            "const a: { b: string /* two */ } = c;\n",
        ),
    ] {
        let shown = shown(path, old, new);
        assert!(shown.starts_with("  changed"), "{path}: {shown}");
    }
}
