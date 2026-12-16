//! A copy's texts cut into files that an agent's tools each show at once.

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::diff::LineKind;
use dffy_core::git::FileDiff;

use crate::review::model::text::one_line;

/// The most of one file. Pi's read tool shows 2000 lines or 50 KiB, Claude's
/// 25,000 tokens, and Codex's shell about 10,000 of them.
const MAX_BYTES: usize = 32 << 10;
const MAX_LINES: usize = 1_000;

/// The most of one line: a longer one is cut.
const MAX_LINE_BYTES: usize = 2_000;

/// Room for a hunk's header.
const HEADER_BYTES: usize = 80;

/// `text` in pieces that each end with a line.
pub(super) fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut at, mut lines) = (0, 0, 0);
    for line in text.split_inclusive('\n') {
        if lines == MAX_LINES || (lines > 0 && at + line.len() - start > MAX_BYTES) {
            out.push(&text[start..at]);
            (start, lines) = (at, 0);
        }
        at += line.len();
        lines += 1;
    }
    if start < at {
        out.push(&text[start..at]);
    }
    out
}

/// A run of a hunk's lines, with how many of each side's they are.
#[derive(Default)]
struct Run {
    /// Where its first is in the old and new text, from 0.
    starts: [usize; 2],
    counts: [usize; 2],
    lines: usize,
    body: Vec<u8>,
}

impl Run {
    /// Adds it to `part`, with its header.
    fn end(self, part: &mut Part) {
        if self.lines == 0 {
            return;
        }
        let at = |side: usize| match self.counts[side] {
            // As git has the place of no lines.
            0 => self.starts[side],
            _ => self.starts[side] + 1,
        };
        let header = format!(
            "@@ -{},{} +{},{} @@\n",
            at(0),
            self.counts[0],
            at(1),
            self.counts[1]
        );
        part.bytes.extend_from_slice(header.as_bytes());
        part.bytes.extend_from_slice(&self.body);
        part.lines += self.lines + 1;
    }
}

/// A part of a file's diff.
struct Part {
    bytes: Vec<u8>,
    lines: usize,
}

impl Part {
    /// Whether `lines` more, of `bytes` in all, go in it too.
    fn fits(&self, lines: usize, bytes: usize) -> bool {
        self.lines + lines < MAX_LINES && self.bytes.len() + bytes + HEADER_BYTES <= MAX_BYTES
    }
}

/// `diff` as git prints one, in parts that each begin with the file's
/// names. A hunk is in one part when it fits there, and otherwise goes on
/// in the next under a header of its own.
pub(super) fn of(diff: &FileDiff) -> Vec<Vec<u8>> {
    let change = &diff.change;
    let name = |start: &str, path: &BStr, there: bool| {
        if there {
            format!("{start}{}", one_line(&path.to_str_lossy()))
        } else {
            "/dev/null".to_owned()
        }
    };
    let top = format!(
        "--- {}\n+++ {}\n",
        name("a/", change.old_path(), change.old.is_some()),
        name("b/", change.path.as_bstr(), change.new.is_some())
    );
    let part = || Part {
        bytes: top.clone().into_bytes(),
        lines: 2,
    };
    let mut out = Vec::new();
    let mut current = part();
    for hunk in &diff.hunks {
        let lines: Vec<Vec<u8>> = (hunk.lines.iter())
            .map(|line| match line.kind {
                LineKind::Context => shown(b' ', diff.new.line(line.new)),
                LineKind::Added => shown(b'+', diff.new.line(line.new)),
                LineKind::Removed => shown(b'-', diff.old.line(line.old)),
            })
            .collect();
        let bytes: usize = lines.iter().map(Vec::len).sum();
        // Its own part, if it fits in one.
        if current.lines > 2 && !current.fits(lines.len(), bytes) && part().fits(lines.len(), bytes)
        {
            out.push(std::mem::replace(&mut current, part()).bytes);
        }
        let mut run = Run::default();
        for (line, text) in hunk.lines.iter().zip(&lines) {
            if run.lines + current.lines > 2
                && !current.fits(run.lines + 2, run.body.len() + text.len())
            {
                std::mem::take(&mut run).end(&mut current);
                out.push(std::mem::replace(&mut current, part()).bytes);
            }
            if run.lines == 0 {
                run.starts = [line.old, line.new];
            }
            run.lines += 1;
            run.counts[0] += usize::from(line.kind != LineKind::Added);
            run.counts[1] += usize::from(line.kind != LineKind::Removed);
            run.body.extend_from_slice(text);
        }
        run.end(&mut current);
    }
    if current.lines > 2 {
        out.push(current.bytes);
    }
    out
}

/// `text`, a line, after `sign`.
fn shown(sign: u8, text: &[u8]) -> Vec<u8> {
    let (text, ended) = match text.strip_suffix(b"\n") {
        Some(text) => (text, true),
        None => (text, false),
    };
    let mut out = vec![sign];
    if text.len() > MAX_LINE_BYTES {
        out.extend_from_slice(&text[..MAX_LINE_BYTES]);
        out.extend_from_slice("[… cut]".as_bytes());
    } else {
        out.extend_from_slice(text);
    }
    out.push(b'\n');
    if !ended {
        out.extend_from_slice(b"\\ No newline at end of file\n");
    }
    out
}
