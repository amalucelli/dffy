//! Staging, unstaging and discarding lines of the uncommitted changes
//! shown (`A`, `U`, `D` and their menu entries). The loop runs the git
//! operations, one at a time, and says how each went; a discard asks
//! first, once the loop has worked out which lines it takes.

use std::sync::Arc;

use dffy_core::git::{Edit, EditPlan, FileChange, FileDiff, Picked, Status};
use dffy_core::view::Staging;

use super::press::Again;
use super::{Action, App, Confirmed, Event, STILL_EDITING, Uncommitted, escape, session};
use crate::keys::{Action as Act, Table};
use crate::render::thousands;
use crate::tui::menu::Offer;

/// What `A`, `U` or `D` takes once it's pressed again, the folds that hid
/// some of it open.
pub(super) struct Unfolded {
    edit: Edit,
    file: usize,
    diff: Arc<FileDiff>,
    picked: Picked,
    /// File view took the whole hunk.
    whole: bool,
    says: String,
    pub(super) again: Again,
}

impl App {
    /// The uncommitted changes shown, if that's what the diff is now: not
    /// a review's range a review plugin switched to.
    pub(super) fn uncommitted_shown(&self) -> Option<Uncommitted> {
        // Since a checkpoint, a hunk isn't the index's or HEAD's: staging or
        // discarding it would change other lines.
        self.uncommitted.filter(|_| {
            !self.piped && self.reviewing.shows_plain() && self.since_checkpoint.is_none()
        })
    }

    /// Where `change`'s lines are, as `which` shows them.
    fn staging_of(which: Uncommitted, change: &FileChange) -> Staging {
        match which {
            Uncommitted::Plain => change.staging.unwrap_or(Staging::Unstaged),
            Uncommitted::Staged => Staging::Staged,
            Uncommitted::Unstaged => Staging::Unstaged,
        }
    }

    /// Why none of the diff shown can be staged.
    fn no_staging(&self) -> String {
        if self.since_checkpoint.is_none() {
            return "staging works on uncommitted changes: plain dffy, --staged or --unstaged"
                .to_owned();
        }
        let back = self.key_for(false, Act::SinceCheckpoint);
        let back = back.unwrap_or_default();
        format!("lines since a checkpoint can't be staged; {back} shows the whole diff again")
    }

    /// `A`, `U` and `D`: the selected lines, else the hunk of the line last
    /// tapped or of the first on screen, go to the loop to stage, unstage or
    /// discard, as far as the file's staging leaves anything to do. With a
    /// lens on that's the lens's lines of the hunk, and what skimming folds
    /// goes along. Nothing that folds hide is taken unseen, nor what has to
    /// go with the lens's lines unsaid: it shows first, and the next press of
    /// the key takes it. Discarding asks first, once the loop has worked out
    /// what it takes ([`Self::discard_planned`]).
    pub(super) fn edit_lines(&mut self, edit: Edit) -> Option<Action> {
        let Some(which) = self.uncommitted_shown() else {
            self.message(self.no_staging());
            return None;
        };
        // Before the selection goes, so the next press can take it.
        if self.editing {
            self.message(STILL_EDITING);
            return None;
        }
        let selected = self.doc.selection.is_some();
        if let Some((_, path)) = (self.was_armed.back.take())
            .filter(|(done, _)| !selected && *done != edit && edit != Edit::Discard)
        {
            return Some(Action::TakeBack { path, edit });
        }
        // Picked lines come from both sides, and one is hidden but in a
        // hunk opened in place.
        let reading = self.doc.document.reading().is_some();
        if reading && selected && !self.doc.selection_opened() {
            let open = (self.key_for(false, Act::Expand))
                .map(|k| format!("; {k} opens the change in place"))
                .unwrap_or_default();
            self.message(format!("staging lines needs both versions{open}"));
            return None;
        }
        if !selected && self.lens_unsure(self.doc.document.pos.file) {
            self.message("still reading what changed here; try again");
            return None;
        }
        if let Some(mut of) = (self.was_armed.unfolded.take()).filter(|of| of.edit == edit) {
            if of.again.press(self.frame) {
                return self.edit_unfolded(of);
            }
            self.armed.unfolded = Some(of);
            return None;
        }
        let tapped = self.take_tapped();
        let (file, mut picked, mut first) = match self.doc.edit_target(tapped) {
            Ok(target) => target,
            Err(why) => {
                self.doc.selection = None;
                self.message(why);
                return None;
            }
        };
        let diff = Arc::clone(self.doc.document.diff_of(file)?);
        let refused = match (edit, Self::staging_of(which, &diff.change)) {
            (Edit::Unstage, Staging::Unstaged) => Some("nothing here is staged"),
            (Edit::Stage, Staging::Staged) => Some("this is staged already"),
            _ => None,
        };
        let refused = refused.map(str::to_owned);
        if let Some(why) = refused.or_else(|| Some(edit.check(&diff).err()?.to_string())) {
            self.doc.selection = None;
            self.message(why);
            return None;
        }
        // It's deleted, whatever lines of it are picked.
        let deletes = edit == Edit::Discard && diff.change.status == Status::Untracked;
        if deletes && picked.changed(&diff) > 0 {
            (picked, first) = self.doc.whole_file(file);
        }
        let mut more = first.len();
        if !first.is_empty() {
            self.doc.open_folds(file, &first);
            if selected
                && !deletes
                && let Ok((_, all, _)) = self.doc.edit_target(None)
            {
                more = all.changed(&diff) - picked.changed(&diff);
                picked = all;
            }
        }
        let unfolded = Unfolded {
            edit,
            file,
            diff,
            picked,
            whole: reading && !selected && self.lens.is_none(),
            says: String::new(),
            again: Again::new(self.frame),
        };
        if more == 0 {
            return self.edit_unfolded(unfolded);
        }
        let key = match edit {
            Edit::Stage => Act::Stage,
            Edit::Unstage => Act::Unstage,
            Edit::Discard => Act::Discard,
        };
        let key = self.key_for(false, key);
        let says = format!(
            "{more} more {} with this, shown now · {} again {}s all {}",
            if more == 1 { "line goes" } else { "lines go" },
            key.unwrap_or_else(|| "that".to_owned()),
            edit.verb(),
            thousands(unfolded.picked.changed(&unfolded.diff))
        );
        self.message = None;
        self.armed.unfolded = Some(Unfolded { says, ..unfolded });
        None
    }

    /// Has the loop do what `of` is, all of which shows, or nothing where the
    /// diff says something else by now: what was said of it isn't so.
    pub(super) fn edit_unfolded(&mut self, of: Unfolded) -> Option<Action> {
        let Unfolded {
            edit,
            file,
            diff,
            picked,
            whole,
            ..
        } = of;
        let now = self.doc.document.diff_of(file);
        // One that was only read again is the same.
        if now.is_none_or(|now| !Arc::ptr_eq(now, &diff) && **now != *diff) {
            self.message(format!(
                "it changed since, so nothing is {}: look at it again",
                edit.done()
            ));
            return None;
        }
        self.doc.selection = None;
        if picked.changed(&diff) == 0 {
            self.message(format!("no changed lines here to {}", edit.verb()));
            return None;
        }
        self.whole_hunk = whole;
        Some(match edit {
            Edit::Discard => Action::PlanDiscard { diff, picked },
            Edit::Stage | Edit::Unstage => Action::EditLines { diff, picked, edit },
        })
    }

    /// What the status bar says once the folds of what a key takes opened.
    pub(super) fn unfolded_says(&self) -> Option<String> {
        self.armed.unfolded.as_ref().map(|of| of.says.clone())
    }

    /// A git operation the loop ran said how it went: the next can run.
    pub(super) fn edit_done(&mut self, event: Event) {
        self.editing = false;
        let whole = std::mem::take(&mut self.whole_hunk);
        match event {
            Event::Edited(Ok(note)) if whole => {
                self.message(format!("{note}: the whole hunk, as file view takes hunks"));
            }
            Event::Edited(Ok(note)) => self.message(note),
            Event::Edited(Err(why)) => self.failed(why),
            Event::Likely { path, edit, note } => {
                let (key, does) = match edit {
                    Edit::Stage => (Act::Unstage, "takes"),
                    Edit::Unstage | Edit::Discard => (Act::Stage, "puts"),
                };
                let key = self.key_for(false, key);
                let key = key.map_or_else(String::new, |key| format!(" · {key} {does} them back"));
                self.message(format!("{note}, as best as can be told{key}"));
                self.says_where = true;
                self.armed.back = Some((edit, path));
            }
            Event::Planned(plan) => self.discard_planned(plan, whole),
            Event::Resolved { path, result } => self.resolved(path, result),
            _ => {}
        }
    }

    /// What a discard takes, as the loop worked it out: the question before
    /// it, naming the lines that go, and with `whole`, that file view took
    /// the whole hunk. `y` has just that done.
    fn discard_planned(&mut self, plan: Result<Box<EditPlan>, String>, whole: bool) {
        let plan = match plan {
            Ok(plan) => plan,
            Err(why) => {
                self.failed(why);
                return;
            }
        };
        // A `y` meant for something opened since would answer the question.
        if self.discard_asked.take() != Some(self.inputs) {
            self.message("discard dropped: other input came before its question");
            return;
        }
        let path = escape(plan.path());
        let applied = plan.applied;
        let prompt = if applied.deleted {
            format!("delete the untracked file {path}? y/n")
        } else {
            let at = match applied.at {
                Some((first, last)) if first == last => format!(" at line {first}"),
                Some((first, last)) => format!(" at lines {first}-{last}"),
                None => String::new(),
            };
            let hunk = if whole { "the whole hunk, " } else { "" };
            format!(
                "discard {hunk}{}{at} of {path}? y/n",
                session::plural(applied.lines, "line")
            )
        };
        self.ask_user(prompt, Confirmed::Run(Action::Discard(plan)), "kept");
    }

    /// Staging, unstaging and discarding on `file`: those its staging
    /// leaves anything to do for.
    pub(super) fn edit_offers(&self, file: usize, selected: bool) -> Vec<Offer> {
        let (Some(which), Some(entry)) = (
            self.uncommitted_shown(),
            self.doc.document.files().get(file),
        ) else {
            return Vec::new();
        };
        // A conflicted file's lines aren't staged: its conflicts are resolved.
        if entry.is_commit() || entry.change().status == Status::Unmerged {
            return Vec::new();
        }
        let staging = Self::staging_of(which, entry.change());
        let what = if selected {
            "selected lines"
        } else if self.lens.is_some() {
            "this part's lines"
        } else {
            "hunk"
        };
        let offer = |label: String, action| Offer::new(&label, action, Table::Main);
        let mut offers = Vec::new();
        if staging != Staging::Staged {
            offers.push(offer(format!("Stage {what}"), Act::Stage));
        }
        if staging != Staging::Unstaged {
            offers.push(offer(format!("Unstage {what}"), Act::Unstage));
        }
        if staging != Staging::Staged {
            offers.push(offer(format!("Discard {what}…"), Act::Discard));
        }
        offers
    }
}
