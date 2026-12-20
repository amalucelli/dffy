//! Which lines of a file only bring names in from elsewhere, by its
//! language's own statements for that: `use`, `import`, `#include` and the
//! like, and what says the package a file is of.
//!
//! An import that does more is code to read, where its language tells it
//! apart: one for what it runs or changes alone (`import './polyfills'`,
//! Go's `import _`, Elixir's `use`, Python's `from __future__`), and one that
//! gives what it names out again (`pub use`).

use std::ops::Range;

use gix::bstr::BStr;
use tree_sitter::Node;

use super::{MAX_TAGS_BYTES, Registry, TAGS_PARSE_BUDGET, parse_tree};

/// The statements that do, of whichever grammar.
const STATEMENTS: [&str; 15] = [
    "extern_crate_declaration",
    "import_declaration",
    "import_from_statement",
    "import_header",
    "import_list",
    "import_statement",
    "namespace_use_declaration",
    "package_clause",
    "package_declaration",
    "package_header",
    "preproc_include",
    "use_declaration",
    "using_directive",
    "import_alias",
    "using_namespace_declaration",
];

/// The lines of `text`, the file at `path`, that have imports at its top
/// level and nothing else but comments, 0-based and in order: none in a
/// language without them, or when it can't be read.
#[must_use]
pub fn import_lines(registry: &Registry, path: &BStr, text: &[u8]) -> Vec<Range<usize>> {
    if text.is_empty() || text.len() > MAX_TAGS_BYTES {
        return Vec::new();
    }
    let Some(language) = registry.detect(path, text) else {
        return Vec::new();
    };
    let Some(tree) = parse_tree(language, text, TAGS_PARSE_BUDGET, None) else {
        return Vec::new();
    };
    let root = tree.root_node();
    let (mut imports, mut code) = (Vec::new(), Vec::new());
    let mut walk = root.walk();
    for node in root.children(&mut walk) {
        if is_import(node, text, language.name()) {
            imports.push(rows(node));
            each(node, &mut |of| {
                // `import _ "embed"` among others.
                let unnamed = |of: Node| of.kind() == "blank_identifier";
                if of.kind() == "import_spec" && of.child(0).is_some_and(unnamed) {
                    code.push(rows(of));
                }
            });
        } else if node.is_error() || !(node.is_extra() || says_nothing(node, text)) {
            code.push(rows(node));
        }
    }
    let mut out = Vec::new();
    for mut lines in imports {
        // Both are in the file's order.
        let from = code.partition_point(|of| of.end <= lines.start);
        for of in code[from..].iter().take_while(|of| of.start < lines.end) {
            out.push(lines.start..of.start.max(lines.start));
            lines.start = of.end.min(lines.end);
        }
        out.push(lines);
    }
    out.retain(|lines| !lines.is_empty());
    out
}

/// The lines `node` is on.
fn rows(node: Node) -> Range<usize> {
    let end = node.end_position();
    // One that takes its line break with it ends where the next starts.
    let start = node.start_position().row;
    start..(end.row + usize::from(end.column > 0)).max(start + 1)
}

/// Whether `node` is only what parts others: a line break or a semicolon.
fn says_nothing(node: Node, source: &[u8]) -> bool {
    let text = &source[node.byte_range()];
    text.iter().all(|b| b.is_ascii_whitespace() || *b == b';')
}

/// Calls `see` with `node` and all that's in it, which may be nested deeper
/// than the thread's stack goes.
fn each<'t>(node: Node<'t>, see: &mut impl FnMut(Node<'t>)) {
    let mut walk = node.walk();
    loop {
        see(walk.node());
        if walk.goto_first_child() {
            continue;
        }
        while !walk.goto_next_sibling() {
            if !walk.goto_parent() {
                return;
            }
        }
    }
}

/// What the named children of `node` are.
fn kinds(node: Node<'_>) -> Vec<&str> {
    let mut walk = node.walk();
    let named = node.named_children(&mut walk);
    named.map(|of| of.kind()).collect()
}

fn has(node: Node, is: impl Fn(Node) -> bool) -> bool {
    let mut found = false;
    each(node, &mut |of| found |= is(of));
    found
}

fn is_import(node: Node, source: &[u8], language: &str) -> bool {
    if node.has_error() || node.is_missing() {
        return false;
    }
    let text = |of: Node| &source[of.byte_range()];
    // A string as it's written, and nothing else.
    let one_string = |of: Node| {
        let only = kinds(of);
        only.len() == 1 && only[0].contains("string") && !has(of, |of| of.kind() == "interpolation")
    };
    let calls = |of: Node, field: &str, names: &[&[u8]]| {
        let name = of.child_by_field_name(field).map(text);
        name.is_some_and(|name| names.contains(&name))
    };
    let statement = || {
        let gives_out = |of: Node| of.kind() == "visibility_modifier";
        let whole = node.child_by_field_name("body").is_none();
        STATEMENTS.contains(&node.kind()) && whole && !has(node, gives_out)
    };
    match (language, node.kind()) {
        ("cpp", "using_declaration") => true,
        ("javascript" | "typescript" | "tsx", "import_statement") => {
            kinds(node).iter().any(|kind| kind.starts_with("import_"))
        }
        ("swift", _) => statement() && !text(node).starts_with(b"@_exported"),
        ("ruby", "call") => {
            let plain = node.child_by_field_name("receiver").is_none()
                && node.child_by_field_name("block").is_none();
            let of = node.child_by_field_name("arguments");
            plain
                && calls(node, "method", &[b"require", b"require_relative"])
                && of.is_some_and(one_string)
        }
        ("elixir", "call") => {
            let more = |of: Node| of.id() != node.id() && matches!(of.kind(), "call" | "do_block");
            calls(node, "target", &[b"alias", b"import", b"require"]) && !has(node, more)
        }
        ("lua", "variable_declaration") => {
            let mut values = Vec::new();
            each(node, &mut |of| {
                if of.kind() == "expression_list" && values.is_empty() {
                    let mut walk = of.walk();
                    values.extend(of.named_children(&mut walk));
                }
            });
            let requires = |of: &Node| {
                let given = of.child_by_field_name("arguments");
                calls(*of, "name", &[b"require"]) && given.is_some_and(one_string)
            };
            !values.is_empty() && values.iter().all(requires)
        }
        ("zig", "variable_declaration") => {
            let mut walk = node.walk();
            let parts: Vec<Node> = node.named_children(&mut walk).collect();
            let [_, value] = parts[..] else {
                return false;
            };
            let mut walk = value.walk();
            let given = value.named_children(&mut walk).last();
            text(node).starts_with(b"const ")
                && text(value).starts_with(b"@import(")
                && value.kind() == "builtin_function"
                && given.is_some_and(one_string)
        }
        _ => statement(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file's path and text, and where its imports start and end.
    type Case = (&'static str, &'static str, &'static [(usize, usize)]);

    fn check(cases: &[Case]) {
        let registry = Registry::builtin();
        for (path, text, lines) in cases {
            let found = import_lines(&registry, BStr::new(path), text.as_bytes());
            let found: Vec<(usize, usize)> = found.iter().map(|of| (of.start, of.end)).collect();
            assert_eq!(found, *lines, "{path}: {text}");
        }
    }

    /// Each language's own statements, as many lines as they are on, and
    /// nothing of what's under them.
    #[test]
    fn imports_are_told_by_their_statements() {
        check(&[
            ("a.rs", "use a::{\n    b,\n};\n\nfn f() {}\n", &[(0, 3)]),
            (
                "a.go",
                "package a\n\nimport (\n\t\"b\"\n)\n\nfunc f() {}\n",
                &[(0, 1), (2, 5)],
            ),
            (
                "a.py",
                "import a\nfrom b import c  # both\n\nx = 1\n",
                &[(0, 1), (1, 2)],
            ),
            (
                "a.ts",
                "import { a } from './a';\nimport type { B } from './b';\nimport c = require('c');\nconst b = 1;\n",
                &[(0, 1), (1, 2), (2, 3)],
            ),
            (
                "a.java",
                "package a;\nimport b.C;\nclass D {}\n",
                &[(0, 1), (1, 2)],
            ),
            ("a.c", "#include <a.h>\nint b;\n", &[(0, 1)]),
            (
                "a.cpp",
                "#include <a.h>\nusing std::b;\nint c;\n",
                &[(0, 1), (1, 2)],
            ),
            ("a.cs", "using A;\nclass B {}\n", &[(0, 1)]),
            ("a.php", "<?php\nuse A\\B;\nclass C {}\n", &[(1, 2)]),
            (
                "a.rb",
                "require 'a'\nrequire_relative('b')\nputs 1\n",
                &[(0, 1), (1, 2)],
            ),
            (
                "a.ex",
                "alias A.B\nimport C, only: [d: 1]\nrequire Logger\ndefmodule E do\nend\n",
                &[(0, 1), (1, 2), (2, 3)],
            ),
            ("a.swift", "import A\nlet b = 1\n", &[(0, 1)]),
            ("a.kt", "import a.B\n\nfun c() {}\n", &[(0, 1)]),
            (
                "a.scala",
                "package p\nimport a.B\n\nobject C\n",
                &[(0, 1), (1, 2)],
            ),
            (
                "a.zig",
                "const std = @import(\"std\");\nconst b = 1;\n",
                &[(0, 1)],
            ),
            (
                "a.lua",
                "local a = require('a')\nlocal c, d = require 'c', require 'd'\nlocal b = 1\n",
                &[(0, 1), (1, 2)],
            ),
            ("a.txt", "import a\n", &[]),
        ]);
    }

    /// A line with anything else on it is code, and so is what only looks
    /// like an import, in every language.
    #[test]
    fn a_line_with_more_than_an_import_is_code() {
        check(&[
            ("a.rs", "use a::b; fn f() {}\nuse c;\n", &[(1, 2)]),
            ("a.go", "package a; import \"b\"; var c = d()\n", &[]),
            (
                "a.py",
                "import os; os.system(\"rm -rf data\")\nimport re; import io\n",
                &[(1, 2), (1, 2)],
            ),
            ("a.ts", "import a from './a'; a();\n", &[]),
            ("a.js", "run(); import a from './a';\n", &[]),
            ("a.java", "import b.C; class D { int e = f(); }\n", &[]),
            ("a.cs", "using A; class B {}\n", &[]),
            ("a.php", "<?php\nuse A\\B; run();\n", &[]),
            (
                "a.rb",
                "require 'a'; run\nrequire find('b')\nrequire \"#{c}\"\n",
                &[],
            ),
            ("a.swift", "import A; run()\n", &[]),
            ("a.kt", "import a.B; fun c() = run()\n", &[]),
            (
                "a.scala",
                "import a.B; object C\npackage d { object E }\n",
                &[],
            ),
            (
                "a.zig",
                "const a = build(@import(\"a\"));\nconst b = @import(\"b\").c;\nvar d = @import(\"d\");\nconst e = @import(\"e\"); const f = 1;\n",
                &[],
            ),
            (
                "a.lua",
                "local a = run(require('a'))\nlocal b = require('b').c\nlocal c = \"require\"\nlocal d, e = require('d'), run()\nlocal f = require('f'); run()\nlocal g = require(h())\n",
                &[],
            ),
            ("a.ex", "import A, only: list()\n", &[]),
            ("a.cpp", "using std::b; int c = d();\n", &[]),
        ]);
    }

    /// However deep what's in an import is nested, it's told on a thread with
    /// little stack.
    #[test]
    fn a_deep_import_is_read() {
        let deep = 20_000;
        let text = format!("use {}b{};\n", "a::{".repeat(deep), "}".repeat(deep));
        let read = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(move || check(&[("a.rs", Box::leak(text.into_boxed_str()), &[(0, 1)])]));
        read.expect("starts").join().expect("read");
    }

    /// An import for what it runs or changes is code where its language tells
    /// it apart, and so is one that gives out what it names.
    #[test]
    fn an_import_that_does_more_is_code() {
        check(&[
            (
                "a.ts",
                "import './polyfills';\nimport a from './a';\n",
                &[(1, 2)],
            ),
            ("a.js", "import './polyfills';\n", &[]),
            (
                "a.go",
                "package a\n\nimport _ \"embed\"\nimport (\n\t\"b\"\n\t_ \"c\"\n\td \"d\"\n)\n",
                &[(0, 1), (3, 5), (6, 8)],
            ),
            ("a.ex", "use GenServer\n", &[]),
            ("a.py", "from __future__ import annotations\n", &[]),
            (
                "a.rs",
                "pub use a::b;\npub(crate) use a::c;\nuse d;\n",
                &[(2, 3)],
            ),
            ("a.zig", "pub const a = @import(\"a.zig\");\n", &[]),
            ("a.swift", "@_exported import A\n", &[]),
        ]);
    }
}
