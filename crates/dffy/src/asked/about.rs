//! Which of the prompts kept in a working tree a diff is about:
//!
//! - Of uncommitted changes, those made on this branch at the commit it's
//!   at: the work since.
//! - Of a range, a commit or a review whose newer side is checked out, those
//!   made on this branch after the commit its two sides have in common, up
//!   to when the newer one was committed.
//! - Of a revision or a checkpoint against the working tree, those made on
//!   this branch since.
//! - Of anything else, none.
//!
//! What was asked before a rebase or an amend isn't about what's after it,
//! as far as this tells. Showing too little is the lesser mistake.

use std::time::{Duration, UNIX_EPOCH};

use dffy_core::git::{Ends, ObjectId, Repo};

use super::Diff;
use super::kept::Place;
use crate::review;

/// What tells whether a request is about a diff.
pub(super) struct About {
    /// Names the diff, for what's written by hand for it. It stays the same
    /// as a branch or a review gets more commits, until what's uncommitted
    /// is committed.
    pub key: String,
    /// What's checked out.
    here: Place,
    rule: Rule,
}

enum Rule {
    /// The prompts made at the commit that's checked out.
    Uncommitted,
    /// Those made between these times, RFC 3339.
    Between {
        /// Not at it, but for a checkpoint: what hands threads over takes
        /// one first, in the same second.
        from: Option<String>,
        at_from: bool,
        /// The newer side's, `None` when that's the working tree or the
        /// index. No prompt made when it was checked out already is about
        /// it.
        to: Option<String>,
    },
    None,
}

impl About {
    pub(super) fn of(repo: &Repo, diff: Diff) -> Self {
        let here = Place::of(repo);
        let revisions = diff.revisions;
        let ends = repo.ends(revisions).ok();
        let id = |id: Option<ObjectId>| id.map(|id| id.to_string());
        let checked_out = |ends: &Ends| ends.head.is_none() || id(ends.head) == here.head;
        let on = match &here.branch {
            Some(branch) => format!("branch {branch}"),
            None => format!("commit {}", here.head.as_deref().unwrap_or_default()),
        };
        let name = |end: Option<ObjectId>| id(end).unwrap_or_default();
        let key = match (diff.review, &ends) {
            (Some(review), _) => format!("review {review}"),
            (None, Some(ends)) if checked_out(ends) => format!("{on} since {}", name(ends.base)),
            (None, Some(ends)) => format!("range {}..{}", name(ends.base), name(ends.head)),
            (None, None) => format!("revisions {:?}", revisions.revs),
        };
        let checkpoint = revisions.since_checkpoint.is_some();
        let rule = match ends.filter(checked_out) {
            None => Rule::None,
            Some(_) if revisions.revs.is_empty() && !checkpoint => Rule::Uncommitted,
            Some(ends) => {
                let time = |id: Option<ObjectId>| {
                    let Some(id) = id else { return Some(None) };
                    let seconds = repo.commit_time(id).ok()?;
                    let since = Duration::from_secs(seconds.try_into().unwrap_or(0));
                    Some(Some(review::timestamp(UNIX_EPOCH + since)))
                };
                match (time(ends.base), time(ends.head)) {
                    (Some(from), Some(to)) => Rule::Between {
                        from,
                        at_from: checkpoint,
                        to,
                    },
                    _ => Rule::None,
                }
            }
        };
        Self { key, here, rule }
    }

    /// Whether the diff is one that prompts can be about.
    pub(super) fn tells(&self) -> bool {
        !matches!(self.rule, Rule::None)
    }

    /// Whether a prompt made `at` this time in this `place` is about it.
    pub(super) fn holds(&self, at: &str, place: &Place) -> bool {
        let at_head = place.head == self.here.head;
        // On no branch, only the commit says it's the same work.
        if place.branch != self.here.branch || (place.branch.is_none() && !at_head) {
            return false;
        }
        match &self.rule {
            Rule::Uncommitted => at_head,
            Rule::Between { from, at_from, to } => {
                let from = from.as_deref().unwrap_or_default();
                let after = at > from || (*at_from && at == from);
                let before = to.as_deref().is_none_or(|to| at <= to && !at_head);
                after && before
            }
            Rule::None => false,
        }
    }
}
