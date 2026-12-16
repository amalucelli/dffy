//! What a file's own code imports, for telling which code depends on which.
//! A lookup wants more than that: what those files include in turn, and
//! what they re-export.

use std::ops::ControlFlow;

use gix::bstr::{BStr, BString, ByteSlice};

use super::names::scan;
use super::{Comments, Navigator, includes, module_folder, preferred_arch, uses};
use crate::git::{Repo, Side};

impl Navigator {
    /// The files of the side that `text`, the code of the file at `path` in
    /// `language`, imports itself, each once: what it includes, `use`s or
    /// otherwise imports, and in Rust the modules its code names by a path
    /// where it uses them. Rust's inline tests don't count. Empty for a file
    /// the side doesn't list.
    #[must_use]
    pub fn direct_imports(
        &self,
        repo: &Repo,
        path: &BStr,
        language: &str,
        text: &[u8],
    ) -> Vec<&BStr> {
        let Some(from) = self.find(path) else {
            return Vec::new();
        };
        let mut files: Vec<u32> = match language {
            "c" | "cpp" => {
                let arch = [b"arch/", preferred_arch(path), b"/include/"].concat();
                let arch = self.arches.iter().find(|a| a.as_slice() == arch);
                includes(text)
                    .filter_map(|name| self.resolve_include(path, name, arch))
                    .collect()
            }
            "rust" => self.rust_imports(repo, path, text),
            _ => self.imported(repo, from, language, text),
        };
        files.retain(|&l| l != from);
        files.sort_unstable();
        files.dedup();
        (files.iter())
            .map(|&l| self.listed[l as usize].path.as_bstr())
            .collect()
    }

    /// The side's files whose paths start with `start`, and where each is.
    pub(crate) fn files_at(&self, start: &[u8]) -> impl Iterator<Item = (&BStr, &Side)> {
        let first = self.listed.partition_point(|l| l.path.as_slice() < start);
        (self.listed[first..].iter())
            .take_while(move |l| l.path.starts_with(start))
            .map(|l| (l.path.as_bstr(), &l.side))
    }

    fn rust_imports(&self, repo: &Repo, from: &BStr, text: &[u8]) -> Vec<u32> {
        let Some(krate) = self.crate_of(from) else {
            return Vec::new();
        };
        let code = rust_code(text);
        let mut paths = uses(&code);
        paths.append(&mut rust_paths(&code));
        paths.sort_unstable();
        paths.dedup();
        let own = module_folder(from);
        // The crate's dependencies, read once one may be named.
        let mut manifest = None;
        let mut out = Vec::new();
        for mut path in paths {
            let Some(first) = path.first() else {
                continue;
            };
            if !matches!(first.as_slice(), b"crate" | b"self" | b"super") {
                let child = |end: &[u8]| self.find(&[own.as_bytes(), first, end].concat());
                if child(b".rs").or_else(|| child(b"/mod.rs")).is_some() {
                    path.insert(0, "self".into());
                } else if self.crate_named(first).is_some() {
                    // Or any name of a module or a variable that's the
                    // name of a crate too.
                    let manifest = manifest.get_or_insert_with(|| {
                        let at = self.find(&[krate.as_bytes(), b"Cargo.toml"].concat());
                        at.and_then(|l| self.text(repo, l)).unwrap_or_default()
                    });
                    if !depends(manifest, first) {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            out.extend(self.used_path(from, &path));
        }
        out
    }
}

/// Whether Cargo manifest `text` names a dependency that code calls `name`.
fn depends(text: &[u8], name: &[u8]) -> bool {
    text.lines().any(|line| {
        let key = line.trim_start();
        let end = key
            .iter()
            .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')));
        key[..end.unwrap_or(key.len())].replace(b"-", b"_") == name
    })
}

/// The lines of Rust source `text` that are code outside its tests.
fn rust_code(text: &[u8]) -> Vec<u8> {
    let indent = |line: &[u8]| line.len() - line.trim_ascii_start().len();
    let mut comments = Comments::new("rust");
    let mut out = Vec::with_capacity(text.len());
    // In what a test attribute is on: since its line, then inside its block.
    let mut attribute = false;
    let mut block: Option<usize> = None;
    for line in text.lines() {
        let Some(code) = comments.line(line) else {
            continue;
        };
        let word = code.trim_ascii();
        if let Some(opened) = block {
            if word.starts_with(b"}") && indent(line) <= opened {
                block = None;
            }
            continue;
        }
        if word.is_empty() || word.starts_with(b"//") {
            continue;
        }
        if word.starts_with(b"#[cfg(test)]") || word.starts_with(b"#[cfg(all(test") {
            attribute = true;
            continue;
        }
        if attribute {
            if word.ends_with(b"{") {
                block = Some(indent(line));
            }
            // The attribute may be one of several.
            attribute = word.starts_with(b"#[");
            continue;
        }
        out.extend_from_slice(code);
        out.push(b'\n');
    }
    out
}

/// The paths of two names or more that Rust code `code` names outside its
/// `use` declarations, where they aren't a type's: `a::b::c`.
fn rust_paths(code: &[u8]) -> Vec<Vec<BString>> {
    let mut out: Vec<Vec<BString>> = Vec::new();
    let mut comments = Comments::new("rust");
    let mut in_use = false;
    for line in code.lines() {
        let Some(line) = comments.line(line) else {
            continue;
        };
        let word = line.trim_ascii_start();
        let declared = ["use ", "pub use ", "pub(crate) use ", "pub(super) use "];
        in_use |= declared.iter().any(|d| word.starts_with(d.as_bytes()));
        if in_use {
            in_use = !line.contains(&b';');
            continue;
        }
        // Where the path so far ends.
        let mut end = None;
        scan(line, "rust", |name, at| {
            let follows = line[..at].ends_with(b"::");
            if follows && end == Some(at - 2) {
                if let Some(path) = out.last_mut() {
                    path.push(name.into());
                }
                end = Some(at + name.len());
            } else if !follows && line[at + name.len()..].starts_with(b"::") {
                out.push(vec![name.into()]);
                end = Some(at + name.len());
            } else {
                end = None;
            }
            ControlFlow::Continue(())
        });
    }
    out.retain(|path| path.len() > 1 && !path[0][0].is_ascii_uppercase());
    out
}
