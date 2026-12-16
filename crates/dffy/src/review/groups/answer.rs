//! What's taken of an agent's answer: the JSON the prompt asks for, found
//! in the reply's text, and of it only what's whole and is about changes
//! the agent was sent. The rest is counted, to say.

use dffy_core::bstr::ByteSlice as _;
use dffy_core::document::Side;

use super::{Group, Risk, To};
use crate::plugin::json::{self, Value};
use crate::review::session::plural;

/// How much of an answer is read, in bytes.
const MAX_BYTES: usize = 1 << 20;

/// How many problems become threads.
pub(super) const MAX_PROBLEMS: usize = 50;

/// The most that's kept of a group's words and a problem's, in characters.
const MAX_TITLE: usize = 120;
const MAX_REASON: usize = 500;
const MAX_TEXT: usize = 4000;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Answer {
    /// The riskiest first, in the agent's order within a risk; each with a
    /// change in it.
    pub groups: Vec<Group>,
    /// By change the agent was sent, where it goes.
    pub to: Vec<To>,
    pub problems: Vec<Problem>,
    pub dropped: Dropped,
}

/// Something wrong the agent found, on a line that may not exist.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Problem {
    pub path: String,
    pub side: Side,
    /// 1-based.
    pub line: usize,
    pub text: String,
}

/// How much of an answer isn't used, by why.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Dropped {
    /// Numbers of no change.
    unknown: usize,
    /// Numbers given again.
    again: usize,
    /// Groups without a change left.
    empty: usize,
    /// Groups without a title, a risk or a list of changes.
    unfinished: usize,
    /// Problems without a path, a side, a line or a text.
    vague: usize,
    /// Problems past [`MAX_PROBLEMS`].
    pub extra: usize,
    /// Problems on no line of the diff's files.
    pub misplaced: usize,
}

impl Dropped {
    /// A few words for each reason there is.
    pub(super) fn words(&self) -> Vec<String> {
        let past = format!("past the first {MAX_PROBLEMS}");
        [
            (self.unknown, "number", "of no change"),
            (self.again, "number", "given again"),
            (self.empty, "group", "without changes"),
            (self.unfinished, "group", "with a part missing"),
            (self.vague, "problem", "with a part missing"),
            (self.extra, "problem", past.as_str()),
            (self.misplaced, "problem", "on no line of the diff's files"),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, what, why)| format!("{} {why}", plural(n, what)))
        .collect()
    }
}

/// The answer in `text`, about `sent` changes, numbered from 1; why
/// there's none.
pub(super) fn parse(text: &str, sent: usize) -> Result<Answer, String> {
    let value = object(text, "groups")?;
    let listed =
        (value.get("groups").and_then(Value::as_array)).ok_or("its groups aren't a list")?;
    let mut dropped = Dropped::default();
    let mut groups = Vec::new();
    // By change, its group in the agent's order.
    let mut to: Vec<Option<usize>> = vec![None; sent];
    for value in listed {
        let Some((group, numbers)) = group(value) else {
            dropped.unfinished += 1;
            continue;
        };
        let at = groups.len();
        let mut holds = false;
        for number in numbers {
            let change = (number.as_usize())
                .and_then(|n| n.checked_sub(1))
                .filter(|change| *change < sent);
            match change {
                None => dropped.unknown += 1,
                Some(change) if to[change].is_some() => dropped.again += 1,
                Some(change) => {
                    to[change] = Some(at);
                    holds = true;
                }
            }
        }
        if holds {
            groups.push(group);
        } else {
            dropped.empty += 1;
        }
    }
    if groups.is_empty() {
        let why = dropped.words().join(", ");
        let colon = if why.is_empty() { "" } else { ": " };
        return Err(format!("no change is in a group{colon}{why}"));
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&at| groups[at].risk);
    let mut place = vec![0; order.len()];
    for (now, &at) in order.iter().enumerate() {
        place[at] = now;
    }
    groups.sort_by_key(|group| group.risk);
    let mut problems = Vec::new();
    for value in (value.get("problems").and_then(Value::as_array))
        .into_iter()
        .flatten()
    {
        match problem(value) {
            Some(problem) if problems.len() < MAX_PROBLEMS => problems.push(problem),
            Some(_) => dropped.extra += 1,
            None => dropped.vague += 1,
        }
    }
    Ok(Answer {
        groups,
        to: (to.iter())
            .map(|at| at.map_or(To::LeftOut, |at| To::Group(place[at])))
            .collect(),
        problems,
        dropped,
    })
}

/// The text of `key`, when it says something, cut at `most` characters.
pub(super) fn text(value: &Value, key: &str, most: usize) -> Option<String> {
    let text = value.get(key)?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(most) {
        Some((end, _)) => format!("{} [… cut]", text[..end].trim_end()),
        None => text.to_owned(),
    })
}

/// A group, and the numbers of its changes.
fn group(value: &Value) -> Option<(Group, &[Value])> {
    let group = Group {
        title: text(value, "title", MAX_TITLE)?,
        risk: Risk::named(value.get("risk")?.as_str()?)?,
        reason: text(value, "reason", MAX_REASON)?,
        explanation: text(value, "explanation", MAX_TEXT)?,
    };
    Some((group, value.get("items")?.as_array()?))
}

fn problem(value: &Value) -> Option<Problem> {
    Some(Problem {
        path: text(value, "path", usize::MAX)?,
        side: side(value)?,
        line: value.get("line")?.as_usize()?,
        text: text(value, "text", MAX_TEXT)?,
    })
}

/// The side `value` names.
pub(super) fn side(value: &Value) -> Option<Side> {
    match value.get("side")?.as_str()? {
        "old" => Some(Side::Old),
        "new" => Some(Side::New),
        _ => None,
    }
}

/// How many times over a text may be read for the answer in it: what
/// starts as an object does may run to the text's end, and may not be it.
const READS: usize = 16;

/// The first JSON object with the field `key` in the first [`MAX_BYTES`] of
/// `text`, alone or with a fence or words around it; or why there's none,
/// as the longest thing that looks like one fails.
pub(super) fn object(text: &str, key: &str) -> Result<Value, String> {
    let bytes = &text.as_bytes()[..text.len().min(MAX_BYTES)];
    let mut why = (0, "it has no JSON object".to_owned());
    let mut left = READS * bytes.len();
    for start in bytes.find_iter("{") {
        let from = &bytes[start..];
        // Braces of code and of words, told from an object at little cost.
        if !from[1..].trim_ascii_start().starts_with(b"\"") {
            continue;
        }
        let (len, read) = match closing(from) {
            Some(len) => (len, json::parse(&from[..len])),
            None => (from.len(), Err("its JSON is cut short".to_owned())),
        };
        match read {
            Ok(value) if value.get(key).is_some() => return Ok(value),
            Ok(_) if len > why.0 => why = (len, format!("its JSON has no {key}")),
            Err(e) if len > why.0 => why = (len, e),
            _ => {}
        }
        let Some(rest) = left.checked_sub(len) else {
            break;
        };
        left = rest;
    }
    Err(why.1)
}

/// How long the JSON object `text` starts with is, when it ends.
pub(super) fn closing(text: &[u8]) -> Option<usize> {
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    for (i, &b) in text.iter().enumerate() {
        match b {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'{' if !quoted => depth += 1,
            b'}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}
