//! An agent's JSON where it isn't quite that, and it's plain what was meant:
//! a quote or a line break within a text that isn't escaped, an escape
//! there's none of, other quotes, a comma too many, another language's words,
//! or the last braces missing.

use crate::plugin::json::{self, Value};

/// How far one thing in it is in another.
const DEPTH: usize = 12;

/// The object that `text` starts with, how long it is, and whether its end
/// is there; `None` when it isn't plain what was meant.
pub(super) fn mend(text: &str) -> Option<(usize, Value, bool)> {
    let mut mending = Mending {
        text,
        at: 0,
        whole: true,
        out: String::with_capacity(text.len()),
    };
    mending.value(true, DEPTH)?;
    let value = json::parse(mending.out.as_bytes()).ok()?;
    Some((mending.at, value, mending.whole))
}

struct Mending<'a> {
    text: &'a str,
    /// Up to where it's read.
    at: usize,
    whole: bool,
    /// That, as JSON.
    out: String,
}

impl<'a> Mending<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// What's next past any blank.
    fn next(&mut self) -> Option<char> {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
        self.rest().chars().next()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.rest().chars().next()?;
        self.at += c.len_utf8();
        Some(c)
    }

    /// Reads a value, which an object has, or else a list.
    fn value(&mut self, in_object: bool, depth: usize) -> Option<()> {
        match self.next()? {
            '{' => self.all(true, depth),
            '[' => self.all(false, depth),
            c if is_quote(c) => self.string(if in_object { In::Object } else { In::List }),
            _ => self.word(),
        }
    }

    /// Reads all of an object, or else of a list.
    fn all(&mut self, object: bool, depth: usize) -> Option<()> {
        let depth = depth.checked_sub(1)?;
        let (open, close) = if object { ('{', '}') } else { ('[', ']') };
        self.take();
        self.out.push(open);
        let (mut any, mut comma) = (false, false);
        loop {
            match self.next() {
                Some(c) if c == close => {
                    self.take();
                    break;
                }
                Some(',') if any && !comma => {
                    self.take();
                    comma = true;
                }
                // Its end is missing.
                None | Some('}' | ']') if any && !comma => {
                    self.whole = false;
                    break;
                }
                Some(_) if any && !comma => return None,
                _ => {
                    self.out.push_str(if any { "," } else { "" });
                    if object {
                        self.string(In::Name)?;
                        (self.next()? == ':').then(|| self.take())?;
                        self.out.push(':');
                    }
                    self.value(object, depth)?;
                    (any, comma) = (true, false);
                }
            }
        }
        self.out.push(close);
        Some(())
    }

    fn string(&mut self, within: In) -> Option<()> {
        self.next();
        let open = self.take().filter(|c| is_quote(*c))?;
        let closes = |c| match open {
            '"' | '\'' => c == open,
            _ => is_quote(c) && c != '\'',
        };
        let mut text = String::new();
        loop {
            match self.take()? {
                '\\' => self.escape(&mut text)?,
                c if closes(c) && self.ends(within) => break,
                c => text.push(c),
            }
        }
        json::string(&mut self.out, &text);
        Some(())
    }

    fn escape(&mut self, text: &mut String) -> Option<()> {
        match self.take()? {
            'n' => text.push('\n'),
            'r' => text.push('\r'),
            't' => text.push('\t'),
            c @ ('"' | '\'' | '\\' | '/') => text.push(c),
            'u' => {
                let hex = self.rest().get(..4);
                let code = hex.and_then(|hex| u32::from_str_radix(hex, 16).ok());
                if let Some(c) = code.and_then(char::from_u32) {
                    text.push(c);
                    self.at += 4;
                } else {
                    text.push_str("\\u");
                }
            }
            c => text.extend(['\\', c]),
        }
        Some(())
    }

    /// Whether a text ends at the quote just read: what's after it goes on
    /// with what it's `within`.
    fn ends(&self, within: In) -> bool {
        let rest = self.rest().trim_start();
        let ends = |rest: &str| {
            // The ends of what it's in, and nothing of words after.
            let left = rest.trim_start_matches(|c: char| c.is_whitespace() || "}]".contains(c));
            left.is_empty() || left.starts_with(',')
        };
        let Some(more) = rest.strip_prefix(',').map(str::trim_start) else {
            return match within {
                In::Name => rest.starts_with(':'),
                In::Object | In::List => ends(rest),
            };
        };
        match within {
            In::Name => false,
            In::Object => ends(more) || is_name(more),
            In::List => ends(more) || more.starts_with(|c| is_quote(c) || "{[".contains(c)),
        }
    }

    /// A number, or a word that JSON has or Python does.
    fn word(&mut self) -> Option<()> {
        let rest = self.rest();
        let part = |c: char| c.is_alphanumeric() || "+-.".contains(c);
        let word = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        let says = match word.to_lowercase().as_str() {
            "true" => "true",
            "false" => "false",
            "null" | "none" => "null",
            _ => word.parse::<f64>().ok().map(|_| word)?,
        };
        self.at += word.len();
        self.out.push_str(says);
        Some(())
    }
}

/// What a text is in.
#[derive(Clone, Copy)]
enum In {
    /// An object, which has it as a name.
    Name,
    Object,
    List,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '“' | '”')
}

/// Whether `text` starts with a name, as an object has it.
fn is_name(text: &str) -> bool {
    let name = text.strip_prefix(is_quote).unwrap_or_default();
    let end = name.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
    let after = end.strip_prefix(is_quote).unwrap_or_default();
    end.len() < name.len() && after.trim_start().starts_with(':')
}
