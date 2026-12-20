//! What there is to settle besides decisions, which takes a decision's
//! states and keys: a problem that a reviewer found, and something that was
//! asked for, with whether the change does it.

use super::{Decision, Sheet, State};
use crate::review::finding::{Answer, Check, Finding, Outcome};
use crate::review::session::plural;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Decision,
    /// A reviewer found a problem, in the thread [`Decision::id`].
    Found(Found),
    /// Something was asked for, or it's there and nobody asked.
    Asked(Answer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub finding: Finding,
    /// Everyone who found it, by name.
    pub by: Vec<String>,
    /// When, in RFC 3339.
    pub at: String,
    /// What the agent that had it to fix said came of it.
    pub came: Option<Outcome>,
}

impl Kind {
    /// What it's called where a decision says what's at stake.
    pub(crate) fn stake(&self) -> String {
        match self {
            Self::Decision => String::new(),
            Self::Found(found) => found.finding.check.name().to_owned(),
            Self::Asked(answer) => match answer {
                Answer::Missing => "✗ not found".to_owned(),
                Answer::Part => "~ in part".to_owned(),
                Answer::Extra => "+ not asked".to_owned(),
                Answer::Done => "done".to_owned(),
            },
        }
    }

    pub(crate) fn found(&self) -> Option<&Found> {
        match self {
            Self::Found(found) => Some(found),
            Self::Decision | Self::Asked(_) => None,
        }
    }

    /// Whether one that's open keeps the change from going in.
    fn holds(&self) -> bool {
        match self {
            Self::Decision => true,
            Self::Found(found) => found.finding.holds(),
            Self::Asked(answer) => matches!(answer, Answer::Missing | Answer::Part),
        }
    }

    /// Which of the groups that a sheet lists one after the other it's in.
    fn group(&self) -> (u8, Option<&Check>) {
        match self {
            Self::Decision => (0, None),
            Self::Asked(_) => (1, None),
            Self::Found(found) => (2, Some(&found.finding.check)),
        }
    }
}

impl Decision {
    /// Whether it keeps the change from going in: nothing was done of it, or
    /// what was didn't settle it.
    pub(crate) fn is_left(&self) -> bool {
        self.kind.holds() && (self.state == State::Open || self.came() == Some(Outcome::Unclear))
    }

    /// What came of its fix, which was handed over.
    pub(crate) fn came(&self) -> Option<Outcome> {
        let fixing = matches!(self.state, State::Fixing(..));
        self.kind.found()?.came.filter(|_| fixing)
    }

    /// Whether its fix is still to come, where that keeps the change from
    /// going in.
    pub(super) fn awaits_fix(&self) -> bool {
        self.kind.holds() && matches!(self.state, State::Fixing(..)) && self.came().is_none()
    }
}

impl Sheet {
    /// Puts them in the order they're listed in: the decisions, what was
    /// asked for, then what was found by what was checked, the open ones
    /// first of each and the worst and surest of those.
    pub(crate) fn sort(&mut self) {
        sort(&mut self.decisions);
    }

    /// How many nothing was done about, whether they keep the change from
    /// going in or not.
    pub(crate) fn open(&self) -> usize {
        let open = self.decisions.iter().filter(|of| of.state == State::Open);
        open.count()
    }

    /// How many of each kind keep the change from going in: `2 decisions and
    /// 1 problem`.
    pub(crate) fn left_words(&self) -> String {
        self.left_by_kind().words()
    }

    pub(crate) fn left_by_kind(&self) -> LeftOf {
        let count = |group: u8| {
            let left = self.decisions.iter().filter(|of| of.is_left());
            left.filter(|of| of.kind.group().0 == group).count()
        };
        LeftOf([count(0), count(1), count(2)])
    }
}

/// How many decisions, things asked for and problems are left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LeftOf([usize; 3]);

impl LeftOf {
    pub(crate) fn add(&mut self, other: Self) {
        for (n, more) in self.0.iter_mut().zip(other.0) {
            *n += more;
        }
    }

    pub(crate) fn words(self) -> String {
        let [decisions, asked, problems] = self.0;
        let asked = match asked {
            0 => None,
            1 => Some("1 thing asked for".to_owned()),
            n => Some(format!("{n} things asked for")),
        };
        let some = |n: usize, one: &str| (n > 0).then(|| plural(n, one));
        let all = [
            some(decisions, "decision"),
            asked,
            some(problems, "problem"),
        ];
        let all: Vec<String> = all.into_iter().flatten().collect();
        listed(&all)
    }
}

/// `a, b and c`.
pub(crate) fn listed<S: AsRef<str>>(all: &[S]) -> String {
    let all: Vec<&str> = all.iter().map(AsRef::as_ref).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

pub(super) fn sort(all: &mut [Decision]) {
    all.sort_by(|a, b| {
        let weight = |of: &Decision| {
            let found = of.kind.found();
            let found = found.map(|found| (found.finding.harm, found.finding.known));
            let answer = match of.kind {
                Kind::Asked(answer) => Some(answer),
                Kind::Decision | Kind::Found(_) => None,
            };
            let settled = of.state != State::Open && !of.is_left();
            (settled, answer, found)
        };
        let group = a.kind.group().cmp(&b.kind.group());
        group.then_with(|| weight(a).cmp(&weight(b)))
    });
}
