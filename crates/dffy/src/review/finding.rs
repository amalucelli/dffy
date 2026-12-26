//! A problem that a reviewer found in a change: a thread's first comment
//! with what the reviewer says of it in a `finding` field. The comment has
//! the place and the words, the problem in its first paragraph and what
//! happens because of it in the rest. Reviewers give findings as JSON, which
//! [`read`] checks; docs/findings.md is the contract.

use std::ops::Range;

use dffy_core::document::Side;

use super::{Comment, Purpose};
use crate::plugin::json::{self, Value};

/// The most characters of a finding's words.
pub(crate) const MAX_SAYS: usize = 200;
pub(crate) const MAX_BECAUSE: usize = 400;
const MAX_CHECK: usize = 24;

/// The most that are taken at once.
pub(crate) const MOST: usize = 100;

/// What was checked that found it. They're in the order that they're listed
/// in: what matters most first.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Check {
    Wrong,
    Unsafe,
    Slow,
    Untested,
    /// The reviewer's own name for what it looked for.
    Other(String),
    Simpler,
}

impl Check {
    /// The five that dffy asks about, in order.
    pub(crate) const OWN: [Self; 5] = [
        Self::Wrong,
        Self::Unsafe,
        Self::Slow,
        Self::Untested,
        Self::Simpler,
    ];

    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Wrong => "wrong",
            Self::Unsafe => "unsafe",
            Self::Slow => "slow",
            Self::Untested => "untested",
            Self::Other(name) => name,
            Self::Simpler => "simpler",
        }
    }

    /// The one called `name`, in whatever case.
    pub(crate) fn named(name: &str) -> Self {
        let name = name.trim().to_lowercase();
        let mut own = Self::OWN.into_iter();
        own.find(|of| of.name() == name)
            .unwrap_or(Self::Other(name))
    }

    /// Whether one of these keeps a change from going in.
    pub(crate) fn holds(&self) -> bool {
        matches!(self, Self::Wrong | Self::Unsafe)
    }

    /// Whether it's something that happens, which can be made to.
    fn happens(&self) -> bool {
        !matches!(self, Self::Untested | Self::Simpler)
    }
}

/// How bad a finding is, the worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) enum Harm {
    /// It loses work, or crashes.
    Loses,
    #[default]
    Wrong,
    Minor,
}

impl Harm {
    const ALL: [Self; 3] = [Self::Loses, Self::Wrong, Self::Minor];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Loses => "loses",
            Self::Wrong => "wrong",
            Self::Minor => "minor",
        }
    }
}

/// How its reviewer knows, the surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Known {
    /// It ran the code and saw it.
    Ran,
    /// It followed the code to it.
    Traced,
    Suspects,
}

impl Known {
    const ALL: [Self; 3] = [Self::Ran, Self::Traced, Self::Suspects];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Traced => "traced",
            Self::Suspects => "suspects",
        }
    }
}

/// The `finding` field of a thread's first comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub check: Check,
    pub harm: Harm,
    pub known: Known,
    /// Who else found it, or in another run, by name, besides the comment's
    /// author.
    pub also: Vec<String>,
}

impl Finding {
    /// Whether it keeps the change from going in while nothing is done about
    /// it.
    pub(crate) fn holds(&self) -> bool {
        self.check.holds() && self.harm != Harm::Minor
    }

    pub(super) fn from_value(value: &Value) -> Result<Self, String> {
        let bad = |key: &str, of: &str| format!("`finding.{key}` must be {of}");
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let check = text("check").ok_or_else(|| bad("check", "a string"))?;
        let also = match value.get("also") {
            None | Some(Value::Null) => Vec::new(),
            Some(also) => (also.as_array().into_iter().flatten())
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        };
        Ok(Self {
            check: Check::named(check),
            harm: (text("harm").and_then(|of| one(&Harm::ALL, Harm::name, of)))
                .ok_or_else(|| bad("harm", "loses, wrong or minor"))?,
            known: (text("known").and_then(|of| one(&Known::ALL, Known::name, of)))
                .ok_or_else(|| bad("known", "ran, traced or suspects"))?,
            also,
        })
    }

    pub(super) fn to_value(&self) -> Value {
        let text = |s: &str| Value::String(s.to_owned());
        let mut fields = vec![
            ("check".to_owned(), text(self.check.name())),
            ("harm".to_owned(), text(self.harm.name())),
            ("known".to_owned(), text(self.known.name())),
        ];
        if !self.also.is_empty() {
            let also = self.also.iter().map(|name| text(name)).collect();
            fields.push(("also".to_owned(), Value::Array(also)));
        }
        Value::Object(fields)
    }
}

fn one<T: Copy>(all: &[T], name: fn(T) -> &'static str, wanted: &str) -> Option<T> {
    let wanted = wanted.trim().to_lowercase();
    all.iter().copied().find(|of| name(*of) == wanted)
}

/// The problem that `comment`, a finding's, says there is, and what happens
/// because of it.
pub(crate) fn words(comment: &Comment) -> (&str, &str) {
    let (says, because) = (comment.text.split_once("\n\n")).unwrap_or((&comment.text, ""));
    (says.trim(), because.trim())
}

/// What came of a fix, as the agent that had it to make says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Tested,
    Fixed,
    NotSo,
    Unclear,
}

impl Outcome {
    /// What an answer starts with that says so.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Tested => "fixed, with a test",
            Self::Fixed => "fixed",
            Self::NotSo => "not so",
            Self::Unclear => "couldn't tell",
        }
    }

    /// What the [`answer`] in `thread` starts with; `None` without one, or
    /// where it starts with none of these.
    pub(crate) fn of(thread: &[&Comment]) -> Option<Self> {
        let answer = answer(thread)?;
        let words = answer.text.trim_start_matches(|c: char| !c.is_alphabetic());
        let words = words.replace('\u{2019}', "'").to_lowercase();
        let all = [Self::Tested, Self::Fixed, Self::NotSo, Self::Unclear];
        let is = |of: &Self| {
            let rest = words.strip_prefix(of.words());
            rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        };
        all.into_iter().find(is)
    }
}

/// The last answer in `thread`, one of a fix; `None` while there's none to
/// what the user said last, who may have started the thread.
pub(crate) fn answer<'a>(thread: &[&'a Comment]) -> Option<&'a Comment> {
    (thread.first()?.purpose == Some(Purpose::Fix)).then_some(())?;
    let asked = thread.iter().rposition(|of| of.author.is_empty())?;
    thread[asked + 1..].last().copied()
}

/// What an agent is asked for at the end of a finding's thread, after the
/// thread itself. With `prove` it's to make the problem happen before it
/// changes anything.
pub(super) fn asks(finding: &Finding, prove: bool) -> String {
    let mut out = String::from("A reviewer says this is so, and it may not be. ");
    if prove && finding.check.happens() {
        out.push_str(
            "Make it happen first: where the repository has tests, write one that fails because \
             of it. Then fix it and see that test pass. If it isn't so, or you can't make it \
             happen, change nothing. ",
        );
    } else {
        out.push_str("If it isn't so, change nothing. ");
    }
    out.push_str(&answers(finding.check != Check::Simpler));
    out
}

/// What an agent is asked for at the end of the thread of any other fix.
pub(super) fn asks_fix() -> String {
    format!(
        "Change only what the thread's last comment asks. {}",
        answers(true)
    )
}

/// What a fix's answer is to start with, for [`Outcome::of`] to tell what
/// came of it.
fn answers(tested: bool) -> String {
    let tested = if tested {
        "\"Fixed, with a test\", "
    } else {
        ""
    };
    format!(
        "Start your reply in the thread with one of these, as it is: {tested}\"Fixed\", \
         \"Not so\" or \"Couldn't tell\". Then say what you changed, or why not.\n"
    )
}

/// A finding as a reviewer gives it, checked but for its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Given {
    /// Which of those given it is, from 1.
    pub at: usize,
    pub place: Place,
    pub says: String,
    pub because: String,
    pub finding: Finding,
}

/// What a reviewer says of something that was asked for, what matters most
/// first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Answer {
    Missing,
    Part,
    /// The change does it, and nobody asked.
    Extra,
    Done,
}

impl Answer {
    const ALL: [Self; 4] = [Self::Missing, Self::Part, Self::Extra, Self::Done];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Part => "part",
            Self::Extra => "extra",
            Self::Done => "done",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        one(&Self::ALL, Self::name, name)
    }
}

/// Something that was asked for, and whether the change does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answered {
    pub answer: Answer,
    pub asked: String,
    /// What's still to do of what's done in part.
    pub missing: Option<String>,
    pub place: Option<Place>,
}

/// The most of what was asked for that's answered at once.
pub(crate) const MOST_ASKED: usize = 8;

/// What `value` answers of something that was asked for, or all that's wrong
/// with it.
pub(crate) fn answered(value: &Value) -> Result<Answered, Vec<String>> {
    let mut problems = Vec::new();
    let asked = words_of(value, "asked", MAX_SAYS, &mut problems);
    let state = value.get("state").and_then(Value::as_str);
    let answer = state.and_then(Answer::named);
    if answer.is_none() {
        problems.push("`state` must be done, part, missing or extra".to_owned());
    }
    let missing = (value.get("missing").is_some_and(|of| *of != Value::Null))
        .then(|| words_of(value, "missing", MAX_BECAUSE, &mut problems))
        .flatten();
    let placed = value.get("path").is_some_and(|of| *of != Value::Null);
    let place = placed.then(|| place(value, &mut problems)).flatten();
    match (asked, answer) {
        (Some(asked), Some(answer)) if problems.is_empty() => Ok(Answered {
            answer,
            asked,
            missing,
            place,
        }),
        _ => Err(problems),
    }
}

/// `value` as a reviewer's answer may have it, with what [`given`] and
/// [`answered`] would refuse for its length, its fields or what it leaves
/// out made fit: nobody can be asked to say it again.
pub(crate) fn tidied(value: &Value) -> Value {
    let Value::Object(fields) = value else {
        return value.clone();
    };
    let cut = |text: &str, most: usize| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        match text.char_indices().nth(most) {
            Some(_) => {
                let end = text.char_indices().nth(most - 1).map_or(0, |(at, _)| at);
                format!("{}…", text[..end].trim_end())
            }
            None => text,
        }
    };
    let is = |names: &[&'static str], of: &Value| {
        of.as_str().is_some_and(|of| {
            let of = of.trim().to_lowercase();
            names.contains(&of.as_str())
        })
    };
    let mut out: Vec<(String, Value)> = Vec::new();
    for (key, value) in fields {
        let value = match (key.as_str(), value) {
            ("says" | "asked", Value::String(text)) => Value::String(cut(text, MAX_SAYS)),
            ("because" | "missing", Value::String(text)) => Value::String(cut(text, MAX_BECAUSE)),
            ("check", Value::String(text)) => Value::String(cut(text, MAX_CHECK)),
            ("harm", of) if !is(&Harm::ALL.map(Harm::name), of) => continue,
            ("known", of) if !is(&Known::ALL.map(Known::name), of) => continue,
            (key, of) if FIELDS.contains(&key) || key == "state" => of.clone(),
            _ => continue,
        };
        out.push((key.clone(), value));
    }
    if !out.iter().any(|(key, _)| key == "known") {
        let suspects = Value::String(Known::Suspects.name().to_owned());
        out.push(("known".to_owned(), suspects));
    }
    Value::Object(out)
}

/// The fields of a finding.
const FIELDS: [&str; 9] = [
    "path", "side", "start", "end", "check", "says", "because", "harm", "known",
];

/// Some lines of a file of a change, as they're given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub path: String,
    pub side: Side,
    /// 0-based, one or more.
    pub lines: Range<usize>,
}

/// The findings `input` gives: a JSON list, an object with them in
/// `findings`, or an object a line. `Err` with everything that's wrong, by
/// the finding's number.
pub(crate) fn read(input: &[u8]) -> Result<Report, Vec<String>> {
    read_all(&values(input)?)
}

/// What a reviewer reports: what it found, and of what was asked for, what
/// the change does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Report {
    pub findings: Vec<Given>,
    pub asked: Vec<Answered>,
}

/// [`read`] of JSON that's parsed.
pub(crate) fn read_all(values: &[Value]) -> Result<Report, Vec<String>> {
    if values.len() > MOST {
        let n = values.len();
        return Err(vec![format!("{n} findings: at most {MOST} at once")]);
    }
    let (mut out, mut problems) = (Report::default(), Vec::new());
    for (i, value) in values.iter().enumerate() {
        let read = if value.get("asked").is_some() {
            answered(value).map(|of| out.asked.push(of))
        } else {
            given(i + 1, value).map(|of| out.findings.push(of))
        };
        if let Err(why) = read {
            problems.extend(why.iter().map(|why| format!("finding {}: {why}", i + 1)));
        }
    }
    if out.asked.len() > MOST_ASKED {
        let n = out.asked.len();
        problems.push(format!("{n} things asked for: at most {MOST_ASKED}"));
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

fn values(input: &[u8]) -> Result<Vec<Value>, Vec<String>> {
    let lines = input.split(|&b| b == b'\n');
    let lines: Vec<(usize, &[u8])> = (lines.enumerate())
        .filter(|(_, line)| !line.trim_ascii().is_empty())
        .collect();
    match json::parse(input) {
        Ok(Value::Array(all)) => Ok(all),
        Ok(value) => match value.get("findings") {
            Some(Value::Array(all)) => Ok(all.clone()),
            Some(_) => Err(vec!["`findings` must be a list".to_owned()]),
            None => Ok(vec![value]),
        },
        Err(why) if lines.len() < 2 => Err(vec![format!("that isn't JSON: {why}")]),
        Err(_) => {
            let (mut out, mut problems) = (Vec::new(), Vec::new());
            for (at, line) in lines {
                match json::parse(line) {
                    Ok(value) => out.push(value),
                    Err(why) => problems.push(format!("line {}: that isn't JSON: {why}", at + 1)),
                }
            }
            if problems.is_empty() {
                Ok(out)
            } else {
                Err(problems)
            }
        }
    }
}

/// The finding `value`, the `at`th given, or all that's wrong with it.
pub(crate) fn given(at: usize, value: &Value) -> Result<Given, Vec<String>> {
    let Value::Object(fields) = value else {
        return Err(vec!["it isn't an object".to_owned()]);
    };
    let mut problems = Vec::new();
    for (key, _) in fields {
        if !FIELDS.contains(&key.as_str()) {
            problems.push(format!("there's no field `{key}`: {}", FIELDS.join(", ")));
        }
    }
    let place = place(value, &mut problems);
    let says = words_of(value, "says", MAX_SAYS, &mut problems);
    let because = words_of(value, "because", MAX_BECAUSE, &mut problems);
    let check = words_of(value, "check", MAX_CHECK, &mut problems);
    let harm = match value.get("harm") {
        None | Some(Value::Null) => Some(Harm::default()),
        Some(harm) => (harm.as_str()).and_then(|of| one(&Harm::ALL, Harm::name, of)),
    };
    if harm.is_none() {
        problems.push("`harm` must be loses, wrong or minor".to_owned());
    }
    let known = value.get("known").and_then(Value::as_str);
    let known = known.and_then(|of| one(&Known::ALL, Known::name, of));
    if known.is_none() {
        problems.push("`known` must be ran, traced or suspects".to_owned());
    }
    match (place, says, because, check, harm, known) {
        (Some(place), Some(says), Some(because), Some(check), Some(harm), Some(known))
            if problems.is_empty() =>
        {
            Ok(Given {
                at,
                place,
                says,
                because,
                finding: Finding {
                    check: Check::named(&check),
                    harm,
                    known,
                    also: Vec::new(),
                },
            })
        }
        _ => Err(problems),
    }
}

/// Where `value` says it is.
pub(crate) fn place(value: &Value, problems: &mut Vec<String>) -> Option<Place> {
    let before = problems.len();
    let path = (value.get("path").and_then(Value::as_str)).filter(|path| !path.is_empty());
    if path.is_none() {
        problems.push("needs `path`, a file of the change".to_owned());
    }
    let side = match value.get("side") {
        None | Some(Value::Null) => Side::New,
        Some(Value::String(side)) if side == "new" => Side::New,
        Some(Value::String(side)) if side == "old" => Side::Old,
        Some(_) => {
            problems.push("`side` must be new or old".to_owned());
            Side::New
        }
    };
    let number = |key: &str| value.get(key).and_then(Value::as_usize).filter(|&n| n > 0);
    let start = number("start");
    let end = match value.get("end") {
        None | Some(Value::Null) => start,
        Some(_) => number("end"),
    };
    let lines = match (start, end) {
        (Some(start), Some(end)) if start <= end => Some(start - 1..end),
        (Some(_), Some(_)) => {
            problems.push("`end` is before `start`".to_owned());
            None
        }
        _ => {
            problems.push("`start` and `end` must be lines, from 1".to_owned());
            None
        }
    };
    let (path, lines) = path.zip(lines).filter(|_| problems.len() == before)?;
    Some(Place {
        path: path.strip_prefix("./").unwrap_or(path).to_owned(),
        side,
        lines,
    })
}

/// The text of `key`, on one line, of at most so many characters.
fn words_of(value: &Value, key: &str, most: usize, problems: &mut Vec<String>) -> Option<String> {
    let text = value.get(key).and_then(Value::as_str).unwrap_or_default();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let long = text.chars().count();
    if text.is_empty() {
        problems.push(format!("needs `{key}`, some text"));
    } else if long > most {
        problems.push(format!("`{key}` has {long} characters: at most {most}"));
    } else {
        return Some(text);
    }
    None
}

impl Place {
    /// `src/a.rs:3-5`.
    pub(crate) fn words(&self) -> String {
        let (first, last) = (self.lines.start + 1, self.lines.end);
        let old = match self.side {
            Side::Old => ", as it was",
            Side::New => "",
        };
        if first == last {
            format!("{}:{first}{old}", self.path)
        } else {
            format!("{}:{first}-{last}{old}", self.path)
        }
    }
}

#[cfg(test)]
mod tests;
