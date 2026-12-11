use super::super::codebase::tests::Fixture;

/// A function called `name` of `lines` lines that does things with `of`.
fn function(name: &str, of: &str, lines: usize) -> String {
    let line = format!("    {of}.push(1 + first({of}.len(), \"text\"));\n");
    let body = line.repeat(lines);
    format!("pub fn {name}({of}: &mut Vec<usize>) {{\n{body}}}\n\n")
}

/// Each copy with the function that it's one of.
fn copies(old: &[(&str, &str)], new: &[(&str, &str)]) -> Vec<String> {
    let f = Fixture::new(old, new);
    let copied = f.uses.copied(&f.codebase);
    let copied = copied.iter().map(|of| {
        let how = if of.exact { "is" } else { "is like" };
        format!(
            "{}:{} {how} {}:{}",
            of.path,
            of.place.lines.start + 1,
            of.of,
            of.lines.start + 1
        )
    });
    copied.collect()
}

#[test]
fn a_function_copied_is_seen() {
    let there = function("there", "list", 12);
    let exact = format!(
        "{}{}",
        function("other", "x", 3),
        function("copy", "list", 12)
    );
    let alike = function("copy", "all", 12);
    let old = [("src/a.rs", &*there)];
    assert_eq!(
        copies(&old, &[("src/b.rs", &exact)]),
        ["src/b.rs:7 is src/a.rs:1"]
    );
    assert_eq!(
        copies(&old, &[("src/b.rs", &alike)]),
        ["src/b.rs:1 is like src/a.rs:1"]
    );
    // Of two new ones that are the same, one is the copy.
    assert_eq!(
        copies(
            &[("src/x.rs", "\n")],
            &[("src/a.rs", &there), ("src/b.rs", &exact)]
        ),
        ["src/b.rs:7 is src/a.rs:1"]
    );
    // One that went to another file, one of few lines, a test's, and one
    // that does something else.
    let gone = "fn kept() {}\n";
    assert_eq!(
        copies(&old, &[("src/a.rs", gone), ("src/b.rs", &there)]),
        [""; 0]
    );
    let [short, other] = [function("short", "list", 3), function("copy", "list", 13)];
    let short = [("src/a.rs", &*short)];
    assert_eq!(copies(&short, &[("src/b.rs", short[0].1)]), [""; 0]);
    assert_eq!(copies(&old, &[("tests/b.rs", &exact)]), [""; 0]);
    assert_eq!(copies(&old, &[("src/b.rs", &other)]), [""; 0]);
}

/// The new code that nothing names, by path and line.
fn unused(old: &[(&str, &str)], new: &[(&str, &str)]) -> Vec<String> {
    let f = Fixture::new(old, new);
    let unused = f.uses.unused(&f.codebase);
    let unused = unused.iter();
    unused
        .map(|of| format!("{}:{}", of.path, of.place.lines.start + 1))
        .collect()
}

#[test]
fn new_code_that_nothing_names_is_seen() {
    let text = "\
fn lonely() {}

pub fn shown() {}

fn named() {}

fn caller() {
    named();
}

#[no_mangle]
fn handler() {}

const UNSAID: u8 = 1;

struct Alone;

impl Iterator for Other {
    fn next_one() {}
}

#[test]
fn a_test() {}

fn main() {}

fn in_text() {}
";
    let old = [("config/a.yaml", "run: in_text and caller\n")];
    assert_eq!(
        unused(&old, &[("src/a.rs", text)]),
        ["src/a.rs:1", "src/a.rs:14", "src/a.rs:16"]
    );
    // What a package that isn't published shows is as hidden.
    let closed = [("Cargo.toml", "[package]\nname = \"a\"\npublish = false\n")];
    assert_eq!(
        unused(&closed, &[("src/a.rs", "pub fn shown() {}\n")]),
        ["src/a.rs:1"]
    );
    let open = [
        ("Cargo.toml", "[package]\nname = \"a\"\n"),
        ("src/lib.rs", "pub mod a;\n"),
    ];
    assert_eq!(
        unused(&open, &[("src/a.rs", "pub fn shown() {}\n")]),
        [""; 0]
    );
}

/// Only what each language says nothing else may name.
#[test]
fn every_language_says_what_is_hidden() {
    for (path, text, want) in [
        (
            "a.go",
            "package a\n\nfunc lonely() {}\n\nfunc Shown() {}\n\nfunc init() {}\n",
            1,
        ),
        (
            "a.py",
            "def _lonely():\n    pass\n\n\ndef shown():\n    pass\n\n\n@route\ndef _marked():\n    pass\n",
            1,
        ),
        (
            "a.ts",
            "function lonely() {}\n\nexport function shown() {}\n\nexport const other = () => {};\n",
            1,
        ),
        (
            "A.java",
            "class A {\n  private void lonely() {}\n\n  void shown() {}\n\n  @Inject\n  private void marked() {}\n}\n",
            1,
        ),
        (
            "a.c",
            "static int lonely_show(void)\n{\n}\nDEVICE_ATTR_RO(lonely);\n",
            0,
        ),
        ("a.rb", "def lonely\nend\n", 0),
        ("a.sh", "lonely() {\n  :\n}\n", 0),
    ] {
        assert_eq!(
            unused(&[("x.txt", "\n")], &[(path, text)]).len(),
            want,
            "{path}"
        );
    }
}
