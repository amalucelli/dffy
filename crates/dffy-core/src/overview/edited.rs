//! How much of a change there is to read.

use gix::bstr::ByteSlice as _;

use crate::diff::{Hunk, LineKind, Unchanged};
use crate::git::FileDiff;
use crate::highlight::Registry;
use crate::navigate::is_generated;
use crate::structural::{Budget, diff_with};

/// A change's lines, added and removed, by whether there's anything in them to
/// read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edited {
    /// Those to read: all that aren't generated or reformatted.
    pub lines: usize,
    /// Those of `lines` that are of whole statements or items that sit
    /// elsewhere in the file. They're there to read, as the order of a
    /// check and what it guards can matter.
    pub moved: usize,
    /// In files that a program writes, by their names alone: what a file says
    /// of itself anyone may have it say. Another project's code is there to
    /// read, as anyone may have edited the copy.
    pub generated: usize,
    /// Where only whitespace or line breaks changed.
    pub reformatted: usize,
    /// Files without lines to count: binary, or too large to diff.
    pub uncounted: usize,
}

impl Edited {
    /// The largest side that's told apart by its syntax, as that takes a
    /// while: above it all lines count as to read.
    const MAX_BYTES: usize = 256 << 10;

    /// Counts the lines of `diff` in, with `grammars` to tell them apart by.
    /// No clock limits that, so any machine counts the same.
    pub fn add(&mut self, diff: &FileDiff, grammars: &Registry) {
        let changed = |hunks: &[Hunk]| -> Vec<Unchanged> {
            let lines = hunks.iter().flat_map(|hunk| &hunk.lines);
            let lines = lines.filter(|line| line.kind != LineKind::Context);
            lines.map(|line| line.unchanged).collect()
        };
        if diff.binary || diff.too_large {
            self.uncounted += 1;
            return;
        }
        if is_generated(diff.change.path.as_bstr()) {
            self.generated += changed(&diff.hunks).len();
            return;
        }
        let small = [&diff.old, &diff.new].map(|side| side.bytes().len() <= Self::MAX_BYTES);
        let syntax = (small == [true; 2]).then(|| {
            let (path, budget) = (diff.change.path.as_bytes(), Budget::COUNTED);
            diff_with(grammars, path, &diff.old, &diff.new, &diff.hunks, budget)
        });
        let lines = match syntax {
            Some(Ok(syntax)) => changed(&syntax.hunks),
            _ => changed(&diff.hunks),
        };
        for line in lines {
            *match line {
                Unchanged::No | Unchanged::Moved => &mut self.lines,
                Unchanged::Layout => &mut self.reformatted,
            } += 1;
            self.moved += usize::from(line == Unchanged::Moved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{Options, Text, hunks};
    use crate::git::{FileChange, Status};

    fn diff(path: &str, old: &str, new: &str) -> FileDiff {
        let [old, new] = [old, new].map(|text| Text::new(text.as_bytes().to_vec()));
        FileDiff {
            change: FileChange {
                path: path.into(),
                status: Status::Modified,
                old: None,
                new: None,
                staging: None,
            },
            hunks: hunks(&old, &new, &Options::default()),
            old,
            new,
            binary: false,
            too_large: false,
            note: None,
        }
    }

    /// Lines are there to read but for those generated or reformatted: a
    /// statement moved below another may do something else there.
    #[test]
    fn lines_are_counted_by_what_there_is_to_read() {
        let old = "fn first() {\n    one(1);\n}\n\nfn second() {\n    two(2, 3);\n}\n\nfn third() {\n    three(3);\n}\n";
        let registry = Registry::builtin();
        let count = |path: &str, new: &str| {
            let mut out = Edited::default();
            out.add(&diff(path, old, new), &registry);
            out
        };
        let edited = old.replace("one(1)", "one(4)");
        assert_eq!(
            count("a.rs", &edited),
            Edited {
                lines: 2,
                ..Edited::default()
            }
        );
        let reformatted = old.replace("two(2, 3);", "two(\n        2,\n        3\n    );");
        let layout = count("a.rs", &reformatted);
        assert_eq!((layout.lines, layout.reformatted), (0, 5));
        let moved = "fn second() {\n    two(2, 3);\n}\n\nfn third() {\n    three(3);\n}\n\nfn first() {\n    one(1);\n}\n";
        let moved = count("a.rs", moved);
        assert!(moved.moved > 0 && moved.lines == moved.moved, "{moved:?}");
        let lock = count("Cargo.lock", &edited);
        assert_eq!((lock.lines, lock.generated), (0, 2));
        let vendored = count("vendor/lib/a.rs", &edited);
        assert_eq!((vendored.lines, vendored.generated), (2, 0));
        let plain = count("a.unknown", &reformatted);
        assert_eq!(
            (plain.lines, plain.reformatted),
            (5, 0),
            "no syntax to tell"
        );
    }

    /// A file that says it's generated may be said so to have it skipped.
    #[test]
    fn a_files_own_word_hides_nothing() {
        let new = "// Code generated by hand. DO NOT EDIT.\nfn a() {\n    b();\n}\n";
        let registry = Registry::builtin();
        let mut out = Edited::default();
        out.add(&diff("a.rs", "", new), &registry);
        assert_eq!((out.lines, out.generated), (4, 0));
    }
}
