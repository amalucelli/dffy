//! What a file's code names things by, as its language's rules say: where
//! the file is (its module, its package), what it imports, and what it gives
//! on of another file's. A use of a name is pinned by it to the whole names
//! it may be, so that [`super::Uses`] tells which definition it is where the
//! language makes that known, and matches by name only where it doesn't.
//!
//! It reads the file's text alone, as go to definition's import readers do,
//! with no other file and no index: whole names are compared once every
//! file of the diff is in.
//!
//! What each language pins:
//!
//! - Rust: `use` paths, globs among them, `crate::`, `self::` and `super::`
//!   paths, the file's own module by Cargo's layout, `Self::` and `self.` of
//!   the type it's in. A name alone that nothing imports, in a file with no
//!   glob import, is the file's own. A path from the code's own crate leads
//!   to another only through a re-export.
//! - JavaScript, TypeScript and TSX: imports and `require` of relative
//!   files, a namespace's members, `this.`; a module's names alone are its
//!   own. A package's import is matched by name: it may be a workspace's.
//! - Python: `import` and `from … import`, a module's members, `self.`.
//! - Go: a package's members by its import path; a name alone is its
//!   package's.
//! - Java and Kotlin: imported types and their members, the file's own
//!   package.

use gix::bstr::{BStr, ByteSlice};
use rustc_hash::{FxHashMap, FxHasher};
use std::hash::Hasher as _;

use super::hash;
use crate::navigate::{aliased_uses, go_aliased_imports, is_package, quoted_after, statement};

/// A whole name, by its segments' [`hash`]es: the first says where it's
/// from (a crate's root, a file's module, a package), the rest the modules,
/// the types and the name in it.
pub(super) type Path = Box<[u32]>;

/// The [`hash`] of a whole name's segments, in order.
pub(super) fn key(path: &[u32]) -> u64 {
    let mut hasher = FxHasher::default();
    for &segment in path {
        hasher.write_u32(segment);
    }
    hasher.finish()
}

/// The segment that stands for all that a glob import or export gives.
pub(super) fn star() -> u32 {
    hash(b"*")
}

/// What a use of a name is pinned to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Pin {
    /// Written alone where nothing imports it: what its file defines (in Go
    /// its package), a local, or what the language has built in. Nothing of
    /// another file. In Rust, only what's in its inline modules, whose
    /// names' [`key`] `module` is.
    Here { module: u64 },
    /// The standard library's, or another package's: nothing of the
    /// repository.
    Outside,
    /// Reached through a value, which no import or module is: a member of
    /// something, never what a file has at its top.
    Member,
    /// One of these whole names.
    Named {
        paths: Box<[Path]>,
        otherwise: Otherwise,
        /// It's of another package than its file's, as a Go package's
        /// member is.
        foreign: bool,
        /// It's reached through a module or a package: no type's member.
        in_module: bool,
    },
}

/// What a [`Pin::Named`] use is of a definition none of whose names it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Otherwise {
    /// It may be it still, through what isn't read: it's matched by name.
    ByName,
    /// It isn't, where the first segment is a file of the diff, whose
    /// re-exports are read: the name is that file's own.
    NotIfKnown,
    /// It isn't: the language has no other way to it.
    Not,
    /// It isn't if it's of another Rust crate: the name starts in the
    /// code's own, where only a re-export of the diff's leads elsewhere.
    NotInOtherCrate,
}

/// What an import gives a name.
#[derive(Debug, Clone)]
enum Imported {
    /// The whole names it may be.
    Names {
        paths: Vec<Vec<u32>>,
        otherwise: Otherwise,
        /// It's a module, or a package, whose members are reached through
        /// it.
        module: bool,
    },
    Outside,
}

impl Imported {
    /// What a script's import that leads `to` gives, of the name `original`
    /// there, or none for a module's.
    fn led(to: &Led, original: Option<&[u8]>) -> Self {
        // A package may be one of the repository's, as a workspace's are.
        let Led::File(to) = to else {
            return Self::Names {
                paths: Vec::new(),
                otherwise: Otherwise::ByName,
                module: original.is_none(),
            };
        };
        let mut path = to.clone();
        path.extend(original.map(hash));
        Self::Names {
            paths: vec![path],
            otherwise: Otherwise::NotIfKnown,
            module: original.is_none(),
        }
    }
}

/// The use made of a name, as [`Scope::pin`] reads it.
pub(super) struct Site<'a> {
    pub(super) word: &'a [u8],
    pub(super) before: &'a [u8],
    /// The type the code it's in is of, and the modules and types that's
    /// in, the outermost first.
    pub(super) container: Option<&'a str>,
    pub(super) within: &'a [Box<str>],
    /// The code it's in is an inline module.
    pub(super) module: Option<&'a str>,
}

/// A file's naming: where it is, what it imports and re-exports, and the
/// pins of its uses.
#[derive(Debug, Default)]
pub(super) struct Scope {
    /// Where its definitions are, each as the first segments of their whole
    /// names: one, or a script's `index` that's its folder too.
    pub(super) homes: Box<[Path]>,
    /// The package its language says a definition seen in its package alone
    /// is seen in: Go's folder, Java's declared package, Rust's crate.
    pub(super) package: Option<u32>,
    /// Rust: the module the file is, a crate's root and the modules down to
    /// it.
    pub(super) module: Option<Path>,
    /// What it gives on under another whole name, as a re-export does: that
    /// name, and the one it is.
    pub(super) aliases: Box<[(Path, Path)]>,
    /// A script's default export's name.
    pub(super) default: Option<u32>,
    /// The pins its uses have, by [`super::Mention`]'s number less one.
    pub(super) pins: Box<[Pin]>,
    /// It's Rust.
    pub(super) rust: bool,
}

/// [`Scope`] while it's read.
pub(super) struct Reading<'a> {
    language: &'a str,
    homes: Vec<Vec<u32>>,
    package: Option<u32>,
    module: Option<Vec<u32>>,
    imports: FxHashMap<&'a [u8], Imported>,
    /// It imports all of something, so a name alone may be from there.
    globs: bool,
    /// What Rust's glob imports import all of, where that's known.
    everything: Vec<Vec<u32>>,
    /// Its names are its own: a script with imports or exports, any file of
    /// most languages.
    own: bool,
    aliases: Vec<(Path, Path)>,
    default: Option<u32>,
    pins: Vec<Pin>,
    numbers: FxHashMap<Pin, u16>,
}

/// A Rust file's crate's root, the modules down to the file, and the crate
/// whose `pub(crate)` it sees.
type Placed<'p> = (Vec<u8>, Vec<&'p [u8]>, Vec<u8>);

/// Where Rust file `path` is by Cargo's layout: its crate's root (a
/// package's `src`, a binary's, a test's, a benchmark's or an example's)
/// with the modules down to it, and the crate whose `pub(crate)` it sees.
/// `None` for a file Cargo doesn't place.
fn rust_module(path: &[u8]) -> Option<Placed<'_>> {
    let parts: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
    // The first: a module may be called `tests`.
    let at = (0..parts.len().saturating_sub(1))
        .find(|&i| matches!(parts[i], b"src" | b"tests" | b"benches" | b"examples"))?;
    let joined = |upto: usize| parts[..upto].join(&b'/');
    let stem = |name: &[u8]| -> Vec<u8> { name.strip_suffix(b".rs").unwrap_or(name).to_vec() };
    let rest = &parts[at + 1..];
    let (root, inside, krate): (Vec<u8>, &[&[u8]], Vec<u8>) = match (parts[at], rest) {
        (b"src", [b"bin", file]) | (b"tests" | b"benches" | b"examples", [file]) => {
            let mut root = joined(at + 1 + usize::from(parts[at] == b"src"));
            root.push(b'/');
            root.extend(stem(file));
            let krate = if parts[at] == b"src" {
                root.clone()
            } else {
                joined(at + 1)
            };
            (root, &[], krate)
        }
        (b"src", [b"bin", _, inside @ ..]) => {
            let root = joined(at + 3);
            (root.clone(), inside, root)
        }
        (b"src", inside) => (joined(at + 1), inside, joined(at + 1)),
        (_, [_, inside @ ..]) => (joined(at + 2), inside, joined(at + 1)),
        _ => return None,
    };
    let mut segments: Vec<&[u8]> = inside.to_vec();
    // A binary's, a test's or an example's own file is its crate's root.
    if let Some(last) = segments.pop() {
        let last = last.strip_suffix(b".rs")?;
        let root_file = segments.is_empty() && matches!(last, b"lib" | b"main");
        if last != b"mod" && !root_file {
            segments.push(last);
        }
    }
    Some((root, segments, krate))
}

/// The folder of `path`, without its trailing `/`.
fn folder(path: &[u8]) -> &[u8] {
    path.rfind_byte(b'/').map_or(&b""[..], |at| &path[..at])
}

/// `spec` under folder `base`, with `.` and `..` worked out; `None` when it
/// leaves the root.
fn joined(base: &[u8], spec: &[u8]) -> Option<Vec<u8>> {
    let mut parts: Vec<&[u8]> = base
        .split(|&b| b == b'/')
        .filter(|p| !p.is_empty())
        .collect();
    for part in spec.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join(&b'/'))
}

/// The files Python module `module` may be from one in folder `dir`, as go
/// to definition finds them, and whether it's one alone: a relative one's,
/// or an absolute one's under each folder above, a `src/` or a `lib/`.
fn python_places(dir: &[u8], module: &[u8]) -> (Vec<Vec<u32>>, bool) {
    let dots = module.iter().take_while(|&&b| b == b'.').count();
    let name = module[dots..].replace(b".", b"/");
    let at = |stem: &[u8]| vec![hash(&[b"python:", stem].concat())];
    if dots > 0 {
        let mut base = dir;
        for _ in 1..dots {
            base = folder(base);
        }
        let stem = match (base.is_empty(), name.is_empty()) {
            (_, true) => base.to_vec(),
            (true, false) => name,
            (false, false) => [base, b"/", &name].concat(),
        };
        return (vec![at(&stem)], true);
    }
    let mut out = Vec::new();
    let mut base = Some(dir);
    while let Some(here) = base {
        for under in [&b""[..], b"src/", b"lib/"] {
            let stem = if here.is_empty() {
                [under, &name[..]].concat()
            } else {
                [here, b"/", under, &name].concat()
            };
            out.push(at(&stem));
        }
        base = (!here.is_empty()).then(|| folder(here));
    }
    (out, false)
}

/// Python source `text`'s `import` and `from` statements, each on a line
/// of its own: a parenthesized list over lines joined, comments left out.
fn python_imports(text: &[u8]) -> Vec<Vec<u8>> {
    let uncommented =
        |line: &[u8]| -> Vec<u8> { line[..line.find_byte(b'#').unwrap_or(line.len())].to_vec() };
    let lines: Vec<&[u8]> = text.lines().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < lines.len() {
        let first = lines[i].trim_start();
        i += 1;
        if !(first.starts_with(b"import ") || first.starts_with(b"from ")) {
            continue;
        }
        let mut line = uncommented(first);
        if line.contains(&b'(') {
            while i < lines.len() && !line.contains(&b')') && line.len() < 16 << 10 {
                line.push(b' ');
                line.extend_from_slice(&uncommented(lines[i].trim()));
                i += 1;
            }
        }
        line.retain(|&b| b != b'(' && b != b')');
        out.push(line);
    }
    out
}

/// Where a script's import leads.
enum Led {
    /// A package's, which only a manifest tells is the repository's or not.
    Package,
    /// A file of the repository, by its home.
    File(Vec<u32>),
}

/// Where script import specifier `spec`, of a script in folder `dir`,
/// leads: none for an alias only a build knows.
fn script_place(dir: &[u8], spec: &[u8]) -> Option<Led> {
    if is_package(spec) {
        return Some(Led::Package);
    }
    if !(spec.starts_with(b"./") || spec.starts_with(b"../")) {
        return None;
    }
    let file = joined(dir, spec)?;
    Some(Led::File(vec![hash(
        &[b"script:", script_stem(&file)].concat(),
    )]))
}

/// The name an `export default` exports, of what's after it: past `async`,
/// `function` and `class`.
fn default_name(rest: &[u8]) -> Option<&[u8]> {
    let name = ["async ", "function* ", "function ", "class "]
        .iter()
        .fold(rest.trim_start(), |n, skip| {
            n.strip_prefix(skip.as_bytes()).unwrap_or(n).trim_start()
        });
    let end = name
        .iter()
        .position(|&b| !is_word_byte(b))
        .unwrap_or(name.len());
    (end > 0).then(|| &name[..end])
}

/// A script's path without the extension its imports may leave off.
fn script_stem(path: &[u8]) -> &[u8] {
    const EXTENSIONS: &[&[u8]] = &[
        b".d.ts", b".ts", b".tsx", b".js", b".jsx", b".mjs", b".cjs", b".mts", b".cts",
    ];
    (EXTENSIONS.iter())
        .find_map(|e| path.strip_suffix(*e))
        .unwrap_or(path)
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// `word`'s bytes in `text`, which outlive the import read: the first time
/// `text` has it whole.
fn word_in<'t>(text: &'t [u8], word: &[u8]) -> Option<&'t [u8]> {
    let whole = |at: &usize| {
        let end = at + word.len();
        (*at == 0 || !is_word_byte(text[at - 1])) && text.get(end).is_none_or(|&b| !is_word_byte(b))
    };
    let at = text.find_iter(word).find(whole)?;
    Some(&text[at..at + word.len()])
}

/// The word `text` ends with.
fn last_word(text: &[u8]) -> &[u8] {
    let start = text
        .iter()
        .rposition(|&b| !is_word_byte(b))
        .map_or(0, |at| at + 1);
    &text[start..]
}

/// The segments of the Rust path that `before` a name ends with, each
/// before a `::`: `None` past a type's arguments or a qualified type,
/// whose path isn't the code's alone.
fn path_before(before: &[u8]) -> Option<Vec<&[u8]>> {
    let mut segments = Vec::new();
    let mut rest = before;
    while let Some(left) = rest.strip_suffix(b"::") {
        if left.ends_with(b">") {
            return None;
        }
        let word = last_word(left);
        if word.is_empty() {
            return None;
        }
        segments.push(word);
        rest = &left[..left.len() - word.len()];
    }
    segments.reverse();
    Some(segments)
}

/// The receiver a member is reached through, as `before` it ends: the word
/// before its `.`, when that's no member itself.
fn receiver(before: &[u8]) -> Option<&[u8]> {
    let left = before.strip_suffix(b".")?;
    let left = left.strip_suffix(b"?").unwrap_or(left);
    let word = last_word(left);
    let ahead = &left[..left.len() - word.len()];
    let plain = !(ahead.ends_with(b".") || ahead.ends_with(b"?.") || ahead.ends_with(b"->"));
    (!word.is_empty() && plain && !word[0].is_ascii_digit()).then_some(word)
}

/// The first of the words a member reached through members is after, as
/// `before` it ends in `a.b.`: `a`. `None` where a call or an index is on
/// the way, or a word isn't plain, whose value can't be told from here.
fn chain_head(before: &[u8]) -> Option<&[u8]> {
    let mut rest = before.strip_suffix(b".")?;
    loop {
        let word = last_word(rest);
        if word.is_empty() || word[0].is_ascii_digit() {
            return None;
        }
        rest = &rest[..rest.len() - word.len()];
        match rest.strip_suffix(b".") {
            Some(left) if !left.ends_with(b".") => rest = left.strip_suffix(b"?").unwrap_or(left),
            Some(_) => return None,
            None => return Some(word),
        }
    }
}

fn segments(path: &[&[u8]]) -> Vec<u32> {
    path.iter().map(|s| hash(s)).collect()
}

impl<'a> Reading<'a> {
    /// The naming of the file at `path`, of `text` in `language`.
    pub(super) fn of(path: &'a BStr, text: &'a [u8], language: &'a str) -> Self {
        let mut out = Self {
            language,
            homes: Vec::new(),
            package: None,
            module: None,
            imports: FxHashMap::default(),
            globs: false,
            everything: Vec::new(),
            own: true,
            aliases: Vec::new(),
            default: None,
            pins: Vec::new(),
            numbers: FxHashMap::default(),
        };
        match language {
            "rust" => out.rust(path, text),
            "javascript" | "typescript" | "tsx" => out.script(path, text),
            "python" => out.python(path, text),
            "go" => out.go(path, text),
            "java" | "kotlin" => out.jvm(text),
            _ => out.own = false,
        }
        out
    }

    fn rust(&mut self, path: &[u8], text: &'a [u8]) {
        // Outside Cargo's layout what module the file is isn't known, nor so
        // what its paths are: its names are matched by name.
        let Some((root, inside, krate)) = rust_module(path) else {
            self.own = false;
            return;
        };
        let mut module = vec![hash(&[b"rust:", &root[..]].concat())];
        module.extend(segments(&inside));
        self.package = Some(hash(&[b"crate:", &krate[..]].concat()));
        self.homes.push(module.clone());
        for (path, alias) in aliased_uses(text) {
            let path: Vec<&[u8]> = path.iter().map(|s| s.as_slice()).collect();
            let (name, path) = match path.split_last() {
                Some((&b"*", parent)) => {
                    self.globs = true;
                    if let Some((to, _)) = self.rust_path(&module, &[], parent) {
                        let mut from = module.clone();
                        from.push(star());
                        self.aliases.push((from.into(), to.clone().into()));
                        self.everything.push(to);
                    }
                    continue;
                }
                Some((&b"self", parent)) => match parent.last() {
                    Some(&name) => (name, parent),
                    None => continue,
                },
                Some((&last, _)) => (last, &path[..]),
                None => continue,
            };
            let name: &[u8] = alias.as_deref().map_or(name, |alias| alias.as_slice());
            let Some(name) = word_in(text, name) else {
                continue;
            };
            match self.rust_path(&module, &[], path) {
                Some((to, otherwise)) => {
                    let mut from = module.clone();
                    from.push(hash(name));
                    self.aliases.push((from.into(), to.clone().into()));
                    self.imports.insert(
                        name,
                        Imported::Names {
                            paths: vec![to],
                            otherwise,
                            module: false,
                        },
                    );
                }
                None => {
                    self.imports.insert(name, Imported::Outside);
                }
            }
        }
        self.module = Some(module);
    }

    /// The whole name Rust path `path` is in a file of `module`, from code in
    /// the modules `within` there, and what it is of a definition that hasn't
    /// that name: one of another crate isn't, where the path starts in its
    /// own (`crate::`, `self::`, `super::`), and may be else, through a
    /// crate the path names first. `None` for the standard library's.
    fn rust_path(
        &self,
        module: &[u32],
        within: &[u32],
        path: &[&[u8]],
    ) -> Option<(Vec<u32>, Otherwise)> {
        let (&first, rest) = path.split_first()?;
        let mut here = module.to_vec();
        here.extend_from_slice(within);
        let (mut out, otherwise) = match first {
            b"crate" => (vec![module[0]], Otherwise::NotInOtherCrate),
            b"self" => (here, Otherwise::NotInOtherCrate),
            b"super" => {
                let ups = path.iter().take_while(|s| **s == b"super").count();
                let keep = here.len().checked_sub(ups).filter(|&n| n >= 1)?;
                here.truncate(keep);
                let mut out = here;
                out.extend(segments(&path[ups..]));
                return Some((out, Otherwise::NotInOtherCrate));
            }
            b"std" | b"core" | b"alloc" | b"proc_macro" | b"test" => return None,
            _ => match self.imports.get(first) {
                Some(Imported::Names {
                    paths, otherwise, ..
                }) if paths.len() == 1 => (paths[0].clone(), *otherwise),
                Some(Imported::Outside) => return None,
                _ => {
                    here.push(hash(first));
                    (here, Otherwise::ByName)
                }
            },
        };
        out.extend(segments(rest));
        Some((out, otherwise))
    }

    fn script(&mut self, path: &[u8], text: &'a [u8]) {
        let stem = script_stem(path);
        self.homes.push(vec![hash(&[b"script:", stem].concat())]);
        if let Some(dir) = stem.strip_suffix(b"/index") {
            self.homes.push(vec![hash(&[b"script:", dir].concat())]);
        }
        self.own = false;
        let home = self.homes[0].clone();
        let dir = folder(path);
        let mut at = 0;
        for line in text.lines_with_terminator() {
            let start = at;
            at += line.len();
            let trimmed = line.trim_start();
            let is_import = trimmed.starts_with(b"import ") || trimmed.starts_with(b"import{");
            let is_export = trimmed.starts_with(b"export ");
            self.own |= is_import || is_export;
            if let Some(rest) = trimmed.strip_prefix(b"export default ") {
                self.default = default_name(rest).map(hash).or(self.default);
            }
            if !(is_import || is_export) {
                continue;
            }
            let offset = start + (line.len() - trimmed.len());
            // Past `import` or `export`.
            let body = statement(&text[offset + 6..]);
            let Some(from_at) = memchr::memmem::rfind(body, b"from") else {
                continue;
            };
            let Some(spec) = quoted_after(&body[from_at..], &[b"from"]).first().copied() else {
                continue;
            };
            let clause = body[..from_at].trim();
            let clause = clause.strip_prefix(b"type ").unwrap_or(clause);
            let to = script_place(dir, spec);
            for (name, original) in script_clause(clause) {
                if is_export {
                    // `export … from` gives the other file's under its name.
                    let Some(Led::File(to)) = &to else {
                        continue;
                    };
                    let mut from = home.clone();
                    let mut target = to.clone();
                    match original {
                        Some(original) => {
                            from.push(hash(name));
                            target.push(hash(original));
                        }
                        None if name == b"*" => from.push(star()),
                        None => continue,
                    }
                    self.aliases.push((from.into(), target.into()));
                    continue;
                }
                let Some(name) = word_in(text, name) else {
                    continue;
                };
                let Some(to) = &to else {
                    continue;
                };
                self.imports.insert(name, Imported::led(to, original));
            }
        }
        self.required(dir, text);
    }

    /// Reads `const x = require("./m")` and `const { a: b } = require("./m")`
    /// of `text`, a script in folder `dir`.
    fn required(&mut self, dir: &[u8], text: &'a [u8]) {
        for at in memchr::memmem::find_iter(text, b"require(") {
            let line = &text[..at];
            let left = &line[memchr::memrchr(b'\n', line).map_or(0, |i| i + 1)..];
            let Some(eq) = memchr::memrchr(b'=', left) else {
                continue;
            };
            let lhs = left[..eq].trim();
            let lhs = ["const ", "let ", "var "]
                .iter()
                .find_map(|k| lhs.strip_prefix(k.as_bytes()))
                .unwrap_or(lhs);
            let Some(spec) = quoted_after(statement(&text[at..]), &[b"require"])
                .first()
                .copied()
            else {
                continue;
            };
            let Some(to) = script_place(dir, spec) else {
                continue;
            };
            self.own = true;
            let names: Vec<(&[u8], Option<&[u8]>)> = match lhs.strip_prefix(b"{") {
                Some(inner) => {
                    let inner = inner.strip_suffix(b"}").unwrap_or(inner);
                    (inner.split_str(","))
                        .map(|item| match item.split_once_str(":") {
                            Some((a, b)) => (b.trim(), Some(a.trim())),
                            None => (item.trim(), Some(item.trim())),
                        })
                        .collect()
                }
                None => vec![(lhs, None)],
            };
            for (name, original) in names {
                let Some(name) = word_in(text, name) else {
                    continue;
                };
                self.imports.insert(name, Imported::led(&to, original));
            }
        }
    }

    fn python(&mut self, path: &[u8], text: &'a [u8]) {
        let stem = (path.strip_suffix(b".py"))
            .or_else(|| path.strip_suffix(b".pyi"))
            .unwrap_or(path);
        let stem = stem.strip_suffix(b"/__init__").unwrap_or(stem);
        self.homes.push(vec![hash(&[b"python:", stem].concat())]);
        let home = self.homes[0].clone();
        let dir = folder(path);
        let places = |module: &[u8]| python_places(dir, module);
        for line in python_imports(text) {
            if let Some(rest) = line.strip_prefix(b"import ") {
                for item in rest.split_str(",") {
                    let mut parts = item.fields();
                    let Some(module) = parts.next() else { continue };
                    let first = module.split(|&b| b == b'.').next().unwrap_or(module);
                    let (name, module) =
                        if let (Some(b"as"), Some(alias)) = (parts.next(), parts.next()) {
                            (alias, module)
                        } else {
                            (first, first)
                        };
                    let Some(name) = word_in(text, name) else {
                        continue;
                    };
                    let (paths, one) = places(module);
                    self.imports.insert(
                        name,
                        Imported::Names {
                            paths,
                            otherwise: if one {
                                Otherwise::NotIfKnown
                            } else {
                                Otherwise::ByName
                            },
                            module: true,
                        },
                    );
                }
            } else if let Some(rest) = line.strip_prefix(b"from ")
                && let Some((module, names)) = rest.split_once_str(" import ")
            {
                let (stems, one) = places(module.trim());
                for item in names.split_str(",") {
                    let mut parts = item.fields();
                    let Some(original) = parts.next() else {
                        continue;
                    };
                    if original == b"*" {
                        self.globs = true;
                        for to in &stems {
                            let mut from = home.clone();
                            from.push(star());
                            self.aliases.push((from.into(), to.clone().into()));
                        }
                        continue;
                    }
                    let name = match (parts.next(), parts.next()) {
                        (Some(b"as"), Some(alias)) => alias,
                        _ => original,
                    };
                    let Some(name) = word_in(text, name) else {
                        continue;
                    };
                    let paths: Vec<Vec<u32>> = (stems.iter())
                        .map(|stem| {
                            let mut path = stem.clone();
                            path.push(hash(original));
                            path
                        })
                        .collect();
                    for to in &paths {
                        let mut from = home.clone();
                        from.push(hash(name));
                        self.aliases.push((from.into(), to.clone().into()));
                    }
                    self.imports.insert(
                        name,
                        Imported::Names {
                            paths,
                            otherwise: if one {
                                Otherwise::NotIfKnown
                            } else {
                                Otherwise::ByName
                            },
                            module: false,
                        },
                    );
                }
            }
        }
    }

    fn go(&mut self, path: &[u8], text: &'a [u8]) {
        let dir = folder(path);
        let home = hash(&[b"go:", dir].concat());
        self.homes.push(vec![home]);
        self.package = Some(home);
        // A dot import gives the package's names alone.
        self.globs = text.lines().any(|line| {
            let line = line.trim_start();
            let line = line
                .strip_prefix(b"import")
                .map_or(line, <[u8]>::trim_start);
            line.starts_with(b". \"")
        });
        for (alias, import) in go_aliased_imports(text) {
            let last = import.rsplit(|&b| b == b'/').next().unwrap_or(import);
            let name = alias.as_deref().unwrap_or(last);
            let Some(name) = word_in(text, name) else {
                continue;
            };
            // Its folder is the end of its path, past the module's own.
            let starts = std::iter::once(0).chain(import.find_iter("/").map(|at| at + 1));
            let paths = starts
                .map(|at| vec![hash(&[b"go:", &import[at..]].concat())])
                .collect();
            self.imports.insert(
                name,
                Imported::Names {
                    paths,
                    otherwise: Otherwise::ByName,
                    module: true,
                },
            );
        }
    }

    fn jvm(&mut self, text: &'a [u8]) {
        let language = self.language.as_bytes();
        let package = text.lines().find_map(|line| {
            let rest = line.trim_start().strip_prefix(b"package ")?;
            let end = rest
                .iter()
                .position(|&b| matches!(b, b';' | b' ' | b'\r'))
                .unwrap_or(rest.len());
            Some(rest[..end].trim().to_vec())
        });
        let at = |package: &[u8]| hash(&[language, b":", package].concat());
        let home = at(package.as_deref().unwrap_or_default());
        self.homes.push(vec![home]);
        self.package = Some(home);
        for line in text.lines() {
            let Some(rest) = line.trim_start().strip_prefix(b"import ") else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest.strip_prefix(b"static ").unwrap_or(rest).trim_start();
            let mut parts = rest.fields();
            let Some(name) = parts.next() else { continue };
            let name = name.strip_suffix(b";").unwrap_or(name);
            let segments: Vec<&[u8]> = name.split(|&b| b == b'.').collect();
            let Some((&last, _)) = segments.split_last() else {
                continue;
            };
            if last == b"*" {
                self.globs = true;
                continue;
            }
            let alias = match (parts.next(), parts.next()) {
                (Some(b"as"), Some(alias)) => alias.strip_suffix(b";").unwrap_or(alias),
                _ => last,
            };
            let Some(alias) = word_in(text, alias) else {
                continue;
            };
            // Which segments are the package isn't written: each split.
            let paths = (1..segments.len())
                .map(|split| {
                    let mut path = vec![at(&segments[..split].join(&b'.'))];
                    path.extend(segments[split..].iter().map(|s| hash(s)));
                    path
                })
                .collect();
            self.imports.insert(
                alias,
                Imported::Names {
                    paths,
                    otherwise: Otherwise::Not,
                    module: false,
                },
            );
        }
    }

    /// The number of the pin of `site`, from 1, if it has one.
    pub(super) fn pin(&mut self, site: &Site) -> Option<u16> {
        let pin = self.pin_of(site)?;
        if let Some(&n) = self.numbers.get(&pin) {
            return Some(n);
        }
        let n = u16::try_from(self.pins.len() + 1).ok()?;
        self.pins.push(pin.clone());
        self.numbers.insert(pin, n);
        Some(n)
    }

    fn pin_of(&self, site: &Site) -> Option<Pin> {
        let named = |paths: Vec<Vec<u32>>, otherwise| Pin::Named {
            paths: paths.into_iter().map(Vec::into_boxed_slice).collect(),
            otherwise,
            foreign: false,
            in_module: false,
        };
        let home = self.homes.first()?;
        // Where the code is: its file's module, and the modules it's in.
        let own = |names: &[&str]| -> Vec<u32> {
            let mut path = home.clone();
            path.extend(names.iter().map(|n| hash(n.as_bytes())));
            path
        };
        let mut within: Vec<&str> = site.within.iter().map(|n| &**n).collect();
        if self.language == "rust" {
            within.extend(site.module);
        }
        let own_member = || {
            let container = site.container?;
            let mut path = own(&within);
            if within.last() != Some(&container) {
                path.push(hash(container.as_bytes()));
            }
            path.push(hash(site.word));
            Some(named(vec![path], Otherwise::ByName))
        };
        match self.language {
            "rust" => {
                let module = self.module.as_ref()?;
                let path = (site.before.ends_with(b"::"))
                    .then(|| path_before(site.before))
                    .flatten();
                if let Some(path) = path {
                    if path.first() == Some(&&b"Self"[..]) && path.len() == 1 {
                        return own_member();
                    }
                    let within: Vec<u32> = within.iter().map(|n| hash(n.as_bytes())).collect();
                    let mut whole = path.clone();
                    whole.push(site.word);
                    return Some(match self.rust_path(module, &within, &whole) {
                        Some((path, otherwise)) => named(vec![path], otherwise),
                        None => Pin::Outside,
                    });
                }
                if site.before.strip_suffix(b".").map(last_word) == Some(b"self") {
                    return own_member();
                }
                if site.before.ends_with(b".") || site.before.ends_with(b"::") {
                    return None;
                }
                let modules: Vec<u32> = within.iter().map(|n| hash(n.as_bytes())).collect();
                let alone = self.alone(site.word, key(&modules));
                if alone.is_some() || self.everything.is_empty() {
                    return alone;
                }
                // What a glob imports, or else the module's own.
                let word = hash(site.word);
                let mut paths = vec![[&own(&within)[..], &[word]].concat()];
                paths.extend(self.everything.iter().map(|to| [&to[..], &[word]].concat()));
                Some(named(paths, Otherwise::ByName))
            }
            "javascript" | "typescript" | "tsx" | "python" | "go" | "java" | "kotlin" => {
                if let Some(of) = receiver(site.before) {
                    if matches!(of, b"this" | b"self" | b"cls") {
                        return own_member();
                    }
                    return self.through(of, site.word);
                }
                if site.before.ends_with(b".") {
                    // Through a member or a call's value; or a module's,
                    // where the way starts at an import.
                    return chain_head(site.before).and_then(|head| self.member(head));
                }
                if site.before.ends_with(b"::") {
                    return None;
                }
                if matches!(self.language, "java" | "kotlin")
                    && !self.imports.contains_key(site.word)
                {
                    let mut path = own(&[]);
                    path.push(hash(site.word));
                    return Some(named(vec![path], Otherwise::ByName));
                }
                self.alone(site.word, 0)
            }
            _ => None,
        }
    }

    /// The pin of `word` reached through `of`, one word before its `.`: what
    /// an import of `of` has, else a member.
    fn through(&self, of: &[u8], word: &[u8]) -> Option<Pin> {
        let Some(Imported::Names {
            paths,
            otherwise,
            module,
        }) = self.imports.get(of)
        else {
            return self.member(of);
        };
        let paths = (paths.iter()).map(|path| {
            let mut path = path.clone();
            path.push(hash(word));
            path.into_boxed_slice()
        });
        Some(Pin::Named {
            paths: paths.collect(),
            otherwise: *otherwise,
            foreign: self.language == "go" && *module,
            in_module: *module,
        })
    }

    /// The pin of a name reached through value `head`, which nothing this
    /// file imports is: a member. Not in Kotlin, whose extension functions
    /// are its top's, nor in a script that's no module, which may reach a
    /// global.
    fn member(&self, head: &[u8]) -> Option<Pin> {
        let scoped = matches!(self.language, "python" | "go")
            || (self.own && matches!(self.language, "javascript" | "typescript" | "tsx"));
        let imported =
            self.imports.contains_key(head) || matches!(head, b"this" | b"self" | b"cls");
        (scoped && !imported && !self.globs).then_some(Pin::Member)
    }

    /// The pin of `word` written alone, in the inline modules whose names'
    /// [`key`] is `module`.
    fn alone(&self, word: &[u8], module: u64) -> Option<Pin> {
        match self.imports.get(word) {
            Some(Imported::Outside) => Some(Pin::Outside),
            Some(Imported::Names { module: true, .. }) => None,
            Some(Imported::Names {
                paths, otherwise, ..
            }) => Some(Pin::Named {
                paths: paths.iter().map(|p| p.clone().into_boxed_slice()).collect(),
                otherwise: *otherwise,
                foreign: false,
                in_module: false,
            }),
            None if self.globs || !self.own => None,
            None => Some(Pin::Here { module }),
        }
    }

    pub(super) fn finish(self) -> Scope {
        Scope {
            homes: self.homes.into_iter().map(Vec::into_boxed_slice).collect(),
            package: self.package,
            module: self.module.map(Vec::into_boxed_slice),
            aliases: self.aliases.into(),
            default: self.default,
            pins: self.pins.into(),
            rust: self.language == "rust",
        }
    }
}

/// The names an import clause, what's between `import` and `from`, brings
/// in, each with the name it has where it's from: `default` for a default
/// import, none for a namespace's, `*` for `export *`.
fn script_clause(clause: &[u8]) -> Vec<(&[u8], Option<&[u8]>)> {
    let mut out = Vec::new();
    let (outside, braces) = match (clause.find_byte(b'{'), clause.find_byte(b'}')) {
        (Some(open), Some(close)) if open < close => (
            vec![&clause[..open], &clause[close + 1..]],
            Some(&clause[open + 1..close]),
        ),
        _ => (vec![clause], None),
    };
    for part in outside.iter().flat_map(|part| part.split_str(",")) {
        let part = part.trim();
        if let Some(ns) = part.strip_prefix(b"*") {
            let ns = ns.trim();
            match ns.strip_prefix(b"as") {
                Some(ns) => out.push((ns.trim(), None)),
                None => out.push((&b"*"[..], None)),
            }
        } else if !part.is_empty() {
            out.push((part, Some(&b"default"[..])));
        }
    }
    for item in braces.iter().flat_map(|b| b.split_str(",")) {
        let item = item.trim();
        let item = item.strip_prefix(b"type ").unwrap_or(item);
        let (original, name) = match item.split_once_str(" as ") {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (item, item),
        };
        if !name.is_empty() {
            out.push((name, Some(original)));
        }
    }
    out
}
