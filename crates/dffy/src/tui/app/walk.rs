//! The walkthrough in the viewer: reading the one kept for the change shown,
//! once a frame is out and whenever its file changes, saying that there's
//! one, and what the overview says of it. The outline shows its pages
//! ([`super::groups`]), and one opens as a lens ([`super::lens`]).

use std::sync::Arc;

use dffy_core::bstr::ByteSlice as _;
use dffy_core::document::Source;
use dffy_core::git::{Repo, Revisions, WhichCheckpoint};

use super::App;
use super::deciding::Errand;
use crate::render::thousands;
use crate::review::groups::read::ReadMarks;
use crate::review::groups::sorted::Unsaid;
use crate::review::groups::walkthrough::{NamesIn, Of, Page, Shown, Walkthrough};
use crate::review::model::text::{one_line, unmarked};
use crate::review::session::plural;
use crate::tui::overview::Paragraph;
use crate::tui::overview::page::board::walk::{Left, Part, Walk};
use crate::tui::tree::{Has, Pages};

/// The change to read the walkthrough of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Walking {
    /// [`App::diffs`].
    pub diff: u64,
    revisions: Revisions,
    reverse: bool,
    review: Option<Shown>,
}

impl Walking {
    /// What its walkthrough is kept by, and what's read of it.
    pub(super) fn of(&self, repo: &Repo) -> Of {
        Of::new(repo, (&self.revisions, self.reverse), self.review.as_ref())
    }

    /// Its work, for [`Errand::Walk`].
    pub(crate) fn read(
        &self,
        repo: &Repo,
    ) -> (
        Result<Option<Walkthrough>, String>,
        Result<ReadMarks, String>,
    ) {
        let of = self.of(repo);
        (of.read(), of.read_marks())
    }

    /// Whether `other` is the same change, whenever each was shown.
    pub(super) fn is(&self, other: &Self) -> bool {
        (&self.revisions, self.reverse, &self.review)
            == (&other.revisions, other.reverse, &other.review)
    }

    /// The revisions that `dffy walkthrough` takes for it: of a review
    /// that's checked out, up to what's checked out, whose walkthrough it
    /// is.
    pub(super) fn to_compare(&self) -> Vec<String> {
        let mut revs = self.revisions.revs.clone();
        if self.review.is_some()
            && let Some(last) = revs.last_mut()
        {
            match last.rfind("..") {
                Some(at) => last.replace_range(at + 2.., "HEAD"),
                None => "HEAD".clone_into(last),
            }
        }
        revs
    }

    /// The other flags that say what it compares, as `dffy findings apply`
    /// takes them, `latest` being the last checkpoint's number: another one
    /// may be taken before that runs.
    pub(super) fn flags(&self, latest: Option<u64>) -> Vec<String> {
        let of = &self.revisions;
        let flags = [
            (of.staged, "--staged"),
            (of.unstaged, "--unstaged"),
            (of.merge_base, "--merge-base"),
            (self.reverse, "-R"),
        ];
        let flags = flags.into_iter().filter(|(on, _)| *on);
        let since = of.since_checkpoint.and_then(|since| match since {
            WhichCheckpoint::Latest => latest,
            WhichCheckpoint::Number(number) => Some(number),
        });
        let since = since.map(|number| ["--since-checkpoint".to_owned(), number.to_string()]);
        flags
            .map(|(_, flag)| flag.to_owned())
            .chain(since.into_iter().flatten())
            .collect()
    }
}

impl App {
    /// Has the loop read the walkthrough kept for the change shown, on
    /// another thread.
    pub(super) fn read_walkthrough(&mut self) {
        self.errands.extend(self.walking().map(Errand::Walk));
    }

    /// The change shown, as its walkthrough is kept by.
    pub(super) fn walking(&self) -> Option<Walking> {
        let selected = self.selected.as_ref().filter(|_| !self.piped);
        // Paths compared outside git have none.
        let (revisions, _) = selected.filter(|_| self.versions.is_none())?;
        Some(Walking {
            diff: self.diffs(),
            revisions: revisions.clone(),
            reverse: self.reverse,
            review: self.review_shown(),
        })
    }

    /// The review shown, by what names it.
    pub(super) fn review_shown(&self) -> Option<Shown> {
        let mode = self.reviewing.mode.as_ref()?;
        Some(Shown {
            review: self.reviewing.reviewed()?,
            head: mode.session.head.clone(),
        })
    }

    /// What's kept of the change that was shown as [`App::diffs`] was
    /// `diff`, or why it can't be read.
    pub(super) fn walkthrough_read(
        &mut self,
        diff: u64,
        kept: Result<Option<Walkthrough>, String>,
    ) {
        let came = self.explained(diff, kept.as_ref().ok().and_then(Option::as_ref));
        if diff != self.diffs() {
            if let Some(agent) = came {
                self.message(format!("{agent} explained the change you asked about"));
            }
            return;
        }
        let kept = match kept {
            Ok(kept) => {
                self.walk_failed = None;
                kept
            }
            Err(why) => {
                // What's said already matters more, and is often of the same
                // directory.
                if self.walk_failed.as_ref() != Some(&why) && self.message.is_none() {
                    self.message(why.clone());
                }
                self.walk_failed = Some(why);
                return;
            }
        };
        let was_there = !std::mem::replace(&mut self.walk_looked_for, true);
        let new = self.grouping.walk(kept);
        let elsewhere = self.grouping.walkthrough().is_some_and(|walk| {
            let names = NamesIn::new(walk);
            let files = self.doc.document.files().iter();
            let mut listed = files.filter(|entry| matches!(entry.source(), Source::Repo));
            !listed.any(|entry| names.has(&entry.change().path.to_str_lossy()))
        });
        let moved = self.grouping.set_elsewhere(elsewhere);
        if !new && !moved {
            return;
        }
        self.show_pages();
        self.make_walk();
        // One that was there as the viewer opened, read before, is no news.
        let walk = self.grouping.walkthrough();
        let had = walk.is_some_and(|walk| self.marks.had_all(walk));
        if new && !(was_there && had) {
            self.say_walkthrough(came.is_some());
        }
    }

    /// Says that there's a walkthrough, that `came` as it was asked for or
    /// not, and the key that shows it.
    fn say_walkthrough(&mut self, came: bool) {
        let Some(agent) = (self.grouping.walkthrough()).map(|walk| one_line(&walk.agent)) else {
            return;
        };
        let said = if came {
            format!("{agent} explained this change")
        } else {
            format!("{agent} wrote a walkthrough of this change")
        };
        let key = self.shows_overview().filter(|_| !self.overview_shown());
        self.message(match key {
            Some(key) => format!("{said} · {key} shows it"),
            None => said,
        });
    }

    /// The changes were put on the walkthrough's pages. One with nothing in
    /// the diff shown isn't of it, as after the branch went on to other
    /// work.
    pub(super) fn walk_sorted(&mut self) {
        let none = |pages: &Pages| pages.whole && pages.each.is_empty();
        if self.tree.pages().as_ref().is_some_and(none) && self.grouping.set_elsewhere(true) {
            self.show_pages();
        }
        self.make_walk();
    }

    /// Makes [`App::walk`] again, after what it's of changed.
    pub(super) fn make_walk(&mut self) {
        let walk = self.grouping.walkthrough().map(|walk| {
            let placed = self.tree.pages();
            let agent = one_line(&walk.agent);
            let has = |page: &Arc<Page>| {
                let placed = placed.as_ref()?;
                let mut pages = placed.each.iter();
                let (_, has) = pages.find(|(of, _)| of.title == page.title)?;
                Some((has, placed.whole))
            };
            // Those that the diff has nothing of are known once it's read.
            let whole = placed.as_ref().is_some_and(|placed| placed.whole);
            let pages = walk.pages.iter().map(|page| (page, has(page)));
            let pages: Vec<Part> = pages
                .filter(|(_, has)| has.is_some() || !whole)
                .map(|(page, has)| part(page, has, &agent))
                .collect();
            let progress = placed.as_ref().and_then(|placed| placed.progress);
            let mut each = placed.iter().flat_map(|placed| &placed.each);
            let older = progress.is_none() && each.any(|(_, has)| has.changed > 0);
            let older = older.then(|| {
                [
                    format!("some changed since {agent} wrote this"),
                    "not all up to date".to_owned(),
                ]
            });
            let left = placed.filter(|placed| placed.whole).map(|placed| Left {
                read: placed.left_read.all,
                changed: placed.left_read.says(),
                kinds: placed.left_kinds,
                unsaid: placed.unsaid.map(Unsaid::words),
                alone: placed.unsaid.is_some_and(|unsaid| unsaid.alone),
                files: placed.left,
            });
            Arc::new(Walk {
                what: one_line(&walk.what),
                by: walk.by(),
                agent: format!("by {agent}"),
                pages,
                left,
                progress,
                older,
            })
        });
        self.walk = walk;
        self.dirty |= self.overview_shown();
    }

    /// `still reading 212 of 388 files`, until every one is.
    pub(super) fn walk_reading(&self) -> String {
        let files = self.doc.document.files().iter();
        let of = files
            .filter(|entry| matches!(entry.source(), Source::Repo))
            .count();
        let left = self.tree.left_of().map_or(of, |(left, _)| left);
        let read = thousands(of.saturating_sub(left));
        format!("still reading {read} of {} files", thousands(of))
    }

    /// The overview's page shows again, as it was left.
    pub(super) fn show_page(&mut self) {
        if !self.overview_shown() {
            self.toggle_overview();
        }
    }
}

/// `page` as the overview has it: what the diff `has` of it once a worker
/// found that, and whether in every file.
fn part(page: &Arc<Page>, has: Option<(&Has, bool)>, agent: &str) -> Part {
    let mut notes = Vec::new();
    if let Some((has, whole)) = has {
        let files = plural(has.files, "file");
        notes.push(if has.changes == has.files {
            files
        } else {
            format!("{} in {files}", plural(has.changes, "change"))
        });
        notes.extend(has.some_of(page).filter(|_| whole));
        // What changed since the user read it is what matters to them.
        if has.changed > 0 && has.read.changed == 0 {
            notes.push(format!("{} changed since {agent} wrote this", has.changed));
        }
    }
    let read = has.map(|(has, _)| has.read).unwrap_or_default();
    let diagram = page.diagram.as_ref();
    Part {
        named: page.title.clone(),
        title: unmarked(&page.title),
        line: unmarked(&page.line),
        text: Paragraph::markdown(&page.text),
        notes,
        read: read.all,
        changed: read.says(),
        boxes: diagram.map_or_else(Vec::new, |diagram| {
            (diagram.boxes.iter())
                .map(|(label, name)| (unmarked(label), *name))
                .collect()
        }),
        arrows: diagram.map_or_else(Vec::new, |diagram| diagram.arrows.clone()),
    }
}
