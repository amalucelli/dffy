//! The asks that a run makes of agents: one for each of the readers of a
//! change, some of them at once, and a last one that puts what they raised
//! in order and makes their pages one walkthrough. A change is read twice,
//! by readers given the same files that know nothing of each other: what one
//! read raises is a sample, and what both do is more likely so. Pages need
//! one telling, so only the first read writes them.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::Ask;
use super::request::Prepared;
use super::summary::order::{self, Order};
use super::summary::pages::{self, Draft, Story, Written};
use super::summary::{Described, Telling};
use crate::copy::ChangeCopy;
use crate::plugin::agent::{Cwd, Ends, Request, Used};
use crate::review::groups::decisions::raised::Raised;
use crate::review::session::plural;

/// How many readers read at once.
const AT_ONCE: usize = 6;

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
    pub(super) described: Box<Described>,
    /// One at least.
    pub(super) readers: Vec<Reader>,
    last: Last,
    /// What the agent of that used, if that's known.
    last_used: Option<Used>,
    /// What a reader's prompt ends with.
    ends: Ends,
    cwd: Cwd,
    /// For as long as a reader is still to be asked.
    copy: Option<ChangeCopy>,
    beside: Option<PathBuf>,
}

/// Who reads a change.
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

/// The ask that puts in order what they raised, and the pages they wrote.
enum Last {
    /// Not made.
    No,
    /// About this many decisions and this many pages, none of what needs no
    /// order.
    Asked { raised: usize, pages: usize },
    /// What it said of each, if that's of use.
    Ended(Option<Order>, Option<Story>),
}

impl Asks {
    pub(super) fn new(prepared: Prepared) -> Self {
        // The reads of a share side by side, so that both have said what
        // they raise of it about as early.
        let shares = prepared.prompts.into_iter().enumerate();
        let readers = shares.flat_map(|(share, prompts)| {
            let prompts = prompts.into_iter().enumerate();
            prompts.map(move |(read, prompt)| Reader {
                prompt: Some(prompt),
                share,
                read,
                ..Reader::default()
            })
        });
        Self {
            described: prepared.described,
            readers: readers.collect(),
            last: Last::No,
            last_used: None,
            ends: prepared.ends,
            cwd: prepared.cwd,
            copy: prepared.copy,
            beside: prepared.beside,
        }
    }

    /// The next of run `run`'s asks to make, as many as there may be at
    /// once.
    pub(super) fn next(&mut self, run: u64) -> Vec<Ask> {
        let going = self.readers.iter().filter(|r| r.is_going()).count();
        let mut out = Vec::new();
        for (number, reader) in self.readers.iter_mut().enumerate() {
            if going + out.len() == AT_ONCE {
                return out;
            }
            if let Some(prompt) = reader.prompt.take() {
                out.push(Ask {
                    id: ask_id(run, number),
                    request: ask(prompt, self.ends),
                    cwd: self.cwd,
                    copy: self.copy.clone(),
                    beside: self.beside.clone(),
                });
            }
        }
        self.copy = None;
        out
    }

    /// The pages that the last ask is to make one walkthrough of: those of
    /// several readers, or of a run before and this one. One reader's are
    /// one telling already.
    pub(super) fn pages_to_join(&self) -> Vec<Draft> {
        let drafts = pages::drafts(&self.readers, &self.described);
        let first = drafts.first().map(|draft| draft.from);
        if drafts.iter().all(|draft| Some(draft.from) == first) {
            return Vec::new();
        }
        drafts
    }

    /// What its readers wrote to read the change by, if they were asked to:
    /// as the last ask has it, or else as they did. What several wrote is
    /// none yet while that's still to answer: each knew only its own files.
    /// `agent` is whose words they are, and `sentence` what it said the
    /// change is.
    pub(super) fn pages(&self, agent: &str, sentence: &str) -> Option<Written<'_>> {
        let story = match &self.last {
            Last::Ended(_, story) => story.as_ref(),
            Last::No | Last::Asked { .. } if self.pages_to_join().is_empty() => None,
            Last::No | Last::Asked { .. } => return pages::unjoined(&self.described),
        };
        pages::written(&self.readers, &self.described, (agent, sentence, story))
    }

    /// The ask of run `run` that has an agent put those `raised` in order,
    /// and make one telling of these `pages` of what `sentence` says.
    pub(super) fn order(
        &mut self,
        run: u64,
        raised: &[Raised],
        (pages, sentence): (&[Draft], &str),
    ) -> Ask {
        self.last = Last::Asked {
            raised: raised.len(),
            pages: pages.len(),
        };
        let mut prompt = String::new();
        if !raised.is_empty() {
            prompt.push_str(&order::prompt(raised));
        }
        if !pages.is_empty() {
            pages::to_join(&mut prompt, pages, (&self.described.about, sentence));
        }
        Ask {
            id: ask_id(run, self.readers.len()),
            request: ask(prompt, Ends::default()),
            cwd: Cwd::Empty,
            copy: None,
            beside: None,
        }
    }

    /// The ids of run `run`'s asks that are going.
    pub(super) fn going(&self, run: u64) -> Vec<u64> {
        let readers = self.readers.iter().enumerate();
        let going = readers.filter(|(_, reader)| reader.is_going());
        let last = matches!(self.last, Last::Asked { .. }).then_some(self.readers.len());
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
        let reader = self.readers.get_mut(number).filter(|r| r.is_going());
        reader.is_some_and(|reader| reader.telling.hear(words, &self.described))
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
            let Last::Asked { raised, pages } = self.last else {
                return false;
            };
            let text = end.unwrap_or_default();
            let order = (raised > 0).then(|| Order::read(&text, raised)).flatten();
            let story = (pages > 0).then(|| Story::read(&text, pages)).flatten();
            self.last = Last::Ended(order, story);
            return true;
        }
        let reader = self.readers.get_mut(number).filter(|r| r.is_going());
        let Some(reader) = reader else {
            return false;
        };
        let answer = end.as_ref().ok().map(String::as_str);
        reader.telling.end(answer, &self.described);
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
            Last::Ended(order, _) => order.as_ref(),
            Last::No | Last::Asked { .. } => None,
        }
    }

    /// What they're doing, `agent` being whose they are, once that's known,
    /// `opened` how many files of how many they opened and `raised` how many
    /// decisions there are so far.
    pub(super) fn words(&self, agent: Option<&str>, opened: Option<&str>, raised: usize) -> String {
        if let Some(orders) = self.orders(agent) {
            return orders;
        }
        let asking = match agent {
            Some(agent) => format!("asking {agent}…"),
            None => "asking…".to_owned(),
        };
        let Some(step) = self.step() else {
            return asking;
        };
        if self.is_one_share() {
            return format!("{asking} {step}");
        }
        format!("{asking} {}", progress(self.counts(), opened, raised))
    }

    /// That what they said is being put in order, once that's all that's
    /// left.
    pub(super) fn orders(&self, agent: Option<&str>) -> Option<String> {
        let Last::Asked { raised, pages } = self.last else {
            return None;
        };
        let agent = agent.unwrap_or("the agent");
        let order = format!("{} in order", plural(raised, "decision"));
        let parts = format!("the parts together, from {}", plural(pages, "draft"));
        Some(match (raised, pages) {
            (_, 0) => format!("{agent} is putting {order}…"),
            (0, _) => format!("{agent} is putting {parts}…"),
            _ => format!("{agent} is putting {parts}, and {order}…"),
        })
    }

    /// How far they are: what the first says that it's doing, or of several
    /// shares, how many are done.
    pub(super) fn step(&self) -> Option<String> {
        if self.is_one_share() {
            return self.readers.iter().find_map(|r| r.progress.clone());
        }
        Some(done(self.counts()))
    }

    /// How many readers go on and how many are done, of how many.
    fn counts(&self) -> (usize, usize, usize) {
        let going = self.readers.iter().filter(|r| r.is_going()).count();
        let done = self.readers.iter().filter(|r| r.end.is_some()).count();
        (going, done, self.readers.len())
    }

    /// One share, read twice: what the first read does says it.
    fn is_one_share(&self) -> bool {
        self.readers.iter().all(|reader| reader.share == 0)
    }
}

/// How far several readers are, `going` and `done` of `of`, with what they
/// `opened` and how many decisions they `raised`: `1 reader, 17/18 done ·
/// 69 files in the prompt, 1 more opened, of 70 · 8 decisions so far`.
/// Short, as a status bar cuts the end, which is the decisions.
pub(super) fn progress(
    counts: (usize, usize, usize),
    opened: Option<&str>,
    raised: usize,
) -> String {
    let mut out = done(counts);
    if let Some(opened) = opened {
        let _ = write!(out, " · {opened}");
    }
    let _ = write!(out, " · {} so far", plural(raised, "decision"));
    out
}

fn done((going, done, of): (usize, usize, usize)) -> String {
    format!("{}, {done}/{of} done", plural(going, "reader"))
}

fn ask(prompt: String, ends: Ends) -> Request {
    Request::Ask {
        agent: None,
        prompt,
        ends,
    }
}
