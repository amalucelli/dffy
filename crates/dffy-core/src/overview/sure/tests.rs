use super::super::File;
use super::super::tests::Change;
use super::*;
use crate::git::Stat;
use crate::outline::tests::{GRAMMARS, diff, renamed};

/// What's plain from the change of `files`, each with its path and its
/// text before and after.
fn sure(files: &[(&str, &str, &str)]) -> Sure {
    let diffs: Vec<FileDiff> = (files.iter())
        .map(|(path, old, new)| diff(path, old, new))
        .collect();
    let listed = diffs
        .iter()
        .map(|diff| File::new(&diff.change, &Stat::default(), &GRAMMARS));
    let mut overview = Overview::new(listed.collect());
    for diff in &diffs {
        overview.witness(diff.change.path.clone(), Evidence::of(diff, &GRAMMARS));
    }
    overview.sure(&Uses::default(), None)
}

/// The facts of it, and what's worth a look.
pub(super) fn all(files: &[(&str, &str, &str)]) -> Vec<Fact> {
    let sure = sure(files);
    let mut all = [sure.facts, sure.look].concat();
    all.sort_by_key(|fact| fact.kind);
    all
}

/// The same, each place as `kind path:line text`.
fn seen(files: &[(&str, &str, &str)]) -> Vec<String> {
    let all = all(files);
    let places = all
        .iter()
        .flat_map(|fact| fact.places.iter().map(move |seen| (fact.kind, seen)));
    places
        .map(|(kind, seen)| {
            format!(
                "{kind:?} {}:{} {}",
                seen.path,
                seen.lines.start + 1,
                seen.text
            )
        })
        .collect()
}

/// The text of what's plain from the new file at `path`, as `kind text`.
fn kinds(path: &str, new: &str) -> Vec<String> {
    let seen = seen(&[(path, "", new)]);
    let short = seen.iter().map(|seen| {
        let mut parts = seen.splitn(3, ' ');
        let kind = parts.next().unwrap_or_default();
        format!("{kind} {}", parts.nth(1).unwrap_or_default())
    });
    short.collect()
}

#[test]
fn a_crash_left_in_is_seen() {
    let text = r#"
fn a() {
    let b = c().unwrap();
    d(format!("{}", e.unwrap()));
    todo!();
    panic!("no");
    // f.unwrap() and panic!()
    let g = "h.unwrap() panic!()";
    i.unwrap_or(1);
    j.lock().unwrap();
    k.expect("it's there");
}

const L: u8 = m().unwrap();

#[cfg(test)]
mod tests {
    #[test]
    fn n() {
        o().unwrap();
    }

    fn helps() {
        panic!("in a test");
    }
}
"#;
    assert_eq!(
        kinds("src/a.rs", text),
        [
            "TestAdded fn n() {",
            "Crash let b = c().unwrap();",
            "Crash d(format!(\"{}\", e.unwrap()));",
            "Crash todo!();",
            "Crash panic!(\"no\");",
        ]
    );
    for path in ["tests/a.rs", "examples/a.rs", "build.rs"] {
        assert_eq!(kinds(path, text), ["TestAdded fn n() {"], "{path}");
    }
}

/// A line that only moved, or that changed beside what's on it, brings
/// nothing.
#[test]
fn what_was_there_is_not_new() {
    let one = "fn a() {\n    b().unwrap();\n}\n";
    let two = "fn c() {\n    if d {\n        b().unwrap();\n    }\n}\n";
    assert_eq!(
        seen(&[("src/a.rs", one, ""), ("src/b.rs", "", two)]),
        [""; 0]
    );
    let edited = "fn a() {\n    b(1).unwrap();\n}\n";
    assert_eq!(seen(&[("src/a.rs", one, edited)]), [""; 0]);
    let more = "fn a() {\n    b(1).unwrap();\n    c().unwrap();\n}\n";
    assert_eq!(seen(&[("src/a.rs", one, more)]).len(), 1);
}

#[test]
fn a_warning_silenced_is_seen() {
    let text = "\
#![allow(dead_code)]

#[expect(clippy::a, reason = \"b\")]
fn a() {}

// Says why `#[allow(x)]` isn't here.
#[cfg_attr(test, allow(x))]
#[cfg(test)]
mod tests {
    #[allow(y)]
    fn b() {}
}
";
    assert_eq!(
        kinds("src/a.rs", text),
        [
            "Silenced #![allow(dead_code)]",
            "Silenced #[expect(clippy::a, reason = \"b\")]",
            "Silenced #[cfg_attr(test, allow(x))]",
            "SilencedInTests #[allow(y)]",
        ]
    );
    let old = "#[allow(a, reason = \"b\")]\nfn a() {}\n";
    let new = "#[expect(a, reason = \"c\")]\nfn a() {}\n";
    assert_eq!(seen(&[("src/a.rs", old, new)]), [""; 0]);
}

/// A Rust test called `name` that does `body`.
fn test(name: &str, body: &str) -> String {
    format!("#[test]\nfn {name}() {{\n{body}}}\n")
}

const CHECKS: &str = "    let a = make();\n    assert_eq!(a.b(1), \"two\");\n    assert!(a.c);\n";

#[test]
fn tests_that_come_and_go_are_seen() {
    let other = "    let x = other();\n    x.go();\n    assert_eq!(x, 3);\n    assert!(x.y());\n";
    let old = test("kept", CHECKS) + &test("gone", other);
    let new = test("kept", CHECKS) + &test("fresh", "    z();\n    w(\"a\");\n");
    assert_eq!(
        seen(&[("tests/a.rs", &old, &new)]),
        [
            "TestReplaced tests/a.rs:7 fn gone() {",
            "TestAdded tests/a.rs:7 fn fresh() {"
        ]
    );
    assert_eq!(
        seen(&[("tests/a.rs", &old, &test("kept", CHECKS))]),
        ["TestRemoved tests/a.rs:7 fn gone() {"]
    );
    let named = old.replace("gone", "a_test_of_the_other_one");
    let renamed = test("kept", CHECKS) + &test("a_test_of_the_other_two", "    q();\n    w();\n");
    assert_eq!(
        seen(&[("tests/a.rs", &named, &renamed)]),
        [
            "AssertionRemoved tests/a.rs:11 assert_eq!(x, 3);",
            "AssertionRemoved tests/a.rs:12 assert!(x.y());"
        ]
    );
}

/// One whose lines are mostly in another file's tests now may be one of
/// those, which isn't sure either way.
#[test]
fn a_test_that_may_be_another_now_is_not_said_to_be_gone() {
    let lines = "    one();\n    two();\n    three();\n";
    let old = test("gone", lines) + &test("kept", CHECKS);
    let long = format!("{lines}    let x = a(b, c, d, e, f, g, h);\n    i(j, k, l, m, n, o, p);\n");
    assert_eq!(
        seen(&[
            ("tests/a.rs", &old, &test("kept", CHECKS)),
            ("tests/b.rs", "", &test("fresh", &long))
        ]),
        [
            "TestReplaced tests/a.rs:1 fn gone() {",
            "TestAdded tests/b.rs:1 fn fresh() {"
        ]
    );
    // Another may be it written anew, or what tests call.
    let helps = format!("fn helps() {{\n{lines}}}\n");
    for new in [test("fresh", "    z::<u8>();\n"), helps] {
        let found = seen(&[
            ("tests/a.rs", &old, &test("kept", CHECKS)),
            ("tests/b.rs", "", &new),
        ]);
        assert_eq!(found[0], "TestReplaced tests/a.rs:1 fn gone() {");
    }
    // One that stays has changed, and the file has the words of the one
    // that's gone. Or another is called as it was.
    let part = test("part", "    make();\n    make();\n");
    let changed = test("kept", &CHECKS.replace("b(1)", "b(2)"));
    let same = test("kept", "    s();\n    t();\n    u();\n");
    for gone in [part, same] {
        let found = seen(&[("tests/a.rs", &(test("kept", CHECKS) + &gone), &changed)]);
        assert!(
            found.len() == 1 && found[0].starts_with("TestReplaced"),
            "{found:?}"
        );
    }
}

/// Many files have a test of the same name, which says nothing of what it
/// tests.
#[test]
fn a_test_is_not_one_in_another_file_for_its_name() {
    for (name, gone, new) in [
        (
            "a_test.go",
            "func TestNew(t *testing.T) {\n\tgot := list.New(1, 2)\n\tif got.Len() != 2 {\n\t\tt.Fatal(\"len\")\n\t}\n}\n",
            "func TestNew(t *testing.T) {\n\tclient, err := mail.New(\"host\")\n\trequire.NoError(t, err)\n\tdefer client.Close()\n}\n",
        ),
        (
            "a.test.ts",
            "it('renders', () => {\n  const page = mount(Page);\n  expect(page.title).toBe('a');\n});\n",
            "it('renders', async () => {\n  await menu.open();\n  expect(menu.items).toHaveLength(3);\n});\n",
        ),
        (
            "test_a.py",
            "def test_invalid():\n    with raises(ValueError):\n        parse(\"x\")\n",
            "def test_invalid():\n    form = Form(name=None)\n    assert not form.is_valid()\n    assert form.errors == [\"name\"]\n",
        ),
        (
            "a_test.rs",
            "#[test]\nfn new() {\n    let list = List::new();\n    assert_eq!(list.len(), 0);\n}\n",
            "#[test]\nfn new() {\n    let mail = Mail::new(\"host\").open();\n    assert!(mail.sent.is_empty());\n}\n",
        ),
    ] {
        let [one, two] = [format!("tests/one/{name}"), format!("tests/two/{name}")];
        let kinds: Vec<Kind> = (all(&[(&one, gone, ""), (&two, "", new)]).iter())
            .map(|fact| fact.kind)
            .collect();
        assert_eq!(kinds, [Kind::TestReplaced, Kind::TestAdded], "{name}");
        // There it's the same one.
        assert_eq!(seen(&[(&one, gone, ""), (&two, "", gone)]), [""; 0]);
    }
}

/// One that only sets up the same, and checks something else, isn't it
/// under another name.
#[test]
fn a_test_is_not_another_for_what_it_sets_up() {
    for (path, sets_up, gone, new) in [
        (
            "a_test.go",
            "\tdb := open(t, \"path\")\n\tdefer db.Close()\n\tuser := create(t, db, \"name\", 3)\n\tif err := db.Save(user); err != nil {\n\t\tt.Fatal(err)\n\t}\n",
            "func TestDelete(t *testing.T) {\n@\tif db.Has(user.ID) {\n\t\tt.Error(\"still there\")\n\t}\n}\n",
            "func TestCount(t *testing.T) {\n@\tif n := db.Count(); n != 1 {\n\t\tt.Errorf(\"got %d\", n)\n\t}\n}\n",
        ),
        (
            "a.test.ts",
            "  const db = await open('path');\n  const user = await db.create({ name: 'a', age: 3 });\n  const page = render(user);\n",
            "it('shows who it is', async () => {\n@  expect(page.title).toBe('a');\n});\n",
            "it('logs out', async () => {\n@  page.press('logout');\n  expect(session.current).toBeNull();\n});\n",
        ),
        (
            "test_a.py",
            "    db = open_db(\"path\")\n    user = db.create(name=\"a\", age=3)\n    page = render(user, db)\n",
            "def test_title():\n@    assert page.title == \"a\"\n",
            "def test_logout():\n@    page.press(\"logout\")\n    assert session.current is None\n",
        ),
    ] {
        let [gone, new] = [gone, new].map(|text| text.replace('@', sets_up));
        let kinds: Vec<Kind> = (all(&[(path, &gone, &new)]).iter())
            .map(|fact| fact.kind)
            .collect();
        assert_eq!(kinds, [Kind::TestReplaced, Kind::TestAdded], "{path}");
    }
}

/// In Go a suite's are methods.
#[test]
fn a_test_that_goes_into_a_suite_is_not_removed() {
    let of = |opens: &str| format!("func {opens}TestA(t *testing.T) {{\n\tb(1)\n\tc(2)\n}}\n");
    let runs = "func Test(t *testing.T) {\n\tRun(t, s{})\n}\n";
    let suite = of("(s) ") + runs;
    assert_eq!(seen(&[("a_test.go", &of(""), &suite)]), [""; 0]);
    assert_eq!(
        seen(&[("a_test.go", &suite, "")]),
        ["TestRemoved a_test.go:1 func (s) TestA(t *testing.T) {"]
    );
}

/// Tests called the same are told apart by what they're in.
#[test]
fn tests_called_the_same_are_not_one() {
    let of = |group: &str, body: &str| {
        format!(
            "describe('{group}', () => {{\n  it('x', () => {{\n    expect(b(1)).toBe({body};\n  }});\n}});\n"
        )
    };
    let old = of("one", "2)") + &of("two", "9)");
    let new = of("two", "9);\n    c()");
    assert_eq!(
        seen(&[("a.test.ts", &old, &new)]),
        ["TestReplaced a.test.ts:2 it('x', () => {"]
    );
}

/// One that went to another file, or that's called something else, is
/// still there.
#[test]
fn a_test_that_moved_is_not_removed() {
    let one = test("one", CHECKS);
    let renamed = test("called_otherwise", CHECKS);
    assert_eq!(seen(&[("tests/a.rs", &one, &renamed)]), [""; 0]);
    assert_eq!(
        seen(&[("tests/a.rs", &one, ""), ("tests/b.rs", "", &one)]),
        [""; 0]
    );
    let inside = format!("#[cfg(test)]\nmod tests {{\n{renamed}\n}}\n");
    assert_eq!(
        seen(&[("tests/a.rs", &one, ""), ("src/b.rs", "", &inside)]),
        [""; 0]
    );
    let more = test("another", &CHECKS.replace("make()", "make_more()"));
    assert_eq!(seen(&[("tests/a.rs", &one, &more)]), [""; 0]);
    // Only some targets have it.
    let some = one.replace(
        "#[test]",
        "#[cfg_attr(not(a), tokio::test)]\n#[cfg_attr(a, test)]",
    );
    assert_eq!(seen(&[("tests/a.rs", &one, &some)]), [""; 0]);
    let helper = "#[cfg_attr(all(a, test), b)]\nfn c() {\n    d().unwrap();\n}\n";
    assert_eq!(kinds("src/a.rs", helper), ["Crash d().unwrap();"]);
}

#[test]
fn a_test_that_expects_something_else_is_seen() {
    let old = test("one", CHECKS);
    let changed = old.replace("\"two\"", "\"three\"");
    assert_eq!(
        seen(&[("tests/a.rs", &old, &changed)]),
        ["AnswerChanged tests/a.rs:4 assert_eq!(a.b(1), \"three\");"]
    );
    // It's given something else, or asks of something else.
    for (from, to) in [("b(1)", "b(2)"), ("make()", "make(3)"), ("a.c", "a.d")] {
        assert_eq!(
            seen(&[("tests/a.rs", &old, &old.replace(from, to))]),
            [""; 0],
            "{to}"
        );
    }
    let table = |rows: &str| {
        test(
            "one",
            &format!("    assert_eq!(a(), [{rows}], \"says\");\n"),
        )
    };
    let [old, new] = [table("\"b\""), table("\"b\", \"c\"")];
    assert_eq!(seen(&[("tests/a.rs", &old, &new)]).len(), 1);
    let says = old.replace("says", "says more");
    assert_eq!(seen(&[("tests/a.rs", &old, &says)]), [""; 0]);
    // Another test, only written like it.
    let old = test("one", CHECKS);
    let like = old
        .replace("\"two\"", "\"three\"")
        .replace("one()", "another()")
        .replace("make()", "q(r)");
    assert_eq!(seen(&[("tests/a.rs", &old, &like)]), [""; 0]);
    // It's only quoted otherwise.
    let ts = "it('a', () => {\n  expect(b).toBe('it\\'s \"c\"');\n});\n";
    let quoted = ts.replace("'it\\'s \"c\"'", "\"it's \\\"c\\\"\"");
    assert_eq!(seen(&[("a.test.ts", ts, &quoted)]), [""; 0]);
    let py = "def test_a():\n    assert b == u'c'\n";
    let quoted = py.replace("u'c'", "\"c\"");
    assert_eq!(seen(&[("test_a.py", py, &quoted)]), [""; 0]);
}

/// Each language's tests expect something else, and are given something
/// else.
#[test]
#[expect(clippy::too_many_lines, reason = "a table: a row per language")]
fn every_language_has_its_own_answers() {
    for (path, text, answer, other) in [
        (
            "a_test.go",
            "func TestA(t *testing.T) {\n\tgot := b(1)\n\tif got != 2 {\n\t\tt.Errorf(\"got %d\", got)\n\t}\n}\n",
            ("!= 2", "!= 3"),
            ("got %d", "found %d"),
        ),
        (
            "b_test.go",
            "func TestA(t *testing.T) {\n\tassert.Equal(t, 2, b(1), \"says\")\n}\n",
            ("(t, 2", "(t, 3"),
            ("says", "says more"),
        ),
        (
            "c_test.go",
            "func TestA(t *testing.T) {\n\trequire.True(t, b == 2, \"says\")\n}\n",
            ("== 2", "== 3"),
            ("says", "says more"),
        ),
        (
            "d_test.go",
            "func TestA(t *testing.T) {\n\tassert.Equal(t, 2, Asks(\"b\"))\n\tassert.Fail(t, \"says\")\n}\n",
            ("(t, 2", "(t, 3"),
            ("\"b\"", "\"c\""),
        ),
        (
            "e_test.go",
            "func TestA(t *testing.T) {\n\tassert.Equal(t, 2, b)\n\tassert.Fail(t, \"says\")\n}\n",
            ("(t, 2", "(t, 3"),
            ("says", "says more"),
        ),
        (
            "f_test.go",
            "func TestA(t *testing.T) {\n\tb := tests.AssertLoad(t, 1)\n\tassert.Equal(t, 2, b)\n}\n",
            ("(t, 2", "(t, 3"),
            ("(t, 1", "(t, 4"),
        ),
        (
            "test_a.py",
            "def test_a():\n    assert b(1) == 2, \"says\"\n",
            ("== 2", "== 3"),
            ("says", "says more"),
        ),
        (
            "test_b.py",
            "def test_a(self):\n    assert b(1) == 2\n",
            ("== 2", "== 3"),
            ("b(1)", "b(4)"),
        ),
        (
            "test_c.py",
            "def test_a():\n    assert f\"a {b}\" in c\n    assert \"d\" in c\n",
            ("\"d\"", "\"e\""),
            ("{b}", "{f()}"),
        ),
        (
            "a.test.ts",
            "it('a', () => {\n  expect(b(1)).toBe(2);\n});\n",
            ("toBe(2)", "toBe(3)"),
            ("b(1)", "b(4)"),
        ),
        (
            "b.test.ts",
            "it('a', () => {\n  expect(b).toBe(`c ${d}`);\n  expect(e).toBe(`f`);\n});\n",
            ("`f`", "`g`"),
            ("${d}", "${h}"),
        ),
        (
            "ATest.java",
            "class ATest {\n  @Test\n  void a() {\n    assertEquals(2, b(1));\n  }\n}\n",
            ("(2,", "(3,"),
            ("b(1)", "b(4)"),
        ),
        (
            "a_spec.rb",
            "it \"a\" do\n  expect(b(1)).to eq(2)\nend\n",
            ("eq(2)", "eq(3)"),
            ("b(1)", "b(4)"),
        ),
        (
            "a_test.exs",
            "test \"a\" do\n  assert b(1) == 2\nend\n",
            ("== 2", "== 3"),
            ("b(1)", "b(4)"),
        ),
        (
            "a_test.cc",
            "TEST(A, B) {\n  EXPECT_EQ(b(1), 2);\n}\n",
            (", 2)", ", 3)"),
            ("b(1)", "b(4)"),
        ),
        (
            "a_test.c",
            "static void a(struct kunit *test)\n{\n\tKUNIT_EXPECT_EQ(test, b(1), 2);\n\tkunit_info(test, \"says\");\n}\nstruct kunit_case c[] = { KUNIT_CASE(a) };\n",
            (", 2)", ", 3)"),
            ("says", "says more"),
        ),
        (
            "tests/ATests.cs",
            "class ATests {\n  [Fact]\n  public void A() {\n    Assert.Equal(2, B(x));\n  }\n}\n",
            ("(2,", "(3,"),
            ("B(x)", "B(y)"),
        ),
        (
            "Tests/ATests.swift",
            "class ATests {\n  func testA() {\n    XCTAssertEqual(b(x), 2)\n  }\n}\n",
            (", 2)", ", 3)"),
            ("b(x)", "b(y)"),
        ),
        (
            "App.Tests/ATests.cs",
            "class ATests {\n  [TestMethod]\n  public void A() {\n    Assert.AreEqual(2, B(x));\n  }\n}\n",
            ("(2,", "(3,"),
            ("B(x)", "B(y)"),
        ),
        (
            "App.Tests/BTests.cs",
            "class BTests {\n  [Test]\n  public void A() {\n    StringAssert.Contains(\"b\", B(x));\n  }\n}\n",
            ("\"b\"", "\"c\""),
            ("B(x)", "B(y)"),
        ),
        (
            "AppTests/ATests.swift",
            "class ATests: XCTestCase {\n  func testA() {\n    XCTAssertEqual(b(x), 2)\n  }\n}\n",
            (", 2)", ", 3)"),
            ("b(x)", "b(y)"),
        ),
        (
            "ATest.kt",
            "class ATest {\n  @Test\n  fun a() {\n    assertEquals(2, b(x))\n  }\n}\n",
            ("(2,", "(3,"),
            ("b(x)", "b(y)"),
        ),
        (
            "ATest.php",
            "<?php class ATest {\n  public function testA() {\n    $this->assertSame(2, b(x));\n  }\n}\n",
            ("(2,", "(3,"),
            ("b(x)", "b(y)"),
        ),
        (
            "a.zig",
            "test \"a\" {\n    try expectEqual(2, b(x));\n}\n",
            ("(2,", "(3,"),
            ("b(x)", "b(y)"),
        ),
    ] {
        let kinds = |(from, to): (&str, &str)| -> Vec<Kind> {
            let new = text.replace(from, to);
            assert_ne!(text, new, "{path}");
            (all(&[(path, text, &new)]).iter())
                .map(|fact| fact.kind)
                .collect()
        };
        assert_eq!(kinds(answer), [Kind::AnswerChanged], "{path}");
        assert_eq!(kinds(other), [], "{path}");
    }
}

/// A test in the language of `path` that does `body`.
fn test_of(path: &str, body: &str) -> String {
    match path {
        "a_test.go" => format!("func TestA(t *testing.T) {{\n\t{body}\n}}\n"),
        "test_a.py" => format!("def test_a(self):\n    {body}\n"),
        "a.test.ts" => format!("it('a', async () => {{\n  {body}\n}});\n"),
        "AppTests/ATests.swift" => {
            format!("final class ATests: XCTestCase {{\n  func testA() {{\n    {body}\n  }}\n}}\n")
        }
        "App.Tests/ATests.cs" => {
            format!("class ATests {{\n  [Fact]\n  public void A() {{\n    {body}\n  }}\n}}\n")
        }
        _ => format!("#[test]\nfn a() {{\n    {body}\n}}\n"),
    }
}

/// What a check says when it fails, and how long it waits or may take, is
/// no answer. What's beside it still is.
#[test]
#[expect(clippy::too_many_lines, reason = "a table: a row per check")]
fn what_a_check_says_when_it_fails_is_no_answer() {
    const NONE: (&str, &str) = ("", "");
    for (path, body, answer, other) in [
        (
            "a.test.ts",
            "assert.equal(x, 1, 'msg');",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "AppTests/ATests.swift",
            "XCTAssertEqual(x, 1, \"msg\")",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "AppTests/ATests.swift",
            "#expect(x == 1, \"msg\")",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "App.Tests/ATests.cs",
            "Assert.AreEqual(1, x, \"msg\");",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "App.Tests/ATests.cs",
            "Assert.True(x == 1, \"msg\");",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a.test.ts",
            "assert(x === 1, 'msg');",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a.test.ts",
            "assert.isTrue(x, 'msg');",
            NONE,
            ("msg", "more"),
        ),
        ("a.test.ts", "assert.fail('msg');", NONE, ("msg", "more")),
        (
            "a.test.ts",
            "expect(x, 'msg').toBe(1);",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a.test.ts",
            "expect(x).not.to.equal(1, 'msg');",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a.test.ts",
            "await expect(x).toHaveText('b', { timeout: 5 });",
            ("'b'", "'c'"),
            ("5", "9"),
        ),
        (
            "a.test.ts",
            "expect(Date.now() - x).toBeLessThan(5);",
            NONE,
            ("5", "9"),
        ),
        (
            "test_a.py",
            "self.assertEqual(x, 1, 'msg')",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "test_a.py",
            "self.assertEqual(x, 1, msg='says')",
            ("1", "2"),
            ("says", "more"),
        ),
        (
            "test_a.py",
            "self.assertTrue(x, 'msg')",
            NONE,
            ("msg", "more"),
        ),
        (
            "test_a.py",
            "expect(x).to_have_text('b', timeout=5)",
            ("'b'", "'c'"),
            ("5", "9"),
        ),
        (
            "test_a.py",
            "assert time.monotonic() - x < 5",
            NONE,
            ("5", "9"),
        ),
        (
            "a_test.go",
            "s.Require().Equal(1, x, \"msg\")",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a_test.go",
            "assert.Equal(1, x, \"msg\")",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a_test.go",
            "require.Eventually(t, x, 5*time.Second, y)",
            NONE,
            ("5", "9"),
        ),
        (
            "a_test.go",
            "if time.Since(x) > 5*time.Second {\n\t\tt.Fatal(\"slow\")\n\t}",
            NONE,
            ("5", "9"),
        ),
        (
            "a.rs",
            "assert_matches!(x, 1, \"msg\");",
            ("1", "2"),
            ("msg", "more"),
        ),
        (
            "a.rs",
            "assert!(x.elapsed() < 5 * SECOND);",
            NONE,
            ("5", "9"),
        ),
    ] {
        let path = if path == "a.rs" { "tests/a.rs" } else { path };
        let text = test_of(path, body);
        let kinds = |(from, to): (&str, &str)| -> Vec<Kind> {
            let new = text.replacen(from, to, 1);
            assert_ne!(text, new, "{body}");
            let found = all(&[(path, &text, &new)]);
            found.iter().map(|fact| fact.kind).collect()
        };
        assert_eq!(kinds(other), [], "{body}");
        if answer != NONE {
            assert_eq!(kinds(answer), [Kind::AnswerChanged], "{body}");
        }
    }
}

/// What's held not to be so is no macro's: there's nothing before its `!`.
#[test]
fn what_is_held_not_to_be_so_has_an_answer() {
    for (path, text) in [
        (
            "a_test.go",
            "func TestA(t *testing.T) {\n\tif !(a == 2) {\n\t\tt.Fatal(\"x\")\n\t}\n}\n",
        ),
        (
            "a.test.ts",
            "it('a', () => {\n  expect(!(a === 2)).toBe(true);\n});\n",
        ),
        (
            "tests/a.rs",
            "#[test]\nfn a() {\n    assert!(!(a == 2));\n}\n",
        ),
    ] {
        let found = seen(&[(path, text, &text.replace('2', "3"))]);
        assert!(
            found.len() == 1 && found[0].starts_with("AnswerChanged"),
            "{path} {found:?}"
        );
    }
}

#[test]
fn a_test_that_checks_less_is_seen() {
    let old = test("one", CHECKS);
    let less = old.replace("    assert!(a.c);\n", "");
    assert_eq!(
        seen(&[("tests/a.rs", &old, &less)]),
        ["AssertionRemoved tests/a.rs:5 assert!(a.c);"]
    );
    // What it checks is in a table now.
    let rows = "    assert_eq!(f(\"a\"), 1);\n    assert_eq!(f(\"b\"), 2);\n    assert_eq!(f(\"c\"), 3);\n";
    let table = "    for (of, want) in [(\"a\", 1), (\"b\", 2), (\"c\", 3)] {\n        assert_eq!(f(of), want);\n    }\n";
    assert_eq!(
        seen(&[("tests/a.rs", &test("one", rows), &test("one", table))]),
        [""; 0]
    );
}

/// What one test checks no more another does, in another file too, or it's
/// checked in other words.
#[test]
fn what_is_checked_elsewhere_is_not_removed() {
    let old = test("one", CHECKS);
    let less = old.replace("    assert!(a.c);\n", "");
    let other = test("other", "    let a = b();\n    assert!(a.c);\n");
    assert_eq!(
        seen(&[("tests/a.rs", &old, &less), ("tests/b.rs", "", &other)]),
        ["TestAdded tests/b.rs:1 fn other() {"]
    );
    let words = old.replace("assert!(a.c)", "assert!(a.c() && d)");
    assert_eq!(seen(&[("tests/a.rs", &old, &words)]), [""; 0]);
}

/// An arm for an error is often what's left of those that another handles,
/// and a value let go of one that can't fail.
#[test]
fn what_is_often_no_error_is_not_seen() {
    for (path, text) in [
        (
            "src/a.rs",
            "fn a() {\n    match b() {\n        Ok(c) => d(c),\n        Err(e) if e.f() => g(e),\n        Err(_) => {}\n    }\n    let _ = write!(s, \"h\");\n}\n",
        ),
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\t_ = c.SetReadDeadline(d)\n\t_ = checkE()\n\tpanic(http.ErrAbortHandler)\n}\n\nfunc f() {\n\tdefer func() {\n\t\tif r := recover(); r != nil {\n\t\t\tpanic(r)\n\t\t}\n\t}()\n}\n",
        ),
        // What the language has, and what makes a value of another.
        (
            "src/a.go",
            "package a\n\ntype kind int\n\nfunc b() {\n\t_ = recover()\n\t_ = copy(c, d)\n\t_ = append(c, d)\n\t_ = len(c)\n\t_ = string(c)\n\t_ = []byte(c)\n\t_ = (*T)(c)\n\t_ = kind(c)\n\t_ = Kind(c)\n\t_ = time.Duration(c)\n\t_ = strings.Map(c, d)\n\t_ = atomic.AddInt32(c, 1)\n}\n",
        ),
        ("src/a.ts", "const a = b();\na.catch(() => {});\nawait a;\n"),
    ] {
        assert_eq!(kinds(path, text), [""; 0]);
    }
}

#[test]
fn an_answer_kept_in_a_file_is_seen() {
    let snap = |line: usize, text: &str| {
        format!("---\nsource: a.rs\nassertion_line: {line}\n---\n{text}\n")
    };
    let old = snap(1, "one");
    let path = "src/snapshots/a.snap";
    assert_eq!(
        seen(&[(path, &old, &snap(1, "two"))]),
        ["AnswerChanged src/snapshots/a.snap:5 two"]
    );
    assert_eq!(seen(&[(path, &old, &snap(2, "one"))]), [""; 0]);
    assert_eq!(seen(&[(path, "", &old)]), [""; 0]);
    // In another folder it's still that test's, but not called otherwise.
    for (to, signs) in [("tests/snapshots/a.snap", 1), ("src/snapshots/b.snap", 0)] {
        let diff = renamed(path, to, &old, &snap(1, "two"));
        assert_eq!(Evidence::of(&diff, &GRAMMARS).signs.len(), signs, "{to}");
    }
}

/// Each language's tests come, go, and are skipped.
#[test]
#[expect(clippy::too_many_lines, reason = "a table: a row per language")]
fn every_language_has_tests_of_its_own() {
    for (path, kept, gone, skipped) in [
        (
            "tests/a.rs",
            "#[tokio::test]\nasync fn a() {\n    b(1);\n    assert!(c(2));\n}\n",
            "#[rstest]\nfn d() {\n    e();\n    f(3);\n}\n",
            ("#[tokio::test]", "#[tokio::test]\n#[ignore = \"slow\"]"),
        ),
        // Each alone in its file.
        (
            "src/a.rs",
            "#[tokio::test(flavor = \"multi_thread\")]\nasync fn a() {\n    b(1);\n    c(2);\n}\n",
            "#[tokio::test(start_paused = true)]\nasync fn d() {\n    e();\n    f(3);\n}\n",
            ("async fn a", "#[ignore]\nasync fn a"),
        ),
        (
            "src/b.rs",
            "#[test_case(1; \"one\")]\nfn a(x: u8) {\n    b(1);\n    c(2);\n}\n",
            "#[test_case::test_matrix(1..3)]\nfn d(x: u8) {\n    e();\n    f(3);\n}\n",
            ("fn a", "#[ignore]\nfn a"),
        ),
        (
            "src/c.rs",
            "#[wasm_bindgen_test]\nfn a() {\n    b(1);\n    c(2);\n}\n",
            "#[wasm_bindgen_test(async)]\nfn d() {\n    e();\n    f(3);\n}\n",
            ("fn a", "#[ignore]\nfn a"),
        ),
        (
            "src/d.rs",
            "#[gtest]\nfn a() {\n    b(1);\n    c(2);\n}\n",
            "#[googletest::gtest]\nfn d() {\n    e();\n    f(3);\n}\n",
            ("fn a", "#[ignore]\nfn a"),
        ),
        (
            "a_test.go",
            "func TestA(t *testing.T) {\n\tb(1)\n\tc(2)\n}\n",
            "func TestD(t *testing.T) {\n\te()\n\tf(3)\n}\n",
            ("\tb(1)", "\tt.Skip(\"slow\")\n\tb(1)"),
        ),
        (
            "b_test.go",
            "var _ = It(\"a\", func() {\n\tb(1)\n\tc(2)\n})\n",
            "var _ = ginkgo.Specify(\"d\", func() {\n\te()\n\tf(3)\n})\n",
            ("It(", "PIt("),
        ),
        (
            "c_test.go",
            "func (s *S) TestA(c *C) {\n\tb(1)\n\tc(2)\n}\n",
            "func (s *S) TestD(c *check.C) {\n\te()\n\tf(3)\n}\n",
            ("", ""),
        ),
        (
            "a_test.ts",
            "Deno.test('a', () => {\n  b(1);\n  c(2);\n});\n",
            "Deno.test({\n  name: 'd',\n  fn() {\n    e();\n    f(3);\n  },\n});\n",
            ("Deno.test(", "Deno.test.ignore("),
        ),
        (
            "a.test.js",
            "QUnit.test('a', (assert) => {\n  b(1);\n  c(2);\n});\n",
            "QUnit.test('d', function (assert) {\n  e();\n  f(3);\n});\n",
            ("QUnit.test(", "QUnit.skip("),
        ),
        (
            "b.test.ts",
            "test(a.name, () => {\n  b(1);\n  c(2);\n});\n",
            "it(d, async () => {\n  e();\n  f(3);\n});\n",
            ("test(", "test.skip("),
        ),
        (
            "b_test.cc",
            "TYPED_TEST(A, B) {\n  b(1);\n  c(2);\n}\n",
            "TYPED_TEST_P(A, D) {\n  e();\n  f(3);\n}\n",
            ("(A, B)", "(A, DISABLED_B)"),
        ),
        (
            "tests/test_a.py",
            "def test_a():\n    b(1)\n    assert c == 2\n\n",
            "def test_d():\n    e()\n    f(3)\n",
            (
                "def test_a",
                "@pytest.mark.skip(reason=\"slow\")\ndef test_a",
            ),
        ),
        (
            "a.test.ts",
            "it('a', () => {\n  b(1);\n  expect(c).toBe(2);\n});\n",
            "test('d', async () => {\n  await e();\n  f(3);\n});\n",
            ("it('a'", "it.fixme('a'"),
        ),
        (
            "a.spec.js",
            "it('a', () => {\n  b(1);\n  expect(c).toBe(2);\n});\n",
            "it('d', function () {\n  e();\n  f(3);\n});\n",
            ("it('a'", "xit('a'"),
        ),
        (
            "src/test/ATest.java",
            "class ATest {\n  @Test\n  void a() {\n    b(1);\n    c(2);\n  }\n",
            "  @Test\n  void d() {\n    e();\n    f(3);\n  }\n}\n",
            ("@Test\n  void a", "@Test\n  @Disabled\n  void a"),
        ),
        (
            "src/test/ATest.kt",
            "class ATest {\n  @Test\n  fun a() {\n    b(1)\n    c(2)\n  }\n",
            "  @Test\n  fun d() {\n    e()\n    f(3)\n  }\n}\n",
            ("@Test\n  fun a", "@Test\n  @Ignore\n  fun a"),
        ),
        (
            "tests/ATests.cs",
            "class ATests {\n  [Fact]\n  public void A() {\n    B(1);\n    C(2);\n  }\n",
            "  [Test]\n  public void D() {\n    E();\n    F(3);\n  }\n}\n",
            ("[Fact]", "[Fact(Skip = \"slow\")]"),
        ),
        (
            "spec/a_spec.rb",
            "it \"a\" do\n  b(1)\n  expect(c).to eq 2\nend\n",
            "it \"d\" do\n  e\n  f(3)\nend\n",
            ("it \"a\"", "xit \"a\""),
        ),
        (
            "tests/ATest.php",
            "<?php class ATest {\n  public function testA() {\n    b(1);\n    c(2);\n  }\n",
            "  public function testD() {\n    e();\n    f(3);\n  }\n}\n",
            ("    b(1)", "    $this->markTestSkipped('slow');\n    b(1)"),
        ),
        (
            "test/a_test.exs",
            "test \"a\" do\n  b(1)\n  assert c == 2\nend\n",
            "test \"d\" do\n  e()\n  f(3)\nend\n",
            ("", ""),
        ),
        (
            "Tests/ATests.swift",
            "class ATests {\n  func testA() {\n    b(1)\n    c(2)\n  }\n",
            "  func testD() {\n    e()\n    f(3)\n  }\n}\n",
            ("    b(1)", "    throw XCTSkip(\"slow\")\n    b(1)"),
        ),
        (
            "App.Tests/ATests.cs",
            "public class ATests {\n  [Test, Category(\"x\")]\n  public void A() {\n    B(1);\n    C(2);\n  }\n",
            "  [TestMethod]\n  public void D() {\n    E();\n    F(3);\n  }\n}\n",
            ("[Test, Category", "[Test, Ignore(\"slow\"), Category"),
        ),
        (
            "App.Tests/BTests.cs",
            "public class BTests {\n  [Xunit.Theory]\n  public void A() {\n    B(1);\n    C(2);\n  }\n",
            "  [TestCase(1)]\n  public void D(int a) {\n    E();\n    F(3);\n  }\n}\n",
            ("[Xunit.Theory]", "[Xunit.Theory(Skip = \"slow\")]"),
        ),
        (
            "AppTests/ATests.swift",
            "final class ATests: XCTestCase {\n  func testA() {\n    b(1)\n    c(2)\n  }\n",
            "  func testD() throws {\n    e()\n    f(3)\n  }\n}\n",
            ("    b(1)", "    throw XCTSkip(\"slow\")\n    b(1)"),
        ),
        (
            "AppTests/Checks.swift",
            "struct Checks {\n  @Test func a() {\n    b(1)\n    c(2)\n  }\n",
            "  @Test(\"d\") func d() async {\n    e()\n    f(3)\n  }\n}\n",
            ("@Test func a", "@Test(.disabled(\"slow\")) func a"),
        ),
        (
            "src/integration/AIT.java",
            "class AIT {\n  @ParameterizedTest\n  void a() {\n    b(1);\n    c(2);\n  }\n",
            "  @org.junit.Test\n  void d() {\n    e();\n    f(3);\n  }\n}\n",
            ("@ParameterizedTest", "@ParameterizedTest @Disabled"),
        ),
        (
            "lib/checks.py",
            "import pytest\n\n\ndef test_a():\n    b(1)\n    c(2)\n\n\n",
            "def test_d():\n    e()\n    f(3)\n",
            ("def test_a", "@pytest.mark.skip\ndef test_a"),
        ),
        (
            "src/sum.check.ts",
            "import { it } from 'vitest';\n\nit('a', () => {\n  b(1);\n  c(2);\n});\n",
            "it('d', () => {\n  e();\n  f(3);\n});\n",
            ("it('a'", "it.skip('a'"),
        ),
        (
            "src/integration/A.kt",
            "class A {\n  @Test\n  fun a() {\n    b(1)\n    c(2)\n  }\n",
            "  @Test\n  fun d() {\n    e()\n    f(3)\n  }\n}\n",
            ("@Test\n  fun a", "@Test(enabled = false)\n  fun a"),
        ),
        (
            "a.zig",
            "test \"a\" {\n    b(1);\n    c(2);\n}\n",
            "test \"d\" {\n    e();\n    f(3);\n}\n",
            ("    b(1)", "    return error.SkipZigTest;\n    b(1)"),
        ),
        (
            "spec/a_spec.lua",
            "it(\"a\", function()\n  b(1)\n  c(2)\nend)\n",
            "it(\"d\", function()\n  e()\n  f(3)\nend)\n",
            ("it(\"a\"", "pending(\"a\""),
        ),
        (
            "tests/ATest.scala",
            "class ATest {\n  test(\"a\") {\n    b(1)\n    c(2)\n  }\n",
            "  test(\"d\") {\n    e()\n    f(3)\n  }\n}\n",
            ("test(\"a\")", "ignore(\"a\")"),
        ),
        (
            "a_test.cc",
            "TEST(A, B) {\n  b(1);\n  c(2);\n}\n",
            "TEST_F(A, D) {\n  e();\n  f(3);\n}\n",
            ("TEST(A, B)", "TEST(A, DISABLED_B)"),
        ),
        (
            "a_test.c",
            "static void a(struct kunit *test)\n{\n\tb(1);\n\tc(2);\n}\nstatic void a_exit(struct kunit *test) {}\nstruct kunit_case cases[] = { KUNIT_CASE(a), KUNIT_CASE(d) };\n",
            "static void d(struct kunit *test)\n{\n\te();\n\tf(3);\n}\n",
            ("", ""),
        ),
    ] {
        let both = kept.to_owned() + gone;
        let close = if kept.matches('{').count() > kept.matches('}').count() {
            "}\n"
        } else {
            ""
        };
        let one = kept.to_owned() + close;
        let count = |old: &str, new: &str| -> Vec<String> {
            (seen(&[(path, old, new)]).iter())
                .map(|seen| seen.split(' ').next().unwrap_or_default().to_owned())
                .collect()
        };
        assert_eq!(count(&both, &one), ["TestRemoved"], "{path}");
        assert_eq!(count(&one, &both), ["TestAdded"], "{path}");
        if !skipped.0.is_empty() {
            let skipped = one.replacen(skipped.0, skipped.1, 1);
            assert_eq!(count(&one, &skipped), ["TestSkipped"], "{path}");
        }
    }
    let one = "it('a', () => {\n  b();\n});\n";
    // Not what several tests are in, nor a part of one.
    for opens in ["test.describe", "test.step", "ignore"] {
        let new = one.to_owned() + &one.replace("it(", &format!("{opens}("));
        assert_eq!(seen(&[("a.test.ts", one, &new)]), [""; 0], "{opens}");
    }
    let only = one.replace("it(", "it.only(");
    assert_eq!(
        seen(&[("a.test.ts", one, &only)]),
        ["TestFocused a.test.ts:1 it.only('a', () => {"]
    );
    // Where something isn't so it runs.
    let ruby = |skips: &str| format!("it \"a\" do\n  {skips}\n  b(1)\nend\n");
    let sometimes = ruby("skip \"slow\" unless fast?");
    let path = "spec/a_spec.rb";
    assert_eq!(seen(&[(path, &ruby("c"), &sometimes)]), [""; 0]);
    assert_eq!(seen(&[(path, &ruby("c"), &ruby("skip \"no\""))]).len(), 1);
    let all = |opens: &str| format!("{opens}('a', () => {{\n{one}}});\n");
    for (opens, kind) in [
        ("describe.only", "TestFocused"),
        ("describe.skip", "TestSkipped"),
    ] {
        let found = seen(&[("a.test.ts", &all("describe"), &all(opens))]);
        assert!(
            found.len() == 1 && found[0].starts_with(kind),
            "{opens} {found:?}"
        );
    }
}

/// A method is a test by its framework's mark, or by `XCTest`'s name in a
/// class that inherits `XCTestCase`, or in a file of tests by its path: not
/// by a mark of another name, one in a comment, or a word in the file.
#[test]
fn a_test_is_what_its_framework_runs() {
    for (path, kept, gone) in [
        (
            "tests/ATests.cs",
            "public class ATests {\n  [Fact]\n  public void A() {\n    B(1);\n  }\n",
            "  // [Fact]\n  [TestInitialize]\n  public void D() {\n    E();\n    F(3);\n  }\n}\n",
        ),
        (
            "AppTests/ATests.swift",
            "final class ATests: XCTestCase {\n  func testA() {\n    b(1)\n  }\n}\n",
            "final class Helper: Base {\n  func testD() {\n    e()\n    f(3)\n  }\n}\n",
        ),
        (
            "AppTests/BTests.swift",
            "final class BTests: XCTestCase {\n  func testA() {\n    b(1)\n  }\n",
            "  func testD(_ x: Int) {\n    e()\n    f(3)\n  }\n}\n",
        ),
        (
            "app/Checks.php",
            "<?php\n// Not a TestCase.\nclass Checks {\n  public function testA() {\n    b(1);\n  }\n",
            "  public function testD() {\n    e();\n    f(3);\n  }\n}\n",
        ),
    ] {
        let both = kept.to_owned() + gone;
        let one = kept.to_owned() + if kept.ends_with("}\n}\n") { "" } else { "}\n" };
        assert_eq!(seen(&[(path, &both, &one)]), [""; 0], "{path}");
    }
}

#[test]
fn what_is_left_to_do_is_seen() {
    let text = "\
// TODO(me): this
fn a() {} // FIXME this too
/// A todo, or TODOS.
// Nothing to do: the TODO is done.
fn b() {
    let c = \"TODO: not this\";
}
";
    assert_eq!(
        kinds("src/a.rs", text),
        ["Todo // TODO(me): this", "Todo fn a() {} // FIXME this too"]
    );
    assert_eq!(
        kinds("a.yaml", "# TODO: this\na: 1\n"),
        ["Todo # TODO: this"]
    );
    assert_eq!(kinds("a.md", "TODO: this\n"), [""; 0]);
}

#[test]
fn code_commented_out_is_seen() {
    let code = "fn a() {\n    // let b = c();\n    // if b {\n    //     d(b);\n    // }\n}\n";
    assert_eq!(
        kinds("src/a.rs", code),
        ["CommentedOut // let b = c(); // if b { //     d(b); // }"]
    );
    let prose = "\
fn a() {
    // The first of these is the one that's asked for; the rest
    // are for later, as `b();` is what
    // has them all.
    //
    // 1. b;
    // 2. c;
}
/// ```
/// let b = c();
/// d(b);
/// e(b);
/// ```
fn b() {}
";
    assert_eq!(kinds("src/a.rs", prose), [""; 0]);
    let code = "def a():\n    # b = c(1)\n    # d(b)\n    # e.f(b)\n    pass\n";
    assert_eq!(
        kinds("src/a.py", code),
        ["CommentedOut # b = c(1) # d(b) # e.f(b)"]
    );
    let prose = "# It takes a list (or a tuple)\n# of what there is (see above)\n# and gives a = b for each\na = 1\n";
    assert_eq!(kinds("src/a.py", prose), [""; 0]);
}

/// What a program writes isn't anyone's to answer for, unless only the
/// change says that one wrote it.
#[test]
fn generated_code_says_nothing() {
    let says = "// Code generated by x. DO NOT EDIT.\n";
    let text = "fn a() {\n    b().unwrap();\n}\n";
    let generated = says.to_owned() + text;
    assert_eq!(seen(&[("src/a.rs", "", &generated)]), [""; 0]);
    assert_eq!(seen(&[("src/a.rs", "fn a() {}\n", &generated)]).len(), 1);
    let licensed = "// Licensed.\n".repeat(30) + &generated;
    assert_eq!(seen(&[("src/a.rs", "", &licensed)]), [""; 0]);
    // What another file's compiled to, and what a Go test reads.
    let todo = "# TODO: this\n";
    for path in [".github/workflows/a.lock.yml", "a/testdata/a.py"] {
        assert_eq!(kinds(path, todo), [""; 0], "{path}");
    }
    assert_eq!(kinds("src/data/a.py", todo).len(), 1);
}

/// A side that can't be read tells nothing, and of one read in part it's
/// not told what's gone.
#[test]
fn what_is_not_read_is_said() {
    let long = format!(
        "fn a() {{\n    b().unwrap();\n}}\n{}",
        "// Long.\n".repeat(70_000)
    );
    let sure = sure(&[("src/a.rs", "fn a() {}\n", &long)]);
    assert_eq!((sure.facts.len(), sure.unread), (0, vec![0]));
    let [one, two] = [test("one", CHECKS), test("two", "    x();\n    y();\n")];
    let broken = format!("{one}#[test]\nfn two( {{\n");
    assert_eq!(seen(&[("tests/a.rs", &(one + &two), &broken)]), [""; 0]);
}

#[test]
fn checks_turned_off_are_seen() {
    let path = ".github/workflows/ci.yml";
    let workflow = "\
jobs:
  test:
    steps:
      - uses: actions/checkout@v4
      - name: Lint
        run: cargo clippy
      - name: Test
        run: |
          cargo nextest run
          cargo test --doc
";
    let off = workflow.replace(
        "        run: cargo clippy\n",
        "        run: cargo clippy || true\n        continue-on-error: true\n",
    );
    assert_eq!(
        seen(&[(path, workflow, &off)]),
        [
            "CheckOff .github/workflows/ci.yml:6 run: cargo clippy || true",
            "CheckOff .github/workflows/ci.yml:7 continue-on-error: true"
        ]
    );
    let gone = workflow.replace("      - name: Lint\n        run: cargo clippy\n", "");
    assert_eq!(
        seen(&[(path, workflow, &gone)]),
        ["StepRemoved .github/workflows/ci.yml:5 - name: Lint run: cargo clippy"]
    );
    // Moved, called something else, or only getting ready.
    let moved = workflow
        .replace("clippy", "nextest run")
        .replace("Lint", "First");
    for new in [
        moved.replace(
            "cargo nextest run\n          cargo",
            "cargo clippy\n          cargo",
        ),
        workflow.replace("name: Test", "name: Tests"),
        workflow.replace("      - uses: actions/checkout@v4\n", ""),
    ] {
        assert_eq!(seen(&[(path, workflow, &new)]), [""; 0], "{new}");
    }
    assert_eq!(
        seen(&[(
            "Makefile",
            "",
            "test:\n\tcargo test || true\nclean:\n\trm x || true\n"
        )]),
        ["CheckOff Makefile:2 cargo test || true"]
    );
}

#[test]
fn rules_that_let_more_pass_are_seen() {
    for (path, old, new) in [
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\ntodo = \"warn\"\n",
            "[workspace.lints.clippy]\ntodo = \"allow\"\n",
        ),
        (
            "tsconfig.json",
            "{\n  \"strict\": true\n}\n",
            "{\n  \"strict\": false\n}\n",
        ),
        (
            ".eslintrc.json",
            "{\n  \"rules\": {\n  }\n}\n",
            "{\n  \"rules\": {\n    \"no-any\": \"off\"\n  }\n}\n",
        ),
        (
            "pyproject.toml",
            "[tool.ruff.lint]\nignore = [\n  \"E1\",\n]\n",
            "[tool.ruff.lint]\nignore = [\n  \"E1\",\n  \"E2\",\n]\n",
        ),
        (
            "pyproject.toml",
            "[tool.coverage.report]\nfail_under = 90\n",
            "[tool.coverage.report]\nfail_under = 80\n",
        ),
        (
            ".golangci.yml",
            "linters:\n  disable:\n    - a\n",
            "linters:\n  disable:\n    - a\n    - b\n",
        ),
        (
            ".rubocop.yml",
            "Style/A:\n  Max: 1\n",
            "Style/A:\n  Enabled: false\n",
        ),
    ] {
        let found = seen(&[(path, old, new)]);
        assert!(
            found.len() == 1 && found[0].starts_with("RuleLoosened"),
            "{path} {found:?}"
        );
        assert_eq!(seen(&[(path, new, old)]), [""; 0], "{path}");
        // Rules there were none of before.
        assert_eq!(seen(&[(path, "", new)]), [""; 0], "{path}");
    }
    let [none, some] = ["", "[lints.rust]\nb = \"deny\"\nc = \"allow\"\n"]
        .map(|lints| format!("[package]\nname = \"a\"\n\n{lints}"));
    assert_eq!(seen(&[("Cargo.toml", &none, &some)]), [""; 0]);
}

#[test]
fn dependencies_that_come_and_go_are_seen() {
    let cargo = |needs: &str| format!("[package]\nname = \"a\"\n\n[dependencies]\n{needs}");
    let [old, new] = [
        cargo("b = \"1.2\"\nc = \"1\"\nd = \"0.3\"\n"),
        cargo("b = \"2\"\nc = \"1.4\"\ne = { version = \"5\" }\nf = { path = \"f\" }\n"),
    ];
    let about = |old: &[(&str, &str)], new: &[(&str, &str)]| -> Vec<String> {
        let [facts, _] = in_all(old, new);
        let short = facts.iter().map(|fact| {
            let (kind, _) = fact.split_once(' ').unwrap_or_default();
            let (_, about) = fact.rsplit_once('"').unwrap_or_default();
            format!("{kind}{about}")
        });
        short.collect()
    };
    assert_eq!(
        about(&[("Cargo.toml", &old)], &[("Cargo.toml", &new)]),
        [
            "DependencyAdded } e 5",
            "DependencyRemoved d",
            "DependencyMoved b 1.2 2"
        ]
    );
    // Two versions of one, each where it was.
    let go = |five: &str, zero: &str| {
        format!(
            "module a\n\nrequire (\n\tx.com/b/v4 v4.1.0\n\tx.com/b/v5 {five}\n\tx.com/c {zero}\n)\n"
        )
    };
    let [old_go, new_go, last] = [
        go("v5.0.0", "v0.3.0"),
        go("v5.1.0", "v0.4.0"),
        go("v5.1.0", "v1.0.0"),
    ];
    let moved = |new: &str| about(&[("go.mod", &old_go)], &[("go.mod", new)]);
    assert_eq!(moved(&new_go), [""; 0]);
    assert_eq!(moved(&last).len(), 1);
    // From one package to another, or one there of its own.
    let [with, without] = [cargo("d = \"1\"\n"), cargo("")];
    let other = "[package]\nname = \"d\"\n";
    let [one, two] = ["x/Cargo.toml", "y/Cargo.toml"];
    assert_eq!(
        about(
            &[(one, &with), (two, &without)],
            &[(one, &without), (two, &with)]
        ),
        [""; 0]
    );
    assert_eq!(
        about(&[(one, &without)], &[(one, &with), ("d/Cargo.toml", other)]),
        [""; 0]
    );
    // Nothing is said without all the manifests there are.
    assert_eq!(seen(&[("Cargo.toml", &old, &new)]), [""; 0]);
}

#[test]
fn what_a_migration_does_is_seen() {
    let text = "\
CREATE TABLE a (id INT);
ALTER TABLE a ADD COLUMN b TEXT;
ALTER TABLE a DROP COLUMN b;
DROP TABLE c;
DELETE FROM a WHERE b = 1;
-- DROP TABLE d;
-- +goose Down
DROP TABLE a;
";
    // Where a migration tool runs it from, or what it says it is.
    for (path, text) in [
        ("db/migrations/1_more.up.sql", text.to_owned()),
        ("sql/V1__init.sql", text.to_owned()),
        (
            "prisma/migrations/20240101_init/migration.sql",
            text.to_owned(),
        ),
        ("migrations/2024_init/up.sql", text.to_owned()),
        ("migrations/20240101_init.sql", text.to_owned()),
        ("db/0001_init.sql", format!("-- +goose Up\n{text}")),
        ("db/schema/1.sql", format!("-- migrate:up\n{text}")),
    ] {
        assert_eq!(
            kinds(path, &text),
            [
                "Dropped ALTER TABLE a DROP COLUMN b;",
                "Dropped DROP TABLE c;",
                "RowsDeleted DELETE FROM a WHERE b = 1;",
                "TableChanged ALTER TABLE a ADD COLUMN b TEXT;",
                "TableAdded CREATE TABLE a (id INT);",
            ],
            "{path}"
        );
    }
    // A fixture's seed, a query, a way back.
    for path in [
        "tests/fixtures/seed.sql",
        "queries/a.sql",
        "db/migrations/1.down.sql",
    ] {
        assert_eq!(kinds(path, text), [""; 0], "{path}");
    }
}

/// What's plain of a change in a repository from the files `old` to `new`:
/// the facts, and what's worth a look, each place as `kind path text
/// about`.
pub(super) fn in_all(old: &[(&str, &str)], new: &[(&str, &str)]) -> [Vec<String>; 2] {
    let change = Change::of(old, new);
    let sure = (change.overview).sure(&change.uses, change.codebase.as_ref());
    assert!(sure.whole);
    [sure.facts, sure.look].map(|facts| {
        let told = facts.iter().flat_map(|fact| {
            fact.places.iter().map(|seen| {
                let about = seen.about.as_deref().unwrap_or("-");
                format!("{:?} {} {} {about}", fact.kind, seen.path, seen.text)
            })
        });
        told.collect()
    })
}

const LONG: &str = "pub fn long(a: &mut Vec<u8>) {\n    a.push(one(1, 2, 3));\n    a.push(two(4, 5, 6));\n    a.push(three(7, 8));\n    a.push(four(9));\n    a.push(five(10, 11));\n}\n";

#[test]
fn what_all_the_code_says_is_seen() {
    let package = "[package]\nname = \"a\"\n\n[dependencies]\nb = \"1\"\n";
    let other = "[package]\nname = \"o\"\n\n[dependencies]\nc = \"1\"\n";
    let lib = "pub fn gone() {}\n\npub fn kept() {}\n";
    let old = [
        ("Cargo.toml", package),
        ("o/Cargo.toml", other),
        ("src/lib.rs", lib),
        ("src/long.rs", LONG),
    ];
    let copy = format!("{}\nfn lonely() {{}}\n", LONG.replace("long", "copy"));
    let [facts, look] = in_all(
        &old,
        &[
            (
                "Cargo.toml",
                &package.replace("b = \"1\"", "c = \"1\"\nd = \"2\""),
            ),
            ("o/Cargo.toml", other),
            ("src/lib.rs", "pub fn kept() {}\n"),
            ("src/long.rs", LONG),
            ("src/copy.rs", &copy),
        ],
    );
    let mut all = [facts, look].concat();
    all.retain(|seen| !seen.starts_with("DeclarationChanged"));
    all.sort_unstable();
    assert_eq!(
        all,
        [
            "ContractExported src/lib.rs pub fn gone() {} -",
            "Copied src/copy.rs pub fn copy(a: &mut Vec<u8>) { src/long.rs:1",
            "DependencyAdded Cargo.toml d = \"2\" d 2",
            "DependencyRemoved Cargo.toml b = \"1\" b",
            "PublicRemoved src/lib.rs pub fn gone() -",
            "Untested src/copy.rs pub fn copy(a: &mut Vec<u8>) { copy",
            "Unused src/copy.rs fn lonely() {} -",
            "Unused src/copy.rs pub fn copy(a: &mut Vec<u8>) { -",
        ]
    );
}

/// Of some of the files, a fact keeps its places in them, and one with none
/// there goes; what's of the change as a whole isn't said of them.
#[test]
fn some_files_have_only_their_own_facts() {
    let silenced = "#[allow(b)]\nfn a() {}\n";
    let files = [
        ("src/a.rs", "", silenced),
        ("src/b.rs", "", silenced),
        ("src/c.rs", "", "fn c() {\n    d().unwrap();\n}\n"),
    ];
    let diffs: Vec<FileDiff> = (files.iter())
        .map(|(path, old, new)| diff(path, old, new))
        .collect();
    let listed = diffs
        .iter()
        .map(|diff| File::new(&diff.change, &Stat::default(), &GRAMMARS));
    let mut overview = Overview::new(listed.collect());
    for diff in &diffs {
        overview.witness(diff.change.path.clone(), Evidence::of(diff, &GRAMMARS));
    }
    let mut whole = overview.sure(&Uses::default(), None);
    whole.apart = vec![vec![0], vec![1]];
    whole.unread = vec![0, 2];
    let some = whole.only(overview.files(), |path| path != "src/a.rs");
    let places = |facts: &[Fact]| -> Vec<String> {
        let all = facts.iter().flat_map(|fact| {
            let places = fact.places.iter();
            places.map(move |seen| format!("{:?} {}", fact.kind, seen.path))
        });
        all.collect()
    };
    let all = |sure: &Sure| places(&[sure.facts.clone(), sure.look.clone()].concat());
    assert_eq!(all(&whole).len(), 3);
    assert_eq!(all(&some), ["Silenced src/b.rs", "Crash src/c.rs"]);
    assert_eq!(some.unread, [2]);
    assert_eq!(some.apart, Vec::<Vec<usize>>::new());
    let none = whole.only(overview.files(), |_| false);
    assert_eq!(all(&none), [""; 0]);
}

/// A kind is a fact only in the languages it's proven in.
#[test]
fn what_is_not_proven_is_worth_a_look() {
    let [rust, shell] = [
        ("src/a.rs", "", "#[allow(b)]\nfn a() {}\n"),
        ("a.sh", "", "# shellcheck disable=SC1\na\n"),
    ];
    let sure = sure(&[rust, shell]);
    let paths = |facts: &[Fact]| -> Vec<(Kind, BString)> {
        let all = facts.iter().flat_map(|fact| {
            fact.places
                .iter()
                .map(|seen| (fact.kind, seen.path.clone()))
        });
        all.collect()
    };
    assert_eq!(paths(&sure.facts), [(Kind::Silenced, "src/a.rs".into())]);
    assert_eq!(paths(&sure.look), [(Kind::Silenced, "a.sh".into())]);
}

#[test]
fn what_may_be_nothing_is_apart_from_the_facts() {
    let used = "pub fn used_one() {\n    1;\n    2;\n    3;\n}\n";
    let caller = |name: &str| format!("fn {name}() {{\n    used_one();\n}}\n");
    let [one, two] = [caller("one"), caller("two")];
    let rest = [("src/one.rs", &*one), ("src/two.rs", &two)];
    let old = [&rest[..], &[("src/used.rs", used), ("src/long.rs", LONG)]].concat();
    let changed = used.replace("1;\n    2;", "4;\n    5;");
    let new = [
        &rest[..],
        &[("src/used.rs", &changed), ("src/here.rs", LONG)],
    ]
    .concat();
    let moved = new.iter().map(|&(path, text)| match path {
        // Not all of the file, which would be it under another name.
        "src/here.rs" => (path, format!("use a::b;\nuse c::d;\n\nstatic A: u8 = 1;\n\n{text}\nstatic B: u8 = 2;\nstatic C: &str = \"more\";\nstatic D: &str = \"more and more\";\nstatic E: &str = \"even more than that\";\nstatic F: &str = \"and that is all of it, or near\";\nstatic G: &str = \"but for this, which is as long as the rest\";\n")),
        _ => (path, text.to_owned()),
    });
    let moved: Vec<(&str, String)> = moved.collect();
    let moved: Vec<(&str, &str)> = moved.iter().map(|(path, text)| (*path, &**text)).collect();
    let [_, look] = in_all(&old, &moved);
    assert_eq!(
        look,
        [
            "Untested src/used.rs used_one used_one",
            "ChangedSilently src/used.rs used_one -",
            "Moved src/here.rs pub fn long(a: &mut Vec<u8>) { src/long.rs",
        ]
    );
}

/// Parts that no import joins could be a change each.
#[test]
fn a_change_of_things_that_have_nothing_to_do_with_each_other_is_seen() {
    let py = |import: &str, n: usize| format!("{import}\nx = [\n{}]\n", "    1,\n".repeat(n));
    let change = |across: &str| {
        let one = py("from one.b import x", 60);
        let two = py(&format!("from two.b import x{across}"), 60);
        let [b, c] = [py("", 50), py("", 40)];
        let files = [
            ("one/a.py", &*one),
            ("one/b.py", &b),
            ("one/c.py", &c),
            ("two/a.py", &two),
            ("two/b.py", &b),
            ("two/c.py", &c),
        ];
        let change = Change::of(&[("x.py", "\n")], &files);
        let sure = change.overview.sure(&change.uses, None);
        let parts = change.overview.parts();
        let groups = sure.apart.iter().map(|group| {
            let files: Vec<usize> = group.iter().flat_map(|&i| parts[i].files.clone()).collect();
            let first = &change.overview.files()[files[0]].path;
            let same = |&file: &usize| change.overview.files()[file].path[..3] == first[..3];
            assert!(files.iter().all(same), "{parts:?}");
            files.len()
        });
        groups.collect::<Vec<_>>()
    };
    assert_eq!(change("").len(), 2);
    assert_eq!(change("\nfrom one.c import x"), [0; 0]);
}

/// What each language throws away, crashes on and silences.
#[test]
fn every_language_has_its_own_shortcuts() {
    for (path, text, want) in [
        (
            "src/a.ts",
            "// eslint-disable-next-line no-any\nconst a = b as any;\ntry {\n  c();\n} catch (e) {}\nd!.e();\nconsole.log(f);\ndebugger;\n// @ts-ignore\ng();\nh().catch(() => {});\ntry {\n  i();\n} catch {\n  // It may not be there.\n}\n",
            &["ErrorDropped 2", "Crash 1", "Silenced 3", "DebugPrint 2"][..],
        ),
        (
            "src/a.py",
            "import a  # noqa\nb = c  # type: ignore[x]\ntry:\n    d()\nexcept Exception:\n    pass\ntry:\n    e()\nexcept KeyError:\n    pass\nbreakpoint()\n",
            &["ErrorDropped 1", "Silenced 2", "DebugPrint 1"],
        ),
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\t_ = c()\n\t_ = d.Close()\n\t_ = d.warnf(\"e\")\n\te, _ := strconv.Atoi(f)\n\tg, _ := h[i]\n\tpanic(j) //nolint:k\n\tfmt.Println(l)\n\t_ = m\n}\n\nfunc MustN() {\n\tpanic(o)\n}\n",
            &["ErrorDropped 2", "Crash 1", "Silenced 1", "DebugPrint 1"],
        ),
        (
            "src/A.java",
            "class A {\n  @SuppressWarnings(\"x\")\n  void b() {\n    try {\n      c();\n    } catch (E e) {\n    }\n  }\n}\n",
            &["ErrorDropped 1", "Silenced 1"],
        ),
        (
            "src/a.kt",
            "@Suppress(\"x\")\nfun a() {\n  b!!.c()\n  try {\n    d()\n  } catch (e: Exception) {\n  }\n  TODO()\n}\n",
            &["ErrorDropped 1", "Crash 2", "Silenced 1"],
        ),
        (
            "src/a.swift",
            "func a() {\n  try! b()\n  // swiftlint:disable x\n  fatalError()\n}\n",
            &["Crash 2", "Silenced 1"],
        ),
        (
            "src/A.cs",
            "class A {\n  [SuppressMessage(\"a\", \"b\")]\n  void B() {\n    try {\n      C();\n    } catch {\n    }\n  }\n}\n#pragma warning disable 1\n",
            &["ErrorDropped 1", "Silenced 2"],
        ),
        (
            "src/a.rb",
            "begin\n  a\nrescue\nend\nb rescue nil\nbinding.pry\n# rubocop:disable X\nc\n",
            &["ErrorDropped 2", "Silenced 1", "DebugPrint 1"],
        ),
        (
            "src/a.php",
            "<?php\ntry {\n  a();\n} catch (E $e) {\n}\n@b();\nvar_dump($c);\n// @phpstan-ignore-next-line\nd();\n",
            &["ErrorDropped 2", "Silenced 1", "DebugPrint 1"],
        ),
        (
            "src/a.zig",
            "fn a() void {\n    b() catch unreachable;\n    c() catch {};\n    @panic(\"d\");\n    std.debug.print(\"\", .{});\n}\n",
            &["ErrorDropped 1", "Crash 2", "DebugPrint 1"],
        ),
        (
            "src/a.scala",
            "object A {\n  def a = ???\n  @nowarn def b = 1\n}\n",
            &["Crash 1", "Silenced 1"],
        ),
        (
            "src/a.ex",
            "IO.inspect(a)\n# credo:disable-for-next-line\nb\n",
            &["Silenced 1", "DebugPrint 1"],
        ),
        (
            "src/a.cc",
            "void a() {\n  try {\n    b();\n  } catch (...) {\n  }\n  c(); // NOLINT\n}\n",
            &["ErrorDropped 1", "Silenced 1"],
        ),
        (
            "src/a.c",
            "void a(void)\n{\n\tBUG_ON(b);\n\tc(); /* NOLINT */\n}\n",
            &["Crash 1", "Silenced 1"],
        ),
        ("src/a.lua", "-- luacheck: ignore\na()\n", &["Silenced 1"]),
        (
            "src/a.sh",
            "# shellcheck disable=SC1\na || true\n",
            &["Silenced 1"],
        ),
    ] {
        let found: Vec<String> = (all(&[(path, "", text)]).iter())
            .filter(|fact| fact.kind != Kind::ContractExported)
            .map(|fact| format!("{:?} {}", fact.kind, fact.places.len()))
            .collect();
        assert_eq!(found, want, "{path}");
    }
}

#[test]
fn what_prints_for_who_writes_it_is_seen() {
    assert_eq!(
        kinds(
            "src/a.rs",
            "fn a() {\n    dbg!(b);\n    println!(\"dbg!(c)\");\n}\n"
        ),
        ["DebugPrint dbg!(b);"]
    );
}

/// A description in a format made for one is seen once a file, where it
/// first changes, by what it is and not by what it's called.
#[test]
fn a_description_is_told_by_its_format() {
    let swagger = "{\n  \"consumes\": [\n    \"application/json\"\n  ],\n  \"swagger\": \"2.0\",\n  \"info\": {}\n}\n";
    let schema = "{\n  \"$schema\": \"https://json-schema.org/draft/2020-12/schema\",\n  \"type\": \"object\"\n}\n";
    let openapi = "openapi: 3.1.0\ninfo:\n  title: a\n";
    let sdl = "type Query {\n  a: Int\n}\n";
    assert_eq!(
        seen(&[
            ("a/store.proto", "", "syntax = \"proto3\";\n"),
            ("b/v1-swagger.generated.json", "", swagger),
            ("c/user.json", "", schema),
            ("d/spec.yaml", "", openapi),
            ("e/schema.graphqls", "", sdl),
        ]),
        [
            "ContractDescribed a/store.proto:1 syntax = \"proto3\";",
            "ContractDescribed b/v1-swagger.generated.json:1 {",
            "ContractDescribed c/user.json:1 {",
            "ContractDescribed d/spec.yaml:1 openapi: 3.1.0",
            "ContractDescribed e/schema.graphqls:1 type Query {",
        ]
    );
    // A config that names its schema, a key that's deeper, a query, another
    // project's copy.
    let config =
        "{\n  \"$schema\": \"https://json.schemastore.org/tsconfig\",\n  \"strict\": true\n}\n";
    let deeper = "{\n  \"paths\": {\n    \"openapi\": \"3\"\n  }\n}\n";
    let icons = "{\n  \"swagger\": \"<svg/>\"\n}\n";
    assert_eq!(
        seen(&[
            ("tsconfig.json", "", config),
            ("openapi.json", "", deeper),
            ("icons.json", "", icons),
            ("packages/openapi/test/app.openapi.json", "", swagger),
            ("a.graphql", "", "query A {\n  a\n}\n"),
            ("vendor/x/api.proto", "", "syntax = \"proto3\";\n"),
        ]),
        [""; 0]
    );
}

/// A Go package's capitalized names are what other packages see, most of
/// them the same program's, so changing one says nothing of a contract.
#[test]
fn what_a_go_package_exports_is_no_contract() {
    let old = "package a\n\nfunc Run() {}\n\nconst (\n\tOne = 1\n)\n";
    let new = "package a\n\nfunc Run(b int) {}\n\nconst (\n\tOne = 1\n\tTwo = 2\n)\n";
    assert_eq!(seen(&[("a/a.go", old, new)]), [""; 0]);
}

/// JSON that a file of tests names by its path, where tests are kept, is
/// what a test reads. A name alone may be any file's, and a manifest that a
/// test reads is still the package's.
#[test]
fn data_a_test_reads_is_seen() {
    let test = "#[test]\nfn replays() {\n    let all = include_str!(\"data/messages.json\");\n    let other = read(\"other.json\");\n    let package = read(\"../pkg/package.json\");\n}\n";
    let files = |text: &'static str| {
        [
            ("tests/a.rs", test),
            ("tests/data/messages.json", text),
            ("tests/data/other.json", text),
            ("pkg/package.json", text),
        ]
    };
    let [facts, look] = in_all(&files("[]\n"), &files("[1]\n"));
    let all = [facts, look].concat();
    let pinned: Vec<&String> = (all.iter())
        .filter(|seen| seen.starts_with("Contract"))
        .collect();
    assert_eq!(pinned, ["ContractPinned tests/data/messages.json [1] -"]);
}

/// What a published package's entry exports is seen where it changes, and
/// nowhere else.
#[test]
fn what_a_published_package_exports_is_seen() {
    let lib = "pub use a::B;\n\npub fn c() {\n    1;\n}\n";
    let more = "pub use a::{B, D};\n\npub fn c() {\n    1;\n}\n";
    let body = "pub use a::B;\n\npub fn c() {\n    2;\n}\n";
    let index = "export { a } from \"./a\";\n";
    let both = "export { a } from \"./a\";\nexport { b } from \"./b\";\n";
    let exported = |manifest: (&str, &str), entry: (&str, &str, &str)| {
        let (path, old, new) = entry;
        let [facts, look] = in_all(&[manifest, (path, old)], &[manifest, (path, new)]);
        let all = [facts, look].concat();
        let all = all.into_iter().filter(|seen| seen.starts_with("Contract"));
        all.collect::<Vec<_>>()
    };
    let crate_ = ("Cargo.toml", "[package]\nname = \"a\"\n");
    assert_eq!(
        exported(crate_, ("src/lib.rs", lib, more)),
        ["ContractExported src/lib.rs pub use a::{B, D}; -"]
    );
    assert_eq!(exported(crate_, ("src/lib.rs", lib, body)), [""; 0]);
    let closed = ("Cargo.toml", "[package]\nname = \"a\"\npublish = false\n");
    assert_eq!(exported(closed, ("src/lib.rs", lib, more)), [""; 0]);
    // What a public module of the crate's root declares public too.
    let module = ("src/m.rs", "pub fn d() {}\n", "pub fn d(e: u8) {}\n");
    let rooted = |manifest| {
        let old = [
            manifest,
            ("src/lib.rs", "pub mod m;\n"),
            (module.0, module.1),
        ];
        let new = [
            manifest,
            ("src/lib.rs", "pub mod m;\n"),
            (module.0, module.2),
        ];
        let [facts, look] = in_all(&old, &new);
        let all = [facts, look].concat();
        all.into_iter()
            .filter(|seen| seen.starts_with("Contract"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rooted(crate_),
        ["ContractExported src/m.rs pub fn d(e: u8) {} -"]
    );
    assert_eq!(rooted(closed), [""; 0]);
    let named = (
        "package.json",
        "{\n  \"name\": \"a\",\n  \"exports\": \"./src/index.ts\"\n}\n",
    );
    assert_eq!(
        exported(named, ("src/index.ts", index, both)),
        ["ContractExported src/index.ts export { b } from \"./b\"; -"]
    );
    // What it names is built, and isn't in the repository.
    let built = (
        "package.json",
        "{\n  \"name\": \"a\",\n  \"main\": \"dist/index.js\"\n}\n",
    );
    assert_eq!(exported(built, ("src/index.ts", index, both)), [""; 0]);
    let private = (
        "package.json",
        "{\n  \"name\": \"a\",\n  \"private\": true,\n  \"exports\": \"./src/index.ts\"\n}\n",
    );
    assert_eq!(exported(private, ("src/index.ts", index, both)), [""; 0]);
}

/// A new or changed function that no test names, of all the tests there
/// are, those the change leaves alone among them. What a test reaches
/// through its own file isn't, and what's run unnamed can't be told.
#[test]
fn what_no_test_names_is_worth_a_look() {
    let test = "#[test]\nfn it_works() {\n    a::tested();\n    b::caller();\n}\n\n#[test]\nfn it_draws() {\n    draw();\n}\n";
    let lib = "pub mod a;\npub mod b;\npub mod c;\n";
    // Of two by one name, a test may call either.
    let c = "pub fn draw() {\n    crate::b::caller();\n    10;\n}\n";
    let a = "pub fn tested() {\n    helper();\n    crate::b::draw();\n}\n\nfn helper() {\n    2;\n    3;\n}\n\npub fn shared() {\n    4;\n    5;\n}\n\npub fn untested() {\n    6;\n    7;\n}\n\npub struct S;\n\nimpl Default for S {\n    fn default() -> Self {\n        8;\n        S\n    }\n}\n";
    let b = "pub fn caller() {\n    crate::a::shared();\n    9;\n}\n\npub fn draw() {\n    11;\n    12;\n}\n";
    let old = [
        ("src/lib.rs", lib),
        ("tests/a.rs", test),
        ("src/b.rs", "\n"),
        ("src/c.rs", c),
    ];
    let new = [
        ("src/lib.rs", lib),
        ("tests/a.rs", test),
        ("src/a.rs", a),
        ("src/b.rs", b),
        ("src/c.rs", c),
    ];
    let [facts, look] = in_all(&old, &new);
    let untested = |all: Vec<String>| -> Vec<String> {
        all.into_iter()
            .filter(|seen| seen.starts_with("Untested"))
            .collect()
    };
    assert_eq!(untested(facts), [""; 0]);
    assert_eq!(
        untested(look),
        [
            "Untested src/a.rs pub fn shared() { shared",
            "Untested src/a.rs pub fn untested() { untested",
        ]
    );
}

/// What no test names comes in the order to look at it: what other files
/// use first, then what has a new power in it, then the largest.
#[test]
fn what_no_test_names_comes_most_used_first() {
    let lib = "pub mod a;\npub mod b;\n";
    let a = "use std::process::Command;\n\npub fn small() {\n    1;\n    2;\n}\n\npub fn big() {\n    1;\n    2;\n    3;\n    4;\n}\n\npub fn powered() {\n    Command::new(\"git\").arg(\"status\");\n    3;\n}\n\npub fn used() {\n    5;\n    6;\n}\n";
    let b = "pub fn caller() {\n    crate::a::used();\n    7;\n}\n";
    let old = [("src/lib.rs", lib), ("src/a.rs", "\n"), ("src/b.rs", "\n")];
    let new = [("src/lib.rs", lib), ("src/a.rs", a), ("src/b.rs", b)];
    let [_, look] = in_all(&old, &new);
    let untested: Vec<String> = (look.into_iter())
        .filter(|seen| seen.starts_with("Untested"))
        .collect();
    assert_eq!(
        untested,
        [
            "Untested src/a.rs pub fn used() { used",
            "Untested src/a.rs pub fn powered() { powered",
            "Untested src/a.rs pub fn big() { big",
            "Untested src/a.rs pub fn small() { small",
            "Untested src/b.rs pub fn caller() { caller",
        ]
    );
}

/// What's plain of the change of the file at `path` from `old` to `new`:
/// the facts, then what's worth a look, each place as `kind text`.
fn said(path: &str, old: &str, new: &str) -> [Vec<String>; 2] {
    let sure = sure(&[(path, old, new)]);
    [sure.facts, sure.look].map(|facts| {
        let places = facts.iter().flat_map(|fact| {
            (fact.places.iter()).map(|seen| format!("{:?} {}", fact.kind, seen.text))
        });
        places.collect()
    })
}

/// TSX is TypeScript with JSX, read by the rules TypeScript is: a `.tsx`
/// file's change says what the same change of a `.ts` file does, each place
/// as sure or as worth a look alike.
#[test]
fn a_tsx_file_is_read_as_typescript_is() {
    let powers = "import { spawn, execFile } from 'child_process';\nimport fs from 'fs';\nconst { A_B } = process.env;\nawait fetch(`https://api.acme.io/${A_B}`);\nspawn('git', ['status']);\nexecFile(n, o);\nspawn('ls', { shell: true });\nfs.writeFileSync(p, q);\nfs.rmSync(r);\nfs.chmodSync(s, 0o777);\neval(t);\nconst u = new Agent({ rejectUnauthorized: false });\nquery(`SELECT * FROM ${e} WHERE f = ` + g);\napp.get('/h', i);\napp.listen(3000);\nj.innerHTML = k;\nsetInterval(l, 1000);\nnew Worker(new URL('./v.ts', import.meta.url));\ndocument.cookie = m;\n";
    let code = "try {\n  a();\n} catch (e) {}\n// TODO: b\n// @ts-ignore\nconst c = d as any;\n";
    let tests = "it('a', () => {\n  expect(b(1)).toBe(2);\n});\nit('c', () => {\n  expect(d()).toBe(3);\n});\nit('g', () => {\n  expect(h()).toBe(6);\n});\n";
    let changed = "it('a', () => {\n  expect(b(1)).toBe(4);\n});\nit('e', () => {\n  // @ts-ignore\n  expect(f()).toBe(5);\n});\n";
    let fewer = "it('a', () => {\n  expect(b(1)).toBe(2);\n});\n";
    for (path, old, new) in [
        ("src/a.ts", "", powers),
        ("src/b.ts", "", code),
        ("src/a.test.ts", tests, changed),
        ("src/b.test.ts", tests, fewer),
    ] {
        let ts = said(path, old, new);
        assert!(!ts[0].is_empty(), "{path}: nothing sure");
        let tsx = path.replace(".ts", ".tsx");
        assert_eq!(said(&tsx, old, new), ts, "{tsx}");
    }
}

/// What code in JSX does is read as the code around it is, in TSX and in
/// JavaScript's JSX.
#[test]
fn code_in_jsx_is_read() {
    let jsx = "export function A() {\n  return (\n    <div>\n      {/* eslint-disable-next-line no-console */}\n      <a href={process.env.NEXT_PUBLIC_B_C} onClick={() => fetch('https://api.acme.io/d')} />\n    </div>\n  );\n}\n";
    let want = [
        "Setting <a href={process.env.NEXT_PUBLIC_B_C} onClick={() => fetch('https://api.acme.io/d')} />",
        "Host <a href={process.env.NEXT_PUBLIC_B_C} onClick={() => fetch('https://api.acme.io/d')} />",
        "Silenced {/* eslint-disable-next-line no-console */}",
    ];
    for path in ["src/a.tsx", "src/a.jsx"] {
        let [mut facts, look] = said(path, "", jsx);
        facts.sort();
        let mut want = want.map(String::from).to_vec();
        want.sort();
        assert_eq!((facts, look), (want, Vec::new()), "{path}");
    }
}
