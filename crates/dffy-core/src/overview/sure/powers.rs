//! What a side's code can do to the outside world: whom it talks to, what
//! it reads, starts, writes and runs, and what it lets in. Not whether
//! that's safe.
//!
//! It's told by names, as the code writes them, so what's called through
//! another name isn't seen. Tests, Cargo's examples, Jest's mocks,
//! Storybook's stories and Cypress's specs say nothing, and Rust's build
//! scripts only what they keep no secret of.
//!
//! To add something that code can do: match it in its language's function,
//! and add what it's written with to [`words`], without which a file that
//! changes nothing else isn't read for it.

use gix::bstr::{BStr, ByteSlice};
use tree_sitter::Node;

use super::reader::{Reader, ancestors, is_comment};
use super::{Kind, hash};
use crate::view::Side;

mod secrets;

pub(in super::super) use secrets::has_secret;
pub(super) use secrets::masked;

/// Whether each place of `kind` is told by its name alone. It's new only
/// when nothing on the old side has that.
pub(super) fn is_named(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Host | Kind::Program | Kind::RouteAdded | Kind::Secret | Kind::Setting
    )
}

/// What `kind` is where no other code does the same, and the word that
/// none would have then: one of `name`, what it's of.
pub(super) fn first(kind: Kind, name: &str) -> Option<(Kind, String)> {
    // Of several, the longest is the least likely to be in other code.
    let word = |name: &str| {
        let words = name.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        let word = words.max_by_key(|word| word.len());
        word.filter(|word| word.len() > 2).map(str::to_owned)
    };
    match kind {
        Kind::Host => Some((Kind::HostFirst, format!("://{name}"))),
        Kind::Program => Some((Kind::ProgramFirst, word(name)?)),
        Kind::Setting => Some((Kind::SettingFirst, word(name)?)),
        // The others are words that mean something else too.
        Kind::SafetyOff if is_switch(name) => Some((Kind::SafetyOffFirst, word(name)?)),
        _ => None,
    }
}

/// Whether what's called `name` is nothing but a switch for a safety.
fn is_switch(name: &str) -> bool {
    const SWITCHES: [&str; 12] = [
        "CERT_NONE",
        "InsecureIgnoreHostKey",
        "InsecureSkipVerify",
        "NODE_TLS_REJECT_UNAUTHORIZED",
        "contextIsolation",
        "csrf_exempt",
        "danger_accept_invalid_certs",
        "nodeIntegration",
        "rejectUnauthorized",
        "strictSSL",
        "unsafe",
        "webSecurity",
    ];
    SWITCHES.contains(&name)
}

/// Whether the file at `path` is for who reads or tests the rest, by where
/// the tool that runs it looks for it: a test's ([`crate::navigate::is_test`]),
/// Cargo's examples, Jest's `__mocks__`, Storybook's `.stories.` and
/// Cypress's `cypress` folder.
pub(super) fn is_apart(path: &BStr) -> bool {
    let mut folders = path.split(|&b| b == b'/');
    let name = folders.next_back().unwrap_or_default();
    let stories = name.split(|&b| b == b'.').any(|part| part == b"stories");
    crate::navigate::is_test(path)
        || stories
        || folders.any(|of| matches!(of, b"__mocks__" | b"cypress"))
        || (name.ends_with(b".rs") && path.split(|&b| b == b'/').any(|of| of == b"examples"))
}

/// Whether what code in `language` can do is told by its syntax.
fn reads(language: &str) -> bool {
    !words(language).is_empty()
}

/// What the lines of `language` that may have a power are written with.
pub(super) fn words(language: &str) -> &'static [&'static str] {
    match language {
        "go" => GO,
        "javascript" | "typescript" | "tsx" => JAVASCRIPT,
        "python" => PYTHON,
        "rust" => RUST,
        _ => &[],
    }
}

const GO: &[&str] = &[
    "(\"/",
    ".Run(",
    "://",
    "AllowAllOrigins",
    "AllowOrigins",
    "AllowedOrigins",
    "Cookie",
    "DELETE",
    "EnvVar",
    "Handle",
    "INSERT",
    "Insecure",
    "Listen",
    "Origin",
    "SELECT",
    "UPDATE",
    "cron",
    "env:",
    "exec.",
    "go ",
    "md5.",
    "os.",
    "rand.",
    "sha1.",
    "template.",
    "time.",
    "unsafe.",
];

const JAVASCRIPT: &[&str] = &[
    "('/",
    "(\"/",
    "://",
    "@All",
    "@Cron",
    "@Delete",
    "@Env",
    "@Get",
    "@Interval",
    "@Patch",
    "@Post",
    "@Put",
    "Cookie",
    "CronJob",
    "DELETE",
    "Function(",
    "GET",
    "HEAD",
    "HTML",
    "INSERT",
    "OPTIONS",
    "Origin",
    "PATCH",
    "POST",
    "PUT",
    "SELECT",
    "UPDATE",
    "Worker",
    "appendFile",
    "chmod",
    "chown",
    "contextIsolation",
    "cookie",
    "copyFile",
    "cors",
    "createHash",
    "createWriteStream",
    "cron",
    "document.write",
    "env",
    "eval(",
    "exec",
    "fork",
    "listen",
    "nodeIntegration",
    "origin",
    "random",
    "rejectUnauthorized",
    "rename",
    "riteFile",
    "rm",
    "setInterval",
    "spawn",
    "strictSSL",
    "unlink",
    "vm.",
    "webSecurity",
];

const PYTHON: &[&str] = &[
    "('/",
    "(\"/",
    "://",
    "CERT_NONE",
    "DELETE",
    "INSERT",
    "Markup",
    "Process",
    "SELECT",
    "Thread",
    "UPDATE",
    "_unverified",
    "chmod",
    "chown",
    "cookie",
    "copy",
    "csrf_exempt",
    "environ",
    "eval",
    "exec",
    "getenv",
    "link",
    "mark_safe",
    "md5",
    "move",
    "open",
    "path(",
    "random",
    "remove",
    "rename",
    "replace",
    "rigins",
    "rmdir",
    "rmtree",
    "run(",
    "sha1",
    "shared_task",
    "subprocess",
    "system",
    "threading",
    "verify",
    "write_",
];

const RUST: &[&str] = &[
    "://", "Command", "Cors", "DELETE", "File", "INSERT", "Listener", "SELECT", "UPDATE",
    "append(", "create", "danger_", "env", "fs::", "fs_err::", "interval", "route(", "spawn",
    "unsafe", "write(",
];

/// A call, or something made as one.
struct Call<'t, 'a> {
    node: Node<'t>,
    /// The last word of what's called, and what's before it.
    name: Node<'t>,
    called: &'a [u8],
    of: &'a [u8],
    given: Vec<Node<'t>>,
}

impl<'t> Call<'t, '_> {
    fn given(&self, at: usize) -> Option<Node<'t>> {
        self.given.get(at).copied()
    }
}

impl<'a> Reader<'a> {
    /// Adds what `node`, a line of which the change has, can do.
    pub(super) fn power(&mut self, node: Node) {
        if self.apart || !reads(self.language) || self.in_tests(node) {
            return;
        }
        if is_string(node) {
            // One that stands alone says what the code does.
            let alone = node
                .parent()
                .is_some_and(|up| up.kind() == "expression_statement");
            if !alone {
                self.secrets_in(node);
            }
            if !self.aside {
                self.host(node);
                self.sql_joined(node);
            }
        }
        if self.aside {
            return;
        }
        match self.language {
            "go" => self.go_power(node),
            "python" => self.python_power(node),
            "rust" => self.rust_power(node),
            _ => self.javascript_power(node),
        }
    }

    /// Adds `kind`, of what's called `name`, where the first of `at` is
    /// that's on a line of the change.
    fn mark(&mut self, kind: Kind, at: &[Node], name: Option<&[u8]>) {
        let row = |node: &Node| node.start_position().row;
        let of = |node: &&Node| !node.has_error() && self.changes(row(node)..row(node) + 1);
        let Some(line) = at.iter().find(of).map(row) else {
            return;
        };
        let named = name.filter(|_| is_named(kind));
        if named.is_some_and(|name| self.side == Side::New && self.has(kind, name)) {
            return;
        }
        let key = hash(named.unwrap_or_else(|| self.text.line(line)));
        self.put(kind, line..line + 1, key);
        if let Some(name) = name {
            self.about(name.to_str_lossy().into());
        }
    }

    /// Whether a line that the change leaves alone has the `name` of a
    /// `kind`.
    fn has(&self, kind: Kind, name: &[u8]) -> bool {
        let text = self.text.bytes();
        let is_word = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
        text.find_iter(name).any(|at| {
            let opens = match (kind, at.checked_sub(1).map(|at| text[at])) {
                (Kind::Host, before) => before == Some(b'/'),
                (Kind::Program, Some(before)) => b"\"'`/".contains(&before),
                (Kind::Setting, before) => before.is_none_or(|b| !is_word(&b) || b == b'.'),
                _ => false,
            };
            let ends = text.get(at + name.len()).is_none_or(|b| !is_word(b));
            let line = || text[..at].find_iter("\n").count();
            opens && ends && !self.changes(line()..line() + 1)
        })
    }

    /// What `node` calls or makes with `new`.
    fn call<'t>(&self, node: Node<'t>) -> Option<Call<'t, 'a>> {
        let field = |of: Node<'t>, names: &[&str]| {
            (names.iter()).find_map(|name| of.child_by_field_name(name))
        };
        let mut called = field(node, &["function", "constructor"])?;
        if called.kind() == "generic_function" {
            called = field(called, &["function"])?;
        }
        let name = field(called, &["field", "property", "attribute", "name"]).unwrap_or(called);
        let of = field(called, &["operand", "object", "value", "path"]);
        let given = node.child_by_field_name("arguments");
        let given = given.filter(|given| !is_string(*given));
        let given = given.map_or_else(Vec::new, |given| {
            let mut walk = given.walk();
            let given = given.named_children(&mut walk);
            given.filter(|of| !is_comment(*of)).collect()
        });
        Some(Call {
            node,
            name,
            called: self.slice(name),
            of: of.map_or(b"", |of| self.slice(of)),
            given,
        })
    }

    /// What the string `node` says between its quotes.
    fn inside(&self, node: Node) -> &'a [u8] {
        let text = self.slice(node);
        let Some(start) = text.find_byteset(b"\"'`") else {
            return b"";
        };
        let quote = text[start];
        let text = text[start..].trim_end_with(|c| c == '#');
        let quotes = if text.len() > 5 && text.starts_with(&[quote; 3]) {
            3
        } else {
            1
        };
        text.get(quotes..text.len().saturating_sub(quotes))
            .unwrap_or_default()
    }

    /// What the string `node` is, when there's no code in it.
    fn literal(&self, node: Node) -> Option<&'a [u8]> {
        let plain = is_string(node) && !has_code(node);
        plain.then(|| self.inside(node))
    }

    fn is_literal(&self, node: Option<Node>, text: &[u8]) -> bool {
        let literal = node.and_then(|node| self.literal(node));
        literal.is_some_and(|literal| literal.eq_ignore_ascii_case(text))
    }

    /// Whether the file has any of `words`.
    fn says(&self, words: &[&str]) -> bool {
        (words.iter()).any(|word| self.text.bytes().contains_str(word))
    }

    /// A setting that's read by the name that `node` is.
    fn setting(&mut self, at: Node, name: Option<Node>) {
        let Some(name) = name.and_then(|name| self.literal(name)) else {
            return;
        };
        self.setting_called(at, name);
    }

    fn setting_called(&mut self, at: Node, name: &[u8]) {
        // What every build tells of itself.
        const BUILDS: [&[u8]; 6] = [b"DEV", b"MODE", b"NODE_ENV", b"PROD", b"SSR", b"BASE_URL"];
        let is_name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        if !name.is_empty() && name.iter().all(is_name) && !BUILDS.contains(&name) {
            self.mark(Kind::Setting, &[at], Some(name));
        }
    }

    /// Whether Python's environment is called that alone here.
    fn has_environ(&self) -> bool {
        self.says(&["from os import"])
    }

    /// Whether `node` may be any HTML: it isn't written out, nor says that
    /// it's made safe.
    fn is_raw(&self, node: Node) -> bool {
        let written = self.literal(node).is_some() || node.kind() == "concatenated_string";
        let text = self.slice(node).to_ascii_lowercase();
        let safe = ["escape", "purify", "sanitiz"];
        !written && !safe.iter().any(|of| text.contains_str(of))
    }

    /// The program that `call` starts, by the name it's given number `at`.
    fn program(&mut self, call: &Call, at: usize) {
        let Some(name) = call.given(at) else { return };
        let places = [call.name, name];
        let Some(text) = self.literal(name) else {
            self.mark(Kind::ProgramBuilt, &places, None);
            return;
        };
        let name = text.rsplit(|b| matches!(b, b'/' | b'\\')).next();
        let name = name.unwrap_or(text);
        let name = name.strip_suffix(b".exe").unwrap_or(name);
        let given = call.given(at + 1).and_then(|node| self.literal(node));
        if is_shell(name) && given.is_some_and(is_command) {
            self.mark(Kind::Shell, &places, None);
        } else if !name.is_empty() && !name.contains(&b' ') {
            self.mark(Kind::Program, &places, Some(name));
        }
    }

    /// The host that the string `node` is of, where the code around it says
    /// that it's one to talk to.
    fn host(&mut self, node: Node) {
        if let Some(host) = host_of(self.inside(node))
            && self.is_address(node)
        {
            self.mark(Kind::Host, &[node], Some(host));
        }
    }

    /// Whether what `node` gives is what code talks to.
    fn is_address(&self, node: Node) -> bool {
        let mut at = node;
        while let Some(up) = at.parent() {
            let name = match up.kind() {
                "binary_expression" => {
                    let by = up.child_by_field_name("operator");
                    let by = by.map_or(&b""[..], |by| self.slice(by));
                    if !matches!(by, b"+" | b"||" | b"??") {
                        return false;
                    }
                    None
                }
                "as_expression"
                | "binary_operator"
                | "boolean_operator"
                | "concatenated_string"
                | "conditional_expression"
                | "expression_list"
                | "literal_element"
                | "parenthesized_expression"
                | "reference_expression"
                | "satisfies_expression"
                | "ternary_expression" => None,
                "argument_list" | "arguments" => {
                    let Some(call) = up.parent().and_then(|node| self.call(node)) else {
                        return false;
                    };
                    // What a setting is when it isn't set.
                    let sets = [&b"os"[..], b"os.environ", b"environ"].contains(&call.of);
                    if sets && call.called.to_ascii_lowercase().starts_with(b"get") {
                        at = call.node;
                        continue;
                    }
                    return is_request(&call);
                }
                "keyed_element" => up.named_child(0),
                _ => {
                    let names = ["name", "left", "key", "pattern", "field", "property"];
                    let mut names = names.iter().map(|name| up.child_by_field_name(name));
                    let Some(name) = names.find_map(|name| name) else {
                        return false;
                    };
                    Some(name)
                }
            };
            if let Some(name) = name {
                return name.id() != at.id()
                    && is_address_name(self.slice(name), self.inside(node));
            }
            at = up;
        }
        false
    }

    /// Whether the string `node` is SQL, and joined with what may be any
    /// text.
    fn sql_joined(&mut self, node: Node) {
        // What a migration joins is the names of tables.
        if !is_sql(self.inside(node)) || self.path.contains_str("migrat") {
            return;
        }
        let Some(up) = node.parent() else { return };
        let mut parts = match up.kind() {
            // One that takes it apart to send what's in it on its own.
            "call_expression" => return,
            "binary_expression" | "binary_operator" => {
                let by = up.child_by_field_name("operator");
                if !by.is_some_and(|by| matches!(self.slice(by), b"+" | b"%")) {
                    return;
                }
                let top = ancestors(node).take_while(|of| of.kind() == up.kind());
                top.last().into_iter().collect()
            }
            // `"".format()`, and what it's given.
            "attribute" => (up.parent().and_then(|node| self.call(node)))
                .filter(|call| call.called == b"format")
                .map_or_else(Vec::new, |call| call.given),
            "argument_list" => {
                let call = up.parent().and_then(|node| self.call(node));
                let call = call.filter(|call| {
                    let first = call.given(0).is_some_and(|first| first.id() == node.id());
                    first && (call.of, call.called) == (b"fmt", b"Sprintf")
                });
                call.map_or_else(Vec::new, |call| call.given)
            }
            _ => Vec::new(),
        };
        parts.push(node);
        if parts.into_iter().any(|of| self.varies(of)) {
            self.mark(Kind::SqlJoined, &[node], None);
        }
    }

    /// Whether what `node` joins may be any text: not what's written out, a
    /// constant as its name says, or what's made safe.
    fn varies(&self, node: Node) -> bool {
        const SAFE: [&[u8]; 7] = [
            b"bind",
            b"escape",
            b"ident",
            b"placeholder",
            b"quote",
            b"repeat",
            b"sanitize",
        ];
        let mut left = vec![node];
        while let Some(node) = left.pop() {
            let mut walk = node.walk();
            match node.kind() {
                _ if is_string(node) => {
                    let code = node.named_children(&mut walk).filter(is_code);
                    left.extend(code.filter_map(|of| of.named_child(0)));
                }
                "binary_expression"
                | "binary_operator"
                | "concatenated_string"
                | "parenthesized_expression"
                | "tuple" => {
                    let parts = node.named_children(&mut walk);
                    left.extend(parts.filter(|of| !is_comment(*of)));
                }
                "int_literal" | "integer" | "number" => {}
                _ => {
                    let code = self.slice(node);
                    let words = words_of(code);
                    let mut words = words.iter();
                    let safe = words.any(|word| SAFE.iter().any(|of| word.starts_with(of)));
                    let constant = !code.iter().any(u8::is_ascii_lowercase);
                    if !safe && !constant {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Whether the line of `node`, or the function it's in, says that it's
    /// of a secret.
    fn is_of_secret(&self, node: Node) -> bool {
        let line = self.text.line(node.start_position().row);
        let functions = [
            "function_declaration",
            "function_definition",
            "function_item",
            "method_declaration",
            "method_definition",
        ];
        let function = ancestors(node).find(|up| functions.contains(&up.kind()));
        let name = function.and_then(|of| of.child_by_field_name("name"));
        is_secret_name(line) || name.is_some_and(|name| is_secret_name(self.slice(name)))
    }

    /// A route of the method and the path `name`.
    fn route(&mut self, call: &Call, method: &[u8], path: &[u8]) {
        let name = match method {
            b"" => path.to_vec(),
            _ => [&method.to_ascii_uppercase()[..], b" ", path].concat(),
        };
        let places: Vec<Node> = [Some(call.name), call.given(0)]
            .into_iter()
            .flatten()
            .collect();
        self.mark(Kind::RouteAdded, &places, Some(&name));
    }

    fn safety_off(&mut self, at: Node, name: &str) {
        self.mark(Kind::SafetyOff, &[at], Some(name.as_bytes()));
    }

    fn go_power(&mut self, node: Node) {
        match node.kind() {
            "call_expression" => {
                if let Some(call) = self.call(node) {
                    self.go_call(&call);
                }
            }
            "go_statement" => self.mark(Kind::Background, &[node], None),
            "keyed_element" => {
                let (Some(key), Some(value)) = (node.named_child(0), node.named_child(1)) else {
                    return;
                };
                match (self.slice(key), self.slice(value)) {
                    (b"InsecureSkipVerify", b"true") => {
                        self.safety_off(node, "InsecureSkipVerify");
                    }
                    (b"AllowAllOrigins", b"true") => self.safety_off(node, "AllowAllOrigins"),
                    (b"AllowedOrigins" | b"AllowOrigins", to) if to.contains_str("\"*\"") => {
                        self.safety_off(node, "AllowedOrigins");
                    }
                    (b"EnvVar" | b"EnvVars", _) => {
                        self.settings_in(value);
                    }
                    _ => {}
                }
            }
            "assignment_statement" => {
                let [left, right] = ["left", "right"].map(|side| node.child_by_field_name(side));
                let left = left.is_some_and(|of| self.slice(of).ends_with(b".InsecureSkipVerify"));
                if left && right.is_some_and(|of| self.slice(of) == b"true") {
                    self.safety_off(node, "InsecureSkipVerify");
                }
            }
            "field_declaration" => {
                let tag = node.child_by_field_name("tag");
                let says = tag.map_or(&b""[..], |tag| self.slice(tag));
                let at = says.find(b"env:\"").filter(|at| {
                    let before = at.checked_sub(1).map(|at| says[at]);
                    matches!(before, Some(b'`' | b' '))
                });
                if let (Some(tag), Some(at)) = (tag, at) {
                    let name = says[at + 5..].split(|b| matches!(b, b'"' | b','));
                    self.setting_called(tag, name.into_iter().next().unwrap_or_default());
                }
            }
            _ => {}
        }
    }

    /// The settings that are listed in `node`.
    fn settings_in(&mut self, node: Node) {
        if is_string(node) {
            self.setting(node, Some(node));
            return;
        }
        for i in 0..node.named_child_count() {
            if let Some(of) = u32::try_from(i).ok().and_then(|i| node.named_child(i)) {
                self.settings_in(of);
            }
        }
    }

    fn go_call(&mut self, call: &Call) {
        let first = call.given(0);
        let at = &[call.name][..];
        match (call.of, call.called) {
            (b"os" | b"syscall", b"Getenv" | b"LookupEnv") => self.setting(call.name, first),
            (b"cli", b"EnvVars") => self.settings_in(call.node),
            (b"exec", b"Command") => self.program(call, 0),
            (b"exec", b"CommandContext") => self.program(call, 1),
            (
                b"os",
                b"WriteFile" | b"Create" | b"CreateTemp" | b"Rename" | b"Symlink" | b"Link"
                | b"Truncate",
            )
            | (b"ioutil", b"WriteFile" | b"TempFile") => self.mark(Kind::FileWritten, at, None),
            (b"os", b"OpenFile") => {
                let how = call.given(1).map_or(&b""[..], |how| self.slice(how));
                // One may be open for both only to lock it.
                let writes = ["O_WRONLY", "O_CREAT", "O_APPEND", "O_TRUNC"];
                if writes.iter().any(|of| how.contains_str(of)) {
                    self.mark(Kind::FileWritten, at, None);
                }
            }
            (b"os", b"Remove" | b"RemoveAll") => self.mark(Kind::FileDeleted, at, None),
            (b"os", b"Chmod" | b"Chown" | b"Lchown") => {
                self.mark(Kind::PermissionChanged, at, None);
            }
            (b"template", b"HTML" | b"JS" | b"CSS" | b"HTMLAttr")
                if first.is_some_and(|of| self.is_raw(of)) =>
            {
                self.mark(Kind::HtmlUnescaped, at, None);
            }
            (b"ssh", b"InsecureIgnoreHostKey") => {
                self.safety_off(call.name, "InsecureIgnoreHostKey");
            }
            // What calls C can't do without.
            (b"unsafe", b"Pointer") if !self.says(&["import \"C\""]) => {
                self.safety_off(call.name, "unsafe.Pointer");
            }
            (b"md5" | b"sha1", _) if self.is_of_secret(call.node) => {
                self.mark(Kind::WeakSecret, at, None);
            }
            (b"rand", _)
                if self.says(&["\"math/rand"])
                    && !self.says(&["\"crypto/rand\""])
                    && self.is_of_secret(call.node) =>
            {
                self.mark(Kind::WeakSecret, at, None);
            }
            (b"net", b"Listen" | b"ListenTCP") | (_, b"ListenAndServe" | b"ListenAndServeTLS") => {
                self.mark(Kind::Listens, at, None);
            }
            (_, b"SetCookie") => self.mark(Kind::CookieSet, at, None),
            (b"time", b"NewTicker" | b"Tick") => self.mark(Kind::Timed, at, None),
            (of, b"AddFunc" | b"AddJob") if of.to_ascii_lowercase().contains_str("cron") => {
                self.mark(Kind::Timed, at, None);
            }
            (_, b"Set" | b"Add")
                if self.is_literal(first, b"Access-Control-Allow-Origin")
                    && self.is_literal(call.given(1), b"*") =>
            {
                self.safety_off(call.name, "Access-Control-Allow-Origin");
            }
            _ => self.go_route(call),
        }
    }

    fn go_route(&mut self, call: &Call) {
        const SERVERS: [&str; 7] = [
            "\"net/http\"",
            "gin-gonic/",
            "go-chi/",
            "gofiber/",
            "gorilla/mux",
            "labstack/echo",
            "modules/web\"",
        ];
        let path = call.given(0).and_then(|node| self.literal(node));
        let (Some(path), Some(handles)) = (path, call.given.last()) else {
            return;
        };
        let handles = matches!(
            handles.kind(),
            "call_expression" | "func_literal" | "identifier" | "selector_expression"
        ) && self.slice(*handles) != b"nil";
        if call.given.len() < 2 || !handles || !self.says(&SERVERS) {
            return;
        }
        if matches!(call.called, b"Handle" | b"HandleFunc") {
            let (method, of) = match path.split_once_str(" ") {
                Some((method, of)) => (method, of),
                None => (&b""[..], path),
            };
            if of.starts_with(b"/") {
                self.route(call, method, of);
            }
        } else if METHODS
            .iter()
            .any(|of| of.eq_ignore_ascii_case(call.called))
            && path.starts_with(b"/")
            && is_router(call.of)
        {
            self.route(call, call.called, path);
        }
    }

    fn javascript_power(&mut self, node: Node) {
        match node.kind() {
            "call_expression" => {
                if let Some(call) = self.call(node) {
                    self.javascript_call(&call);
                }
            }
            "new_expression" => {
                let Some(call) = self.call(node) else { return };
                match (call.of, call.called) {
                    (b"", b"Function") | (b"vm", b"Script") => {
                        self.mark(Kind::TextRun, &[node], None);
                    }
                    (b"", b"Worker") => self.mark(Kind::Background, &[node], None),
                    (b"", b"CronJob") => self.mark(Kind::Timed, &[node], None),
                    _ => {}
                }
            }
            "member_expression" => {
                let name = node.child_by_field_name("property");
                if self.is_environment(node.child_by_field_name("object"))
                    && !is_set(node)
                    && let Some(name) = name
                {
                    self.setting_called(name, self.slice(name));
                }
            }
            "subscript_expression" => {
                if self.is_environment(node.child_by_field_name("object")) && !is_set(node) {
                    self.setting(node, node.child_by_field_name("index"));
                }
            }
            "variable_declarator" => {
                let names = node.child_by_field_name("name");
                let names = names.filter(|names| names.kind() == "object_pattern");
                if let Some(names) = names
                    && self.is_environment(node.child_by_field_name("value"))
                {
                    let mut walk = names.walk();
                    for of in names.named_children(&mut walk) {
                        let name = (of.child_by_field_name("key"))
                            .or_else(|| of.child_by_field_name("left"))
                            .unwrap_or(of);
                        if name.kind() != "rest_pattern" {
                            self.setting_called(name, self.slice(name));
                        }
                    }
                }
            }
            "jsx_attribute" => {
                let name = node.named_child(0).map(|of| self.slice(of));
                if name == Some(b"dangerouslySetInnerHTML") && self.is_raw(node) {
                    self.mark(Kind::HtmlUnescaped, &[node], None);
                }
            }
            "assignment_expression" => self.javascript_assignment(node),
            "pair" => self.javascript_pair(node),
            "decorator" => self.javascript_decorator(node),
            "export_statement" => self.next_route(node),
            _ => {}
        }
    }

    /// Whether `node` is the environment itself.
    fn is_environment(&self, node: Option<Node>) -> bool {
        let text = node.map(|node| self.slice(node));
        matches!(text, Some(b"process.env" | b"import.meta.env" | b"Bun.env"))
    }

    fn javascript_assignment(&mut self, node: Node) {
        let [left, right] = ["left", "right"].map(|side| node.child_by_field_name(side));
        let (Some(left), Some(right)) = (left, right) else {
            return;
        };
        let name = left.child_by_field_name("property");
        let name = name.map_or(&b""[..], |name| self.slice(name));
        match name {
            // A style has no HTML in it.
            b"innerHTML" | b"outerHTML"
                if self.is_raw(right) && !self.slice(left).starts_with(b"style") =>
            {
                self.mark(Kind::HtmlUnescaped, &[node], None);
            }
            b"NODE_TLS_REJECT_UNAUTHORIZED" => {
                self.safety_off(node, "NODE_TLS_REJECT_UNAUTHORIZED");
            }
            b"cookie" if self.slice(left) == b"document.cookie" => {
                self.mark(Kind::CookieSet, &[node], None);
            }
            _ => {}
        }
    }

    fn javascript_pair(&mut self, node: Node) {
        let [key, value] = ["key", "value"].map(|side| node.child_by_field_name(side));
        let (Some(key), Some(value)) = (key, value) else {
            return;
        };
        let any = self.is_literal(Some(value), b"*");
        let switches: [(&str, &[u8]); 5] = [
            ("contextIsolation", b"false"),
            ("nodeIntegration", b"true"),
            ("rejectUnauthorized", b"false"),
            ("strictSSL", b"false"),
            ("webSecurity", b"false"),
        ];
        let (key_text, value) = (self.slice(key), self.slice(value));
        let switch = switches
            .iter()
            .find(|(name, off)| name.as_bytes() == key_text && *off == value);
        if let Some((name, _)) = switch {
            self.safety_off(node, name);
        } else if any && self.is_literal(Some(key), b"Access-Control-Allow-Origin") {
            self.safety_off(node, "Access-Control-Allow-Origin");
        } else if any && key_text == b"origin" {
            let mut calls = ancestors(node).filter_map(|up| self.call(up));
            let cors = calls.next().is_some_and(|call| {
                let name = call.called.to_ascii_lowercase();
                name == b"cors" || name == b"enablecors"
            });
            if cors {
                self.safety_off(node, "Access-Control-Allow-Origin");
            }
        }
    }

    fn javascript_decorator(&mut self, node: Node) {
        let Some(call) = node.named_child(0).and_then(|node| self.call(node)) else {
            return;
        };
        match call.called {
            b"Env" => self.setting(call.name, call.given(0)),
            b"Cron" | b"Interval" => self.mark(Kind::Timed, &[node], None),
            b"Get" | b"Post" | b"Put" | b"Patch" | b"Delete" | b"All"
                if self.says(&["Controller("]) =>
            {
                let path = call.given(0).and_then(|node| self.literal(node));
                self.route(&call, call.called, path.unwrap_or(b"/"));
            }
            _ => {}
        }
    }

    /// The route that `node`, an export, is for Next.
    fn next_route(&mut self, node: Node) {
        let mut folders = self.path.split(|&b| b == b'/');
        let file = folders.next_back().unwrap_or_default();
        if !matches!(
            file,
            b"route.ts" | b"route.js" | b"route.tsx" | b"route.jsx"
        ) || !folders.any(|folder| folder == b"app")
        {
            return;
        }
        let Some(declared) = node.child_by_field_name("declaration") else {
            return;
        };
        let name = declared.child_by_field_name("name").or_else(|| {
            let first = declared.named_child(0)?;
            first.child_by_field_name("name")
        });
        let Some(name) = name.filter(|name| METHODS.contains(&self.slice(*name))) else {
            return;
        };
        let path = self.path.as_bstr();
        let end = path.len() - file.len() - 1;
        let start = path.find(b"app/").map_or(0, |at| at + 3).min(end);
        let route = [self.slice(name), b" ", &path[start..end]].concat();
        self.mark(Kind::RouteAdded, &[name], Some(&route));
    }

    /// Whether the script `node` is in declares `name` itself, as a variable
    /// or a function, which a call by the name alone is then to. A variable
    /// that a `require` gives is the module's, as an import is.
    fn declares(&self, node: Node, name: &[u8]) -> bool {
        let mut root = node;
        while let Some(parent) = root.parent() {
            root = parent;
        }
        let names = |bound: Node| {
            let mut cursor = bound.walk();
            loop {
                let at = cursor.node();
                let named = matches!(
                    at.kind(),
                    "identifier" | "shorthand_property_identifier_pattern"
                );
                if named && self.slice(at) == name {
                    return true;
                }
                if cursor.goto_first_child() {
                    continue;
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return false;
                    }
                }
            }
        };
        let mut cursor = root.walk();
        loop {
            let at = cursor.node();
            let required = at.child_by_field_name("value").is_some_and(|value| {
                value.kind() == "call_expression"
                    && (value.child_by_field_name("function"))
                        .is_some_and(|of| self.slice(of) == b"require")
            });
            let bound = match at.kind() {
                "variable_declarator" if !required => at.child_by_field_name("name"),
                "function_declaration" => at.child_by_field_name("name"),
                _ => None,
            };
            if bound.is_some_and(names) {
                return true;
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return false;
                }
            }
        }
    }

    fn javascript_call(&mut self, call: &Call) {
        let first = call.given(0);
        let at = &[call.name][..];
        match (call.of, call.called) {
            (b"", b"eval")
            | (
                b"vm",
                b"runInContext" | b"runInNewContext" | b"runInThisContext" | b"compileFunction",
            ) => {
                self.mark(Kind::TextRun, at, None);
            }
            (b"document", b"write" | b"writeln") => self.mark(Kind::HtmlUnescaped, at, None),
            (_, b"insertAdjacentHTML") if call.given(1).is_some_and(|of| !is_string(of)) => {
                self.mark(Kind::HtmlUnescaped, at, None);
            }
            (b"Deno.env", b"get") => self.setting(call.name, first),
            (b"Math", b"random") if self.is_of_secret(call.node) => {
                self.mark(Kind::WeakSecret, at, None);
            }
            (b"" | b"crypto", b"createHash")
                if (self.is_literal(first, b"md5") || self.is_literal(first, b"sha1"))
                    && self.is_of_secret(call.node) =>
            {
                self.mark(Kind::WeakSecret, at, None);
            }
            (b"", b"setInterval" | b"setCookie") if self.declares(call.node, call.called) => {}
            (b"" | b"window" | b"globalThis", b"setInterval") | (b"cron", b"schedule") => {
                self.mark(Kind::Timed, at, None);
            }
            (b"cluster", b"fork") => self.mark(Kind::Background, at, None),
            (b"Bun" | b"Deno", b"serve") => self.mark(Kind::Listens, at, None),
            (of, b"listen") if is_server(of) => self.mark(Kind::Listens, at, None),
            (of, b"cookie") if call.given.len() > 1 && is_response(of) => {
                self.mark(Kind::CookieSet, at, None);
            }
            (b"", b"setCookie") => self.mark(Kind::CookieSet, at, None),
            (b"", b"cors") if call.given.is_empty() => {
                self.safety_off(call.name, "Access-Control-Allow-Origin");
            }
            (_, b"set" | b"setHeader" | b"header" | b"append")
                if self.is_literal(first, b"Access-Control-Allow-Origin")
                    && self.is_literal(call.given(1), b"*") =>
            {
                self.safety_off(call.name, "Access-Control-Allow-Origin");
            }
            (_, b"setHeader" | b"header" | b"append") if self.is_literal(first, b"Set-Cookie") => {
                self.mark(Kind::CookieSet, at, None);
            }
            (of, name)
                if METHODS.iter().any(|of| of.eq_ignore_ascii_case(name)) && is_server(of) =>
            {
                let path = first.and_then(|node| self.literal(node));
                if let Some(path) = path.filter(|path| path.starts_with(b"/"))
                    && call.given.len() > 1
                {
                    self.route(call, name, path);
                }
            }
            _ => {
                self.javascript_program(call);
                self.javascript_file(call);
            }
        }
    }

    fn javascript_program(&mut self, call: &Call) {
        let name = call.called;
        let execa = matches!(name, b"execa" | b"execaSync") && self.says(&["execa"]);
        let node = matches!(
            name,
            b"exec"
                | b"execSync"
                | b"execFile"
                | b"execFileSync"
                | b"fork"
                | b"spawn"
                | b"spawnSync"
        ) && matches!(call.of, b"" | b"cp" | b"child_process" | b"childProcess")
            && self.says(&["child_process", "cross-spawn"]);
        if !execa && !node {
            return;
        }
        let shell = (call.given.iter().skip(1)).any(|of| {
            let of = self.slice(*of);
            of.starts_with(b"{") && of.contains_str("shell: true")
        });
        // Given a list, it's another one called so.
        let list =
            (call.given(1)).is_some_and(|of| of.kind() == "array" || self.slice(of) == b"args");
        if shell || (matches!(name, b"exec" | b"execSync") && !list) {
            self.mark(Kind::Shell, &[call.name], None);
        } else {
            self.program(call, 0);
        }
    }

    fn javascript_file(&mut self, call: &Call) {
        let name = call.called.strip_suffix(b"Sync").unwrap_or(call.called);
        // Other things are called so too.
        let alone = matches!(
            name,
            b"appendFile" | b"copyFile" | b"createWriteStream" | b"unlink" | b"writeFile"
        );
        let of = match call.of {
            b"fs" | b"fse" | b"fsp" | b"fsPromises" | b"fs.promises" => true,
            b"" => alone || name != call.called,
            _ => false,
        };
        let kind = match name {
            b"appendFile" | b"copyFile" | b"cp" | b"createWriteStream" | b"outputFile"
            | b"outputJson" | b"rename" | b"symlink" | b"truncate" | b"writeFile"
            | b"writeJson" => Kind::FileWritten,
            b"emptyDir" | b"remove" | b"rm" | b"rmdir" | b"unlink" => Kind::FileDeleted,
            b"chmod" | b"chown" => Kind::PermissionChanged,
            _ => return,
        };
        let imports = [
            "'fs'",
            "\"fs\"",
            "'fs/",
            "\"fs/",
            "node:fs",
            "fs-extra",
            "graceful-fs",
        ];
        if of && self.says(&imports) {
            self.mark(kind, &[call.name], None);
        }
    }

    fn python_power(&mut self, node: Node) {
        match node.kind() {
            "call" => {
                if let Some(call) = self.call(node) {
                    self.python_call(&call);
                }
            }
            "subscript" => {
                let of = node.child_by_field_name("value").map(|of| self.slice(of));
                let is = of == Some(b"os.environ") || of == Some(b"environ") && self.has_environ();
                if is && !is_set(node) {
                    self.setting(node, node.child_by_field_name("subscript"));
                }
            }
            "comparison_operator" => {
                let text = self.slice(node);
                if text.ends_with(b" in os.environ") {
                    self.setting(node, node.named_child(0));
                }
            }
            "keyword_argument" => {
                let [name, value] = ["name", "value"].map(|side| node.child_by_field_name(side));
                let (Some(name), Some(value)) = (name, value) else {
                    return;
                };
                let all = [&b"[\"*\"]"[..], b"['*']"].contains(&self.slice(value));
                match (self.slice(name), self.slice(value)) {
                    (b"verify", b"False") => {
                        let call = ancestors(node).find_map(|up| self.call(up));
                        let asks = |call: &Call| {
                            is_request(call)
                                || matches!(call.called, b"AsyncClient" | b"Client" | b"Session")
                        };
                        if call.is_some_and(|call| asks(&call)) {
                            self.safety_off(node, "verify");
                        }
                    }
                    (b"allow_origins", _) if all => self.safety_off(node, "allow_origins"),
                    (b"cert_reqs", b"ssl.CERT_NONE") => self.safety_off(node, "CERT_NONE"),
                    _ => {}
                }
            }
            "assignment" => {
                let [left, right] = ["left", "right"].map(|side| node.child_by_field_name(side));
                let (Some(left), Some(right)) = (left, right) else {
                    return;
                };
                match (self.slice(left), self.slice(right)) {
                    (left, b"False") if left.ends_with(b".check_hostname") => {
                        self.safety_off(node, "check_hostname");
                    }
                    (left, b"ssl.CERT_NONE") if left.ends_with(b".verify_mode") => {
                        self.safety_off(node, "CERT_NONE");
                    }
                    _ => {}
                }
            }
            "decorator" => self.python_decorator(node),
            _ => {}
        }
    }

    fn python_decorator(&mut self, node: Node) {
        let text = self.slice(node).trim_ascii_end();
        let name = text.split(|&b| b == b'(').next().unwrap_or_default();
        let last = name.rsplit(|b| matches!(b, b'.' | b'@')).next();
        match last.unwrap_or_default() {
            b"csrf_exempt" => self.safety_off(node, "csrf_exempt"),
            b"shared_task" | b"periodic_task" => self.mark(Kind::Background, &[node], None),
            method => {
                let Some(call) = node.named_child(0).and_then(|node| self.call(node)) else {
                    return;
                };
                let path = call.given(0).and_then(|node| self.literal(node));
                let Some(path) = path.filter(|path| path.starts_with(b"/")) else {
                    return;
                };
                if matches!(method, b"route" | b"websocket" | b"api_route") {
                    self.route(&call, b"", path);
                } else if METHODS.iter().any(|of| of.eq_ignore_ascii_case(method)) {
                    self.route(&call, method, path);
                }
            }
        }
    }

    fn python_call(&mut self, call: &Call) {
        let first = call.given(0);
        let at = &[call.name][..];
        match (call.of, call.called) {
            (b"os", b"getenv") | (b"os.environ", b"get") => self.setting(call.name, first),
            (b"environ", b"get") if self.has_environ() => self.setting(call.name, first),
            (b"subprocess", b"run" | b"call" | b"check_call" | b"check_output" | b"Popen") => {
                self.python_program(call);
            }
            (b"os", b"system" | b"popen")
            | (b"asyncio", b"create_subprocess_shell")
            | (b"subprocess", b"getoutput" | b"getstatusoutput") => {
                self.mark(Kind::Shell, at, None);
            }
            (b"asyncio", b"create_subprocess_exec") => self.program(call, 0),
            (b"", b"exec" | b"eval") => self.mark(Kind::TextRun, at, None),
            (b"", b"mark_safe" | b"Markup") if first.is_some_and(|of| self.is_raw(of)) => {
                self.mark(Kind::HtmlUnescaped, at, None);
            }
            (b"", b"open") => {
                let mode = call.given.iter().skip(1).find_map(|of| {
                    let named = of.child_by_field_name("value");
                    self.literal(named.unwrap_or(*of))
                });
                let writes = mode.is_some_and(|mode| {
                    mode.len() < 4
                        && mode.iter().all(|b| b"rwaxbt+U".contains(b))
                        && mode.iter().any(|b| b"wax+".contains(b))
                });
                if writes {
                    self.mark(Kind::FileWritten, at, None);
                }
            }
            (_, b"write_text" | b"write_bytes")
            | (b"shutil", b"copy" | b"copy2" | b"copyfile" | b"copytree" | b"move")
            | (b"os", b"rename" | b"replace" | b"symlink" | b"link") => {
                self.mark(Kind::FileWritten, at, None);
            }
            (b"os", b"remove" | b"unlink" | b"rmdir" | b"removedirs") | (b"shutil", b"rmtree") => {
                self.mark(Kind::FileDeleted, at, None);
            }
            (of, b"unlink") if !of.is_empty() => self.mark(Kind::FileDeleted, at, None),
            (b"os", b"chmod" | b"chown") | (b"shutil", b"chown") => {
                self.mark(Kind::PermissionChanged, at, None);
            }
            (of, b"chmod") if !of.is_empty() => self.mark(Kind::PermissionChanged, at, None),
            (b"hashlib", b"md5" | b"sha1") | (b"random", _) if self.is_of_secret(call.node) => {
                self.mark(Kind::WeakSecret, at, None);
            }
            (b"ssl", b"_create_unverified_context") => {
                self.safety_off(call.name, "_create_unverified_context");
            }
            (b"uvicorn" | b"app", b"run") => self.mark(Kind::Listens, at, None),
            (_, b"set_cookie") => self.mark(Kind::CookieSet, at, None),
            (b"threading", b"Thread")
            | (b"multiprocessing", b"Process")
            | (_, b"ThreadPoolExecutor" | b"ProcessPoolExecutor") => {
                self.mark(Kind::Background, at, None);
            }
            (b"threading", b"Timer") => self.mark(Kind::Timed, at, None),
            (b"", b"path" | b"re_path") if self.path.ends_with(b"urls.py") => {
                let path = first.and_then(|node| self.literal(node));
                if let Some(path) = path.filter(|_| call.given.len() > 1) {
                    self.route(call, b"", path);
                }
            }
            _ => {}
        }
    }

    fn python_program(&mut self, call: &Call) {
        let shell = (call.given.iter()).any(|of| self.slice(*of) == b"shell=True");
        if shell {
            self.mark(Kind::Shell, &[call.name], None);
            return;
        }
        let Some(first) = call.given(0) else { return };
        if matches!(first.kind(), "list" | "tuple") {
            let mut walk = first.walk();
            let given = first.named_children(&mut walk);
            let given = given.filter(|of| !is_comment(*of)).collect();
            let call = Call { given, ..*call };
            self.program(&call, 0);
        } else {
            self.program(call, 0);
        }
    }

    fn rust_power(&mut self, node: Node) {
        match node.kind() {
            "call_expression" => {
                if let Some(call) = self.call(node) {
                    self.rust_call(&call);
                }
            }
            "unsafe_block" => self.safety_off(node, "unsafe"),
            "function_item" | "impl_item" => {
                let text = self.slice(node);
                let head = &text[..text.find_byteset(b"({").unwrap_or(text.len())];
                if head.split(|&b| b == b' ').any(|word| word == b"unsafe") {
                    self.safety_off(node, "unsafe");
                }
            }
            "macro_invocation" => {
                let name = node.child_by_field_name("macro").map(|of| self.slice(of));
                let mut walk = node.walk();
                let given = node
                    .children(&mut walk)
                    .find(|of| of.kind() == "token_tree");
                let text = given.and_then(|given| given.named_child(0));
                // `{A_TABLE}` is a constant.
                let varies = |text: &[u8]| {
                    let mut parts = text.split(|&b| b == b'{').skip(1);
                    parts.any(|part| {
                        let name = part.split(|&b| b == b'}').next().unwrap_or_default();
                        !name.iter().any(u8::is_ascii_uppercase)
                            || name.iter().any(u8::is_ascii_lowercase)
                    })
                };
                if name == Some(b"format")
                    && let Some(text) = text.and_then(|text| self.literal(text))
                    && is_sql(text)
                    && varies(text)
                    && !given.is_some_and(|given| self.slice(given).contains_str("quote"))
                    && !self.path.contains_str("migrat")
                {
                    self.mark(Kind::SqlJoined, &[node], None);
                }
            }
            // What fills in an argument of a command line.
            "string_literal" if node.parent().is_some_and(|up| up.kind() == "token_tree") => {
                let before = node.prev_sibling();
                let name = before.and_then(|before| before.prev_sibling());
                let is =
                    |of: Option<Node>, text: &[u8]| of.is_some_and(|of| self.slice(of) == text);
                let attribute = || ancestors(node).any(|up| up.kind() == "attribute_item");
                if is(before, b"=") && is(name, b"env") && attribute() {
                    self.setting(node, Some(node));
                }
            }
            _ => {}
        }
    }

    fn rust_call(&mut self, call: &Call) {
        let first = call.given(0);
        let at = &[call.name][..];
        let of = call.of.rsplit(|&b| b == b':').next().unwrap_or_default();
        match (of, call.called) {
            (b"env", b"var" | b"var_os") => self.setting(call.name, first),
            (b"Command", b"new") => self.rust_program(call),
            (b"fs" | b"fs_err", b"write" | b"rename" | b"copy" | b"hard_link")
            | (b"File", b"create" | b"create_new") => self.mark(Kind::FileWritten, at, None),
            (b"fs" | b"fs_err", b"remove_file" | b"remove_dir" | b"remove_dir_all") => {
                self.mark(Kind::FileDeleted, at, None);
            }
            (b"fs" | b"fs_err", b"set_permissions") => {
                self.mark(Kind::PermissionChanged, at, None);
            }
            (_, b"write" | b"append" | b"create" | b"create_new")
                if call.of.contains_str("OpenOptions")
                    && first.is_some_and(|of| self.slice(of) == b"true") =>
            {
                self.mark(Kind::FileWritten, at, None);
            }
            (_, b"danger_accept_invalid_certs" | b"danger_accept_invalid_hostnames")
                if first.is_some_and(|of| self.slice(of) == b"true") =>
            {
                self.safety_off(call.name, "danger_accept_invalid_certs");
            }
            (b"CorsLayer", b"permissive" | b"very_permissive") => {
                self.safety_off(call.name, "CorsLayer");
            }
            (b"TcpListener" | b"UnixListener", b"bind") => {
                self.mark(Kind::Listens, at, None);
            }
            (b"thread" | b"tokio" | b"task", b"spawn" | b"spawn_blocking") => {
                self.mark(Kind::Background, at, None);
            }
            (b"time", b"interval" | b"interval_at") => self.mark(Kind::Timed, at, None),
            (_, b"route") if call.given.len() == 2 => {
                let path = first.and_then(|node| self.literal(node));
                if let Some(path) = path.filter(|path| path.starts_with(b"/")) {
                    self.route(call, b"", path);
                }
            }
            _ => {}
        }
    }

    fn rust_program(&mut self, call: &Call) {
        // A command line of the program's own is called the same.
        let process = call.of.contains_str("process")
            || (self.says(&["process::Command", "process::{"]) && !self.says(&["clap::"]));
        if !process {
            return;
        }
        let chain = ancestors(call.node)
            .take_while(|up| matches!(up.kind(), "call_expression" | "field_expression"));
        let all = chain.last().unwrap_or(call.node);
        let name = call.given(0).and_then(|of| self.literal(of));
        let line = [&b"\"-c\""[..], b"\"/C\"", b"\"/c\""];
        if name.is_some_and(is_shell) && line.iter().any(|of| self.slice(all).contains_str(of)) {
            self.mark(Kind::Shell, &[call.name], None);
        } else {
            self.program(call, 0);
        }
    }
}

/// What a web framework calls what it routes by.
const METHODS: [&[u8]; 7] = [
    b"GET", b"POST", b"PUT", b"PATCH", b"DELETE", b"HEAD", b"OPTIONS",
];

fn is_string(node: Node) -> bool {
    matches!(
        node.kind(),
        "interpreted_string_literal"
            | "raw_string_literal"
            | "string"
            | "string_literal"
            | "template_string"
    )
}

/// Whether the string `node` has code in it.
fn has_code(node: Node) -> bool {
    let mut walk = node.walk();
    let mut parts = node.named_children(&mut walk);
    parts.any(|of| is_code(&of))
}

/// Whether `node` is the code in a string.
fn is_code(node: &Node) -> bool {
    matches!(node.kind(), "template_substitution" | "interpolation")
}

/// Whether `node` is given something else, or taken away.
fn is_set(node: Node) -> bool {
    node.parent().is_some_and(|up| match up.kind() {
        "assignment_expression" | "assignment" => {
            let left = up.child_by_field_name("left");
            left.is_some_and(|left| left.id() == node.id())
        }
        "unary_expression" => up.child(0).is_some_and(|of| of.kind() == "delete"),
        "delete_statement" => true,
        _ => false,
    })
}

fn is_shell(name: &[u8]) -> bool {
    matches!(
        name.rsplit(|&b| b == b'/').next(),
        Some(b"sh" | b"bash" | b"zsh" | b"dash" | b"fish" | b"cmd" | b"powershell" | b"pwsh")
    )
}

/// Whether what a shell is given says that a command follows.
fn is_command(given: &[u8]) -> bool {
    matches!(
        given,
        b"-c" | b"-lc" | b"-ec" | b"/c" | b"/C" | b"-Command" | b"-command"
    )
}

/// The last name of `of`, in lower case: `app` of `this.app`.
fn last_name(of: &[u8]) -> Vec<u8> {
    let of = of.strip_suffix(b"()").unwrap_or(of);
    let name = of.rsplit(|b| !(b.is_ascii_alphanumeric() || *b == b'_'));
    name.into_iter()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Whether what's called `of` routes requests, in Go.
fn is_router(of: &[u8]) -> bool {
    let name = last_name(of);
    let names = [
        &b"r"[..],
        b"m",
        b"e",
        b"g",
        b"app",
        b"api",
        b"rg",
        b"web",
        b"srv",
        b"server",
    ];
    let has = ["router", "mux", "group", "engine"];
    names.contains(&&*name) || has.iter().any(|of| name.contains_str(of))
}

/// Whether what's called `of` takes requests, in JavaScript.
fn is_server(of: &[u8]) -> bool {
    let name = last_name(of);
    let ends = [&b"app"[..], b"router", b"server", b"fastify", b"hono"];
    ends.iter().any(|end| name.ends_with(end))
}

fn is_response(of: &[u8]) -> bool {
    matches!(&*last_name(of), b"res" | b"resp" | b"response" | b"reply")
}

/// The words that `name` is made of, in lower case.
fn words_of(name: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = vec![Vec::new()];
    let mut last = b' ';
    for (i, &b) in name.iter().enumerate() {
        // The `U` of both `baseUrl` and `APIUrl`.
        let next = name.get(i + 1).is_some_and(u8::is_ascii_lowercase);
        let hump = b.is_ascii_uppercase()
            && (last.is_ascii_lowercase() || (last.is_ascii_uppercase() && next));
        if hump || !b.is_ascii_alphanumeric() {
            out.push(Vec::new());
        }
        if let Some(word) = out.last_mut().filter(|_| b.is_ascii_alphanumeric()) {
            word.push(b.to_ascii_lowercase());
        }
        last = b;
    }
    out.retain(|word| !word.is_empty());
    out
}

/// Whether what's called `name` is where something is talked to, when it's
/// `text`: one that's only called a URL may be there to click.
fn is_address_name(name: &[u8], text: &[u8]) -> bool {
    const IS: [&[u8]; 8] = [
        b"api",
        b"apis",
        b"baseurl",
        b"endpoint",
        b"endpoints",
        b"proxy",
        b"upstream",
        b"webhook",
    ];
    const MAY: [&[u8]; 3] = [b"host", b"uri", b"url"];
    const NOT: [&[u8]; 39] = [
        b"about",
        // Where a browser goes to log in.
        b"auth",
        b"authorize",
        b"blog",
        b"bug",
        b"changelog",
        b"description",
        b"doc",
        b"docs",
        b"documentation",
        b"example",
        b"feedback",
        b"help",
        b"home",
        b"homepage",
        b"href",
        b"icon",
        b"image",
        b"info",
        b"issue",
        b"issues",
        b"learn",
        b"license",
        b"link",
        b"logo",
        b"message",
        // Where a key is to be had.
        b"key",
        b"keys",
        b"namespace",
        b"placeholder",
        b"privacy",
        b"project",
        b"pull",
        b"reference",
        b"schema",
        b"support",
        b"terms",
        b"website",
        b"wiki",
    ];
    let words = words_of(name);
    let has = |of: &[&[u8]]| words.iter().any(|word| of.contains(&&**word));
    let pair = |a: &[u8], b: &[u8]| words.windows(2).any(|of| of[0] == a && of[1] == b);
    let api = ["://api.", "/api/", "/v1/"];
    let is = has(&IS)
        || pair(b"base", b"url")
        || pair(b"token", b"url")
        || has(&MAY) && api.iter().any(|of| text.contains_str(of));
    is && !has(&NOT)
}

/// Whether `call` asks a host for something.
fn is_request(call: &Call) -> bool {
    let name = call.called.to_ascii_lowercase();
    match &*name {
        b"$fetch"
        | b"axios"
        | b"eventsource"
        | b"fetch"
        | b"got"
        | b"ky"
        | b"newrequest"
        | b"newrequestwithcontext"
        | b"ofetch"
        | b"sendbeacon"
        | b"urlopen"
        | b"urlretrieve"
        | b"websocket" => true,
        b"delete" | b"get" | b"head" | b"patch" | b"post" | b"postform" | b"put" | b"request"
        | b"stream" => {
            const ASK: [&[u8]; 10] = [
                b"axios",
                b"client",
                b"fetch",
                b"got",
                b"http",
                b"https",
                b"httpx",
                b"ky",
                b"reqwest",
                b"requests",
            ];
            let of = words_of(&last_name(call.of));
            let whole = last_name(call.of);
            ASK.contains(&&*whole)
                || of.iter().any(|word| ASK.contains(&&**word))
                || whole.ends_with(b"client")
        }
        _ => false,
    }
}

/// The host that `text` is an address at, unless that's made up or no one
/// talks to it.
fn host_of(text: &[u8]) -> Option<&[u8]> {
    const NOT: [&str; 20] = [
        "apache.org",
        "creativecommons.org",
        "docs.",
        "example",
        "gnu.org",
        "help.",
        "json-schema.org",
        "localhost",
        "mozilla.org",
        "opensource.org",
        "openxmlformats.org",
        "ogp.me",
        "schema.org",
        "schemas.",
        "spdx.org",
        "support.",
        "w3.org",
        "xmlsoap.org",
        "xmlns",
        "your",
    ];
    const PAGES: [&str; 11] = [
        "#",
        "/blob/",
        "/blog",
        "/discussions",
        "/docs",
        "/issues",
        "/learn",
        "/pull/",
        "/releases/",
        "/tree/",
        "/wiki",
    ];
    let at = text.find(b"://")?;
    if !matches!(&text[..at], b"http" | b"https" | b"ws" | b"wss") {
        return None;
    }
    let rest = &text[at + 3..];
    if text.iter().any(u8::is_ascii_whitespace) {
        return None;
    }
    let end = (rest.iter()).position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')));
    let (host, after) = rest.split_at(end.unwrap_or(rest.len()));
    let (name, top) = host.rsplit_once_str(".")?;
    let made = !matches!(after.first(), None | Some(b'/' | b'?' | b':'))
        || after.first() == Some(&b':') && !after.get(1).is_some_and(u8::is_ascii_digit);
    let top = top.len() > 1 && top.iter().all(u8::is_ascii_alphabetic);
    let own = [&b".internal"[..], b".invalid", b".local", b".test"];
    let is = !made
        && top
        && !name.is_empty()
        && !NOT.iter().any(|of| host.contains_str(of))
        && !own.iter().any(|end| host.ends_with(end))
        && !PAGES.iter().any(|of| after.contains_str(of));
    is.then_some(host)
}

/// Whether `text` is SQL, and no sentence.
fn is_sql(text: &[u8]) -> bool {
    let mut words = text.fields();
    let (Some(first), Some(second)) = (words.next(), words.next()) else {
        return false;
    };
    let has = |word: &[u8]| text.fields().any(|of| of == word);
    match first {
        b"SELECT" => has(b"FROM"),
        b"INSERT" => second == b"INTO" || second == b"OR",
        b"UPDATE" => has(b"SET"),
        b"DELETE" => second == b"FROM",
        // What changes tables takes their names no other way.
        _ => false,
    }
}

/// Whether `name`, or a line of code, says that it's of a secret.
fn is_secret_name(name: &[u8]) -> bool {
    const IS: [&[u8]; 12] = [
        b"credential",
        b"credentials",
        b"csrf",
        b"nonce",
        b"otp",
        b"passwd",
        b"password",
        b"passwords",
        b"salt",
        b"secret",
        b"secrets",
        b"token",
    ];
    words_of(name).iter().any(|word| IS.contains(&&**word))
}

#[cfg(test)]
mod tests;
