//! What looks like a key or a password on a line of any file: by the shape
//! that those who give it out give it, or by its name and how little of it
//! reads as words. It's never told whole.

use std::borrow::Cow;
use std::ops::Range;

use gix::bstr::ByteSlice;
use tree_sitter::Node;

use super::super::reader::Reader;
use super::super::{Kind, hash};
use super::{reads, words_of};

/// What keys open with, with how many follow at least.
const OPENS: [(&[u8], usize); 20] = [
    (b"AIza", 35),
    (b"AKIA", 16),
    (b"ASIA", 16),
    (b"dop_v1_", 60),
    (b"ghp_", 36),
    (b"gho_", 36),
    (b"ghr_", 36),
    (b"ghs_", 36),
    (b"ghu_", 36),
    (b"github_pat_", 40),
    (b"glpat-", 20),
    (b"hf_", 30),
    (b"npm_", 36),
    (b"rk_live_", 20),
    (b"shpat_", 32),
    (b"sk-ant-", 40),
    (b"sk-proj-", 40),
    (b"sk_live_", 20),
    (b"xoxb-", 24),
    (b"xoxp-", 24),
];

/// What a key kept in a file opens with.
const BEGINS: &str = "-----BEGIN ";
const PRIVATE: &str = "PRIVATE KEY-----";

impl Reader<'_> {
    /// Whether a line that the change has may have a secret, which its
    /// syntax tells.
    pub(in super::super) fn may_have_secrets(&self) -> bool {
        let mut lines = self.changed.iter().map(|&at| self.text.line(at));
        !self.apart && reads(self.language) && lines.any(|line| secret(line, 0).is_some())
    }

    /// Adds the secrets on the lines that the change has, where its syntax
    /// isn't read for them.
    pub(in super::super) fn secrets(&mut self) {
        if self.apart || self.language == "markdown" || reads(self.language) {
            return;
        }
        for i in 0..self.changed.len() {
            self.secrets_on(self.changed[i]);
        }
    }

    /// Adds those on the lines of the string `node`.
    pub(super) fn secrets_in(&mut self, node: Node) {
        if node.byte_range().len() < SHORTEST {
            return;
        }
        for at in node.start_position().row..=node.end_position().row {
            if self.changes(at..at + 1) {
                self.secrets_on(at);
            }
        }
    }

    fn secrets_on(&mut self, at: usize) {
        let line = self.text.line(at);
        let mut from = 0;
        while let Some(found) = secret(line, from) {
            from = found.end;
            let text = &line[found];
            let next = (at + 1 < self.text.len()).then(|| self.text.line(at + 1));
            let kind = if text.starts_with(BEGINS.as_bytes()) {
                has_body(text, next).then_some(Kind::Secret)
            } else if is_key(text) {
                Some(Kind::Secret)
            } else {
                Some(Kind::SecretLike)
            };
            if let Some(kind) = kind {
                self.put(kind, at..at + 1, hash(text));
            }
        }
    }
}

/// Whether the key that `text` opens is there, on its line or on the `next`,
/// and not only what one opens with.
fn has_body(text: &[u8], next: Option<&[u8]>) -> bool {
    const LEAST: usize = 40;
    let after = text
        .find(PRIVATE)
        .map_or(&b""[..], |at| &text[at + PRIVATE.len()..]);
    let is_part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
    [Some(after), next].into_iter().flatten().any(|line| {
        let mut parts = line.split(|b| !is_part(b));
        parts.any(|part| part.len() >= LEAST)
    })
}

/// `line` with no more than the start of each secret on it.
pub(in super::super) fn masked(line: &str) -> Cow<'_, str> {
    /// How much of one says which it is.
    const SHOWN: usize = 4;
    let mut out = String::new();
    let mut from = 0;
    while let Some(found) = secret(line.as_bytes(), from) {
        let whole = line.as_bytes()[found.clone()].starts_with(BEGINS.as_bytes());
        let shown = if whole {
            (BEGINS.len())
                .max(line[found.clone()].find(PRIVATE).unwrap_or_default() + PRIVATE.len())
        } else {
            SHOWN
        };
        out.push_str(&line[from..found.start + shown]);
        out.push('…');
        from = found.end;
    }
    if from == 0 {
        return Cow::Borrowed(line);
    }
    out.push_str(&line[from..]);
    Cow::Owned(out)
}

/// Where the first secret on `line` is, past byte `from`.
fn secret(line: &[u8], from: usize) -> Option<Range<usize>> {
    let is_part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/');
    let mut at = from;
    while at < line.len() {
        let Some(start) = line[at..].iter().position(is_part) else {
            break;
        };
        let start = at + start;
        let len = line[start..].iter().position(|b| !is_part(b));
        let end = len.map_or(line.len(), |len| start + len);
        at = end;
        if end - start < SHORTEST {
            continue;
        }
        if line[start..end].starts_with(BEGINS.trim_end().as_bytes())
            && line[start..].contains_str(PRIVATE)
        {
            return Some(start..line.trim_ascii_end().len());
        }
        if is_key(&line[start..end]) || is_random(&line[start..end]) && is_named(line, start..end) {
            return Some(start..end);
        }
    }
    None
}

/// How long one is at least.
const SHORTEST: usize = 10;

/// Whether `text` has the shape of a key that some service gives out.
fn is_key(text: &[u8]) -> bool {
    OPENS.iter().any(|(opens, least)| {
        let rest = text.strip_prefix(*opens);
        rest.is_some_and(|rest| {
            rest.len() >= *least
                && rest.iter().any(u8::is_ascii_digit)
                && varied(rest) >= 10
                && !is_made_up(rest)
        })
    })
}

/// How many different letters and digits `text` has.
fn varied(text: &[u8]) -> usize {
    let mut seen = [false; 256];
    for &b in text {
        seen[usize::from(b)] = true;
    }
    seen.iter().filter(|seen| **seen).count()
}

/// Whether `text` is there in place of a secret.
fn is_made_up(text: &[u8]) -> bool {
    const SAYS: [&str; 11] = [
        "1234567",
        "abcdef",
        "changeme",
        "dummy",
        "example",
        "fake",
        "placeholder",
        "sample",
        "test",
        "xxx",
        "your",
    ];
    let text = text.to_ascii_lowercase();
    SAYS.iter().any(|of| text.contains_str(of))
}

/// Whether `text` reads as no words.
fn is_random(text: &[u8]) -> bool {
    const LEAST: usize = 20;
    let class = |b: &u8| match b {
        b'a'..=b'z' => 0,
        b'A'..=b'Z' => 1,
        b'0'..=b'9' => 2,
        _ => 3,
    };
    let turns = text.windows(2).filter(|pair| {
        let [a, b] = [class(&pair[0]), class(&pair[1])];
        a != b && a < 3 && b < 3
    });
    text.len() >= LEAST
        && text.iter().any(u8::is_ascii_digit)
        && turns.count() * 4 >= text.len()
        && varied(text) >= 10
        && !is_made_up(text)
}

/// Whether what's quoted at `at` of `line` is all of what's kept under a
/// name that says it's secret.
fn is_named(line: &[u8], at: Range<usize>) -> bool {
    const IS: [&[u8]; 6] = [
        b"apikey",
        b"passwd",
        b"password",
        b"secret",
        b"token",
        b"accesskey",
    ];
    let (before, after) = (&line[..at.start], &line[at.end..]);
    let Some(&quote) = before.last().filter(|b| b"\"'`".contains(b)) else {
        return false;
    };
    // It may be padded.
    if after.trim_start_with(|c| c == '=').first() != Some(&quote) {
        return false;
    }
    let before = before[..before.len() - 1].trim_ascii_end();
    if before.contains_str("example") {
        return false;
    }
    let Some(before) = before
        .strip_suffix(b"=")
        .or_else(|| before.strip_suffix(b":"))
    else {
        return false;
    };
    let before = before.strip_suffix(b":").unwrap_or(before).trim_ascii_end();
    let before = before.trim_end_with(|c| matches!(c, '"' | '\'' | '[' | ']'));
    let start = before
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')));
    let words = words_of(&before[start.map_or(0, |at| at + 1)..]);
    let has = |of: &[&[u8]]| words.iter().any(|word| of.contains(&&**word));
    let pair = |a: &[u8], b: &[u8]| words.windows(2).any(|of| of[0] == a && of[1] == b);
    let is =
        has(&IS) || pair(b"api", b"key") || pair(b"private", b"key") || pair(b"access", b"key");
    // What's of one, for all to know.
    is && !has(&[
        b"address", b"hash", b"id", b"name", b"public", b"type", b"url",
    ])
}
