//! The tests of a file, and what a change does to them: those it adds and
//! removes, and of those that stay, what they no longer check and which of
//! them expect something else now.

use std::ops::Range;

use gix::bstr::{BStr, ByteSlice};
use rustc_hash::{FxHashMap, FxHashSet};
use tree_sitter::{Node, Tree};

use super::reader::{self, Above, Reader};
use super::{Kind, hash};
use crate::highlight::each_leaf;
use crate::highlight::tested::{self, Marked};
use crate::navigate::is_test as is_test_path;
use crate::outline::{Group, hosts};
use crate::view::Side;

/// A test.
#[derive(Debug, Clone)]
pub(super) struct Case {
    name: u64,
    /// A hash of its name, below those of the calls it's in, as several
    /// tests may be called the same.
    path: u64,
    /// The hashes of its name's words, sorted.
    called: Box<[u64]>,
    /// The file it's in, where others are compared with it.
    pub(super) file: usize,
    /// A hash of all of it past its name.
    body: u64,
    /// The hashes of its words, sorted.
    words: Box<[u64]>,
    pub(super) lines: Range<usize>,
    /// Its name's bytes, and the line that's on.
    title: Range<usize>,
    named: usize,
    /// Others in its file may have become it too.
    pub(super) joined: bool,
    /// Which of a list it is.
    pub(super) at: usize,
    bytes: Range<usize>,
    skipped: bool,
    focused: bool,
    asserts: Vec<Assert>,
}

/// Something a test checks.
#[derive(Debug, Clone)]
struct Assert {
    /// A hash of all of it but what it expects.
    asks: u64,
    /// A hash of the values written in it that it expects.
    answer: u64,
    lines: Range<usize>,
    words: Vec<u64>,
}

/// Whether `text`, in `language`, has the words of a test framework's
/// marks ([`tested`]), and so is worth parsing for them.
pub(super) fn may_mark(text: &[u8], language: &str) -> bool {
    let marks: &[&str] = match language {
        "csharp" => &["Fact", "Theory", "Test"],
        "java" | "kotlin" => &[
            "Test",
            "org.junit",
            "org.testng",
            "kotlin.test",
            "io.kotest",
        ],
        "swift" => &["Test", "Suite"],
        "php" => &["TestCase"],
        "scala" => &["Suite", "Spec", "org.scalatest", "munit"],
        "elixir" => &["ExUnit.Case"],
        "python" => &["pytest", "unittest"],
        "javascript" | "typescript" | "tsx" => &["vitest", "@jest/globals", ":test"],
        "ruby" => &["minitest", "test/unit", "rspec"],
        "cpp" => &["gtest", "gmock", "catch", "boost/test"],
        _ => &[],
    };
    marks.iter().any(|mark| text.contains_str(mark))
}

/// Whether the file at `path`, `text`, in `language` and of `group`, may
/// have tests.
pub(super) fn may_have(path: &BStr, text: &[u8], language: &str, group: Group) -> bool {
    match language {
        "rust" => [
            "test]",
            "test(",
            "proptest!",
            "quickcheck",
            "test_case",
            "test_matrix",
        ]
        .iter()
        .any(|word| text.contains_str(word)),
        "go" => path.ends_with(b"_test.go"),
        "c" => text.contains_str("struct kunit"),
        "zig" => text.contains_str("test "),
        _ => group == Group::Tests,
    }
}

/// The tests in `tree`, `reader`'s, with what each checks.
pub(super) fn cases(reader: &Reader, tree: &Tree) -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    reader::walk(tree, |node, above| {
        if !node.is_named() {
            return true;
        }
        if let Some(case) = case(reader, node, above) {
            out.push(case);
            return true;
        }
        let of = out
            .last_mut()
            .filter(|of| of.bytes.contains(&node.start_byte()));
        if let Some(of) = of
            && let Some(assert) = assert(reader, node)
        {
            of.asserts.push(assert);
            return false;
        }
        true
    });
    out
}

/// What makes a node a test.
struct Made<'t> {
    /// Its name.
    name: Node<'t>,
    /// The last node of it.
    last: Node<'t>,
    /// It isn't run, as what's around its name says.
    skipped: bool,
}

/// The Rust test that `node`, below the attributes `above`, is.
fn rust_test<'t>(reader: &Reader, node: Node<'t>, above: &Above<'t>) -> Option<Made<'t>> {
    if node.kind() == "function_item" {
        let mut attributes = above.iter().map(|of| reader.slice(*of));
        attributes.find(|text| is_test(text))?;
        return Some(Made {
            name: name_of(node)?,
            last: node,
            skipped: above.iter().any(|of| is_ignored(reader.slice(*of))),
        });
    }
    // What's in a macro is read as words alone.
    let before = node.prev_sibling().filter(|_| node.kind() == "identifier");
    let before = before.filter(|of| reader.slice(*of) == b"fn")?;
    let mut around = std::iter::successors(before.parent(), Node::parent);
    let made = around.find(|up| up.kind() == "macro_invocation")?;
    let last = std::iter::successors(node.next_sibling(), Node::next_sibling)
        .take(8)
        .find(|of| reader.slice(*of).starts_with(b"{"))?;
    (reader.slice(made).starts_with(b"proptest")).then_some(Made {
        name: node,
        last,
        skipped: false,
    })
}

/// The test that `node`, below the attributes `above`, is, in another
/// language.
fn other_test<'t>(reader: &Reader, node: Node<'t>, above: &Above<'t>) -> Option<Made<'t>> {
    let mut skipped = false;
    let name = match (reader.language, node.kind()) {
        ("go", kind @ ("function_declaration" | "method_declaration")) => {
            let name = name_of(node)?;
            // A suite's.
            if kind == "method_declaration" {
                let takes = node.child_by_field_name("parameters")?;
                let takes = reader.slice(takes);
                let checks = takes.ends_with(b"*C)") || takes.ends_with(b"check.C)");
                (takes == b"()" || takes.contains_str("testing.T") || checks).then_some(())?;
            }
            let text = reader.slice(name);
            let is = [&b"Test"[..], b"Fuzz", b"Example"].iter().any(|start| {
                let rest = text.strip_prefix(*start);
                rest.is_some_and(|rest| !rest.first().is_some_and(u8::is_ascii_lowercase))
            });
            // The second is what runs a suite.
            let is = is && !matches!(text, b"TestMain" | b"Test");
            is.then_some(name)?
        }
        ("python", "function_definition") => {
            let name = name_of(node).filter(|name| reader.slice(*name).starts_with(b"test"))?;
            skipped = above.iter().any(|of| {
                let text = reader.slice(*of).trim_ascii();
                let text = text.split(|&b| b == b'(').next().unwrap_or_default();
                matches!(
                    text,
                    b"@pytest.mark.skip" | b"@unittest.skip" | b"@mark.skip" | b"@skip"
                )
            });
            name
        }
        ("java" | "csharp", "method_declaration")
        | ("kotlin" | "swift", "function_declaration") => {
            let mut walk = node.walk();
            let name = name_of(node).or_else(|| {
                let mut children = node.children(&mut walk);
                children.find(|of| of.kind() == "simple_identifier")
            })?;
            // In a file of tests by its path, a class may inherit `XCTestCase`
            // through another file's, which XCTest runs the same.
            let xctest = reader.language == "swift"
                && is_test_path(reader.path)
                && reader.slice(name).starts_with(b"test");
            match tested::marked(node, reader.text.bytes(), reader.language) {
                Some(Marked::Test(test)) => skipped = test.skipped,
                _ if xctest => {}
                _ => return None,
            }
            name
        }
        ("php", "method_declaration") => {
            let name = name_of(node)?;
            let before = &reader.text.bytes()[node.start_byte()..name.start_byte()];
            let is = reader.slice(name).starts_with(b"test") || before.contains_str("#[Test");
            is.then_some(name)?
        }
        ("ruby", "method") => {
            name_of(node).filter(|name| reader.slice(*name).starts_with(b"test_"))?
        }
        ("zig", "test_declaration") => node.named_child(0)?,
        ("c", "function_definition") => {
            let declared = node.child_by_field_name("declarator")?;
            let takes = declared.child_by_field_name("parameters")?;
            let name = declared.child_by_field_name("declarator")?;
            let listed = |by: &str| {
                let listed = [by.as_bytes(), reader.slice(name)].concat();
                reader.text.bytes().contains_str(listed)
            };
            let is = reader.slice(takes).contains_str("struct kunit *")
                && (listed("KUNIT_CASE(") || listed("KUNIT_CASE_PARAM("));
            is.then_some(name)?
        }
        ("cpp", "function_definition") => {
            let declared = node.child_by_field_name("declarator")?;
            let text = reader.slice(declared);
            let is = [
                &b"TEST("[..],
                b"TEST_F(",
                b"TEST_P(",
                b"TYPED_TEST(",
                b"TYPED_TEST_P(",
            ];
            skipped = text.contains_str("DISABLED_");
            declared
                .child_by_field_name("parameters")
                .filter(|_| is.iter().any(|opens| text.starts_with(opens)))?
        }
        (
            "go" | "javascript" | "typescript" | "tsx" | "ruby" | "elixir" | "lua" | "php"
            | "scala",
            "call_expression" | "call" | "function_call" | "function_call_expression",
        ) => called(reader, node)?,
        _ => return None,
    };
    Some(Made {
        name,
        last: node,
        skipped,
    })
}

/// The test that `node`, below the attributes `above`, is.
fn case(reader: &Reader, node: Node, above: &Above) -> Option<Case> {
    let Made {
        name,
        last,
        skipped,
    } = match reader.language {
        "rust" => rust_test(reader, node, above)?,
        _ => other_test(reader, node, above)?,
    };
    let opens = reader.slice(node);
    let mut words = opens.split(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.'));
    let (_, opens) = past_module(words.next().unwrap_or_default());
    let calls = node.kind().contains("call");
    let skips = [
        &b"xit"[..],
        b"xtest",
        b"it.skip",
        b"test.skip",
        b"pending",
        b"ignore",
        b"it.todo",
        b"test.todo",
        b"it.fixme",
        b"test.fixme",
        b"test.ignore",
        b"skip",
        b"todo",
        b"PIt",
        b"PSpecify",
        b"XIt",
        b"XSpecify",
    ];
    let alone = [&b"fit"[..], b"ftest", b"only", b"FIt", b"FSpecify"];
    let first = above.first().map_or(node, |of| *of);
    // Some end past the last line break.
    let end = (last.end_position().row + 1).min(reader.text.len());
    let lines = first.start_position().row..end;
    let body = &reader.text.bytes()[name.end_byte()..last.end_byte()];
    let hashes = |words: &mut dyn Iterator<Item = &[u8]>| -> Box<[u64]> {
        let mut words: Vec<u64> = words.filter(|word| !word.is_empty()).map(hash).collect();
        words.sort_unstable();
        words.into()
    };
    let named = reader.slice(name);
    let mut path = named.to_vec();
    for up in reader::ancestors(node).filter(|up| calls && up.kind() == node.kind()) {
        let first = up
            .child_by_field_name("arguments")
            .and_then(|of| of.named_child(0));
        path.extend(first.map_or(&b""[..], |of| reader.slice(of)));
    }
    Some(Case {
        name: hash(named),
        path: hash(&path),
        called: hashes(&mut named.split(|b| !b.is_ascii_alphanumeric())),
        file: 0,
        body: hash(body),
        words: hashes(&mut body.split(|&b| !is_word(b))),
        lines,
        title: name.byte_range(),
        named: name.start_position().row,
        joined: false,
        at: 0,
        bytes: node.start_byte()..last.end_byte(),
        skipped: skipped || (calls && skips.contains(&opens)) || skips_itself(reader, last),
        focused: calls && (opens.ends_with(b".only") || alone.contains(&opens)),
        asserts: Vec::new(),
    })
}

impl Case {
    /// The same, number `at` of a list of those of every file, in file
    /// number `file`.
    pub(super) fn placed(&self, at: usize, file: usize) -> Self {
        Self {
            file,
            at,
            ..self.clone()
        }
    }

    /// Whether most of its words are among `words`, so that it may be part
    /// of another test now.
    pub(super) fn is_made_of(&self, words: &FxHashSet<u64>) -> bool {
        let mut all = self.words.to_vec();
        all.dedup();
        let there = all.iter().filter(|word| words.contains(word)).count();
        100 * there >= MADE_OF * all.len()
    }

    /// Whether it may check what `other` does, as far as both say what they
    /// check: those that only set up the same don't.
    fn may_check(&self, other: &Self) -> bool {
        let [a, b] = [self, other].map(|of| {
            let words = of.asserts.iter().flat_map(|assert| &assert.words);
            // What nearly all Go tests check.
            let usual = [hash(b"err"), hash(b"nil")];
            let mut words: Vec<u64> = words.copied().filter(|of| !usual.contains(of)).collect();
            words.sort_unstable();
            words
        });
        a.is_empty() || b.is_empty() || shared(&a, &b) >= CHECKS_ALIKE
    }

    /// Whether `text` has its name, as `reader`'s side has that.
    pub(super) fn is_named_in(&self, reader: &Reader, text: &[u8]) -> bool {
        text.contains_str(&reader.text.bytes()[self.title.clone()])
    }

    /// How it's told of: by the line of `reader`'s its name is on.
    pub(super) fn text(&self, reader: &Reader) -> Box<str> {
        reader::line_text(reader.text, self.named)
    }
}

fn name_of(node: Node) -> Option<Node> {
    node.child_by_field_name("name")
}

/// What `text` calls past the module that makes tests by it, and that.
fn past_module(text: &[u8]) -> (&[u8], &[u8]) {
    const MODULES: [&[u8]; 3] = [b"Deno.", b"QUnit.", b"ginkgo."];
    let of = MODULES.iter().find(|of| text.starts_with(of));
    text.split_at(of.map_or(0, |of| of.len()))
}

/// The name of the test that `node`, a call, makes.
fn called<'t>(reader: &Reader, node: Node<'t>) -> Option<Node<'t>> {
    const NAMES: &[&[u8]] = &[
        b"it",
        b"test",
        b"specify",
        b"fit",
        b"ftest",
        b"xit",
        b"xtest",
        b"xspecify",
    ];
    const QUNITS: &[&[u8]] = &[b"test", b"skip", b"todo", b"only"];
    const GINKGOS: &[&[u8]] = &[
        b"It",
        b"Specify",
        b"FIt",
        b"FSpecify",
        b"PIt",
        b"PSpecify",
        b"XIt",
        b"XSpecify",
    ];
    // What's for several tests, or a step of one.
    const PARTS: [&str; 6] = ["describe", "step", "before", "after", "use", "extend"];
    let (module, text) = past_module(reader.slice(node));
    let names = match (reader.language, module) {
        ("go", _) => GINKGOS,
        (_, b"QUnit.") => QUNITS,
        _ => NAMES,
    };
    let word = text
        .iter()
        .position(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))?;
    let word = &text[..word];
    let skips = match reader.language {
        "scala" => word == b"ignore",
        "lua" | "ruby" => word == b"pending",
        _ => false,
    };
    if !skips && !names.contains(&word) {
        return None;
    }
    let calls = &text[word.len()..text.find_byte(b'(').unwrap_or(text.len()).max(word.len())];
    if calls.starts_with(b".") && PARTS.iter().any(|part| calls.contains_str(part)) {
        return None;
    }
    // Its outermost call, in what's called in turn.
    let arguments = node
        .child_by_field_name("arguments")
        .or_else(|| (node.children(&mut node.walk())).find(|of| of.kind() == "arguments"))?;
    let calls = node.child_by_field_name("function").unwrap_or(node);
    let arguments = match calls.child_by_field_name("arguments") {
        Some(inner) if reader.language == "scala" => inner,
        None if reader.language == "scala" => return None,
        _ => arguments,
    };
    let first = arguments.named_child(0)?;
    let first = if first.kind() == "argument" {
        first.named_child(0)?
    } else {
        first
    };
    if first.kind().contains("string") {
        return Some(first);
    }
    if !matches!(reader.language, "javascript" | "typescript" | "tsx") {
        return None;
    }
    match first.kind() {
        // What it does comes after it.
        "identifier" | "member_expression" | "binary_expression" => {
            let does = arguments.named_child(1)?;
            let does = matches!(does.kind(), "arrow_function" | "function_expression");
            does.then_some(first)
        }
        "function_expression" if module == b"Deno." => name_of(first),
        "object" if module == b"Deno." => {
            let mut walk = first.walk();
            let mut pairs = first.named_children(&mut walk);
            let pair = pairs.find(|of| {
                let key = of.child_by_field_name("key");
                key.is_some_and(|key| reader.slice(key) == b"name")
            });
            pair?.child_by_field_name("value")
        }
        _ => None,
    }
}

/// Whether the body of the test `node` opens by skipping it.
fn skips_itself(reader: &Reader, node: Node) -> bool {
    let text = reader.slice(node);
    let Some(open) = text.find_byteset(b"{\n") else {
        return false;
    };
    let body = text[open + 1..].trim_ascii_start();
    let opens: &[&str] = match reader.language {
        "go" => &["t.Skip(", "t.Skipf(", "t.SkipNow("],
        "php" => &["$this->markTestSkipped("],
        "zig" => &["return error.SkipZigTest"],
        "cpp" => &["GTEST_SKIP()"],
        "swift" => &["throw XCTSkip("],
        "ruby" => &["skip\n", "skip \"", "pending\n"],
        _ => &[],
    };
    // Ruby's may skip it only where something is so.
    let line = body.lines().next().unwrap_or_default();
    let sometimes =
        reader.language == "ruby" && [" if ", " unless "].iter().any(|of| line.contains_str(of));
    !sometimes && opens.iter().any(|of| body.starts_with(of.as_bytes()))
}

/// Whether the Rust attribute `text` makes a function a test.
fn is_test(text: &[u8]) -> bool {
    reader::is_test_attribute(text) && !text.starts_with(b"#[cfg(")
}

fn is_ignored(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"#[").unwrap_or(text).trim_ascii_start();
    let rest = text.strip_prefix(b"ignore");
    rest.is_some_and(|rest| rest.first().is_none_or(|b| !b.is_ascii_alphanumeric()))
}

/// What `node`, in a test, checks.
fn assert(reader: &Reader, node: Node) -> Option<Assert> {
    let kind = node.kind();
    if reader.language == "go" && kind == "if_statement" {
        let body = node.child_by_field_name("consequence")?;
        let fails = [&b"t.Error"[..], b"t.Fatal"];
        fails
            .iter()
            .find(|of| reader.slice(body).contains_str(of))?;
        return Some(Assert::of(reader, node.child_by_field_name("condition")?));
    }
    let calls = kind == "macro_invocation"
        || kind == "assert_statement"
        || kind.contains("call")
        || kind.contains("invocation");
    if !calls {
        return None;
    }
    let text = reader.slice(node);
    let head = &text[..text.find_byte(b'(').unwrap_or(text.len())];
    let words: &[&str] = match reader.language {
        "rust" => &["assert", "prop_assert"],
        "go" => &["assert", "require"],
        _ => &[
            "assert",
            "expect",
            "should",
            "verify",
            "xctassert",
            "kunit_assert",
            "kunit_expect",
        ],
    };
    let mut named = head.split(|b| !(b.is_ascii_alphanumeric() || *b == b'_'));
    // NUnit's and MSTest's classes of checks but `Assert`.
    let classes: &[&[u8]] = match reader.language {
        "csharp" => &[
            b"ClassicAssert",
            b"CollectionAssert",
            b"StringAssert",
            b"FileAssert",
            b"DirectoryAssert",
        ],
        _ => &[],
    };
    let is = named.any(|word| {
        let lower = word.to_ascii_lowercase();
        words.iter().any(|of| lower.starts_with(of.as_bytes())) || classes.contains(&word)
    });
    let not = match reader.language {
        "rust" => kind != "macro_invocation" && head.contains(&b'.'),
        // It gives what the test goes on with.
        "go" => node
            .parent()
            .is_some_and(|up| up.kind() == "expression_list"),
        _ => false,
    };
    (is && !not).then(|| Assert::of(reader, node))
}

/// Functions that what they take is held to.
const COMPARES: &str = "contains contains_key starts_with ends_with eq equals includes startsWith \
    endsWith toBe toEqual is_match matches";

/// A run of values written out, as [`Assert::asks`] has it.
const VALUES: &[u8] = b"\0";

impl Assert {
    fn key(&self) -> u64 {
        self.asks ^ self.answer
    }

    /// What `node` checks.
    fn of(reader: &Reader, node: Node) -> Self {
        // Each with where it starts.
        let mut words: Vec<(&[u8], usize)> = Vec::new();
        each_leaf(node, &mut |leaf| {
            words.push((reader.slice(leaf), leaf.start_byte()));
        });
        let at = |i: Option<usize>| {
            let word = i.and_then(|i| words.get(i));
            word.map_or(&b""[..], |(word, _)| *word)
        };
        // How many brackets in what it's given is, if it's given it in any.
        let bare = at(Some(0)) == b"assert" && !matches!(at(Some(1)), b"(" | b"!" | b"." | b"::");
        let condition = node.kind() == "binary_expression";
        let outer = usize::from(!bare && !condition && node.kind() != "assert_statement");
        let limits = limits(reader, node);
        let timed = is_timed(&words);
        let mut asks: Vec<&[u8]> = Vec::new();
        let mut answer: Vec<&[u8]> = Vec::new();
        // All of it, and each bracket open in it.
        let mut open = vec![Open {
            asked: false,
            left: if node.kind() == "assert_statement" {
                1
            } else {
                usize::MAX
            },
        }];
        // How many are open around what's only how long it waits, or what
        // it says.
        let mut aside: Option<usize> = None;
        for (i, &(word, start)) in words.iter().enumerate() {
            let before = at(i.checked_sub(1));
            // A Rust macro's is before its `!`.
            let name = if before == b"!" {
                at(i.checked_sub(2))
            } else {
                before
            };
            let named = (name.last())
                .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b')' | b']'));
            let inside = open.len() > outer;
            let mut opens = |asked: bool| {
                let limit = limits.iter().find(|(at, _)| *at == start);
                let left = limit.map_or(usize::MAX, |(_, most)| *most);
                open.push(Open { asked, left });
            };
            match word {
                b"(" => {
                    // Elsewhere it makes a value of what it's given.
                    let calls = matches!(reader.language, "csharp" | "go")
                        || !name.first().is_some_and(u8::is_ascii_uppercase);
                    let lower = named && calls;
                    let compares = COMPARES.split(' ').any(|of| of.as_bytes() == name);
                    opens(inside && lower && !compares);
                }
                b"[" => opens(named && before != b"!"),
                b"{" => opens(false),
                b")" | b"]" | b"}" if open.len() > 1 => drop(open.pop()),
                b"," => {
                    if let Some(of) = open.last_mut() {
                        of.left = of.left.saturating_sub(1);
                    }
                }
                _ => {}
            }
            if aside.is_some_and(|of| open.len() < of || (open.len() == of && word == b",")) {
                aside = None;
            } else if is_aside(reader.language, word, at(Some(i + 1))) {
                aside = Some(open.len());
            }
            if aside.is_some() || open.iter().any(|of| of.left == 0) {
                continue;
            }
            let asked = open.iter().any(|of| of.asked);
            let value = is_value(word) && before != b"." && !asked && !timed;
            if !value {
                asks.push(word);
                continue;
            }
            // However it's quoted, but not as what isn't.
            let quoted = word.find_byteset(b"\"'`").is_some();
            answer.push(if quoted { b"\"" } else { b"" });
            let bare = word.trim_start_with(|c| quoted && matches!(c, 'u' | 'r' | 'R'));
            let parts = bare.split(|b| b"\"'`\\".contains(b));
            answer.extend(parts.filter(|part| !part.is_empty()));
            match asks[..] {
                [.., last, b","] if last == VALUES => drop(asks.pop()),
                _ => asks.push(VALUES),
            }
        }
        Self {
            asks: hash(&asks.join(&b'\x01')),
            answer: hash(&answer.join(&b'\x01')),
            lines: node.start_position().row..node.end_position().row + 1,
            words: (words.iter().skip(1))
                .filter(|(word, _)| word.iter().any(u8::is_ascii_alphanumeric))
                .map(|(word, _)| hash(word))
                .collect(),
        }
    }
}

/// A bracket open in what a test checks.
struct Open {
    /// What's in it is what's asked, and not the answer.
    asked: bool,
    /// How many of what's listed in it count from here on.
    left: usize,
}

/// The lists of what the calls that `node` is made of are given, where the
/// last of one only says why it failed: each by where it opens, with how
/// many come before that.
fn limits(reader: &Reader, node: Node) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut next = Some(node);
    while let Some(of) = next {
        let field = |name| of.child_by_field_name(name);
        // Swift's calls and macros name what they call first.
        let first = || of.named_child(0).filter(|_| reader.language == "swift");
        let called = field("function").or_else(|| field("macro")).or_else(first);
        let given = field("arguments").or_else(|| of.child(of.child_count().saturating_sub(1)));
        if let (Some(called), Some(given)) = (called, given)
            && let Some(most) = limit(reader, reader.slice(called), given)
        {
            out.push((given.start_byte(), most));
        }
        next = ["function", "object", "operand"]
            .into_iter()
            .find_map(field);
    }
    out
}

/// How many of what's `given` to what's `called` come before what only says
/// why it failed, or how long it waits; `None` where that isn't known.
fn limit(reader: &Reader, called: &[u8], given: Node) -> Option<usize> {
    let is_word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let start = called.iter().rposition(|b| !is_word(b));
    let (of, name) = called.split_at(start.map_or(0, |at| at + 1));
    match reader.language {
        "rust" => match name {
            b"assert" | b"debug_assert" | b"prop_assert" => Some(1),
            b"assert_matches" | b"debug_assert_matches" => Some(2),
            _ => (name.ends_with(b"_eq") || name.ends_with(b"_ne")).then_some(2),
        },
        "go" => {
            let of = of.to_ascii_lowercase();
            (of.contains_str("assert") || of.contains_str("require")).then_some(())?;
            let with = [
                &b"Equal"[..],
                b"Exactly",
                b"Contains",
                b"Len",
                b"Elements",
                b"JSONEq",
                b"Regexp",
                b"Greater",
                b"Less",
                b"InDelta",
                b"Within",
                b"ErrorIs",
                b"Subset",
            ];
            let most = match name {
                name if name.starts_with(b"Fail") => 0,
                name if with.iter().any(|of| name.contains_str(of)) => 2,
                _ => 1,
            };
            // The test, which one that holds it isn't given.
            let first = given.named_child(0).map_or(&b""[..], |of| reader.slice(of));
            let test =
                matches!(first, b"t" | b"b" | b"f" | b"tb" | b"tt") || first.ends_with(b"T()");
            Some(most + usize::from(test))
        }
        "javascript" | "typescript" | "tsx" if called.starts_with(b"expect") => {
            // What's asked, and Chai's matchers.
            const ONE: &str = "expect soft poll above below contain eq eql equal equals include \
                includes least lengthOf match most";
            ONE.split(' ').any(|of| of.as_bytes() == name).then_some(1)
        }
        "javascript" | "typescript" | "tsx" if called.contains_str("assert") => Some(match name {
            b"fail" => 0,
            b"isAbove" | b"isAtLeast" | b"isAtMost" | b"isBelow" => 2,
            b"assert" | b"exists" | b"ifError" | b"notExists" | b"notOk" | b"ok" => 1,
            b"approximately" | b"closeTo" => 3,
            _ if name.to_ascii_lowercase().ends_with(b"propertyval") => 3,
            _ if name.starts_with(b"is") => 1,
            _ => 2,
        }),
        "python" => match name.strip_prefix(b"assert")? {
            b"True" | b"False" | b"IsNone" | b"IsNotNone" => Some(1),
            of if [&b"Raises"[..], b"Warns", b"Logs", b"NoLogs"]
                .iter()
                .any(|opens| of.starts_with(opens)) =>
            {
                None
            }
            of => of.first().is_some_and(u8::is_ascii_uppercase).then_some(2),
        },
        // Swift Testing's and XCTest's.
        "swift" => match name {
            b"expect"
            | b"require"
            | b"XCTAssert"
            | b"XCTAssertTrue"
            | b"XCTAssertFalse"
            | b"XCTAssertNil"
            | b"XCTAssertNotNil"
            | b"XCTAssertNoThrow"
            | b"XCTAssertThrowsError" => Some(1),
            _ if name.starts_with(b"XCTAssert") => Some(2),
            _ => None,
        },
        // xUnit's, NUnit's and MSTest's.
        "csharp"
            if of
                .strip_suffix(b".")
                .is_some_and(|of| of.ends_with(b"Assert")) =>
        {
            match name {
                b"True" | b"False" | b"Null" | b"NotNull" | b"Empty" | b"NotEmpty" | b"IsTrue"
                | b"IsFalse" | b"IsNull" | b"IsNotNull" | b"IsEmpty" | b"IsNotEmpty" => Some(1),
                b"AreEqual" | b"AreNotEqual" | b"AreSame" | b"AreNotSame" | b"That" => Some(2),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether `word`, with `after` it, names how long a check waits or what it
/// says when it fails.
fn is_aside(language: &str, word: &[u8], after: &[u8]) -> bool {
    match (language, after) {
        ("python", b"=") => {
            matches!(word, b"msg" | b"err_msg") || word.to_ascii_lowercase().contains_str("timeout")
        }
        ("javascript" | "typescript" | "tsx", b":") => {
            word.to_ascii_lowercase().contains_str("timeout")
        }
        _ => false,
    }
}

/// Whether what `words` check is how long something took.
fn is_timed(words: &[(&[u8], usize)]) -> bool {
    let compares = |word: &[u8]| {
        matches!(word, b"<" | b"<=" | b">" | b">=")
            || word.to_ascii_lowercase().contains_str("less")
    };
    let clocks = |word: &[u8]| {
        let name = word.first().is_some_and(u8::is_ascii_alphabetic);
        let word = word.to_ascii_lowercase();
        let has = ["elapsed", "monotonic", "perf_counter"];
        name && (word == b"since" || word == b"took" || has.iter().any(|of| word.contains_str(of)))
    };
    let mut pairs = words.iter().zip(words.iter().skip(2));
    let reads = pairs.any(|((of, _), (name, _))| {
        matches!(
            (*of, *name),
            (b"Date" | b"performance", b"now") | (b"time", b"time")
        )
    });
    words.iter().any(|(word, _)| compares(word))
        && (reads || words.iter().any(|(word, _)| clocks(word)))
}

/// Whether a leaf of a syntax tree is a value written out.
fn is_value(word: &[u8]) -> bool {
    let start =
        word.trim_start_with(|c| matches!(c, 'r' | 'b' | 'f' | 'u' | 'c' | 'R' | '#' | '@'));
    // Python's and JavaScript's that has code in it isn't.
    let made = (word[..word.len() - start.len()].contains(&b'f') && start.contains(&b'{'))
        || (start.starts_with(b"`") && start.contains_str("${"));
    start
        .first()
        .is_some_and(|b| !made && matches!(b, b'"' | b'\'' | b'`'))
        || word.first().is_some_and(u8::is_ascii_digit)
        || matches!(
            word,
            b"true" | b"false" | b"True" | b"False" | b"None" | b"nil" | b"null"
        )
}

/// What a change does to a file's tests, the sides of `readers` having the
/// cases `cases`: adds what's plain to the readers', and gives those that
/// either side alone has.
pub(super) fn compare(readers: &mut [Reader; 2], cases: [Vec<Case>; 2]) -> [Vec<Case>; 2] {
    for (reader, cases) in readers.iter_mut().zip(&cases) {
        for case in cases {
            for (is, kind) in [
                (case.skipped, Kind::TestSkipped),
                (case.focused, Kind::TestFocused),
            ] {
                if is {
                    reader.put(kind, case.named..case.named + 1, case.name);
                }
            }
        }
    }
    let (pairs, mut left) = paired(cases);
    let new_words = added_words(&readers[1]);
    let mut gains = false;
    for [old, new] in &pairs {
        let touched = |side: usize, case: &Case| readers[side].changes(case.lines.clone());
        if !touched(0, old) && !touched(1, new) {
            continue;
        }
        gains |= touched(1, new);
        let same = |a: &Assert, b: &Assert| (a.asks, a.answer) == (b.asks, b.answer);
        let (mut olds, mut news) = without_both(&old.asserts, &new.asserts, same);
        let mut changed = Vec::new();
        olds.retain(|old| {
            let at = news.iter().position(|new| new.asks == old.asks);
            changed.extend(at.map(|at| (*old, news.remove(at))));
            at.is_none()
        });
        // Under another name it may be another test, only written like it.
        let all = old.words.len() + new.words.len();
        if old.name != new.name && 200 * common(&old.words, &new.words) < MADE_OF * all {
            changed.clear();
        }
        for (old, new) in changed {
            if readers[1].changes(new.lines.clone()) {
                let was = reader::lines_text(readers[0].text, old.lines.clone());
                readers[1].put(Kind::AnswerChanged, new.lines.clone(), new.key());
                readers[1].about(was);
            }
        }
        let gone = olds.len().saturating_sub(news.len());
        // What it checked may be in a table or a function of its own now.
        olds.retain(|old| !old.words.iter().all(|word| new_words.contains_key(word)));
        for old in olds.into_iter().take(gone) {
            if readers[0].changes(old.lines.clone()) {
                readers[0].put(Kind::AssertionRemoved, old.lines.clone(), old.key());
            }
        }
        // What another test checked is checked here.
        for new in news {
            readers[1].put(Kind::AssertionRemoved, new.lines.clone(), new.key());
        }
    }
    for new in left[1].iter().flat_map(|case| &case.asserts) {
        readers[1].put(Kind::AssertionRemoved, new.lines.clone(), new.key());
    }
    let there: FxHashSet<u64> = pairs.iter().map(|[_, new]| new.name).collect();
    for case in &mut left[0] {
        case.joined = there.contains(&case.name);
    }
    // The tests that stay and gain something may have gained one that's
    // gone.
    if gains && !left[0].is_empty() {
        let text = readers[1].text.bytes();
        let words: FxHashSet<u64> = text.split(|&b| !is_word(b)).map(hash).collect();
        for case in &mut left[0] {
            case.joined |= case.is_made_of(&words);
        }
    }
    left
}

/// The words, and the hosts, on the lines that the change adds to
/// `reader`'s side, each with how many times it's there.
pub(super) fn added_words(reader: &Reader) -> FxHashMap<u64, u32> {
    let lines = reader.changed.iter().map(|&line| reader.text.line(line));
    let mut out = FxHashMap::default();
    let mut add = |word: &[u8]| *out.entry(hash(word)).or_default() += 1;
    for line in lines {
        line.split(|&b| !is_word(b))
            .chain(hosts(line))
            .for_each(&mut add);
        // A value as it's written.
        for quoted in line.split(|&b| b == b'"').skip(1).step_by(2) {
            add(&[b"\"", quoted, b"\""].concat());
        }
    }
    out
}

/// What's left of `old` and `new` once those that are the `same` are gone.
fn without_both<'a, T>(
    old: &'a [T],
    new: &'a [T],
    same: impl Fn(&T, &T) -> bool,
) -> (Vec<&'a T>, Vec<&'a T>) {
    let mut left: Vec<&T> = new.iter().collect();
    let mut olds: Vec<&T> = old.iter().collect();
    olds.retain(|old| {
        let at = left.iter().position(|new| same(old, new));
        if let Some(at) = at {
            left.remove(at);
        }
        at.is_none()
    });
    (olds, left)
}

/// Those of the old and the new cases that are one test: by its name, by
/// what it does, or by most of that. And those left on either side.
pub(super) fn paired([old, new]: [Vec<Case>; 2]) -> (Vec<[Case; 2]>, [Vec<Case>; 2]) {
    let mut pairs = Vec::new();
    // Many files have a test called `new`.
    let near =
        |was: &Case, is: &Case| was.file == is.file || shared(&was.words, &is.words) >= ALIKE;
    let [old, new] = by((old, new), |case| case.path, near, &mut pairs);
    let [old, new] = by((old, new), |case| case.name, near, &mut pairs);
    let [old, new] = by((old, new), |case| case.body, |_, _| true, &mut pairs);
    let mut alike: Vec<(usize, usize, usize)> = Vec::new();
    if old.len() * new.len() <= MOST_COMPARED {
        for (o, was) in old.iter().enumerate() {
            for (n, is) in new.iter().enumerate() {
                let called = if was.file == is.file {
                    shared(&was.called, &is.called)
                } else {
                    0
                };
                let percent = shared(&was.words, &is.words).max(called);
                if percent >= ALIKE && was.may_check(is) {
                    alike.push((percent, o, n));
                }
            }
        }
    }
    alike.sort_unstable_by_key(|&(percent, o, n)| (std::cmp::Reverse(percent), o, n));
    let (mut old, mut new): (Vec<_>, Vec<_>) = (
        old.into_iter().map(Some).collect(),
        new.into_iter().map(Some).collect(),
    );
    for (_, o, n) in alike {
        if old[o].is_some()
            && let Some(of) = new[n].take()
            && let Some(was) = old[o].take()
        {
            pairs.push([was, of]);
        }
    }
    let left = [old, new].map(|side| side.into_iter().flatten().collect());
    (pairs, left)
}

/// How many of their words in a hundred two tests share at least to be one,
/// changed and called something else: of all they do, or in one file of
/// what they're called.
const ALIKE: usize = 60;

/// How many of the words of what they check, if both check anything.
const CHECKS_ALIKE: usize = 50;

/// How many of a test's words in a hundred other tests have at least for it
/// to be maybe part of them, or to be one for sure under another name.
const MADE_OF: usize = 85;

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii()
}

/// How many pairs of tests are compared word for word at most. Past it, one
/// that changed and is called something else is gone, and new.
const MOST_COMPARED: usize = 200_000;

/// How many in a hundred of the sorted `a` and `b` are in both.
fn shared(a: &[u64], b: &[u64]) -> usize {
    200 * common(a, b) / (a.len() + b.len()).max(1)
}

/// How many of the sorted `a` and `b` are in both.
fn common(a: &[u64], b: &[u64]) -> usize {
    let (mut i, mut j, mut both) = (0, 0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        both += usize::from(x == y);
        (i, j) = (i + usize::from(x <= y), j + usize::from(y <= x));
    }
    both
}

/// Takes out of `old` and `new` those with the same `key` that `may` be one,
/// in order.
fn by(
    (old, mut new): (Vec<Case>, Vec<Case>),
    key: impl Fn(&Case) -> u64,
    may: impl Fn(&Case, &Case) -> bool,
    pairs: &mut Vec<[Case; 2]>,
) -> [Vec<Case>; 2] {
    let mut there: FxHashMap<u64, Vec<Case>> = FxHashMap::default();
    for case in new.drain(..).rev() {
        there.entry(key(&case)).or_default().push(case);
    }
    let mut left = Vec::new();
    for case in old {
        let same = there.get_mut(&key(&case)).and_then(|same| {
            let at = same.iter().rposition(|of| may(&case, of))?;
            Some(same.remove(at))
        });
        match same {
            Some(of) => pairs.push([case, of]),
            None => left.push(case),
        }
    }
    let mut new: Vec<Case> = there.into_values().flatten().collect();
    new.sort_by_key(|case| case.lines.start);
    [left, new]
}

/// Whether a file of the likes of `path` is what a test's answer is held
/// to.
pub(super) fn is_answer(path: &BStr) -> bool {
    // insta's, syrupy's and ApprovalTests'.
    let ends = [&b".snap"[..], b".ambr", b".approved.txt"];
    ends.iter().any(|end| path.ends_with(end))
}

/// Where `text`, kept in a file for a test, starts to be the answer: past
/// what insta writes above it.
pub(super) fn answer_start(text: &crate::diff::Text) -> usize {
    if text.is_empty() || text.line(0).trim_ascii() != b"---" {
        return 0;
    }
    let mut lines = 1..text.len().min(20);
    lines
        .find(|&line| text.line(line).trim_ascii() == b"---")
        .map_or(0, |line| line + 1)
}

/// The side that what `kind` says is on.
pub(super) fn side(kind: Kind) -> Side {
    match kind {
        Kind::AssertionRemoved | Kind::StepRemoved => Side::Old,
        _ => Side::New,
    }
}
