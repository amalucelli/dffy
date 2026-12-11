use super::super::tests::{Files, LONG};
use super::*;

impl Files {
    /// Each function that's told of, with how it's reached by what's said
    /// of the change alone.
    fn reached(&self) -> Vec<String> {
        shown(&self.uses.reached(None))
    }

    /// The same, when the files are all there are.
    fn reached_of_all(&self) -> Vec<String> {
        shown(&self.uses.reached(Some(&Codebase::of(&self.uses))))
    }
}

pub(super) fn shown(reached: &[Reached]) -> Vec<String> {
    (reached.iter())
        .map(|of| format!("{} {:?}", of.id.name, of.reach))
        .collect()
}

/// `name` as a function of a few lines that calls `calls`.
fn function(name: &str, calls: &str) -> String {
    format!("pub fn {name}() {{\n    {calls};\n    more();\n}}\n\n")
}

const TEST: &str = "#[test]\nfn it_works() {\n    one_thing();\n}\n";

/// From a test in a file of tests, and one in a file of other code.
#[test]
fn a_test_reaches_what_it_uses_and_what_that_uses() {
    let code = [
        function("one_thing", "another_thing()"),
        function("another_thing", "1"),
        function("nothing", "another_thing()"),
    ]
    .concat();
    let want = ["one_thing Directly", "another_thing Through", "nothing No"];
    let files = Files::of(&[("src/a.rs", "", &code), ("tests/a.rs", "", TEST)]);
    assert_eq!(files.reached(), want);
    let inline = format!("{code}#[cfg(test)]\nmod tests {{\n    {TEST}}}\n");
    assert_eq!(Files::of(&[("src/a.rs", "", &inline)]).reached(), want);
    assert_eq!(
        Files::of(&[("src/a.rs", "", &code), ("benches/a.rs", "", TEST)]).reached(),
        ["one_thing No", "another_thing No", "nothing No"],
        "a benchmark"
    );
}

/// What was there before may have tests that the change leaves alone, or
/// be used by code that does. It and all it uses can't be told of, unless
/// the change's own tests reach it.
#[test]
fn what_was_there_may_have_tests_already() {
    let code =
        |one: &str, two: &str| function("old_thing", one) + &function("other_old_thing", two);
    let old = code("1", "1");
    let now = code("2", "new_thing()") + &function("new_thing", "1");
    let change = ("src/a.rs", &*old, &*now);
    assert_eq!(
        Files::of(&[change]).reached(),
        [
            "old_thing Unknown",
            "other_old_thing Unknown",
            "new_thing Unknown"
        ]
    );
    // It calls the old one on a line the change keeps.
    let test = "#[test]\nfn it_works() {\n    old_thing();\n    first();\n}\n";
    let changed = test.replace("first", "second");
    let files = Files::of(&[change, ("tests/a.rs", test, &changed)]);
    assert_eq!(
        files.reached(),
        [
            "old_thing Directly",
            "other_old_thing Unknown",
            "new_thing Unknown"
        ]
    );
    let files = Files::of(&[change, ("tests/a.rs", "", test)]);
    assert_eq!(
        files.reached_of_all(),
        ["old_thing Directly", "other_old_thing No", "new_thing No"],
        "nothing's left to read"
    );
}

/// A name two functions have is the one's that the code says, or else it
/// can't be told which.
#[test]
fn a_name_that_two_have_is_not_told_of() {
    let member = |of: &str| {
        let run = function("make", "1");
        format!("pub struct {of};\n\nimpl {of} {{\n{run}}}\n")
    };
    let code = [("src/a.rs", member("One")), ("src/b.rs", member("Two"))];
    let reached = |test: &str| {
        let test = format!("#[test]\nfn t() {{\n    {test};\n}}\n");
        let [one, two] = &code;
        let files = Files::of(&[
            (one.0, "", &one.1),
            (two.0, "", &two.1),
            ("tests/a.rs", "", &test),
        ]);
        files.reached().join(", ")
    };
    for (test, want) in [
        ("One::make()", "make Directly, make No"),
        ("One::make(); Two::make()", "make Directly, make Directly"),
        ("x.make(One, Two)", "make Unknown, make Unknown"),
        ("x.make(One)", "make Directly, make Unknown"),
        ("x.make()", "make Unknown, make Unknown"),
        ("Three::make()", "make No, make No"),
        ("let make = || 1; make()", "make No, make No"),
        ("1", "make No, make No"),
    ] {
        assert_eq!(reached(test), want, "{test}");
    }
}

/// A call of a method that std's types have may be any of theirs.
#[test]
fn a_usual_name_is_not_told_of() {
    let store = format!(
        "pub struct Store;\n\nimpl Store {{\n{}}}\n",
        function("get", "1")
    );
    for (call, want) in [
        ("Store::get()", "get Directly"),
        ("x.get(Store)", "get Unknown"),
    ] {
        let test = format!("#[test]\nfn t() {{\n    {call};\n}}\n");
        let files = Files::of(&[("src/a.rs", "", &store), ("tests/a.rs", "", &test)]);
        assert_eq!(files.reached(), [want], "{call}");
    }
}

/// What a trait asks for runs where nothing says so, and so may what it
/// uses. A function passed on by its name may be a local of that.
#[test]
fn what_runs_unnamed_is_not_told_of() {
    let code = "pub struct One;

impl Drop for One {
    fn drop(&mut self) {
        let a = used_by_drop();
        more(a);
    }
}

fn used_by_drop() -> u8 {
    let x = 1;
    x + 1
}

fn passed() {
    let x = 1;
    more(x);
}

pub fn passes_on() {
    let x = [1];
    x.map(passed);
}
";
    let test = "#[test]\nfn t() {\n    passes_on();\n}\n";
    let files = Files::of(&[("src/a.rs", "", code), ("tests/a.rs", "", test)]);
    assert_eq!(
        files.reached(),
        [
            "drop Unknown",
            "used_by_drop Unknown",
            "passed Unknown",
            "passes_on Directly"
        ]
    );
}

/// All of a program may run when a test runs it.
#[test]
fn what_a_program_runs_is_not_told_of() {
    let code = format!("{}{}", function("main", "used()"), function("used", "1"));
    for (test, want) in [
        ("run(env!(\"CARGO_BIN_EXE_x\"))", "used Unknown"),
        ("main()", "used Unknown"),
        ("run(\"x\")", "used No"),
    ] {
        let test = format!("#[test]\nfn t() {{\n    {test};\n}}\n");
        let files = Files::of(&[("x/src/main.rs", "", &code), ("x/tests/a.rs", "", &test)]);
        assert_eq!(files.reached(), [want], "{test}");
        let other = Files::of(&[("y/src/main.rs", "", &code), ("x/tests/a.rs", "", &test)]);
        assert_ne!(other.reached(), ["used Through"], "{test}");
    }
}

/// Code names only what it can see.
#[test]
fn a_private_function_is_its_modules() {
    let code = "fn hidden() {\n    let x = 1;\n    x + 1\n}\n";
    for (path, test, want) in [
        ("src/a.rs", "src/a/tests.rs", "hidden Directly"),
        ("src/a/mod.rs", "src/a/tests.rs", "hidden Directly"),
        ("src/a.rs", "src/b/tests.rs", "hidden No"),
    ] {
        let text = "#[test]\nfn t() {\n    hidden();\n}\n";
        let files = Files::of(&[(path, "", code), (test, "", text)]);
        assert_eq!(files.reached(), [want], "{path} {test}");
    }
}

/// A module may go by another name.
#[test]
fn a_function_of_a_module_is_not_one_here() {
    let here = format!(
        "use inner as outer;\n\npub struct One;\n\nimpl One {{\n{}}}\n",
        function("go_on", "outer::go_on()")
    );
    let test = "#[test]\nfn t() {\n    One::go_on();\n}\n";
    let files = Files::of(&[
        ("src/a.rs", "", &here),
        ("src/a/inner.rs", "", &function("go_on", "1")),
        ("tests/a.rs", "", test),
    ]);
    let reached = files.reached();
    assert_eq!(reached[0], "go_on Directly");
    assert_ne!(reached[1], "go_on No");
}

/// Only functions that have code of their own to test.
#[test]
fn what_is_not_worth_a_test_is_left_out() {
    let files = Files::of(&[
        (
            "src/a.rs",
            LONG,
            "pub struct One;

pub trait Two {
    fn declared(&self);
}

impl One {
    pub fn getter(&self) -> u8 {
        self.one
    }
}

pub const THREE: u8 = 3;

#[cfg(test)]
mod tests {
    fn helper() {
        one();
        two();
    }
}
",
        ),
        ("src/moved.rs", "", LONG),
        ("src/main.rs", "", &function("main", "1")),
        ("tests/a.rs", "", &function("helper", "1")),
        ("examples/a.rs", "", &function("shown", "1")),
        ("a.h", "", "int f(int a);\n"),
        ("a.c", "", "int f(int a)\n{\n\tint b = a;\n\treturn b;\n}\n"),
    ]);
    assert_eq!(files.reached(), ["f No"]);
}
