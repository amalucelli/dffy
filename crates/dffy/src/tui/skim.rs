//! Skimming: which changed lines of a file fold so that the rest is read
//! first, its tests and the bodies of its new functions. A worker finds them
//! by the file's outline; which of them fold is the viewer's to say
//! ([`super::app::App`]'s level), and the core folds them
//! ([`dffy_core::document::Document::set_aside`]).

use std::sync::Arc;

use dffy_core::diff::LineKind;
use dffy_core::document::{Lines, Side};
use dffy_core::git::{FileChange, FileDiff, Repo};
use dffy_core::outline::{Group, Outline};

use super::worker::Done;
use crate::review::groups::owners::lines_where;

/// The least lines of a body that fold: with fewer, the row in their place
/// saves nothing worth a key to see them.
const LEAST_BODY: usize = 5;

/// What may fold of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Skimmed {
    /// Those of its tests, all of them in a file of tests.
    pub tests: Lines,
    /// The bodies of its new functions, tests among them.
    pub bodies: Lines,
}

impl Skimmed {
    fn of(diff: &FileDiff, outline: &Outline) -> Self {
        let tests = if outline.group == Group::Tests {
            let changed = |kind, side: Side| {
                let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
                let lines = lines.filter(move |line| line.kind == kind);
                lines.map(move |line| match side {
                    Side::Old => line.old..line.old + 1,
                    Side::New => line.new..line.new + 1,
                })
            };
            Lines::new(
                changed(LineKind::Removed, Side::Old),
                changed(LineKind::Added, Side::New),
            )
        } else {
            lines_where(diff, outline, |item| item.test)
        };
        let bodies = outline.items.iter().filter_map(|item| item.body.clone());
        let bodies = bodies.filter(|body| body.len() >= LEAST_BODY);
        Self {
            tests,
            bodies: Lines::new(None, bodies),
        }
    }
}

/// What a fold's row says it has, by its kind as [`super::app::App`] sets
/// them aside: its changed lines, one of them.
pub(crate) fn line_of(kind: u8) -> &'static str {
    match kind {
        0 => "other changed line",
        1 => "test line",
        _ => "line",
    }
}

/// Finds what may fold of a file.
pub(crate) struct SkimJob {
    pub file: usize,
    pub version: u64,
    pub change: FileChange,
    /// Its line diff, and its outline, if they're at hand.
    pub diff: Option<Arc<FileDiff>>,
    pub outline: Option<Arc<Outline>>,
}

impl SkimJob {
    /// Nothing that folds, for a file that can't be diffed or outlined, and
    /// no answer for one that isn't what its outline was read from any more.
    pub(crate) fn run(self, repo: Option<&Repo>, options: &dffy_core::diff::Options) -> Done {
        let read = || {
            let diff = repo?.file_diff(self.change, options).ok()?;
            Some(Arc::new(diff))
        };
        let of = |skimmed| Done::Skim {
            file: self.file,
            version: self.version,
            skimmed,
        };
        let Some(diff) = self.diff.or_else(read) else {
            return of(Some(Skimmed::default()));
        };
        let outline = match self.outline {
            Some(outline) if outline.is_of(&diff) => Some(outline),
            Some(_) => return of(None),
            None => Outline::of(&diff, crate::grammars()).ok().map(Arc::new),
        };
        let skimmed = outline.map(|outline| Skimmed::of(&diff, &outline));
        of(Some(skimmed.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::groups::tests::diff;

    fn skimmed(path: &str, old: &str, new: &str) -> [String; 2] {
        let diff = diff(path, old, new);
        let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
        let Skimmed { tests, bodies } = Skimmed::of(&diff, &outline);
        [tests, bodies].map(|lines| {
            let ranges = |side: Side, sign: char| {
                let ranges = lines.ranges(side).iter();
                ranges
                    .map(move |r| format!("{sign}{}-{}", r.start + 1, r.end))
                    .collect::<Vec<_>>()
            };
            [ranges(Side::Old, '-'), ranges(Side::New, '+')]
                .concat()
                .join(" ")
        })
    }

    /// The tests inside a file are found with what's above them and what was
    /// edited in them, all of a file of tests, whatever its name, and the
    /// bodies of new functions that have a few lines, in every language.
    #[test]
    fn tests_and_new_bodies_are_found() {
        let body = "    a();\n    b();\n    c();\n    d();\n    e();\n";
        let rust = format!(
            "/// Says it.\npub fn new() {{\n{body}}}\n\npub fn short() {{\n    a();\n}}\n\n\
             #[cfg(test)]\nmod tests {{\n    use super::*;\n\n    #[test]\n    fn works() {{\n        new();\n    }}\n}}\n"
        );
        assert_eq!(skimmed("src/a.rs", "", &rust), ["+13-22", "+3-7"]);
        let old = "fn f() {\n    1;\n}\n\n#[test]\nfn t() {\n    f();\n}\n";
        let new = "fn f() {\n    2;\n}\n\n#[test]\nfn t() {\n    f(1);\n}\n";
        assert_eq!(skimmed("src/a.rs", old, new), ["-7-7 +7-7", ""]);

        let go = format!("package a\n\nfunc New() {{\n{body}}}\n");
        assert_eq!(skimmed("a.go", "", &go), ["", "+4-8"]);
        assert_eq!(skimmed("a_test.go", "", &go)[0], "+1-9");
        let vitest =
            format!("import {{ test }} from 'vitest';\n\ntest('new', () => {{\n{body}}});\n");
        assert_eq!(skimmed("src/a.ts", "", &vitest)[0], "+1-9");
        let ts = format!("export const make = () => {{\n{body}}};\n");
        assert_eq!(skimmed("src/a.ts", "", &ts), ["", "+2-6"]);
        let python = format!("def make():\n    '''Makes it.'''\n{body}");
        assert_eq!(skimmed("a.py", "", &python), ["", "+3-7"]);
        // Nothing tells the bodies apart.
        let css = ".a {\n  b: c;\n  d: e;\n  f: g;\n  h: i;\n  j: k;\n}\n";
        assert_eq!(skimmed("a.css", "", css), ["", ""]);
    }
}
