//! The asks that a run makes of agents: one, or when several read a change,
//! one for each of these readers, some of them at once, and a last one that
//! puts what they raised in order. A change is read twice, by readers given
//! the same files that know nothing of each other: what one read raises is
//! a sample, and what both do is more likely so.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::Ask;
use super::request::{Asked, Prepared};
use super::summary::order::{self, Order};
use super::summary::{self, Telling};
use crate::copy::ChangeCopy;
use crate::plugin::agent::{Cwd, Ends, Request, Used};
use crate::review::groups::decisions::raised::Raised;
use crate::review::session::plural;

/// How many readers read at once.
const AT_ONCE: usize = 6;

/// How many times a change is read, each share of it by a reader of its
/// own.
const READS: usize = 2;

/// The asks of a run have its id, each with its number from 0 above this
/// many bits, which no run's id comes to.
const BITS: u32 = 32;

/// The run that ask `id` is of, and its number there.
pub(super) fn run_of(id: u64) -> (u64, usize) {
    let number = usize::try_from(id >> BITS).unwrap_or(usize::MAX);
    (id & ((1 << BITS) - 1), number)
}

fn ask_id(run: u64, number: usize) -> u64 {
    run | (number as u64) << BITS
}

/// What a run asks.
pub(super) struct Asks {
    /// What its answers are taken by.
    pub(super) asked: Asked,
    /// One at least.
    pub(super) readers: Vec<Reader>,
    last: Last,
    /// What the agent of that used, if that's known.
    last_used: Option<Used>,
    cwd: Cwd,
    /// For as long as a reader is still to be asked.
    copy: Option<ChangeCopy>,
    beside: Option<PathBuf>,
}

/// Who reads a change, or sorts it.
#[derive(Default)]
pub(super) struct Reader {
    /// Until it's asked.
    prompt: Option<String>,
    progress: Option<String>,
    /// What it said so far of a change it reads.
    pub(super) telling: Telling,
    /// The files that it opened, when that's known, and what it used.
    pub(super) opened: Option<Vec<String>>,
    used: Option<Used>,
    /// Its answer, or why there's none, once it ended.
    pub(super) end: Option<Result<String, String>>,
    /// It was stopped at its turns, before it said all it would.
    pub(super) out_of_turns: bool,
    /// Which of the files it's given, by [`super::summary::Described::shares`],
    /// and of which read it's one.
    pub(super) share: usize,
    pub(super) read: usize,
}

impl Reader {
    fn is_going(&self) -> bool {
        self.prompt.is_none() && self.end.is_none()
    }
}

/// The ask that puts in order what they raised.
enum Last {
    /// Not made.
    No,
    /// About this many.
    Asked(usize),
    /// What it said, if that's of use.
    Ended(Option<Order>),
}

impl Asks {
    pub(super) fn new(prepared: Prepared) -> Self {
        let reads = match prepared.asked {
            Asked::Summary(_) => READS,
            Asked::Groups(_) => 1,
        };
        // The reads of a share side by side, so that both have said what
        // they raise of it about as early.
        let shares = prepared.prompts.into_iter().enumerate();
        let readers = shares.flat_map(|(share, prompt)| {
            (0..reads).map(move |read| Reader {
                prompt: Some(prompt.clone()),
                share,
                read,
                ..Reader::default()
            })
        });
        Self {
            asked: prepared.asked,
            readers: readers.collect(),
            last: Last::No,
            last_used: None,
            cwd: prepared.cwd,
            copy: prepared.copy,
            beside: prepared.beside,
        }
    }

    /// The next of run `run`'s asks to make, as many as there may be at
    /// once.
    pub(super) fn next(&mut self, run: u64) -> Vec<Ask> {
        let going = self.readers.iter().filter(|r| r.is_going()).count();
        let ends = match &self.asked {
            Asked::Summary(_) => summary::request::ENDS,
            Asked::Groups(_) => Ends::default(),
        };
        let mut out = Vec::new();
        for (number, reader) in self.readers.iter_mut().enumerate() {
            if going + out.len() == AT_ONCE {
                return out;
            }
            if let Some(prompt) = reader.prompt.take() {
                out.push(Ask {
                    id: ask_id(run, number),
                    request: ask(prompt, ends),
                    cwd: self.cwd,
                    copy: self.copy.clone(),
                    beside: self.beside.clone(),
                });
            }
        }
        self.copy = None;
        out
    }

    /// The ask of run `run` that has an agent put those `raised` in order.
    pub(super) fn order(&mut self, run: u64, raised: &[Raised]) -> Ask {
        self.last = Last::Asked(raised.len());
        Ask {
            id: ask_id(run, self.readers.len()),
            request: ask(order::prompt(raised), Ends::default()),
            cwd: Cwd::Empty,
            copy: None,
            beside: None,
        }
    }

    /// The ids of run `run`'s asks that are going.
    pub(super) fn going(&self, run: u64) -> Vec<u64> {
        let readers = self.readers.iter().enumerate();
        let going = readers.filter(|(_, reader)| reader.is_going());
        let last = matches!(self.last, Last::Asked(_)).then_some(self.readers.len());
        going
            .map(|(number, _)| number)
            .chain(last)
            .map(|number| ask_id(run, number))
            .collect()
    }

    /// Ask `number` does this.
    pub(super) fn progress(&mut self, number: usize, progress: String) {
        if let Some(reader) = self.readers.get_mut(number) {
            reader.progress = Some(progress);
        }
    }

    /// Ask `number` said `words`; whether that says anything new of a
    /// change.
    pub(super) fn hear(&mut self, number: usize, words: &str) -> bool {
        let Asked::Summary(described) = &self.asked else {
            return false;
        };
        let reader = self.readers.get_mut(number).filter(|r| r.is_going());
        reader.is_some_and(|reader| reader.telling.hear(words, described))
    }

    /// Ask `number` was stopped at its turns.
    pub(super) fn out_of_turns(&mut self, number: usize) {
        if let Some(reader) = self.readers.get_mut(number) {
            reader.out_of_turns = true;
        }
    }

    /// Ask `number` used this.
    pub(super) fn use_up(&mut self, number: usize, used: Used) {
        match self.readers.get_mut(number) {
            Some(reader) => reader.used = Some(used),
            None => self.last_used = Some(used),
        }
    }

    /// What each that was asked used, as far as that's known.
    pub(super) fn used(&self) -> Vec<Option<Used>> {
        let asked = self.readers.iter().filter(|reader| reader.prompt.is_none());
        let last = (!matches!(self.last, Last::No)).then_some(self.last_used);
        asked.map(|reader| reader.used).chain(last).collect()
    }

    /// Whether any raised something to decide.
    pub(super) fn raised_some(&self) -> bool {
        self.readers
            .iter()
            .any(|reader| reader.telling.raised_some())
    }

    /// Ask `number` ended so. False for one that had already.
    pub(super) fn end(&mut self, number: usize, end: Result<String, String>) -> bool {
        if number == self.readers.len() {
            let Last::Asked(count) = self.last else {
                return false;
            };
            let order = end.ok().and_then(|text| Order::read(&text, count));
            self.last = Last::Ended(order);
            return true;
        }
        let reader = self.readers.get_mut(number).filter(|r| r.is_going());
        let Some(reader) = reader else {
            return false;
        };
        if let Asked::Summary(described) = &self.asked {
            let answer = end.as_ref().ok().map(String::as_str);
            reader.telling.end(answer, described);
        }
        reader.end = Some(end);
        true
    }

    /// Whether every reader ended.
    pub(super) fn ended(&self) -> bool {
        self.readers.iter().all(|reader| reader.end.is_some())
    }

    /// Why there's nothing to take of them, when they all failed: the first
    /// one's reason.
    pub(super) fn failed(&self) -> Option<&str> {
        let why = |reader: &Reader| match &reader.end {
            Some(Err(_)) => true,
            Some(Ok(_)) | None => false,
        };
        match &self.readers[0].end {
            Some(Err(first)) if self.readers.iter().all(why) => Some(first),
            _ => None,
        }
    }

    /// Whether any said something of a change.
    pub(super) fn said_some(&self) -> bool {
        self.readers.iter().any(|reader| !reader.telling.is_empty())
    }

    /// Whether what they raised is still to be put in order.
    pub(super) fn unordered(&self) -> bool {
        matches!(self.last, Last::No)
    }

    pub(super) fn in_order(&self) -> Option<&Order> {
        match &self.last {
            Last::Ended(order) => order.as_ref(),
            Last::No | Last::Asked(_) => None,
        }
    }

    /// What they're doing, `agent` being whose they are, once that's known,
    /// `opened` how many files of how many they opened and `raised` how many
    /// decisions there are so far.
    pub(super) fn words(&self, agent: Option<&str>, opened: Option<&str>, raised: usize) -> String {
        if let Last::Asked(count) = self.last {
            let agent = agent.unwrap_or("the agent");
            return format!("{agent} puts {} in order…", plural(count, "decision"));
        }
        let mut words = match agent {
            Some(agent) => format!("asking {agent}…"),
            None => "asking…".to_owned(),
        };
        // Of one share, read twice, what the first read does says it.
        if self.readers.iter().all(|reader| reader.share == 0) {
            if let Some(progress) = self.readers.iter().find_map(|r| r.progress.as_ref()) {
                words.push(' ');
                words.push_str(progress);
            }
            return words;
        }
        let of = self.readers.len();
        let going = self.readers.iter().filter(|r| r.is_going()).count();
        let done = self.readers.iter().filter(|r| r.end.is_some()).count();
        words.push(' ');
        words.push_str(&progress((going, done, of), opened, raised));
        words
    }
}

/// How far several readers are, `going` and `done` of `of`, with what they
/// `opened` and how many decisions they `raised`: `1 reader, 17/18 done ·
/// 69 files in the prompt, 1 more opened, of 70 · 8 decisions so far`.
/// Short, as a status bar
/// cuts the end, which is the decisions.
pub(super) fn progress(
    (going, done, of): (usize, usize, usize),
    opened: Option<&str>,
    raised: usize,
) -> String {
    let mut out = format!("{}, {done}/{of} done", plural(going, "reader"));
    if let Some(opened) = opened {
        let _ = write!(out, " · {opened}");
    }
    let _ = write!(out, " · {} so far", plural(raised, "decision"));
    out
}

fn ask(prompt: String, ends: Ends) -> Request {
    Request::Ask {
        agent: None,
        prompt,
        ends,
    }
}
