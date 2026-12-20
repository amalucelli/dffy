//! Which of the prompts kept in a working tree a diff is about:
//!
//! - Of uncommitted changes, those made at the commit that's checked out: the
//!   work since, which a switch of branches takes along.
//! - Of a range, a commit or a review whose newer side is checked out, those
//!   made on this branch after the commit its two sides have in common, up
//!   to when the newer one was committed.
//! - Of a revision or a checkpoint against the working tree, those made on
//!   this branch since.
//! - Of anything else, none.
//!
//! A branch may be renamed, or made after the work began, so those made on
//! another are this one's too where they were made at a commit between the
//! two sides, or at the older one when that branch is gone or has no commit
//! that isn't here.
//!
//! What was asked before a rebase or an amend isn't about what's after it,
//! as far as this tells. Showing too little is the lesser mistake.

use std::collections::HashMap;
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
    /// What [`is_among`] said of other places: many prompts are made in one.
    among: HashMap<Place, bool>,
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
        /// Its two sides, the newer one being what's checked out.
        sides: Option<(ObjectId, ObjectId)>,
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
                let head = here.head.as_ref().and_then(|head| commit(head));
                match (time(ends.base), time(ends.head)) {
                    (Some(from), Some(to)) => Rule::Between {
                        from,
                        at_from: checkpoint,
                        to,
                        sides: ends.base.zip(head),
                    },
                    _ => Rule::None,
                }
            }
        };
        Self {
            key,
            here,
            rule,
            among: HashMap::new(),
        }
    }

    /// Whether the diff is one that prompts can be about.
    pub(super) fn tells(&self) -> bool {
        !matches!(self.rule, Rule::None)
    }

    /// Whether a prompt made `at` this time in this `place` is about it.
    pub(super) fn holds(&mut self, repo: &Repo, at: &str, place: &Place) -> bool {
        let at_head = place.head == self.here.head;
        match &self.rule {
            Rule::Uncommitted => at_head,
            Rule::Between {
                from,
                at_from,
                to,
                sides,
            } => {
                let from = from.as_deref().unwrap_or_default();
                let after = at > from || (*at_from && at == from);
                let before = to.as_deref().is_none_or(|to| at <= to && !at_head);
                let here = place.branch.is_some() && place.branch == self.here.branch;
                if !(after && before) || here || at_head {
                    return after && before;
                }
                let Some(sides) = *sides else { return false };
                if let Some(among) = self.among.get(place) {
                    return *among;
                }
                let among = is_among(repo, place, sides);
                self.among.insert(place.clone(), among);
                among
            }
            Rule::None => false,
        }
    }
}

fn commit(id: &str) -> Option<ObjectId> {
    ObjectId::from_hex(id.as_bytes()).ok()
}

/// Whether what was made in `place`, not this branch, led to the commits
/// between `older` and `newer`, as far as their history tells.
fn is_among(repo: &Repo, place: &Place, (older, newer): (ObjectId, ObjectId)) -> bool {
    let Some(made_at) = place.head.as_ref().and_then(|head| commit(head)) else {
        return false;
    };
    let holds = |a, b| repo.is_ancestor(a, b).unwrap_or(false);
    let within = |of| holds(older, of) && holds(of, newer);
    if made_at != older {
        return within(made_at);
    }
    let Some(branch) = &place.branch else {
        return false;
    };
    let now = repo.resolve_show(&format!("refs/heads/{branch}"));
    now.map_or(true, |(now, _)| within(now))
}
