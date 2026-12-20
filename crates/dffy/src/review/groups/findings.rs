//! Findings as they come in: each is put on its lines in the change, which
//! must be in or near what changes, and starts a thread in the comments
//! file, unless it's there already. Two are one where the same was checked
//! and they show some of the same lines, so a review run again, or by
//! another, adds its name and no second copy.

pub(crate) mod checks;
pub(crate) mod command;
pub(crate) mod request;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BString, ByteSlice as _};
use dffy_core::diff::Options;
use dffy_core::document::Side;
use dffy_core::git::{FileChange, FileDiff, Repo};
use dffy_core::outline::{Group, Outline, Unlisted};

use self::checks::Checked;
use super::decisions::raised::{Pinned, Raised, Within};
use super::decisions::{Found, Kind, listed};
use super::entries;
use super::summary::{Held, Now, hashes};
use crate::review::finding::{self, Finding, Given, Place};
use crate::review::model::{Comments, compose};
use crate::review::{self, Comment, Op};

/// What came of [`Files::add`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Added {
    pub new: usize,
    /// Those there already, which now name this reviewer too.
    pub again: usize,
    /// Those the user resolved before, whose code is as it was then.
    pub done: usize,
}

impl Added {
    /// `3 findings added, 1 there already`.
    pub(crate) fn words(self) -> String {
        let mut out = match self.new {
            0 => "no new findings".to_owned(),
            1 => "1 finding added".to_owned(),
            n => format!("{n} findings added"),
        };
        for (n, what) in [
            (self.again, "there already"),
            (self.done, "resolved before"),
        ] {
            if n > 0 {
                let _ = write!(out, ", {n} {what}");
            }
        }
        out
    }
}

/// The files of a change that some findings are in.
pub(crate) struct Files {
    held: Held,
}

impl Files {
    /// Reads those of `changes` that `wanted` takes by path, the old one of
    /// a renamed file too.
    pub(crate) fn read(
        repo: &Repo,
        (changes, options): (&[FileChange], &Options),
        wanted: impl Fn(&str) -> bool,
    ) -> Self {
        let files = changes.iter().filter(|change| {
            let paths = [change.path.as_bstr(), change.old_path()];
            paths.iter().any(|path| wanted(&path.to_str_lossy()))
        });
        let files = files.filter_map(|change| {
            let diff = repo.file_diff(change.clone(), options).ok()?;
            let outline = Outline::of(&diff, crate::grammars())
                .unwrap_or_else(|_| Outline::unread(Group::Other, Unlisted::NoLanguage));
            let entries = entries(&diff, &outline);
            Some((Some(diff), outline, entries))
        });
        Self {
            held: Held::new(files),
        }
    }

    /// Those that `given` are in.
    pub(crate) fn of(
        repo: &Repo,
        diff: (&[FileChange], &Options),
        given: &[Given],
        more: &[Comment],
    ) -> Self {
        let paths = given.iter().map(|of| of.place.path.as_str());
        let paths: Vec<&str> = paths.chain(more.iter().map(|of| &*of.path)).collect();
        Self::read(repo, diff, |path| {
            let is = |of: &&str| *of == path || of.strip_suffix(path).is_some_and(ends_folder);
            paths.iter().any(is)
        })
    }

    /// The comment, without its words, on the lines of `place`; or why it
    /// can't be there.
    pub(crate) fn locate(&self, place: &Place) -> Result<Comment, String> {
        let path = self.held.named(&place.path);
        let Some(diff) = self.held.diff(path, place.side) else {
            return Err(format!("{path} isn't in the change"));
        };
        let len = side_of(diff, place.side).len();
        if place.lines.end > len {
            let lines = match len {
                1 => "1 line".to_owned(),
                n => format!("{n} lines"),
            };
            return Err(format!("{path} has {lines}: {}", place.words()));
        }
        if self.held.within(path, place.side, &place.lines).is_none() {
            let at = place.words();
            return Err(format!("{at} isn't in or near what changes"));
        }
        compose::draft(&diff.change, diff, place.side, place.lines.clone()).map_err(str::to_owned)
    }

    /// The lines of `place`, when they're in or near what changes.
    fn pin(&self, place: &Place) -> Option<Pinned> {
        let path = self.held.named(&place.path);
        let text = side_of(self.held.diff(path, place.side)?, place.side);
        (place.lines.end <= text.len()).then_some(())?;
        Some(Pinned {
            within: Some(self.held.within(path, place.side, &place.lines)?),
            path: path.to_owned(),
            side: place.side,
            start: place.lines.start,
            anchor: Anchor::new(text, place.lines.clone()),
            note: None,
        })
    }

    /// Where the lines of `comment`, as it was written, are now: nowhere
    /// once they changed, as what's found there since may be something else.
    fn now(&self, comment: &Comment) -> Option<Place> {
        let was = written(comment)?;
        let text = side_of(self.held.diff(&was.path, was.side)?, was.side);
        let lines = (comment.anchor.as_ref()?)
            .place(text, was.lines.start)
            .same()?;
        Some(Place { lines, ..was })
    }

    /// The comments that start the threads of `given`, in the name of `by`;
    /// or all that's wrong with their places, by number.
    pub(crate) fn comments(&self, given: &[Given], by: &str) -> Result<Vec<Comment>, Vec<String>> {
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        for one in given {
            match self.locate(&one.place) {
                Ok(at) => out.push(Comment {
                    text: format!("{}\n\n{}", one.says, one.because),
                    author: by.to_owned(),
                    local_only: true,
                    finding: Some(one.finding.clone()),
                    ..at
                }),
                Err(why) => problems.push(format!("finding {}: {why}", one.at)),
            }
        }
        if problems.is_empty() {
            Ok(out)
        } else {
            Err(problems)
        }
    }

    /// Starts the threads of `found` in `file`, on `branch`, but for those
    /// it has already.
    pub(crate) fn add(
        &self,
        found: Vec<Comment>,
        file: &Path,
        branch: Option<&str>,
    ) -> Result<Added, String> {
        let now = SystemTime::now();
        review::update(file, |review| {
            let mut added = Added::default();
            let there = (review.comments.iter().enumerate())
                .filter(|(_, of)| of.finding.is_some() && of.in_reply_to.is_none())
                .filter(|(_, of)| of.on_branch(branch))
                .filter_map(|(at, of)| Some((at, self.now(of)?)));
            let mut there: Vec<(usize, Place)> = there.collect();
            let mut ops = Vec::new();
            for comment in found {
                let place = self.now(&comment);
                let same = place.and_then(|place| {
                    let mut like: Vec<(usize, usize)> = (there.iter().enumerate())
                        .filter(|(_, (_, of))| of.meets(&place))
                        .filter(|(_, (at, _))| {
                            let of = review.comments[*at].finding.as_ref();
                            of.map(|of| &of.check) == comment.finding.as_ref().map(|of| &of.check)
                        })
                        .map(|(i, (_, of))| (of.apart(&place), i))
                        .collect();
                    like.sort_unstable();
                    Some(like.first()?.1)
                });
                // Each is the same as one of them at most: two that one
                // reviewer tells apart stay two.
                let Some((at, _)) = same.map(|i| there.remove(i)) else {
                    added.new += 1;
                    ops.push(Op::Add {
                        comment: Box::new(Comment {
                            branch: branch.map(str::to_owned),
                            ..comment
                        }),
                        reply_to: None,
                    });
                    continue;
                };
                let was = &mut review.comments[at];
                if was.resolved {
                    added.done += 1;
                } else {
                    added.again += 1;
                    let author = was.author.clone();
                    if let (Some(was), Some(found)) = (&mut was.finding, &comment.finding) {
                        was.take_in(found, &author, &comment.author);
                    }
                }
            }
            review.apply(ops, now)?;
            Ok(added)
        })
    }
}

/// The lines that `comment` was written on, the file by its path on their
/// side.
fn written(comment: &Comment) -> Option<Place> {
    let (side, lines) = comment.range()?;
    let (side, path) = match side {
        review::Side::Old => {
            let path = comment.old_path.as_ref().unwrap_or(&comment.path);
            (Side::Old, path)
        }
        review::Side::New => (Side::New, &comment.path),
    };
    Some(Place {
        path: path.clone(),
        side,
        lines,
    })
}

/// Whether what's before a path in a longer one ends a folder's name.
fn ends_folder(before: &str) -> bool {
    before.ends_with('/')
}

fn side_of(diff: &FileDiff, side: Side) -> &dffy_core::diff::Text {
    match side {
        Side::Old => &diff.old,
        Side::New => &diff.new,
    }
}

impl Place {
    fn meets(&self, other: &Self) -> bool {
        (&self.path, self.side) == (&other.path, other.side)
            && self.lines.start < other.lines.end
            && other.lines.start < self.lines.end
    }

    /// How far its first and last lines are from those of `other`.
    fn apart(&self, other: &Self) -> usize {
        self.lines.start.abs_diff(other.lines.start) + self.lines.end.abs_diff(other.lines.end)
    }
}

impl Finding {
    /// `other`, the same one, was found by `by`: the comment's `author`
    /// again or someone else, who may know it better or find it worse.
    fn take_in(&mut self, other: &Self, author: &str, by: &str) {
        self.known = self.known.min(other.known);
        self.harm = self.harm.min(other.harm);
        if by != author && !self.also.iter().any(|name| name == by) {
            self.also.push(by.to_owned());
        }
    }
}

/// What there is to settle that no decision is: what reviewers found, and
/// what was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Others {
    pub(super) raised: Vec<Raised>,
    checked: Option<Arc<Checked>>,
}

/// What of a change a check doesn't tell of: there's some.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Since {
    /// [`checks::Ran::what`], and the part it was of.
    pub what: String,
    pub part: Option<String>,
    /// The files that are other code than it read, by path, and those it
    /// read none of.
    pub changed: Vec<String>,
    pub unread: Vec<String>,
}

impl Others {
    /// The findings of `comments` on the files listed, but for those whose
    /// threads are resolved, and what was `checked`.
    pub(crate) fn of(comments: &Comments, checked: Option<&Arc<Checked>>) -> Self {
        let open = comments.findings().filter(|first| !first.resolved);
        let asked = checked.and_then(|checked| checked.asked.as_ref());
        let asked = asked.into_iter().flat_map(|asked| asked.rows().to_vec());
        Self {
            raised: open.filter_map(raised).chain(asked).collect(),
            checked: checked.filter(|of| !of.runs.is_empty()).cloned(),
        }
    }

    /// What each check there was doesn't tell of, `now` being every change
    /// there is: what's gone needs no check.
    pub(super) fn since(&self, now: &[Now]) -> Vec<Since> {
        let Some(checked) = &self.checked else {
            return Vec::new();
        };
        let now = hashes(now.iter().map(|now| now.entry));
        let since = checked.runs.iter().map(|ran| {
            let (mut changed, mut unread) = (Vec::new(), Vec::new());
            for (path, hash) in &now {
                // What it read none of may be in no part it was of.
                let missed = ran.part.is_none() && !ran.left_out.contains_key(path);
                match ran.files.get(path) {
                    Some(was) if was != hash => changed.push(path.clone()),
                    None if missed => unread.push(path.clone()),
                    _ => {}
                }
            }
            changed.sort();
            unread.sort();
            Since {
                what: ran.what.clone(),
                part: ran.part.clone(),
                changed,
                unread,
            }
        });
        since
            .filter(|of| !of.changed.is_empty() || !of.unread.is_empty())
            .collect()
    }

    /// Whether there's nothing to find in the code.
    pub(crate) fn is_empty(&self) -> bool {
        self.raised.is_empty() && self.checked.is_none()
    }

    /// Those in the files at `paths`.
    pub(crate) fn only(&self, paths: &[BString]) -> Self {
        let within = |of: &&Raised| {
            let mut proof = of.proof.iter().filter_map(|pinned| pinned.within.as_ref());
            proof.any(|within| paths.iter().any(|path| path == within.path.as_bytes()))
        };
        Self {
            raised: self.raised.iter().filter(within).cloned().collect(),
            ..self.clone()
        }
    }
}

/// The finding that `comment` starts a thread for, as a decision is raised:
/// it's found in the code as it is now, and shown, as one of those is.
fn raised(comment: &Comment) -> Option<Raised> {
    let found = comment.finding.as_ref()?;
    let place = written(comment)?;
    let pinned = Pinned {
        path: place.path,
        side: place.side,
        start: place.lines.start,
        anchor: comment.anchor.clone()?,
        note: None,
        within: Some(Within {
            path: comment.path.clone(),
            definition: None,
        }),
    };
    let (says, because) = finding::words(comment);
    let mut by = vec![review::who(&comment.author).into_owned()];
    by.extend(found.also.iter().cloned());
    let agent = listed(&by);
    let kind = Kind::Found(Found {
        finding: found.clone(),
        by,
        at: comment.created.clone(),
        came: None,
    });
    let because = (!because.is_empty()).then(|| because.to_owned());
    Some(Raised::other(
        kind,
        (comment.id.clone(), agent),
        (says.to_owned(), because),
        vec![pinned],
    ))
}
