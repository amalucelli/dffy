//! What an ask took: for how long, and the turns, tokens and dollars that
//! its agent's program says. What that doesn't say isn't known, and is
//! never worked out from anything else.

use std::time::Instant;

use serde_json::{Value, json};

/// What one run of an agent's program says it used.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Used {
    /// How often its model answered, each time after a round trip.
    pub turns: Option<u64>,
    /// The tokens its model was sent, those it had cached too, and those it
    /// wrote.
    pub sent: Option<u64>,
    pub wrote: Option<u64>,
    pub usd: Option<f64>,
    /// Whether it ran on an API key, so that `usd` is what that key is
    /// charged, rather than a login to a plan; `None` when it doesn't say.
    pub api_key: Option<bool>,
}

/// What an ask took, whose agent's program may run more than once.
pub(crate) struct Took {
    started: Instant,
    /// When it said something first.
    first: Option<Instant>,
    runs: Vec<Used>,
}

impl Took {
    /// Of an ask that starts now.
    pub(crate) fn new() -> Self {
        Self {
            started: Instant::now(),
            first: None,
            runs: Vec::new(),
        }
    }

    /// The program ran, and said something `first` then.
    pub(crate) fn ran(&mut self, first: Option<Instant>, used: Used) {
        self.first = self.first.or(first);
        self.runs.push(used);
    }

    /// For dffy: until now, with what's known of every run; null when the
    /// program never ran.
    pub(crate) fn value(&self) -> Value {
        if self.runs.is_empty() {
            return Value::Null;
        }
        let since = |at: Instant| at.duration_since(self.started).as_millis();
        let all = |of: fn(&Used) -> Option<u64>| self.runs.iter().map(of).sum::<Option<u64>>();
        let usd = self.runs.iter().map(|used| used.usd).sum::<Option<f64>>();
        let mut out = json!({"ms": u64::try_from(since(Instant::now())).ok()});
        for (key, value) in [
            (
                "first_ms",
                json!(self.first.and_then(|at| u64::try_from(since(at)).ok())),
            ),
            ("turns", json!(all(|used| used.turns))),
            ("sent_tokens", json!(all(|used| used.sent))),
            ("wrote_tokens", json!(all(|used| used.wrote))),
            ("usd", json!(usd)),
            (
                "api_key",
                if self.runs.iter().all(|used| used.api_key == Some(true)) {
                    json!(true)
                } else {
                    Value::Null
                },
            ),
        ] {
            if !value.is_null() {
                out[key] = value;
            }
        }
        out
    }
}
