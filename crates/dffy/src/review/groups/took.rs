//! What it took an agent, or several, to read a change: kept with what they
//! said of it, to say so there and before the next run. What isn't known of
//! each agent isn't known of the run, but for the cost, of which a part is
//! the least it was.

use std::time::Duration;

use super::kept;
use crate::plugin::agent::Used;
use crate::plugin::json::Value;
use crate::review::number;

/// What a run took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Took {
    /// How long, until what came of it was there to take.
    pub time: Duration,
    /// And until the first decision was.
    pub first: Option<Duration>,
    /// How many agents were asked.
    pub agents: usize,
    /// How often their models answered.
    pub turns: Option<usize>,
    /// The tokens they were sent and wrote.
    pub tokens: Option<usize>,
    pub cost: Option<Cost>,
    /// How long it took the slowest of them to say something, in
    /// milliseconds: what's kept to tell where the time goes.
    first_word: Option<usize>,
    /// The changed lines its readers were given, and how many readers
    /// there were, side by side, for each of its reads.
    pub read: Option<(usize, usize)>,
}

/// What earlier runs took for the lines they read, to say what another
/// would take: [`Pace::of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pace {
    /// How many runs it's of.
    pub runs: usize,
    /// Their time, in milliseconds, and the lines each reader of theirs had,
    /// summed: readers read side by side, so a run's time goes by those.
    ms: usize,
    reader_lines: usize,
    /// Of those whose cost is what an API key was charged: what they cost,
    /// in millionths of a dollar, whether that's all of it, and their
    /// lines.
    cost: usize,
    whole: bool,
    cost_lines: usize,
}

/// What a run would take, by a [`Pace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Takes {
    pub time: Duration,
    pub cost: Option<Cost>,
}

impl Pace {
    /// Of the runs that took `took`: `None` when none says what it read.
    pub(crate) fn of_runs<'a>(took: impl IntoIterator<Item = &'a Took>) -> Option<Self> {
        let mut out = Self {
            runs: 0,
            ms: 0,
            reader_lines: 0,
            cost: 0,
            whole: true,
            cost_lines: 0,
        };
        for took in took {
            let Some((lines, readers)) = took.read.filter(|&(lines, _)| lines > 0) else {
                continue;
            };
            out.runs += 1;
            out.ms = out.ms.saturating_add(millis(took.time));
            out.reader_lines += (lines / readers.max(1)).max(1);
            if let Some(cost) = took.cost.filter(|cost| cost.api_key) {
                out.cost = out.cost.saturating_add(cost.millionths);
                out.whole &= cost.whole;
                out.cost_lines += lines;
            }
        }
        (out.runs > 0).then_some(out)
    }

    /// What a run of `lines` changed lines, by `readers` side by side,
    /// would take at this pace.
    pub(crate) fn of(&self, (lines, readers): (usize, usize)) -> Takes {
        let each = lines / readers.max(1);
        let ms = self.ms.saturating_mul(each) / self.reader_lines.max(1);
        Takes {
            time: Duration::from_millis(u64::try_from(ms).unwrap_or(u64::MAX)),
            cost: (self.cost_lines > 0).then(|| Cost {
                millionths: self.cost.saturating_mul(lines) / self.cost_lines,
                whole: self.whole,
                api_key: true,
            }),
        }
    }

    /// How long a run of so much took before: `None` where each reader had
    /// far more lines in those runs, or far fewer, as the time a run takes
    /// whatever it reads counts for more the fewer there are.
    pub(crate) fn like(&self, (lines, readers): (usize, usize)) -> Option<Duration> {
        let each = (lines / readers.max(1)).max(1);
        let before = (self.reader_lines / self.runs.max(1)).max(1);
        let alike = each <= 3 * before && before <= 3 * each;
        alike.then(|| self.of((lines, readers)).time)
    }

    /// For each 1,000 changed lines: how long a reader takes, and what a
    /// run costs, when that's known.
    pub(crate) fn per_thousand(&self) -> Takes {
        self.of((1000, 1))
    }
}

/// What a run cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cost {
    /// In millionths of a dollar.
    pub millionths: usize,
    /// It's what every agent cost, and not of some alone.
    pub whole: bool,
    /// Every agent ran on an API key, so it's what those keys were charged,
    /// at the API's prices. Else it's what the agents' programs say the
    /// run would cost at those prices, which isn't what a plan's
    /// subscriber pays.
    pub api_key: bool,
}

impl Took {
    /// Of a run that took so long, until the first decision too, whose
    /// agents `used` this, as far as that's known of each.
    pub(super) fn new((time, first): (Duration, Option<Duration>), used: &[Option<Used>]) -> Self {
        let all = |of: fn(&Used) -> Option<usize>| -> Option<usize> {
            used.iter().map(|used| used.as_ref().and_then(of)).sum()
        };
        let costs = || used.iter().map(|used| used.as_ref()?.cost);
        let known = costs().flatten().count();
        let words = used.iter().flatten().filter_map(|used| used.first_ms);
        // As it's kept.
        let whole = |time: Duration| Duration::from_millis(millis(time) as u64);
        Self {
            time: whole(time),
            first: first.map(whole),
            agents: used.len(),
            turns: all(|used| used.turns),
            tokens: all(|used| used.tokens),
            cost: (known > 0).then(|| Cost {
                millionths: costs().flatten().sum(),
                whole: known == used.len(),
                api_key: used
                    .iter()
                    .all(|used| used.is_some_and(|used| used.api_key)),
            }),
            first_word: words.max(),
            read: None,
        }
    }

    pub(super) fn value(&self) -> Value {
        let mut fields = vec![
            ("ms", number(millis(self.time))),
            ("agents", number(self.agents)),
        ];
        let more = [
            ("first_ms", self.first.map(millis)),
            ("word_ms", self.first_word),
            ("turns", self.turns),
            ("tokens", self.tokens),
            ("cost", self.cost.map(|cost| cost.millionths)),
            ("lines", self.read.map(|(lines, _)| lines)),
            ("readers", self.read.map(|(_, readers)| readers)),
        ];
        for (key, value) in more {
            fields.extend(value.map(|value| (key, number(value))));
        }
        if let Some(cost) = &self.cost {
            fields.push(("whole_cost", Value::Bool(cost.whole)));
            if cost.api_key {
                fields.push(("api_key", Value::Bool(true)));
            }
        }
        kept::object(fields)
    }

    /// `None` for what isn't one.
    pub(super) fn decode(value: &Value) -> Option<Self> {
        let of = |key| value.get(key).and_then(Value::as_usize);
        let time = |key| of(key).map(|ms| Duration::from_millis(ms as u64));
        Some(Self {
            time: time("ms")?,
            first: time("first_ms"),
            agents: of("agents")?,
            turns: of("turns"),
            tokens: of("tokens"),
            cost: of("cost").map(|millionths| Cost {
                millionths,
                whole: value.get("whole_cost") == Some(&Value::Bool(true)),
                api_key: value.get("api_key") == Some(&Value::Bool(true)),
            }),
            first_word: of("word_ms"),
            read: of("lines").zip(of("readers")),
        })
    }
}

fn millis(time: Duration) -> usize {
    usize::try_from(time.as_millis()).unwrap_or(usize::MAX)
}
