//! Where code may name a definition from, by its language's rules of who
//! sees what: Rust's `pub` and its forms, Go's capitals, a script's exports,
//! the `private` of the languages with classes, C's `static`. What a
//! language doesn't enforce, such as Python's `_`, is seen anywhere.

use gix::bstr::ByteSlice;

use super::Half;
use crate::highlight::{DefinitionKind, Shape, is_function};

/// Where code may name a definition from. Each is narrower than the one
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Seen {
    /// Wherever its file is.
    #[default]
    Anywhere,
    /// Rust's `pub(crate)` and `pub(in …)`: its crate.
    Crate,
    /// Rust's `pub(super)`: the module its module is in, and those in that.
    Parent,
    /// Rust's private: its module and those in it.
    Module,
    /// Go's lowercase names, Java's package-private: its package.
    Package,
    /// Its file alone: a module script's name it doesn't export, a member
    /// that's `private`, C's `static`, Zig's without `pub`, Elixir's `defp`.
    File,
}

/// What a side's text says of all its definitions' visibility, read once.
pub(super) struct Sides {
    /// A script with imports or exports is a module, whose names are its
    /// own. One without shares them with every other script.
    module: bool,
    /// The names a script exports by a list or as its default.
    exported: Vec<Vec<u8>>,
    /// C# with a `partial` type, whose `private` members its other files
    /// see.
    partial: bool,
}

impl Sides {
    pub(super) fn of(half: &Half) -> Self {
        let text = half.text.bytes();
        let script = matches!(&*half.language, "javascript" | "typescript" | "tsx");
        let mut exported = Vec::new();
        let mut module = false;
        if script {
            for line in text.lines() {
                let line = line.trim_start();
                module |= line.starts_with(b"import ") || line.starts_with(b"export ");
                if let Some(rest) = line.strip_prefix(b"export default ") {
                    exported.push(word(rest).to_vec());
                } else if let Some(list) = line.strip_prefix(b"export {") {
                    let list = list.split_str("}").next().unwrap_or_default();
                    for item in list.split_str(",") {
                        let name = item.split_str(" as ").next().unwrap_or_default();
                        exported.push(name.trim().to_vec());
                    }
                }
                module |= line.starts_with(b"module.exports") || line.starts_with(b"exports.");
            }
            // CommonJS names what it exports anywhere in its object.
            if let Some(at) = text.find("module.exports") {
                let rest = &text[at..];
                exported.extend((rest.split(|b| !is_word_byte(*b))).map(<[u8]>::to_vec));
            }
        }
        Self {
            module,
            exported,
            partial: &*half.language == "csharp" && text.find("partial ").is_some(),
        }
    }
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The word `text` starts with, past `function`, `class` and `async`.
fn word(text: &[u8]) -> &[u8] {
    let mut rest = text;
    for skip in [&b"async "[..], b"function ", b"function* ", b"class "] {
        rest = rest.strip_prefix(skip).unwrap_or(rest).trim_start();
    }
    let end = rest
        .iter()
        .position(|b| !is_word_byte(*b))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Where definition `i` of `half` is seen from, `seen` having the
/// definitions' around it; `sides` is what the side says of them all.
pub(super) fn seen(half: &Half, sides: &Sides, seen: &[Seen], i: usize) -> Seen {
    let s = &half.shapes[i];
    let around = s.around.map(|a| (&half.shapes[a], seen[a]));
    let line = half.text.line(s.named).trim_ascii_start();
    match &*half.language {
        "rust" => rust(s, around, line),
        "go" => {
            let public = s.name.starts_with(|c: char| c.is_uppercase());
            if public {
                Seen::Anywhere
            } else {
                Seen::Package
            }
        }
        "javascript" | "typescript" | "tsx" => {
            let before = before_name(line, &s.name);
            if s.name.starts_with('#') || has_word(before, b"private") {
                return Seen::File;
            }
            let top = around.is_none_or(|(a, _)| a.kind == DefinitionKind::Module);
            let text = half.text.bytes();
            let above = &text[s.leading..half.text.offset(s.named).max(s.leading)];
            let exports = text[s.bytes.start..].starts_with(b"export")
                || line.starts_with(b"export ")
                || above.find("export").is_some()
                || sides.exported.iter().any(|name| name == s.name.as_bytes());
            if top && sides.module && !exports && s.kind != DefinitionKind::Reexport {
                Seen::File
            } else {
                Seen::Anywhere
            }
        }
        "java" | "kotlin" | "scala" | "swift" | "php" | "csharp" => {
            let before = before_name(line, &s.name);
            let private = has_word(before, b"private") || has_word(before, b"fileprivate");
            // `private[pkg]` is seen in the package named.
            if private && !before.contains_str("private[") {
                let partial = &*half.language == "csharp" && sides.partial;
                return if partial { Seen::Anywhere } else { Seen::File };
            }
            if &*half.language == "java" && is_package_private(s, around, before) {
                return Seen::Package;
            }
            Seen::Anywhere
        }
        "c" | "cpp" => {
            let header = super::is_header(half.path);
            let file_level = s.container.is_none() && around.is_none();
            let is_static = line.starts_with(b"static ")
                || line.starts_with(b"inline static ")
                || line.starts_with(b"static inline ");
            if file_level && is_static && !header {
                Seen::File
            } else {
                Seen::Anywhere
            }
        }
        "zig" => {
            let top = s.container.is_none() && around.is_none();
            if top && !line.starts_with(b"pub ") && !line.starts_with(b"export ") {
                Seen::File
            } else {
                Seen::Anywhere
            }
        }
        "elixir" if line.starts_with(b"defp ") || line.starts_with(b"defmacrop ") => Seen::File,
        _ => Seen::Anywhere,
    }
}

/// Rust's rules: an item's own `pub`, a trait's items and an enum's variants
/// as their trait or enum, and what implements a trait wherever that is.
fn rust(s: &Shape, around: Option<(&Shape, Seen)>, line: &[u8]) -> Seen {
    let inherits = around.filter(|(a, _)| {
        matches!(a.kind, DefinitionKind::Enum | DefinitionKind::Trait)
            || (s.implements && a.kind == DefinitionKind::Trait)
    });
    if let Some((_, seen)) = inherits {
        return seen;
    }
    if s.implements || s.kind == DefinitionKind::Macro {
        // A macro is seen by where its definition is in the text, or
        // anywhere it's exported to: not by `pub`.
        return Seen::Anywhere;
    }
    // Attributes may share its line.
    let mut line = line;
    while let Some(rest) = line.strip_prefix(b"#[") {
        let end = rest.find_byte(b']').map_or(rest.len(), |at| at + 1);
        line = rest[end..].trim_ascii_start();
    }
    let Some(rest) = line.strip_prefix(b"pub") else {
        return Seen::Module;
    };
    if rest.first().is_some_and(u8::is_ascii_whitespace) {
        return Seen::Anywhere;
    }
    let Some(inner) = rest.strip_prefix(b"(") else {
        return Seen::Module;
    };
    let inner = inner
        .split(|&b| b == b')')
        .next()
        .unwrap_or_default()
        .trim_ascii();
    match inner {
        b"super" => Seen::Parent,
        b"self" => Seen::Module,
        _ => Seen::Crate,
    }
}

/// Whether a Java definition with `before` its name on its line has no
/// access modifier where that means its package alone: a class's member or
/// a type at the file's top. An interface's members are public, and so are
/// an enum's constants.
fn is_package_private(s: &Shape, around: Option<(&Shape, Seen)>, before: &[u8]) -> bool {
    let modified = [&b"public"[..], b"protected", b"private"]
        .iter()
        .any(|word| has_word(before, word));
    let placed = match around {
        None => s.container.is_none(),
        Some((a, _)) => {
            a.kind == DefinitionKind::Class
                && (is_function(s.kind) || s.kind == DefinitionKind::Field)
        }
    };
    !modified && placed && s.kind != DefinitionKind::Enumerator
}

/// What's before `name` on `line`, or all of it.
fn before_name<'a>(line: &'a [u8], name: &str) -> &'a [u8] {
    let name = name.strip_prefix('#').unwrap_or(name);
    line.find(name.as_bytes()).map_or(line, |at| &line[..at])
}

/// Whether `text` has `word` as a whole word.
fn has_word(text: &[u8], word: &[u8]) -> bool {
    text.split(|b| !is_word_byte(*b)).any(|w| w == word)
}

/// Whether a definition seen from `seen` is one other files may use as the
/// language exports it: Rust's `pub`, a script's export, Go's capitals, and
/// what Python doesn't mark as its file's own with a `_`.
pub(super) fn exports(half: &Half, s: &Shape, seen: Seen) -> bool {
    match &*half.language {
        "python" => !s.name.starts_with('_'),
        "c" | "cpp" => seen == Seen::Anywhere && super::is_header(half.path),
        _ => seen == Seen::Anywhere,
    }
}
