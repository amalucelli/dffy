//! What pins what a project promises to those outside it, told by what a
//! file is and never by what it's called: a description in a format made
//! for that, data that a test reads, and what a package exports by its
//! language's rules. Each is told of a file once, where it first changes.

use gix::bstr::{BStr, ByteSlice};

use super::{Kind, Sign, changed, hash, line_text};
use crate::git::FileDiff;
use crate::navigate::{is_lock, is_test, is_vendored};
use crate::view::Side;

/// [`Kind::ContractDescribed`] of `diff`'s file: Protocol Buffers', Thrift's
/// and Avro's by their extensions, GraphQL's by the types it defines, and
/// `OpenAPI`'s, `AsyncAPI`'s and a JSON Schema's by their top keys. One where
/// a test tool looks for tests is a test's.
pub(super) fn described(diff: &FileDiff) -> Option<Sign> {
    let path: &BStr = diff.change.path.as_ref();
    if is_vendored(path) || is_lock(path) || is_test(path) {
        return None;
    }
    let sides = [&diff.old, &diff.new].map(crate::diff::Text::bytes);
    let is = match &*extension(path) {
        "avsc" | "proto" | "thrift" => true,
        "graphql" | "graphqls" | "gql" => sides.iter().any(|text| defines_types(text)),
        "json" => sides.iter().any(|text| json_describes(text)),
        "yaml" | "yml" => sides.iter().any(|text| yaml_describes(text)),
        _ => false,
    };
    if !is {
        return None;
    }
    first(diff, Kind::ContractDescribed, |_, _| true)
}

/// The extension of the file at `path`, in lower case.
fn extension(path: &BStr) -> String {
    let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let extension = name.rsplit_once_str(".").map_or(&b""[..], |(_, of)| of);
    extension.to_str_lossy().to_lowercase()
}

/// Whether GraphQL `text` defines a schema's types, as a query doesn't.
fn defines_types(text: &[u8]) -> bool {
    const OPENS: [&[u8]; 9] = [
        b"directive @",
        b"enum ",
        b"extend ",
        b"input ",
        b"interface ",
        b"scalar ",
        b"schema ",
        b"type ",
        b"union ",
    ];
    text.lines()
        .any(|line| OPENS.iter().any(|opens| line.starts_with(opens)))
}

/// The keys of a description's top, and the JSON Schema meta-schema that a
/// schema's `$schema` names.
const KEYS: [&str; 3] = ["asyncapi", "openapi", "swagger"];
const META: &str = "json-schema.org";

/// Whether `key`, with `value` after its colon, is a description's: one of
/// [`KEYS`] that holds the version of the format, as `"2.0"`.
fn is_described_by(key: &[u8], value: &[u8]) -> bool {
    let value = value.trim_ascii_start();
    let value = value
        .strip_prefix(b"\"")
        .or_else(|| value.strip_prefix(b"'"))
        .unwrap_or(value);
    KEYS.iter().any(|of| key == of.as_bytes()) && value.first().is_some_and(u8::is_ascii_digit)
}

/// How much of a file its top keys are looked for in: YAML's lines, and
/// all of a JSON file up to that, which is parsed whole.
const HEAD: usize = 16 << 20;

/// Whether JSON `text` has a description's key at its top, or a `$schema`
/// that's a JSON Schema's.
fn json_describes(text: &[u8]) -> bool {
    use serde_json::Value;
    let Some(Value::Object(top)) = (text.len() <= HEAD)
        .then(|| serde_json::from_slice(text).ok())
        .flatten()
    else {
        return false;
    };
    let says =
        |key: &str, of: &dyn Fn(&str) -> bool| top.get(key).and_then(Value::as_str).is_some_and(of);
    let versioned = |value: &str| value.starts_with(|c: char| c.is_ascii_digit());
    KEYS.iter().any(|key| says(key, &versioned)) || says("$schema", &|value| value.contains(META))
}

/// The same, of YAML `text`, whose top keys start their lines.
fn yaml_describes(text: &[u8]) -> bool {
    let text = &text[..text.len().min(HEAD)];
    text.lines().any(|line| {
        let top = !line
            .first()
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'#');
        let Some((key, value)) = line.split_once_str(":").filter(|_| top) else {
            return false;
        };
        let key = key.trim_ascii_end();
        let key = (key.strip_prefix(b"\"")).map_or(key, |of| of.strip_suffix(b"\"").unwrap_or(of));
        is_described_by(key, value) || (key == b"$schema" && value.contains_str(META))
    })
}

/// `kind` at the first line that `diff` changes, of the new side and then
/// of the old, that `counts` takes.
fn first(diff: &FileDiff, kind: Kind, counts: impl Fn(Side, usize) -> bool) -> Option<Sign> {
    for (side, text) in [(Side::New, &diff.new), (Side::Old, &diff.old)] {
        if let Some(line) = changed(diff, side)
            .into_iter()
            .find(|&line| counts(side, line))
        {
            return Some(Sign {
                kind,
                side,
                lines: line..line + 1,
                text: line_text(text, line),
                key: hash(&diff.change.path),
                hunk: 0,
                about: None,
            });
        }
    }
    None
}

/// [`Kind::ContractPinned`] of `diff`'s file, if it's JSON or JSON Lines
/// where a test tool keeps tests: it pins one once a test reads it, which
/// takes all the code. Elsewhere it's the project's own, as a manifest that
/// a test reads is.
pub(super) fn data(diff: &FileDiff) -> Option<Sign> {
    let path: &BStr = diff.change.path.as_ref();
    let json = matches!(&*extension(path), "json" | "jsonl" | "ndjson");
    if !json || !is_test(path) || is_vendored(path) {
        return None;
    }
    first(diff, Kind::ContractPinned, |_, _| true)
}

/// How many lines a list of what's exported has at most.
const LONGEST_LIST: usize = 200;

/// What changes of what the file of `diff`, in `language`, exports, by the
/// language's rules: Go's names that start with a capital outside an
/// `internal` package, a test's or a program's, which is all it takes, and
/// for a Rust module or a JavaScript or TypeScript file, what it declares at
/// its top with `pub` or `export`, and what a `pub use` or an `export` of
/// many names lists: that pins a contract where it's a published package's
/// entry, which takes all its code.
pub(super) fn exports(diff: &FileDiff, language: &str) -> Option<Sign> {
    let path: &BStr = diff.change.path.as_ref();
    if is_vendored(path) {
        return None;
    }
    if language == "go" {
        return go_exports(diff);
    }
    let (declares, lists): (&[&[u8]], &[&[u8]]) = match language {
        "rust" => (&[b"pub "], &[b"pub use "]),
        "typescript" | "tsx" | "javascript" => {
            (&[b"export "], &[b"export {", b"export type {", b"export *"])
        }
        _ => return None,
    };
    first(diff, Kind::ContractExported, |side, line| {
        let text = if side == Side::New {
            &diff.new
        } else {
            &diff.old
        };
        let at = text.line(line);
        if declares.iter().any(|of| at.starts_with(of)) {
            return true;
        }
        // Of a list that goes on over lines, the line it starts on.
        let indented = at.first().is_some_and(u8::is_ascii_whitespace);
        let above = (line.saturating_sub(LONGEST_LIST)..line).rev();
        let opener = above
            .map(|above| text.line(above))
            .find(|above| above.first().is_some_and(|b| !b.is_ascii_whitespace()));
        indented && opener.is_some_and(|above| lists.iter().any(|of| above.starts_with(of)))
    })
}

/// [`exports`] of a Go file: Go's own rules say what other packages see.
fn go_exports(diff: &FileDiff) -> Option<Sign> {
    let path: &BStr = diff.change.path.as_ref();
    let mut folders = path.split(|&b| b == b'/');
    folders.next_back();
    let internal = folders.any(|folder| folder == b"internal");
    let program = [&diff.old, &diff.new]
        .iter()
        .any(|text| text.bytes().lines().any(|line| line == b"package main"));
    if internal || program || path.ends_with(b"_test.go") {
        return None;
    }
    first(diff, Kind::ContractExported, |side, line| {
        let text = if side == Side::New {
            &diff.new
        } else {
            &diff.old
        };
        go_declares_exported(text, line)
    })
}

/// Whether line `line` of Go `text` declares a name other packages see: a
/// function, a type, a variable or a constant at the top, a method of a
/// type they see, or one of a group of them.
fn go_declares_exported(text: &crate::diff::Text, line: usize) -> bool {
    let at = text.line(line);
    let exported = |name: &[u8]| name.first().is_some_and(u8::is_ascii_uppercase);
    let word = |rest: &[u8]| -> Vec<u8> {
        let rest = rest.trim_ascii_start();
        let end = (rest.iter())
            .position(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
            .unwrap_or(rest.len());
        rest[..end].to_vec()
    };
    if let Some(rest) = at.strip_prefix(b"func ") {
        let Some(rest) = rest.strip_prefix(b"(") else {
            return exported(&word(rest));
        };
        // The receiver's type, past its name and a pointer.
        let close = rest.find_byte(b')').unwrap_or(rest.len());
        let receiver = rest[..close].trim_ascii();
        let ty = receiver
            .rsplit(|&b| b == b' ' || b == b'*')
            .next()
            .unwrap_or_default();
        let ty = ty.split(|&b| b == b'[').next().unwrap_or_default();
        return exported(ty) && exported(&word(&rest[(close + 1).min(rest.len())..]));
    }
    for opens in [&b"type "[..], b"var ", b"const "] {
        if let Some(rest) = at.strip_prefix(opens) {
            return exported(&word(rest));
        }
    }
    // One of a group, `const (` and the like, which is no type's body.
    if !at.first().is_some_and(u8::is_ascii_whitespace) {
        return false;
    }
    let above = (line.saturating_sub(LONGEST_LIST)..line).rev();
    let opener = above
        .map(|above| text.line(above))
        .find(|above| above.first().is_some_and(|b| !b.is_ascii_whitespace()));
    let grouped = opener.is_some_and(|above| {
        [&b"const ("[..], b"var (", b"type ("]
            .iter()
            .any(|of| above.starts_with(of))
    });
    grouped && exported(&word(at))
}
