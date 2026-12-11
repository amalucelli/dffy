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
}

/// What a run cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cost {
    /// In millionths of a dollar.
    pub millionths: usize,
    /// It's what every agent cost, and not of some alone.
    pub whole: bool,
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
            }),
            first_word: words.max(),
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
        ];
        for (key, value) in more {
            fields.extend(value.map(|value| (key, number(value))));
        }
        if let Some(cost) = &self.cost {
            fields.push(("whole_cost", Value::Bool(cost.whole)));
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
            }),
            first_word: of("word_ms"),
        })
    }
}

fn millis(time: Duration) -> usize {
    usize::try_from(time.as_millis()).unwrap_or(usize::MAX)
}
