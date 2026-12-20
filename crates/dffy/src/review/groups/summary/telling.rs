//! What an agent says as it reads a change: a JSON object for each thing,
//! said once it's sure of it, among whatever else it says. Each is taken as
//! soon as it's whole, and mended where it's plain what was meant
//! ([`super::mend`]). One that can't be read is counted: it may be a
//! decision, and nobody would know.

use std::collections::HashSet;

use dffy_core::bstr::ByteSlice as _;

use super::mend::mend;
use super::pages::{heard, heard_what};
use super::{Described, MAX_SUMMARY, line};
use crate::plugin::agent::MAX_SAID;
use crate::plugin::json::{self, Value};
use crate::review::groups::answer::{self, closing};
use crate::review::groups::decisions::MOST;
use crate::review::groups::decisions::raised::{self, Dropped, Raised, yes};
use crate::review::groups::walkthrough::given::Told;

/// How much of it is read, in bytes: no more than is heard of it on the way,
/// so that whatever it says past that counts as lost.
const MAX_BYTES: usize = MAX_SAID;

/// The fields that tell one of its objects from any other, and those that
/// one of these has in another shape than it was asked for.
const FIELDS: [&str; 9] = [
    "summary",
    "decision",
    "decisions",
    "stake",
    "drop",
    "done",
    "what",
    "page",
    "pages",
];
const ODD: [&str; 2] = ["says", "proof"];

/// What an agent said so far.
#[derive(Default)]
pub(in crate::review::groups) struct Telling {
    text: String,
    /// Up to where it's read.
    at: usize,
    /// The objects taken, so that one said again isn't taken again, but for
    /// what was taken back since.
    taken: HashSet<String>,
    /// What can't be read or used, to count it once.
    lost: HashSet<String>,
    pub(super) summary: Option<String>,
    /// What it says the change is, above the pages to read it by, and these,
    /// each title once.
    pub(super) what: Option<String>,
    pub(super) pages: Vec<Told>,
    /// Pages that can't be read, or that miss some of their words.
    pub(super) wordless: usize,
    pub(super) decisions: Vec<Raised>,
    /// Those it took back.
    pub(super) back: Vec<Raised>,
    /// It said so when it was done.
    decided: bool,
    pub(super) dropped: Dropped,
}

/// The next of its objects.
enum Next {
    /// As it's written and read, and whether its end is there.
    One(String, Value, bool),
    /// The first line of one that can't be read.
    Unread(String),
}

impl Telling {
    /// Takes `more` that it said of what was `described`, and returns
    /// whether that says anything new.
    pub(in crate::review::groups) fn hear(&mut self, more: &str, described: &Described) -> bool {
        let room = MAX_BYTES.saturating_sub(self.text.len());
        let mut end = more.len().min(room);
        while !more.is_char_boundary(end) {
            end -= 1;
        }
        self.text.push_str(&more[..end]);
        if end < more.len() {
            self.lose("what there's no room for".to_owned());
        }
        self.take_all(described, false)
    }

    /// It said all it will, of which the last is the `answer`, if there's
    /// one: it may have said that on the way.
    pub(in crate::review::groups) fn end(&mut self, answer: Option<&str>, described: &Described) {
        if let Some(answer) = answer
            && !self.text.trim_end().ends_with(answer.trim())
        {
            // Apart from what broke off before it.
            self.hear("\n", described);
            self.hear(answer, described);
        }
        self.take_all(described, true);
    }

    /// Takes each of its objects there is, `over` when there'll be no more.
    fn take_all(&mut self, described: &Described, over: bool) -> bool {
        let mut new = false;
        while let Some(next) = self.next(over) {
            match next {
                Next::One(text, value, whole) => {
                    if self.taken.insert(text.clone()) {
                        let lost = self.dropped.decisions();
                        self.take(&value, whole, described);
                        if self.dropped.decisions() > lost {
                            self.lost.insert(text);
                        }
                        new = true;
                    }
                }
                Next::Unread(text) => new |= self.lose(text),
            }
        }
        new
    }

    /// Counts `text` as what can't be read, unless it was.
    fn lose(&mut self, text: String) -> bool {
        // One that starts as a page does is no decision.
        let page = text.starts_with('{')
            && names(&text)
                .next()
                .is_some_and(|name| name == "page" || name == "pages");
        let new = self.lost.insert(text);
        if page {
            self.wordless += usize::from(new);
        } else {
            self.dropped.unread += usize::from(new);
        }
        new
    }

    /// The next of its objects, `over` when one that isn't whole won't be.
    fn next(&mut self, over: bool) -> Option<Next> {
        loop {
            self.at += self.text.as_bytes()[self.at..].find_byte(b'{')?;
            let from = &self.text[self.at..];
            let inside = from[1..].trim_ascii_start();
            if inside.is_empty() && !over {
                return None;
            }
            // Braces of code and of words, told from an object at little
            // cost.
            let quoted = QUOTES.iter().any(|quote| inside.starts_with(quote))
                || inside.starts_with('\'') && starts_known(from);
            if !quoted {
                self.at += 1;
                continue;
            }
            let closed = closing(from.as_bytes());
            if let Some((len, value)) = closed.and_then(|len| Some((len, read(&from[..len])?))) {
                if is_known(&value) {
                    let text = from[..len].to_owned();
                    self.at += len;
                    return Some(Next::One(text, value, true));
                }
                if ODD.iter().any(|field| value.get(field).is_some()) {
                    let text = from[..len].to_owned();
                    self.at += len;
                    return Some(Next::Unread(text));
                }
                self.at += 1;
                continue;
            }
            // It may have broken off: then another starts a line after it.
            let bound = another(from).or_else(|| over.then_some(from.len()));
            let end = match (closed, bound) {
                (Some(closed), Some(bound)) => closed.min(bound),
                (closed, bound) => closed.or(bound)?,
            };
            let first = match closed {
                Some(_) => &from[..end],
                None => from[..end].lines().next().unwrap_or_default(),
            };
            if !starts_known(from) && !says_any(first) {
                self.at += 1;
                continue;
            }
            // In a list that goes on, each is one of it.
            if !over && closed.is_none() && in_list(&from[..end]) {
                return None;
            }
            let mut mended = [Some(end), bound].into_iter().flatten();
            let mended = mended.find_map(|end| mend(&from[..end]).filter(|(_, v, _)| is_known(v)));
            if let Some((len, value, whole)) = mended {
                let text = from[..len].to_owned();
                self.at += len;
                return Some(Next::One(text, value, whole));
            }
            // Where a quote isn't escaped, its end isn't where it looks.
            bound?;
            let text = from[..end].lines().next().unwrap_or_default().to_owned();
            self.at += end;
            return Some(Next::Unread(text));
        }
    }

    /// Takes the object `value`, whose end is there if it's `whole`.
    fn take(&mut self, value: &Value, whole: bool, described: &Described) {
        if let Some(summary) = line(value, "summary", MAX_SUMMARY) {
            self.summary = Some(summary);
        }
        let Value::Object(fields) = value else {
            return;
        };
        let list = |key: &str| value.get(key).and_then(Value::as_array);
        if let Some(what) = heard_what(value) {
            self.what = Some(what);
        }
        for pages in ["page", "pages"].iter().filter_map(|key| value.get(key)) {
            let (pages, wordless) = heard(pages);
            self.wordless += wordless;
            for page in pages {
                let title = |of: &&mut Told| of.page.title == page.page.title;
                match self.pages.iter_mut().find(title) {
                    Some(was) => *was = page,
                    None => self.pages.push(page),
                }
            }
        }
        // Each of those by one name, if it has several.
        let raised = |(key, _): &&(String, Value)| key == "decision" || key == "decisions";
        for (_, raised) in fields.iter().filter(raised) {
            self.raise(raised, described);
        }
        if value.get("decision").is_none() && value.get("stake").is_some() {
            self.raise(value, described);
        }
        if let Some(stake) = value.get("drop").and_then(Value::as_str) {
            self.drop(stake, value.get("says").and_then(Value::as_str));
        }
        self.decided |=
            (whole && list("decisions").is_some()) || value.get("done").and_then(yes) == Some(true);
    }

    fn raise(&mut self, value: &Value, described: &Described) {
        if let Value::Array(listed) = value {
            for value in listed {
                self.raise(value, described);
            }
            return;
        }
        let find = |path: &str, side, lines| described.find(path, side, lines);
        let Some(mut raised) = raised::read(value, &find, &mut self.dropped) else {
            return;
        };
        self.back.retain(|of| !of.repeats(&raised));
        if let Some(was) = self.decisions.iter_mut().find(|was| was.repeats(&raised)) {
            let other = was.words() != raised.words();
            raised.id.clone_from(&was.id);
            let before = std::mem::replace(was, raised);
            if other {
                was.take_in(before);
            } else {
                was.merged = before.merged;
            }
        } else if self.decisions.len() == MOST {
            self.dropped.extra += 1;
        } else {
            self.decisions.push(raised);
        }
    }

    /// Takes back the decision with `stake` at stake, the one that `says`
    /// this when it's told which.
    fn drop(&mut self, stake: &str, says: Option<&str>) {
        let says = says.map(str::to_lowercase);
        let is = |of: &Raised| {
            let same = says.as_ref().is_none_or(|says| {
                let end = ['.', ' '];
                of.says.to_lowercase().trim_matches(end) == says.trim_matches(end)
            });
            of.is_called(stake) && same
        };
        let all = 0..self.decisions.len();
        let fit: Vec<usize> = all.filter(|&at| is(&self.decisions[at])).collect();
        match fit[..] {
            [] => {}
            [at] => {
                self.back.push(self.decisions.remove(at));
                self.taken.clone_from(&self.lost);
            }
            _ => self.dropped.unclear += 1,
        }
    }

    /// Whether it said nothing to show.
    pub(in crate::review::groups) fn is_empty(&self) -> bool {
        self.summary.is_none() && self.decisions.is_empty()
    }

    /// Whether it raised something to decide.
    pub(in crate::review::groups) fn raised_some(&self) -> bool {
        !self.decisions.is_empty()
    }

    /// Whether it said that there's no more to decide than it did.
    pub(super) fn is_decided(&self) -> bool {
        self.decided
    }

    /// Why it's no answer, when it's empty.
    pub(in crate::review::groups) fn why(&self) -> String {
        let why = answer::object(&self.text, "summary").err();
        why.unwrap_or_else(|| "its summary is empty".to_owned())
    }
}

/// The quotes that an object's names may have, the one that JSON has first.
const QUOTES: [&str; 3] = ["\"", "“", "”"];

/// The object that `text` is, its quotes whichever they are.
fn read(text: &str) -> Option<Value> {
    let value = json::parse(text.as_bytes()).or_else(|e| {
        if !QUOTES[1..].iter().any(|quote| text.contains(quote)) {
            return Err(e);
        }
        json::parse(text.replace(['“', '”'], "\"").as_bytes())
    });
    value.ok()
}

/// Whether it's one of the objects there are.
fn is_known(value: &Value) -> bool {
    FIELDS.iter().any(|field| value.get(field).is_some())
}

/// Where, past its first line, another of its objects starts in `text`.
fn another(text: &str) -> Option<usize> {
    let lines = text.match_indices("\n{").map(|(at, _)| at + 1);
    let mut lines = lines.filter(|&at| {
        let from = &text[at..];
        let whole = || closing(from.as_bytes()).and_then(|len| read(&from[..len]));
        starts_known(from) || whole().is_some_and(|value| is_known(&value))
    });
    lines.next()
}

/// The names in `text` as an object has them: in quotes, and a colon after.
fn names(text: &str) -> impl Iterator<Item = &str> {
    let quote = |c: char| matches!(c, '"' | '\'' | '“' | '”');
    let colons = text.match_indices(':').map(|(at, _)| at);
    colons.filter_map(move |at| {
        let name = text[..at].trim_end().strip_suffix(quote)?;
        let start = name.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        start.ends_with(quote).then(|| &name[start.len()..])
    })
}

/// Whether `text` has a name that one of its objects has.
fn says_any(text: &str) -> bool {
    names(text).any(|name| FIELDS.contains(&name) || ODD.contains(&name))
}

/// Whether the first name in `text`, right after a brace, is one that one
/// of its objects has.
fn starts_known(text: &str) -> bool {
    let inside = text[1..].trim_start();
    let end = inside.find(':').unwrap_or(0);
    names(&inside[..inside.len().min(end + 1)]).any(|name| FIELDS.contains(&name))
}

/// Whether a list in `text` hasn't ended.
fn in_list(text: &str) -> bool {
    let (mut open, mut quoted, mut escaped) = (Vec::new(), false, false);
    for b in text.bytes() {
        match b {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'{' | b'[' => open.push(b),
            b'}' | b']' => drop(open.pop()),
            _ => {}
        }
    }
    open.contains(&b'[')
}
