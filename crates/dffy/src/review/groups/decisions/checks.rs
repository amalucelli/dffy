//! What the checks of a change say, the user's own and those on its
//! review's host, as one list.

use crate::checks::{self, Checks, Outcome};
use crate::plugin::review::CheckState;
use crate::review::session::{HostSays, Standing};

/// How many checks are named of those that say the same.
const NAMED: usize = 3;

/// What a check of a change says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    pub name: String,
    pub came: Came,
    /// That's of other code, or may be: it changed since.
    pub other_code: bool,
}

/// What a check came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Came {
    Passed,
    Failed {
        /// `failed with status 1`.
        how: String,
        /// The end of what it printed, which may hold anything.
        end: String,
    },
    NotRun,
    /// It runs, or is about to.
    Running,
    /// Nobody knows: it couldn't be read, or isn't yet.
    Unknown,
}

impl Check {
    /// What each of the user's `checks` says now.
    pub(crate) fn all(checks: &Checks) -> Vec<Self> {
        let listed = checks.listed().iter().map(|check| {
            let came = |ran: &checks::Ran| match &ran.outcome {
                Outcome::Passed => Came::Passed,
                Outcome::Stopped => Came::NotRun,
                how => Came::Failed {
                    how: how.words(),
                    end: ran.output.text.clone(),
                },
            };
            let (came, other_code) = match checks.state(check) {
                checks::State::Ran(ran) => (came(ran), false),
                checks::State::Old(ran) | checks::State::Unsure(ran) => (came(ran), true),
                checks::State::NotRun => (Came::NotRun, false),
                checks::State::Waiting | checks::State::Running(..) => (Came::Running, false),
            };
            Self {
                name: check.name.clone(),
                came,
                other_code,
            }
        });
        listed.collect()
    }

    /// What each check on the host of a review says, as the `host` does.
    pub(crate) fn of_host(host: &HostSays) -> Vec<Self> {
        let other_code = host.standing == Standing::OtherCommit;
        let listed = host.checks.iter().filter_map(|check| {
            let came = match check.state {
                CheckState::Passed => Came::Passed,
                CheckState::Failed => Came::Failed {
                    how: match &check.reason {
                        Some(reason) => format!("failed: {reason}"),
                        None => "failed".to_owned(),
                    },
                    end: String::new(),
                },
                CheckState::Running => Came::Running,
                CheckState::Cancelled => Came::NotRun,
                CheckState::Skipped => return None,
            };
            Some(Self {
                name: check.name.clone(),
                came,
                other_code,
            })
        });
        let mut out: Vec<Self> = listed.collect();
        if matches!(host.standing, Standing::Asking | Standing::Unread) {
            out.push(Self {
                name: "some of the review's checks".to_owned(),
                came: Came::Unknown,
                other_code: false,
            });
        }
        out
    }

    /// Whether it says that this code is broken.
    pub(crate) fn failing(&self) -> bool {
        matches!(self.came, Came::Failed { .. }) && !self.other_code
    }

    /// Whether it says that this code passes it.
    pub(crate) fn passes(&self) -> bool {
        self.came == Came::Passed && !self.other_code
    }

    pub(crate) fn runs(&self) -> bool {
        self.came == Came::Running
    }
}

/// `lint, test, build and 2 more`.
pub(super) fn named(names: &[&str]) -> String {
    let words = names[..names.len().min(NAMED)].join(", ");
    match names.len().saturating_sub(NAMED) {
        0 => words,
        more => format!("{words} and {more} more"),
    }
}

/// Why `checks` don't say that the code passes them, a few words each.
pub(crate) fn doubts(checks: &[Check]) -> Vec<String> {
    if checks.is_empty() {
        return vec!["nothing was checked".to_owned()];
    }
    let says = |is: &dyn Fn(&Check) -> bool, what: &str| {
        let checks = checks.iter().filter(|check| is(check));
        let names: Vec<&str> = checks.map(|check| check.name.as_str()).collect();
        (!names.is_empty()).then(|| format!("{} {what}", named(&names)))
    };
    let ran = |check: &Check| matches!(check.came, Came::Passed | Came::Failed { .. });
    [
        says(&Check::failing, "failed"),
        says(&|c| c.came == Came::NotRun, "didn't run"),
        says(&Check::runs, "didn't end yet"),
        says(&|c| c.came == Came::Unknown, "can't be read"),
        says(
            &|c| c.other_code && ran(c),
            "didn't run since the code changed",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}
