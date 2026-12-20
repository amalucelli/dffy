//! The JSON in an agent's answer, found in the reply's text whatever is
//! around it, and what its fields say.

use dffy_core::bstr::ByteSlice as _;
use dffy_core::document::Side;

use crate::plugin::json::{self, Value};

/// How much of an answer is read, in bytes.
const MAX_BYTES: usize = 1 << 20;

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
