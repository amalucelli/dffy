//! Tests as their code marks them, in the languages whose test tools keep
//! tests in files of their own and tell a test by what's written on it. A
//! file with one is tests, whatever its name.
//!
//! - C#: `xUnit`'s `[Fact]` and `[Theory]`, `NUnit`'s `[Test]`,
//!   `[TestCase]` and `[TestCaseSource]`, `MSTest`'s `[TestMethod]` and
//!   `[DataTestMethod]`. Skipped by a `Skip` argument, or `[Ignore]`.
//! - Java and Kotlin: `JUnit`'s and `TestNG`'s `@Test`, and `JUnit` 5's
//!   `@ParameterizedTest`, `@RepeatedTest`, `@TestFactory` and
//!   `@TestTemplate`. Skipped by `@Disabled`, `@Ignore`, or `TestNG`'s
//!   `enabled = false`.
//! - Swift: Swift Testing's `@Test`, skipped by `.disabled()`, and
//!   `@Suite`; a class that inherits `XCTestCase`, whose methods called
//!   `test…` that take nothing `XCTest` runs.
//! - PHP: a class that extends `PHPUnit`'s `TestCase`.
//! - Scala: a class or an object that extends one of `ScalaTest`'s or
//!   `MUnit`'s suites.
//! - Elixir: a module that uses `ExUnit.Case`.
//!
//! A file is tests too when it imports a test framework's own module, in
//! the languages whose test files do ([`FRAMEWORKS`]): Python's along with
//! a function the framework runs, called `test…`. Its cases still need
//! their marks.
//!
//! A mark is the framework's name as written, in any namespace, with C#'s
//! `Attribute` after it or not. One a project makes of its own, such as an
//! attribute or a base class that derives from the framework's, isn't
//! known from the file that uses it.

use tree_sitter::{Node, Tree};

/// A test the code marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Test {
    /// What's written on it says it isn't run.
    pub(crate) skipped: bool,
}

/// What a test framework's marks make of a definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marked {
    /// It's a test.
    Test(Test),
    /// It's a type or a module that holds tests.
    Tests,
}

/// Whether `language` is one whose tests are marked as this module says.
fn marks_by_definitions(language: &str) -> bool {
    matches!(
        language,
        "csharp" | "elixir" | "java" | "kotlin" | "php" | "scala" | "swift"
    )
}

/// Whether a file in `language` may be told tests by its code: by marks
/// on its definitions, or by importing a test framework.
pub(crate) fn marks_tests(language: &str) -> bool {
    marks_by_definitions(language) || FRAMEWORKS.iter().any(|(of, _)| *of == language)
}

/// By language, the test frameworks' own modules, whose import makes a file
/// tests: a name, or a prefix ending in `.` or `/`.
const FRAMEWORKS: &[(&str, &[&str])] = &[
    ("swift", &["XCTest", "Testing"]),
    ("java", &["org.junit.", "org.testng."]),
    (
        "kotlin",
        &["org.junit.", "org.testng.", "kotlin.test.", "io.kotest."],
    ),
    ("scala", &["org.scalatest.", "munit.", "munit"]),
    ("python", &["pytest", "pytest.", "unittest", "unittest."]),
    ("javascript", JAVASCRIPT),
    ("typescript", JAVASCRIPT),
    ("tsx", JAVASCRIPT),
    (
        "ruby",
        &["minitest/autorun", "test/unit", "rspec", "rspec/autorun"],
    ),
    (
        "cpp",
        &["gtest/", "gmock/", "catch2/", "catch.hpp", "boost/test/"],
    ),
];

/// Vitest's, Jest's own when its globals are imported, Node's and Bun's.
const JAVASCRIPT: &[&str] = &["vitest", "@jest/globals", "node:test", "bun:test"];

/// Whether `module`, imported in `language`, is a test framework's own.
fn is_framework(language: &str, module: &[u8]) -> bool {
    let Some((_, modules)) = FRAMEWORKS.iter().find(|(of, _)| *of == language) else {
        return false;
    };
    modules.iter().any(|of| {
        let of = of.as_bytes();
        let prefix = matches!(of.last(), Some(b'.' | b'/'));
        module == of || (prefix && module.starts_with(of))
    })
}

/// Whether the file `tree`, of `source` in `language`, imports a test
/// framework, as its tests do: in Python, along with functions the
/// frameworks run, called `test…`.
fn imports_framework(tree: &Tree, source: &[u8], language: &str) -> bool {
    let root = tree.root_node();
    let mut walk = root.walk();
    let mut top: Vec<Node> = root.named_children(&mut walk).collect();
    // Kotlin keeps its imports in a list.
    let lists: Vec<Node> = (top.iter().copied())
        .filter(|of| of.kind() == "import_list")
        .collect();
    for list in lists {
        top.extend(list.named_children(&mut list.walk()));
    }
    let imports = top.iter().any(|&of| {
        imported(of, source, language).is_some_and(|module| is_framework(language, module))
    });
    imports && (language != "python" || top.iter().any(|&of| has_python_test(of, source)))
}

/// The module that `node`, at the top of a file of `language`, imports.
fn imported<'s>(node: Node, source: &'s [u8], language: &str) -> Option<&'s [u8]> {
    let written = text(node, source);
    let unquoted = |of: Node| {
        let quote = |b: &u8| matches!(b, b'"' | b'\'' | b'`' | b'<' | b'>');
        let text = text(of, source);
        let start = text.iter().position(|b| !quote(b)).unwrap_or(text.len());
        let end = text
            .iter()
            .rposition(|b| !quote(b))
            .map_or(start, |at| at + 1);
        &text[start..end.max(start)]
    };
    match (language, node.kind()) {
        ("swift", "import_declaration") => {
            let mut walk = node.walk();
            let name = node
                .named_children(&mut walk)
                .find(|of| of.kind() == "identifier")?;
            text(name, source).split(|&b| b == b'.').next()
        }
        ("java" | "kotlin" | "scala", "import_declaration" | "import_header") => {
            let path = written.strip_prefix(b"import")?.trim_ascii();
            let path = path.strip_prefix(b"static ").unwrap_or(path).trim_ascii();
            Some(path.strip_suffix(b";").unwrap_or(path).trim_ascii())
        }
        ("python", "import_statement") => {
            let name = node.named_child(0)?;
            let name = name.child_by_field_name("name").unwrap_or(name);
            Some(text(name, source))
        }
        ("python", "import_from_statement") => {
            Some(text(node.child_by_field_name("module_name")?, source))
        }
        ("javascript" | "typescript" | "tsx", "import_statement") => {
            Some(unquoted(node.child_by_field_name("source")?))
        }
        ("ruby", "call") => {
            let method = node.child_by_field_name("method")?;
            (text(method, source) == b"require").then_some(())?;
            let argument = node.child_by_field_name("arguments")?.named_child(0)?;
            Some(unquoted(argument))
        }
        ("cpp", "preproc_include") => Some(unquoted(node.child_by_field_name("path")?)),
        _ => None,
    }
}

/// Whether `node`, at the top of a Python file, is a function called
/// `test…`, or a class with a method so called, as pytest and unittest run.
fn has_python_test(node: Node, source: &[u8]) -> bool {
    fn definition(node: Node) -> Option<Node> {
        match node.kind() {
            "decorated_definition" => node.child_by_field_name("definition"),
            _ => Some(node),
        }
    }
    let named_test = |node: Node| {
        node.kind() == "function_definition"
            && (node.child_by_field_name("name"))
                .is_some_and(|name| text(name, source).starts_with(b"test"))
    };
    let Some(node) = definition(node) else {
        return false;
    };
    if node.kind() != "class_definition" {
        return named_test(node);
    }
    let Some(body) = node.child_by_field_name("body") else {
        return false;
    };
    let mut walk = body.walk();
    body.named_children(&mut walk)
        .any(|of| definition(of).is_some_and(named_test))
}

/// What the marks on `node`, a definition of `language` in `source`, make
/// of it.
pub(crate) fn marked(node: Node, source: &[u8], language: &str) -> Option<Marked> {
    match (language, node.kind()) {
        ("csharp" | "java", "method_declaration")
        | ("kotlin" | "swift", "function_declaration") => {
            test(node, source, language).map(Marked::Test)
        }
        ("swift", "class_declaration") => {
            let mut marks = markers(node, source);
            let suite = marks.any(|(name, _)| name == b"Suite");
            (suite || inherits_xctestcase(node, source)).then_some(Marked::Tests)
        }
        ("php", "class_declaration") => {
            let mut walk = node.walk();
            let base = node.children(&mut walk).find(|c| c.kind() == "base_clause");
            let base = base.map(|base| last_segment(text(base, source)));
            (base == Some(b"TestCase")).then_some(Marked::Tests)
        }
        ("scala", "class_definition" | "object_definition") => {
            let extends = node.child_by_field_name("extend")?;
            let mut walk = extends.walk();
            let mut types = extends.children_by_field_name("type", &mut walk);
            let suite = types.any(|of| {
                let name = last_segment(text(of, source));
                let name = name.split(|&b| b == b'[').next().unwrap_or_default();
                SCALA_SUITES.contains(&name)
            });
            suite.then_some(Marked::Tests)
        }
        ("elixir", "call") => {
            let target = node.child_by_field_name("target");
            if target.is_none_or(|of| text(of, source) != b"defmodule") {
                return None;
            }
            let mut walk = node.walk();
            let block = node.children(&mut walk).find(|c| c.kind() == "do_block")?;
            let mut walk = block.walk();
            let uses = block.named_children(&mut walk).any(|call| {
                let target = call.child_by_field_name("target");
                let first = (call.named_children(&mut call.walk()))
                    .find(|c| c.kind() == "arguments")
                    .and_then(|of| of.named_child(0));
                call.kind() == "call"
                    && target.is_some_and(|of| text(of, source) == b"use")
                    && first.is_some_and(|of| text(of, source) == b"ExUnit.Case")
            });
            uses.then_some(Marked::Tests)
        }
        _ => None,
    }
}

/// Whether `tree`, of `source` in `language`, is tests by its code: it
/// imports a test framework, or has code one marks. It reads the imports
/// and the declarations, not what's in the functions.
pub(crate) fn has_tests(tree: &Tree, source: &[u8], language: &str) -> bool {
    if imports_framework(tree, source, language) {
        return true;
    }
    if !marks_by_definitions(language) {
        return false;
    }
    let mut walk = tree.walk();
    loop {
        let node = walk.node();
        if marked(node, source, language).is_some() {
            return true;
        }
        let inside = !is_body(node.kind()) && walk.goto_first_child();
        if !inside {
            while !walk.goto_next_sibling() {
                if !walk.goto_parent() {
                    return false;
                }
            }
        }
    }
}

/// Whether nodes of `kind` hold a function's code, or a value, where no
/// test is declared.
fn is_body(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "function_body"
            | "compound_statement"
            | "constructor_body"
            | "arrow_expression_clause"
            | "computed_property"
            | "lambda_literal"
            | "lambda_expression"
            | "indented_block"
            | "do_block"
            | "parameter_list"
            | "formal_parameters"
            | "function_value_parameters"
    ) || kind.contains("string")
        || kind.contains("comment")
}

/// The test the method `node` of `language` is, if it's one.
fn test(node: Node, source: &[u8], language: &str) -> Option<Test> {
    let (tests, skips): (&[&[u8]], &[&[u8]]) = match language {
        "csharp" => (
            &[
                b"Fact",
                b"Theory",
                b"Test",
                b"TestCase",
                b"TestCaseSource",
                b"TestMethod",
                b"DataTestMethod",
            ],
            &[b"Ignore"],
        ),
        "java" | "kotlin" => (
            &[
                b"Test",
                b"ParameterizedTest",
                b"RepeatedTest",
                b"TestFactory",
                b"TestTemplate",
            ],
            &[b"Disabled", b"Ignore"],
        ),
        "swift" => (&[b"Test"], &[]),
        _ => return None,
    };
    let mut test = false;
    let mut skipped = false;
    for (name, args) in markers(node, source) {
        let marks = tests.contains(&name);
        test |= marks;
        skipped |= skips.contains(&name) || (marks && skips_by(language, args));
    }
    if !test && language == "swift" {
        test = is_xctest(node, source);
    }
    test.then_some(Test { skipped })
}

/// Whether the arguments `args` of a test's mark in `language` say it
/// isn't run, whatever else is so.
fn skips_by(language: &str, args: &[u8]) -> bool {
    let args: Vec<u8> = args
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let has = |word: &[u8]| args.windows(word.len()).any(|of| of == word);
    match language {
        "csharp" => (args.windows(5)).enumerate().any(|(at, of)| {
            let before = at.checked_sub(1).map(|at| args[at]);
            of == b"Skip=" && before.is_none_or(|b| matches!(b, b'(' | b','))
        }),
        "java" | "kotlin" => has(b"enabled=false"),
        "swift" => has(b".disabled(") && !has(b".disabled(if:"),
        _ => false,
    }
}

/// Whether the Swift function `node` is one `XCTest` runs: a method called
/// `test…` that takes nothing, of a class that inherits `XCTestCase`.
fn is_xctest(node: Node, source: &[u8]) -> bool {
    let named = node.child_by_field_name("name");
    let named = named.is_some_and(|of| text(of, source).starts_with(b"test"));
    let mut walk = node.walk();
    let takes = node.children(&mut walk).any(|c| c.kind() == "parameter");
    let class = node.parent().filter(|of| of.kind() == "class_body");
    let class = class.and_then(|of| of.parent());
    named && !takes && class.is_some_and(|of| inherits_xctestcase(of, source))
}

/// Whether the Swift type `node` inherits `XCTestCase` itself.
fn inherits_xctestcase(node: Node, source: &[u8]) -> bool {
    let mut walk = node.walk();
    let mut from = node
        .children(&mut walk)
        .filter(|c| c.kind() == "inheritance_specifier");
    node.kind() == "class_declaration"
        && from.any(|of| last_segment(text(of, source)) == b"XCTestCase")
}

/// The attributes and annotations written on the definition `node`, each
/// as its name without its namespace and what it's given.
fn markers<'s>(node: Node, source: &'s [u8]) -> impl Iterator<Item = (&'s [u8], &'s [u8])> {
    let mut out = Vec::new();
    let mut walk = node.walk();
    for child in node.children(&mut walk) {
        if !matches!(child.kind(), "attribute_list" | "modifiers") {
            continue;
        }
        let mut walk = child.walk();
        for of in child.named_children(&mut walk) {
            if matches!(of.kind(), "attribute" | "annotation" | "marker_annotation") {
                out.push(of);
            }
        }
    }
    out.into_iter().map(move |of| {
        let written = text(of, source);
        let written = written.strip_prefix(b"@").unwrap_or(written);
        let open = written
            .iter()
            .position(|&b| b == b'(')
            .unwrap_or(written.len());
        let (name, args) = written.split_at(open);
        let name = last_segment(name.trim_ascii());
        let name = name.strip_suffix(b"Attribute").unwrap_or(name);
        (name, args)
    })
}

/// `name` past its namespace, its use-site target and its generic
/// arguments.
fn last_segment(name: &[u8]) -> &[u8] {
    let name = name.trim_ascii();
    let name = name.split(|&b| b == b'<').next().unwrap_or_default();
    let start = name
        .iter()
        .rposition(|&b| matches!(b, b'.' | b'\\' | b':' | b' '))
        .map_or(0, |at| at + 1);
    &name[start..]
}

fn text<'s>(node: Node, source: &'s [u8]) -> &'s [u8] {
    &source[node.byte_range()]
}

/// `ScalaTest`'s styles, as classes and as traits, and `MUnit`'s suites.
const SCALA_SUITES: &[&[u8]] = &[
    b"AnyFunSuite",
    b"AnyFlatSpec",
    b"AnyFunSpec",
    b"AnyWordSpec",
    b"AnyFreeSpec",
    b"AnyPropSpec",
    b"AnyFeatureSpec",
    b"AsyncFunSuite",
    b"AsyncFlatSpec",
    b"AsyncFunSpec",
    b"AsyncWordSpec",
    b"AsyncFreeSpec",
    b"AsyncFeatureSpec",
    b"FunSuite",
    b"FlatSpec",
    b"FunSpec",
    b"WordSpec",
    b"FreeSpec",
    b"PropSpec",
    b"FeatureSpec",
    b"ScalaCheckSuite",
];
