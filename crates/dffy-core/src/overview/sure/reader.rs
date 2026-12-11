//! Reading one side of a file for what's plain from its syntax: the walk
//! of its tree, and what each language writes each [`Kind`] as.

use std::ops::Range;

use gix::bstr::{BStr, ByteSlice};
use tree_sitter::{Node, Tree};

use super::{Kind, Sign, hash, powers};
use crate::diff::Text;
use crate::view::Side;

/// How many lines of comments that read as code are code left out.
const LEAST_COMMENTED: usize = 3;

/// One side of a file.
#[expect(
    clippy::struct_excessive_bools,
    reason = "what the file's path says of it, each its own field"
)]
pub(super) struct Reader<'a> {
    pub(super) side: Side,
    pub(super) path: &'a BStr,
    pub(super) language: &'a str,
    pub(super) text: &'a Text,
    /// The lines the change adds to it, or removes from it, ascending.
    pub(super) changed: Vec<usize>,
    /// All of it is tests.
    pub(super) tests: bool,
    /// It doesn't run where the rest does.
    pub(super) aside: bool,
    /// It's for who reads or tests the rest.
    pub(super) apart: bool,
    /// It changes a database, and not back.
    pub(super) migrates: bool,
    /// It may be a program's own, which prints as it should.
    pub(super) program: bool,
    pub(super) signs: Vec<Sign>,
    /// The bytes of the last test, or module of tests, come to.
    test: Range<usize>,
}

/// The node itself and those above it that are attributes of it.
pub(super) type Above<'t> = [Node<'t>];

/// Goes over the nodes of `tree` in order, into those that `visit` says,
/// giving it each with the attributes directly above it.
pub(super) fn walk<'t>(tree: &'t Tree, mut visit: impl FnMut(Node<'t>, &Above<'t>) -> bool) {
    let mut cursor = tree.walk();
    let mut above: Vec<Vec<Node>> = vec![Vec::new()];
    loop {
        let node = cursor.node();
        let here = above.len() - 1;
        // Finding the parent of one that the grammar only misses there takes
        // stack for every node around it.
        let there = !node.byte_range().is_empty();
        let enter = there && visit(node, &above[here]);
        match node.kind() {
            "attribute_item" | "decorator" => above[here].push(node),
            kind if kind.contains("comment") => {}
            _ => above[here].clear(),
        }
        if enter && cursor.goto_first_child() {
            above.push(Vec::new());
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            above.pop();
        }
    }
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        side: Side,
        (path, language): (&'a BStr, &'a str),
        text: &'a Text,
        changed: Vec<usize>,
    ) -> Self {
        Self {
            side,
            path,
            language,
            text,
            changed,
            tests: false,
            aside: false,
            apart: false,
            migrates: false,
            program: false,
            signs: Vec::new(),
            test: 0..0,
        }
    }

    pub(super) fn slice(&self, node: Node) -> &'a [u8] {
        &self.text.bytes()[node.byte_range()]
    }

    /// Whether the lines that the change has may have something worth
    /// parsing the file for: what every sign of any is written with.
    pub(super) fn may_say(&self) -> bool {
        const ANY: &[&str] = &[
            "FIXME",
            "NOLINT",
            "NOSONAR",
            "TODO",
            "XXX",
            "allow",
            "disable",
            "expect",
            "ignore",
            "inspection",
            "mypy",
            "no cover",
            "nocov",
            "nolint",
            "noqa",
            "nosec",
            "nowarn",
            "off",
            "skip",
            "uppress",
        ];
        let own: &[&str] = match self.language {
            "rust" => &["unwrap", "panic", "todo", "unimplemented", "dbg"],
            "javascript" => &["catch", "debugger", "console."],
            "typescript" | "tsx" => &["catch", "debugger", "console.", "as any", "!", "@ts-"],
            "python" => &["except", "breakpoint", "set_trace"],
            "go" => &["_ ", "panic", "Dump", "Println"],
            "java" | "cpp" => &["catch", "#pragma"],
            "csharp" => &["catch", "Break", "#pragma"],
            "kotlin" => &["catch", "!!"],
            "scala" => &["catch", "???"],
            "swift" => &["catch", "try!", "fatalError", "dump", "debugPrint"],
            "zig" => &["catch", "@panic", "debug.print"],
            "ruby" => &["rescue", "binding.", "byebug"],
            "php" => &["catch", "@", "var_dump", "dd"],
            "elixir" => &["inspect", "pry", "dbg"],
            "c" => &["BUG", "#pragma"],
            "lua" => &["luacheck"],
            "sql" if self.migrates => return !self.changed.is_empty(),
            _ => &[],
        };
        let powers = if self.apart || self.aside {
            &[]
        } else {
            powers::words(self.language)
        };
        let hash = !matches!(self.language, "c" | "cpp" | "csharp" | "rust");
        // How many comments there are one after another.
        let (mut run, mut last) = (0, None);
        self.changed.iter().any(|&at| {
            let line = self.text.line(at);
            let opens = line.trim_ascii_start();
            let comment = opens.starts_with(b"//")
                || opens.starts_with(b"--")
                || (hash && opens.starts_with(b"#"));
            let follows = last.is_some_and(|last| last + 1 == at);
            run = match (comment, follows) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => run + 1,
            };
            last = Some(at);
            run >= LEAST_COMMENTED
                || (ANY.iter().chain(own).chain(powers)).any(|word| line.contains_str(word))
        })
    }

    /// Whether the change has any of `lines`.
    pub(super) fn changes(&self, lines: Range<usize>) -> bool {
        let next = self.changed.partition_point(|&line| line < lines.start);
        self.changed.get(next).is_some_and(|&line| line < lines.end)
    }

    /// Whether the change has any line of `node`.
    pub(super) fn touches(&self, node: Node) -> bool {
        self.changes(node.start_position().row..node.end_position().row + 1)
    }

    /// Reads `tree`, the side's.
    pub(super) fn read(&mut self, tree: &Tree) {
        let rust = self.language == "rust";
        let mut commented = Commented::default();
        walk(tree, |node, above| {
            if node.is_error() {
                return true;
            }
            let inside = self.test.contains(&node.start_byte());
            if rust && !inside && above.iter().any(|of| is_test_attribute(self.slice(*of))) {
                self.test = node.byte_range();
            }
            let touched = self.touches(node);
            if touched {
                self.visit(node);
                if is_comment(node) {
                    self.comment(node);
                    self.commented(&mut commented, node);
                }
            }
            touched && node.kind() != "macro_definition" && !is_comment(node)
        });
        self.end_commented(&mut commented);
    }

    pub(super) fn in_tests(&self, node: Node) -> bool {
        self.tests || self.test.contains(&node.start_byte())
    }

    /// Adds that `kind` is on the lines of `node`, when the change has the
    /// first of them.
    fn add(&mut self, kind: Kind, node: Node) {
        let line = node.start_position().row;
        let lines = match kind {
            // Some end past the line break.
            Kind::Silenced if node.end_position().column == 0 => line..node.end_position().row,
            Kind::Silenced => line..node.end_position().row + 1,
            _ => line..line + 1,
        };
        if node.has_error() || !self.changes(lines.clone()) {
            return;
        }
        let tests = self.in_tests(node);
        let kind = match kind {
            Kind::Silenced if tests => Kind::SilencedInTests,
            Kind::Crash | Kind::ErrorDropped | Kind::DebugPrint if tests || self.aside => return,
            kind => kind,
        };
        let key = match kind {
            Kind::Silenced | Kind::SilencedInTests => silenced_key(self.slice(node)),
            _ => hash(self.text.line(line)),
        };
        self.put(kind, lines, key);
    }

    pub(super) fn put(&mut self, kind: Kind, lines: Range<usize>, key: u64) {
        // Each of several names on a line counts.
        let named = powers::is_named(kind);
        let same =
            |sign: &Sign| sign.kind == kind && sign.lines == lines && (!named || sign.key == key);
        let again = self.signs.last().is_some_and(same);
        // `a.unwrap() + b.unwrap()` is one place to look at.
        if again && !matches!(kind, Kind::Silenced | Kind::SilencedInTests) {
            return;
        }
        self.signs.push(Sign {
            kind,
            side: self.side,
            text: lines_text(self.text, lines.clone()),
            lines,
            key,
            hunk: 0,
            about: None,
        });
    }

    /// Says `about` of what was added last.
    pub(super) fn about(&mut self, about: Box<str>) {
        if let Some(sign) = self.signs.last_mut() {
            sign.about = Some(about);
        }
    }

    /// Reads `node`, a line of which the change has.
    fn visit(&mut self, node: Node) {
        if !node.is_named() {
            return;
        }
        self.power(node);
        match self.language {
            "rust" => self.rust(node),
            "javascript" | "typescript" | "tsx" => self.javascript(node),
            "python" => self.python(node),
            "go" => self.go(node),
            "sql" if self.migrates => self.sql(node),
            _ => self.other(node),
        }
    }

    fn rust(&mut self, node: Node) {
        match node.kind() {
            "attribute_item" | "inner_attribute_item" if silences(self.slice(node)) => {
                self.add(Kind::Silenced, node);
            }
            "macro_invocation" => {
                let name = node.child_by_field_name("macro").map(|n| self.slice(n));
                if let Some(kind) = name.and_then(rust_macro) {
                    self.add(kind, node);
                }
            }
            "call_expression" => {
                let Some(called) = node.child_by_field_name("function") else {
                    return;
                };
                let of = called.child_by_field_name("value");
                let (Some(name), Some(of)) = (called.child_by_field_name("field"), of) else {
                    return;
                };
                let plain = self.slice(name) == b"unwrap" && !is_poisoned(self.slice(of));
                let checked = |up: Node| matches!(up.kind(), "const_item" | "static_item");
                if plain && !ancestors(node).any(checked) {
                    self.add(Kind::Crash, name);
                }
            }
            // What's in a macro is read as words alone.
            "identifier" if node.parent().is_some_and(|up| up.kind() == "token_tree") => {
                let word = self.slice(node);
                if !matches!(
                    word,
                    b"unwrap" | b"panic" | b"todo" | b"unimplemented" | b"dbg"
                ) {
                    return;
                }
                let is = |node: Option<Node>, text: &[u8]| {
                    node.is_some_and(|node| self.slice(node) == text)
                };
                let kind = if word == b"unwrap" {
                    let called = is(node.next_sibling(), b"()") && is(node.prev_sibling(), b".");
                    let start = node.parent().map_or(0, |up| up.start_byte());
                    let before = &self.text.bytes()[start..node.start_byte()];
                    let before = before.strip_suffix(b".").unwrap_or(before);
                    (called && !is_poisoned(before)).then_some(Kind::Crash)
                } else {
                    rust_macro(word).filter(|_| is(node.next_sibling(), b"!"))
                };
                if let Some(kind) = kind {
                    self.add(kind, node);
                }
            }
            _ => {}
        }
    }

    fn javascript(&mut self, node: Node) {
        match node.kind() {
            "catch_clause" if is_empty_block(self.slice(node)) => {
                self.add(Kind::ErrorDropped, node);
            }
            "as_expression" if self.slice(node).ends_with(b" as any") => {
                self.add(Kind::Silenced, node);
            }
            "non_null_expression" => self.add(Kind::Crash, node),
            "debugger_statement" => self.add(Kind::DebugPrint, node),
            "call_expression" => {
                let called = self.callee(node);
                if matches!(called, b"console.log" | b"console.debug" | b"console.dir")
                    && !self.program
                {
                    self.add(Kind::DebugPrint, node);
                }
                if self.tests {
                    let is = |opens: &[u8], ends: &[u8]| {
                        let of = called.strip_prefix(opens);
                        let of = of.or_else(|| called.strip_suffix(ends));
                        matches!(of, Some(b"describe" | b"suite" | b"test.describe"))
                    };
                    if is(b"f", b".only") {
                        self.add(Kind::TestFocused, node);
                    } else if is(b"x", b".skip") {
                        self.add(Kind::TestSkipped, node);
                    }
                }
                let nothing = |name: Option<Node>| {
                    let name = name.map(|name| self.slice(name).trim_ascii());
                    matches!(name, Some(b"(() => {})" | b"(_ => {})" | b"((_) => {})"))
                };
                // A promise that has a name may be waited for elsewhere, with
                // its error.
                let of = node.child_by_field_name("function").filter(|of| {
                    let object = of.child_by_field_name("object");
                    object.is_some_and(|object| object.kind() == "call_expression")
                });
                let of = of.and_then(|of| of.child_by_field_name("property"));
                if let Some(of) = of.filter(|of| self.slice(*of) == b"catch")
                    && nothing(node.child_by_field_name("arguments"))
                {
                    self.add(Kind::ErrorDropped, of);
                }
            }
            _ => {}
        }
    }

    fn python(&mut self, node: Node) {
        match node.kind() {
            "except_clause" => {
                let mut walk = node.walk();
                let parts: Vec<Node> = node.named_children(&mut walk).collect();
                let Some((body, caught)) = parts.split_last() else {
                    return;
                };
                let caught = caught.first().map_or(&b""[..], |of| self.slice(*of));
                let name = caught.split(|&b| b == b' ').next().unwrap_or_default();
                let any = matches!(name, b"" | b"Exception" | b"BaseException");
                if any && matches!(self.slice(*body).trim_ascii(), b"pass" | b"...") {
                    self.add(Kind::ErrorDropped, node);
                }
            }
            "call" if matches!(self.callee(node), b"breakpoint" | b"pdb.set_trace") => {
                self.add(Kind::DebugPrint, node);
            }
            "call" if self.callee(node).ends_with(b"suppress") => {
                let arguments = node.child_by_field_name("arguments");
                let caught = arguments.map(|of| self.slice(of));
                if matches!(caught, Some(b"(Exception)" | b"(BaseException)")) {
                    self.add(Kind::ErrorDropped, node);
                }
            }
            _ => {}
        }
    }

    fn go(&mut self, node: Node) {
        match node.kind() {
            "assignment_statement" | "short_var_declaration" => {
                let left = node.child_by_field_name("left").map(|n| self.slice(n));
                let right = node.child_by_field_name("right");
                let call = right.and_then(|right| right.named_child(0));
                let call = call.filter(|call| call.kind() == "call_expression");
                let (Some(left), Some(call)) = (left, call) else {
                    return;
                };
                let called = self.callee(call);
                let alone = left == b"_" && !is_written(called) && !self.gives_no_error(call);
                if alone || (left.ends_with(b", _") && gives_error(called)) {
                    self.add(Kind::ErrorDropped, node);
                }
            }
            "call_expression" => match self.callee(node) {
                b"panic" => {
                    // One that's meant to, or goes on with one there was.
                    let must = |up: Node| {
                        let name = up.child_by_field_name("name").map(|n| self.slice(n));
                        let function = matches!(
                            up.kind(),
                            "function_declaration" | "method_declaration" | "func_literal"
                        );
                        let named = name.is_some_and(|name| {
                            name.starts_with(b"Must") || matches!(name, b"init" | b"main")
                        });
                        function && (named || self.slice(up).contains_str("recover()"))
                    };
                    // The server's own way to drop a request.
                    let drops = self.slice(node).contains_str("ErrAbortHandler");
                    if !drops && !ancestors(node).any(must) {
                        self.add(Kind::Crash, node);
                    }
                }
                b"spew.Dump" => self.add(Kind::DebugPrint, node),
                b"fmt.Println" if !self.program => self.add(Kind::DebugPrint, node),
                _ => {}
            },
            _ => {}
        }
    }

    /// Whether what Go's `call` gives is seen to be no error, or may be a
    /// value of a type that it makes.
    fn gives_no_error(&self, call: Node) -> bool {
        // Those of its library none of whose functions gives an error alone.
        const PACKAGES: [&[u8]; 13] = [
            b"atomic", b"bits", b"bytes", b"errors", b"maps", b"math", b"reflect", b"slices",
            b"sort", b"strings", b"time", b"unicode", b"unsafe",
        ];
        const OWN: &str = "any append bool byte cap complex complex128 complex64 copy error \
            float32 float64 imag int int16 int32 int64 int8 len make max min new real recover \
            rune string uint uint16 uint32 uint64 uint8 uintptr";
        let Some(called) = call.child_by_field_name("function") else {
            return true;
        };
        let name = self.slice(called);
        match called.kind() {
            "identifier" => {
                let text = self.text.bytes();
                let says = |word: &str| text.contains_str([word.as_bytes(), name].concat());
                let one = call
                    .child_by_field_name("arguments")
                    .is_some_and(|of| of.named_child_count() == 1);
                let exported = name.first().is_some_and(u8::is_ascii_uppercase);
                OWN.split(' ').any(|own| own.as_bytes() == name)
                    || says("type ")
                    || (one && exported && !says("func "))
            }
            "selector_expression" => {
                let of = name.split(|&b| b == b'.').next().unwrap_or_default();
                PACKAGES.contains(&of)
                    || matches!(
                        name,
                        b"http.HandlerFunc" | b"json.RawMessage" | b"os.FileMode"
                    )
            }
            _ => true,
        }
    }

    /// What a migration does to a database.
    fn sql(&mut self, node: Node) {
        let mut walk = node.walk();
        let mut has = |kind: &str| node.children(&mut walk).any(|of| of.kind() == kind);
        let kind = match node.kind() {
            "create_table" => Kind::TableAdded,
            "alter_table" if has("drop_column") => Kind::Dropped,
            "alter_table" => Kind::TableChanged,
            "drop_table" => Kind::Dropped,
            "delete" => Kind::RowsDeleted,
            "statement" if has("keyword_truncate") => Kind::RowsDeleted,
            _ => return,
        };
        // What undoes the migration is past this.
        let before = &self.text.bytes()[..node.start_byte()];
        let undoes = ["+goose Down", "migrate:down", "-- Down"];
        if !undoes.iter().any(|of| before.contains_str(of)) {
            self.add(kind, node);
        }
    }

    /// What the other languages write, each in a way or two.
    fn other(&mut self, node: Node) {
        let text = self.slice(node);
        let kind = match (self.language, node.kind()) {
            (
                "java" | "csharp" | "php" | "scala" | "cpp" | "kotlin" | "swift",
                "catch_clause" | "catch_block",
            ) => is_empty_block(text).then_some(Kind::ErrorDropped),
            (
                "java" | "kotlin" | "scala",
                "annotation" | "marker_annotation" | "file_annotation",
            ) => {
                let text = text.trim_start_with(|c| c == '@');
                let text = text.strip_prefix(b"file:").unwrap_or(text);
                let name = text.iter().take_while(|b| b.is_ascii_alphanumeric());
                matches!(
                    &text[..name.count()],
                    b"SuppressWarnings" | b"Suppress" | b"SuppressLint" | b"nowarn"
                )
                .then_some(Kind::Silenced)
            }
            ("csharp", "attribute") => text
                .starts_with(b"SuppressMessage")
                .then_some(Kind::Silenced),
            ("csharp", "preproc_pragma") => text
                .contains_str("warning disable")
                .then_some(Kind::Silenced),
            ("c" | "cpp", "preproc_call") => {
                let silences =
                    text.contains_str("diagnostic ignored") || text.contains_str("warning(disable");
                (text.starts_with(b"#pragma") && silences).then_some(Kind::Silenced)
            }
            ("kotlin", "postfix_expression") => text.ends_with(b"!!").then_some(Kind::Crash),
            ("swift", "try_expression") => text.starts_with(b"try!").then_some(Kind::Crash),
            ("scala", "operator_identifier") => (text == b"???").then_some(Kind::Crash),
            ("zig", "catch_expression") if text.ends_with(b"catch unreachable") => {
                Some(Kind::Crash)
            }
            ("zig", "catch_expression") => {
                text.ends_with(b"catch {}").then_some(Kind::ErrorDropped)
            }
            ("ruby", "rescue_modifier") => {
                text.ends_with(b" rescue nil").then_some(Kind::ErrorDropped)
            }
            ("ruby", "rescue") => {
                let empty = node.child_by_field_name("body").is_none();
                let narrow = node.child_by_field_name("exceptions").is_some();
                (empty && !narrow).then_some(Kind::ErrorDropped)
            }
            ("php", "error_suppression_expression") => Some(Kind::ErrorDropped),
            (
                _,
                "call_expression"
                | "call"
                | "function_call_expression"
                | "invocation_expression"
                | "builtin_function"
                | "identifier",
            ) => self.called(node),
            _ => None,
        };
        if let Some(kind) = kind {
            self.add(kind, node);
        }
    }

    /// What calling what `node` calls is, where calling it says it.
    fn called(&self, node: Node) -> Option<Kind> {
        // Ruby's that are called with nothing.
        if node.kind() == "identifier" {
            let alone = node.parent().is_some_and(|up| {
                matches!(
                    up.kind(),
                    "body_statement" | "program" | "then" | "block_body"
                )
            });
            let pry = self.language == "ruby" && matches!(self.slice(node), b"byebug");
            return (pry && alone).then_some(Kind::DebugPrint);
        }
        let (crashes, prints): (&[&str], &[&str]) = match self.language {
            "c" => (&["BUG", "BUG_ON"], &[]),
            "swift" => (&["fatalError"], &["dump", "debugPrint"]),
            "kotlin" => (&["TODO"], &[]),
            "zig" => (&["@panic"], &["std.debug.print"]),
            "ruby" => (&[], &["binding.pry", "binding.irb"]),
            "php" => (&[], &["var_dump", "dd"]),
            "elixir" => (&[], &["IO.inspect", "IEx.pry", "dbg"]),
            "csharp" => (&[], &["Debugger.Break"]),
            _ => return None,
        };
        let called = self.callee(node);
        let is = |names: &[&str]| names.iter().any(|name| name.as_bytes() == called);
        if is(crashes) {
            Some(Kind::Crash)
        } else {
            is(prints).then_some(Kind::DebugPrint)
        }
    }

    /// What `node`, a call, calls, as it's written.
    pub(super) fn callee(&self, node: Node) -> &'a [u8] {
        let text = self.slice(node);
        let ends = |b: &u8| matches!(b, b'(' | b'{' | b'"' | b'\'') || b.is_ascii_whitespace();
        &text[..text.iter().position(ends).unwrap_or(text.len())]
    }

    /// Reads the comment `node`.
    fn comment(&mut self, node: Node) {
        let first = node.start_position().row;
        let mut codes = false;
        for (i, line) in self.slice(node).lines().enumerate() {
            let line_at = first + i;
            // Between lines of code for people to copy.
            if uncommented(line).starts_with(b"```") {
                codes = !codes;
            }
            if codes || !self.changes(line_at..line_at + 1) {
                continue;
            }
            let tests = self.in_tests(node);
            for of in [Some(uncommented(line)), later_directive(line)] {
                let Some(of) = of else { continue };
                if is_todo(of) {
                    let key = hash(line);
                    self.put(Kind::Todo, line_at..line_at + 1, key);
                } else if is_directive(of) {
                    let kind = if tests {
                        Kind::SilencedInTests
                    } else {
                        Kind::Silenced
                    };
                    self.put(kind, line_at..line_at + 1, hash(of));
                }
            }
        }
    }

    /// Takes the comment `node` into the run of `commented`.
    fn commented(&mut self, commented: &mut Commented, node: Node) {
        let line = node.start_position().row;
        let text = self.slice(node).trim_ascii_end();
        let alone = self.text.line(line).trim_ascii() == text;
        let documents = [&b"///"[..], b"//!", b"/*", b"#!", b"---", b"=begin"];
        if !alone
            || documents.iter().any(|opens| text.starts_with(opens))
            || !self.changes(line..line + 1)
        {
            return;
        }
        if commented.lines.end != line {
            self.end_commented(commented);
            commented.lines = line..line;
        }
        commented.lines.end = line + 1;
        let start = text.iter().position(|b| !b"/#-;".contains(b));
        commented
            .text
            .extend_from_slice(&text[start.unwrap_or(text.len())..]);
        commented.text.push(b'\n');
    }

    fn end_commented(&mut self, commented: &mut Commented) {
        let Commented { lines, text } = std::mem::take(commented);
        if lines.len() >= LEAST_COMMENTED && is_code(self.language, &text) {
            self.put(Kind::CommentedOut, lines, hash(&text));
        }
    }
}

/// Comments on lines one after another.
#[derive(Default)]
struct Commented {
    lines: Range<usize>,
    /// What they say.
    text: Vec<u8>,
}

/// Whether `text`, what comments say, is code of `language`: most of its
/// lines are written as code is, and none ends as a sentence does.
fn is_code(language: &str, text: &[u8]) -> bool {
    let lines = || {
        text.lines()
            .map(<[u8]>::trim_ascii)
            .filter(|l| !l.is_empty())
    };
    let ends = |line: &&[u8]| match language {
        // Nothing ends a statement: it calls or assigns something.
        "bash" | "elixir" | "go" | "kotlin" | "lua" | "python" | "ruby" | "scala" | "swift" => {
            let is_name = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.');
            let named = line.iter().take_while(|b| is_name(b)).count();
            let rest = line[named..].trim_ascii_start();
            let sets = [&b"="[..], b":="].iter().any(|of| rest.starts_with(of));
            let calls = line[named..].starts_with(b"(") && line.ends_with(b")");
            named > 0 && (sets || calls)
        }
        _ => line.last().is_some_and(|end| b";{}".contains(end)),
    };
    let coded = lines().filter(ends).count();
    coded >= 2 && coded * 2 >= lines().count() && !lines().any(|line| line.ends_with(b"."))
}

/// The nodes `node` is in, the innermost first.
pub(super) fn ancestors(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.parent(), Node::parent)
}

pub(super) fn is_comment(node: Node) -> bool {
    node.kind().contains("comment")
}

/// Line `line` of `text`, as it's told of.
pub(in crate::overview) fn line_text(text: &Text, line: usize) -> Box<str> {
    lines_text(text, line..line + 1)
}

/// `lines` of `text`, as they're told of.
pub(super) fn lines_text(text: &Text, lines: Range<usize>) -> Box<str> {
    const LONGEST: usize = 200;
    let mut out = String::new();
    // A node may end past the last line break.
    for line in lines.start..lines.end.min(text.len()) {
        let line = text.line(line).to_str_lossy();
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&powers::masked(line.trim()));
        if let Some((at, _)) = out.char_indices().nth(LONGEST) {
            out.truncate(at);
            out.push('…');
            break;
        }
    }
    out.into()
}

/// Whether `text` ends with a block that has nothing in it, not even a
/// comment.
fn is_empty_block(text: &[u8]) -> bool {
    let inside = text.strip_suffix(b"}").map(<[u8]>::trim_ascii_end);
    inside.is_some_and(|text| text.ends_with(b"{"))
}

/// Whether the Rust attribute `text` makes what it's on a test, or code
/// for tests alone.
pub(super) fn is_test_attribute(text: &[u8]) -> bool {
    let text: Vec<u8> = (text.iter().copied())
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let Some(text) = text.strip_prefix(b"#[") else {
        return false;
    };
    let end = text.find_byteset(b"(=]").unwrap_or(text.len());
    let (path, rest) = text.split_at(end);
    match path {
        b"cfg" => rest.starts_with(b"(test)") || rest.starts_with(b"(all(test,"),
        // Past what it's one under.
        b"cfg_attr" => (rest.split(|&b| b == b',').skip(1)).any(|of| {
            let end = of.find_byteset(b"(=)]").unwrap_or(of.len());
            // The end of what it's under.
            let under = of[end..] == *b")";
            !under && (of[..end] == *b"test" || of[..end].ends_with(b"::test"))
        }),
        path => matches!(
            path.rsplit(|&b| b == b':').next(),
            Some(
                b"gtest"
                    | b"quickcheck"
                    | b"rstest"
                    | b"test"
                    | b"test_case"
                    | b"test_matrix"
                    | b"wasm_bindgen_test"
            )
        ),
    }
}

/// Whether the Rust attribute `text` silences a lint.
fn silences(text: &[u8]) -> bool {
    let text: Vec<u8> = (text.iter().copied())
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let text = text.trim_start_with(|c| matches!(c, '#' | '!'));
    let opens = [&b"[allow("[..], b"[expect("];
    opens.iter().any(|of| text.starts_with(of))
        || (text.starts_with(b"[cfg_attr(")
            && (text.contains_str(",allow(") || text.contains_str(",expect(")))
}

/// What silencing code by `text` is told by: what it silences, however it
/// does.
fn silenced_key(text: &[u8]) -> u64 {
    let Some(open) = text.find_byte(b'(') else {
        return hash(text);
    };
    let words = text[open..].split(|b| !(b.is_ascii_alphanumeric() || b"_:".contains(b)));
    let words = words.take_while(|word| *word != b"reason");
    let mut words: Vec<&[u8]> = words.filter(|word| !word.is_empty()).collect();
    words.sort_unstable();
    hash(&words.concat())
}

/// What the Rust macro called `name` is.
fn rust_macro(name: &[u8]) -> Option<Kind> {
    match name {
        b"todo" | b"unimplemented" | b"panic" => Some(Kind::Crash),
        b"dbg" => Some(Kind::DebugPrint),
        _ => None,
    }
}

/// Whether unwrapping what Rust code `of` gives crashes only where other
/// code has: a lock's, and what's written to text, which doesn't fail.
fn is_poisoned(of: &[u8]) -> bool {
    let of = of.trim_ascii_end();
    let locks = [&b".lock()"[..], b".read()", b".write()", b".join()"];
    locks.iter().any(|end| of.ends_with(end))
        || [&b"write!("[..], b"writeln!("]
            .iter()
            .any(|start| of.starts_with(start))
}

/// Whether calling Go's `called` fails only where nothing can be done of
/// it, or may not give an error, as its name says.
fn is_written(called: &[u8]) -> bool {
    const WORDS: [&str; 12] = [
        "close", "deadline", "encode", "flush", "info", "log", "print", "register", "sync", "walk",
        "warn", "write",
    ];
    let name = called.rsplit(|&b| b == b'.').next().unwrap_or(called);
    let name = name.to_ascii_lowercase();
    // Those say whether something is so.
    let asks = ["can", "check", "ensure", "has", "is", "should"];
    WORDS.iter().any(|word| name.contains_str(word))
        || asks.iter().any(|word| name.starts_with(word.as_bytes()))
}

/// Whether the last of what Go's `called` gives, of its library, is an
/// error.
fn gives_error(called: &[u8]) -> bool {
    let Some(at) = called.find_byte(b'.') else {
        return false;
    };
    match (&called[..at], &called[at + 1..]) {
        (b"strconv", name) => name.starts_with(b"Parse") || name == b"Atoi",
        (b"json" | b"yaml" | b"xml", name) => name.starts_with(b"Marshal"),
        (b"io" | b"ioutil", name) => name.starts_with(b"Read"),
        (b"os", name) => matches!(
            name,
            b"Open" | b"Create" | b"ReadFile" | b"Stat" | b"Getwd" | b"Hostname" | b"ReadDir"
        ),
        (b"http", name) => matches!(name, b"Get" | b"Post" | b"NewRequest"),
        (b"url" | b"time", name) => name.starts_with(b"Parse"),
        (b"filepath", name) => matches!(name, b"Abs" | b"Rel" | b"Glob"),
        _ => false,
    }
}

/// What a line of a comment says, past what opens it.
fn uncommented(line: &[u8]) -> &[u8] {
    let line = line.trim_ascii();
    let start = line
        .iter()
        .position(|b| !b"/*#-!<;%\"= \t".contains(b))
        .unwrap_or(line.len());
    &line[start..]
}

/// What a comment's `line` says past a second mark, as Python's checkers
/// read one.
fn later_directive(line: &[u8]) -> Option<&[u8]> {
    let line = line.trim_start_with(|c| c == '#');
    let at = line.find(b"# ")?;
    Some(line[at + 2..].trim_ascii_start())
}

/// Whether what a comment says is something left to do.
fn is_todo(text: &[u8]) -> bool {
    let words = [&b"TODO"[..], b"FIXME", b"XXX"];
    words.iter().any(|word| {
        let rest = text.strip_prefix(*word);
        rest.is_some_and(|rest| matches!(rest.first(), None | Some(b':' | b'(' | b' ' | b'-')))
    })
}

/// Whether what a comment says silences a warning of some checker.
fn is_directive(text: &[u8]) -> bool {
    const OPENS: &[&str] = &[
        "#nosec",
        ":nocov:",
        "@codeCoverageIgnore",
        "@diagnostic disable",
        "@phpstan-ignore",
        "@psalm-suppress",
        "@ts-expect-error",
        "@ts-ignore",
        "@ts-nocheck",
        "NOLINT",
        "NOSONAR",
        "biome-ignore",
        "c8 ignore",
        "checkov:skip",
        "cppcheck-suppress",
        "credo:disable",
        "eslint-disable",
        "hadolint ignore",
        "istanbul ignore",
        "lint:ignore",
        "luacheck: ignore",
        "mypy: ignore",
        "noinspection",
        "nolint",
        "noqa",
        "nosec",
        "oxlint-disable",
        "phpcs:disable",
        "phpcs:ignore",
        "pragma: no cover",
        "pylint: disable",
        "pyright: ignore",
        "rubocop:disable",
        "ruff: noqa",
        "scalafix:off",
        "scalastyle:off",
        "shellcheck disable",
        "sobelow_skip",
        "stylelint-disable",
        "swiftlint:disable",
        "tfsec:ignore",
        "tslint:disable",
        "type: ignore",
        "v8 ignore",
        "yamllint disable",
    ];
    OPENS.iter().any(|opens| {
        let rest = text.strip_prefix(opens.as_bytes());
        // A word that only starts so, or a sentence of one.
        rest.is_some_and(|rest| !matches!(rest.first(), Some(b'.' | b'`' | b',' | b'\'')))
    })
}
