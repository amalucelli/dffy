//! What the checks on a review's host, its CI, say of the change.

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
    /// `failed: lint`, as its host says.
    Failed(String),
    NotRun,
    /// It runs, or is about to.
    Running,
    /// Nobody knows: it couldn't be read, or isn't yet.
    Unknown,
}

impl Check {
    /// What each check on the host of a review says, as the `host` does.
    pub(crate) fn of_host(host: &HostSays) -> Vec<Self> {
        let other_code = host.standing == Standing::OtherCommit;
        let listed = host.checks.iter().filter_map(|check| {
            let came = match check.state {
                CheckState::Passed => Came::Passed,
                CheckState::Failed => Came::Failed(match &check.reason {
                    Some(reason) => format!("failed: {reason}"),
                    None => "failed".to_owned(),
                }),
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
        matches!(self.came, Came::Failed(_)) && !self.other_code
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
        return vec!["no CI ran on this".to_owned()];
    }
    let says = |is: &dyn Fn(&Check) -> bool, what: &str| {
        let checks = checks.iter().filter(|check| is(check));
        let names: Vec<&str> = checks.map(|check| check.name.as_str()).collect();
        (!names.is_empty()).then(|| format!("{} {what}", named(&names)))
    };
    let ran = |check: &Check| matches!(check.came, Came::Passed | Came::Failed(_));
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
