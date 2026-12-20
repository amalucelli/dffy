//! Lenses: the changes of one of a walkthrough's pages, or those on none,
//! shown alone in the order the outline has them. The core folds the rest
//! ([`dffy_core::document::Document::set_places`]); this says which lines
//! those changes are, once workers tell them apart, and keeps that so as
//! files are read, edited and sorted again.
//!
//! A file whose lines aren't told apart yet shows whole. One edited since
//! keeps the lines it had, moved with their text, until the new ones come.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::document::{Lines, Place, Shows, Side};
use dffy_core::git::FileDiff;

use super::press::Again;
use super::{App, jumps};
use crate::keys::Action as Act;
use crate::review::groups::read::{self, State, What as Marks};
use crate::review::groups::{Entry, What};
use crate::review::model;
use crate::review::session::plural;
use crate::tui::tree::{Item, LensOf, Seen};
use crate::tui::worker::{Job, LensJob};

/// Files whose lines are asked for at a time, as outlines are.
const AT_ONCE: usize = 16;

/// How long lines told apart of files not shown wait for more of them.
const FIT_AFTER: Duration = Duration::from_millis(250);

/// The lens that's on.
pub(super) struct Lens {
    of: LensOf,
    changes: Vec<Seen>,
    /// The change to go to once its lines are told apart.
    going: Option<usize>,
    /// Lines were told apart that the diff wasn't given yet, and when it last
    /// was.
    loose: bool,
    fitted: Instant,
    /// The overview opened it, and `esc` goes back there.
    from_overview: bool,
    /// The file it was opened at the top of, which may be in a later change
    /// of it than the first, until the diff's own moves go to one.
    top: Option<usize>,
    /// Where `n` went on from, and where `N` went back from, each to go
    /// through again.
    back: Vec<Stop>,
    ahead: Vec<Stop>,
}

/// Where code that a part names beside its change was opened from.
pub(super) struct Beside {
    place: jumps::Place,
    /// [`Lens::from_overview`].
    from_overview: bool,
    /// It was opened from the overview's page.
    on_page: bool,
    /// How many places there were to jump back to as it showed.
    jumps: Option<usize>,
}

/// Where the view was as `n` or `N` left it.
enum Stop {
    /// The top that the lens was opened at.
    Top,
    /// A place, and which of the lens's changes the view was on there.
    At(jumps::Place, Option<usize>),
}

impl Lens {
    fn new(of: LensOf) -> Self {
        Self {
            of,
            changes: Vec::new(),
            going: None,
            loose: false,
            fitted: Instant::now(),
            from_overview: false,
            top: None,
            back: Vec::new(),
            ahead: Vec::new(),
        }
    }

    /// The files its changes are in, in its order.
    fn files(&self) -> Vec<usize> {
        let mut files: Vec<usize> = self.changes.iter().map(|seen| seen.file).collect();
        files.dedup();
        files
    }

    fn has(&self, file: usize) -> bool {
        self.changes.iter().any(|seen| seen.file == file)
    }
}

/// At the end of a page, what another `n` does, until another key comes.
pub(super) struct Ending {
    of: LensOf,
    /// The page opened next, or else the overview shows.
    next: Option<LensOf>,
    /// All of it as it was then, which is what was read.
    what: Marks,
    says: String,
    pub(super) again: Again,
}

/// The lines of each of a file's changes.
pub(super) struct Told {
    entries: Arc<[Entry]>,
    lines: Vec<Option<Lines>>,
    /// The version of the entry whose diff they're of.
    version: u64,
    /// They were moved with their text since.
    moved: bool,
}

impl App {
    /// Opens the pages' row selected. One that others are under unfolds, as
    /// a folder does, and what it's of shows as a lens, the keys staying in
    /// the panel to go through them; with its lens on already, it folds. A
    /// change is gone to in the diff, in its page's lens. False on a row
    /// that's of neither.
    pub(super) fn open_lens(&mut self) -> bool {
        let item = self.tree.item();
        let here = self.tree.lens_here();
        let Some((of, on)) = here.filter(|_| item != Some(Item::Beside)) else {
            return false;
        };
        if let Some(Item::Page { open, .. } | Item::Dir { open }) = item {
            let shows = self.lens.as_ref().is_some_and(|lens| lens.of == of);
            self.tree.set_open(!(open && shows));
            if !shows {
                let changed = self.tree.first_changed(&of).filter(|_| on.is_none());
                let line = changed.and_then(|at| self.tree.changed_line(&of, at));
                self.turn_lens(of, on.or(changed));
                self.land_on_changed(line);
            } else if !open {
                self.show_words();
            }
            return true;
        }
        self.leave();
        self.enter_lens(of, on.unwrap_or(0));
        true
    }

    /// Goes to what's other code since the user read it inside the change
    /// gone to.
    fn land_on_changed(&mut self, line: Option<(Side, usize)>) {
        if let Some((side, line)) = line {
            self.land_at(side, line..line + 1, None);
        }
    }

    /// Unfolds the page selected, or what's on none, and shows its changes
    /// alone from what's said of it.
    pub(super) fn show_part(&mut self) {
        if let Some((of, _)) = self.tree.lens_here() {
            self.tree.set_open(true);
            self.turn_lens(of, None);
        }
    }

    /// With the row of the page whose lens is on selected, shows what's said
    /// of it, unless that's at the top of the screen.
    fn show_words(&mut self) {
        let pos = self.doc.document.pos;
        let top = pos.part <= 1 && (pos.row, pos.offset) == (0, 0);
        let words = top && self.tree.page_on(pos.file).is_some();
        if self.tree.on_page() && !words {
            self.move_lens();
        }
    }

    /// The row that the pages' row selected was under is now: one of a page
    /// shows what's said of it, as moving onto it does.
    pub(super) fn rose_in_pages(&mut self) {
        if self.on_lens() {
            self.show_words();
        }
    }

    /// Shows the changes of `of` alone, the keys on the diff at its change
    /// `on`.
    fn enter_lens(&mut self, of: LensOf, on: usize) {
        self.forget_land();
        self.doc.selection = None;
        self.put_lens(of);
        self.go_in_lens(on);
        self.leave_panel();
    }

    /// Opens the walkthrough's page with the title `page`, or what's on none,
    /// from the overview: straight to its first change in the diff, or to
    /// the one that the page `name`s there. False when that isn't in the
    /// diff, or not found yet.
    pub(super) fn open_page(&mut self, page: Option<&str>, name: Option<usize>) -> bool {
        self.by_page = true;
        self.show_pages();
        if !self.tree.select_page(page, name) {
            return false;
        }
        // That's for [`App::open_beside`] to open.
        if self.tree.item() == Some(Item::Beside) {
            return true;
        }
        let Some((of, on)) = self.tree.lens_here() else {
            return false;
        };
        let changed = self.tree.first_changed(&of).filter(|_| on.is_none());
        let line = changed.and_then(|at| self.tree.changed_line(&of, at));
        let on = on.or(changed);
        self.enter_lens(of, on.unwrap_or(0));
        self.land_on_changed(line);
        if let Some(lens) = &mut self.lens {
            lens.from_overview = true;
        }
        self.sync_page();
        if on.is_none() {
            self.go_to_words();
        }
        true
    }

    /// Goes to the top of the lens, unless its file is read whole: its first
    /// change may be far below.
    fn go_to_words(&mut self) {
        if self.doc.document.reading().is_none() {
            self.go_to_top();
        }
    }

    /// At the top of the lens, its first change, for a file that's read whole
    /// from now on.
    pub(super) fn leave_words(&mut self) {
        let file = self.doc.document.pos.file;
        let of = self.lens.as_ref().filter(|_| self.at_lens_top());
        let first = of.and_then(|lens| lens.changes.iter().position(|seen| seen.file == file));
        if let Some(first) = first {
            self.go_in_lens(first);
        }
    }

    /// Goes to the top of the file shown, the first of the lens's, where
    /// what's said of it is.
    fn go_to_top(&mut self) {
        self.doc.document.top();
        if let Some(lens) = &mut self.lens {
            (lens.going, lens.top) = (None, Some(self.doc.document.pos.file));
        }
    }

    /// The lens's change the view is on: none yet where it was opened.
    fn lens_place(&mut self) -> Option<usize> {
        if self.at_lens_top() {
            return None;
        }
        self.doc.place_shown()
    }

    /// Whether the view is still where the lens was opened.
    fn at_lens_top(&self) -> bool {
        let pos = self.doc.document.pos;
        let top = self.lens.as_ref().and_then(|lens| lens.top);
        top == Some(pos.file) && pos.part <= 1 && (pos.row, pos.offset) == (0, 0)
    }

    /// `n` in a lens, or `N` without `next`: back through where that was, or
    /// on to what wasn't on screen of its changes since it was opened, as
    /// [`Doc::read_on`] does. Back past the first is what's said of it.
    /// Returns the file that opened, if another.
    pub(super) fn read_lens(&mut self, next: bool) -> Result<Option<usize>, ()> {
        self.read_on |= next;
        self.tighten_lens();
        let shown = self.doc.document.pos.file;
        let another = |app: &Self| {
            let file = app.doc.document.pos.file;
            (file != shown).then_some(file)
        };
        let from = self.lens_place();
        let here = if self.at_lens_top() {
            Some(Stop::Top)
        } else {
            self.place().map(|place| Stop::At(place, from))
        };
        if self.retrace(next) {
            self.keep_stop(here, !next);
            return Ok(another(self));
        }
        let gone = self.doc.read_on(from, next);
        match gone {
            Ok(file) => {
                self.keep_stop(here, !next);
                self.go_on_in_lens();
                Ok(file)
            }
            Err(()) if !next && !self.at_lens_top() => {
                self.keep_stop(here, true);
                self.lens_to_top();
                Ok(another(self))
            }
            Err(()) => {
                if next {
                    self.go_on_in_lens();
                }
                Err(())
            }
        }
    }

    fn keep_stop(&mut self, stop: Option<Stop>, ahead: bool) {
        if let (Some(lens), Some(stop)) = (&mut self.lens, stop) {
            if ahead {
                lens.ahead.push(stop);
            } else {
                lens.back.push(stop);
            }
        }
    }

    /// Goes to the last place that `N` went back from, or without `next` that
    /// `n` went on from. False when there's none.
    fn retrace(&mut self, next: bool) -> bool {
        loop {
            let Some(lens) = &mut self.lens else {
                return false;
            };
            let stops = if next {
                &mut lens.ahead
            } else {
                &mut lens.back
            };
            let (place, on) = match stops.pop() {
                None => return false,
                Some(Stop::Top) => {
                    self.lens_to_top();
                    return true;
                }
                Some(Stop::At(place, on)) => (place, on),
            };
            if self.place().as_ref() == Some(&place) || !self.go_to_place(place) {
                continue;
            }
            if let Some(lens) = &mut self.lens {
                (lens.going, lens.top) = (None, None);
            }
            if let Some(on) = on {
                self.doc.document.rest_on(on);
            }
            return true;
        }
    }

    /// Shows what's said of the lens, at the top of its first file.
    fn lens_to_top(&mut self) {
        let first = self.lens.as_ref().and_then(|lens| lens.changes.first());
        if let Some(file) = first.map(|seen| seen.file) {
            self.doc.goto_file(file);
            self.sync_threads();
            self.sync_page();
            self.go_to_top();
            self.dirty = true;
            self.kept = false;
        }
    }

    /// `n` on the last change of a page: says that, and what `n` does next,
    /// which marks the page read and goes on to one that isn't. False where
    /// there's no page to mark.
    pub(super) fn say_page_end(&mut self) -> bool {
        let Some(of) = self.lens_of() else {
            return false;
        };
        let Some(Ok(marked)) = self.tree.marks_of(&of) else {
            return false;
        };
        let next = self.tree.next_unread(&of);
        let goes = match &next {
            Some(next) => format!("opens {}", self.tree.numbered(next)),
            None => "goes to the overview".to_owned(),
        };
        let marks = if marked.state == State::Read {
            ""
        } else {
            "marks it read and "
        };
        let key = self.key_for(false, Act::NextChange);
        let key = key.unwrap_or_else(|| "that again".to_owned());
        let folded = self.bodies_folded();
        let folded = folded.map_or_else(String::new, |folded| format!(" · {folded}"));
        self.armed.ending = Some(Ending {
            of,
            next,
            what: marked.what,
            says: format!("that's all of it{folded} · {key} again {marks}{goes}"),
            again: Again::new(self.frame),
        });
        self.message = None;
        self.dirty = true;
        true
    }

    /// What the status bar says at the end of a page.
    pub(super) fn page_ends(&self) -> Option<String> {
        self.armed.ending.as_ref().map(|ending| ending.says.clone())
    }

    /// `n` again at the end of a page, once that said what it does: goes on.
    /// Held down it does nothing more. False elsewhere, and where the page has
    /// other code by now: `n` goes to that, or says its end again.
    pub(super) fn ends_page(&mut self) -> bool {
        let of = self.lens_of();
        let Some(mut ending) = (self.was_armed.ending)
            .take()
            .filter(|ending| Some(&ending.of) == of.as_ref())
        else {
            return false;
        };
        if ending.again.press(self.frame) {
            return self.turn_page(ending);
        }
        self.armed.ending = Some(ending);
        true
    }

    /// Marks what the page had as it ended read, and opens the next that
    /// isn't, or with none left, shows the overview. False where it has other
    /// code by now, which nobody was told of.
    pub(super) fn turn_page(&mut self, ending: Ending) -> bool {
        let Ending { of, next, what, .. } = ending;
        let now = self.tree.marks_of(&of);
        let same = matches!(&now, Some(Ok(now)) if read::is_same(&what, &now.what));
        self.mark(what, true);
        if !same {
            return false;
        }
        let from = self.lens.as_ref().is_some_and(|lens| lens.from_overview);
        let opened = match &next {
            Some(LensOf::Page(title)) => self.open_page(Some(title), None),
            Some(LensOf::Rest) => self.open_page(None, None),
            None => false,
        };
        if opened {
            self.tree.fold_row_of(&of);
            if let Some(lens) = &mut self.lens {
                lens.from_overview = from;
            }
            return true;
        }
        self.drop_lens();
        self.tree.fold_row_of(&of);
        self.show_page();
        if let Some(overview) = &mut self.overview {
            overview.page().select_part(&of);
        }
        self.dirty = true;
        true
    }

    /// Where `esc` in the diff goes from the lens that's on: back to the
    /// overview that opened it, or to the whole diff.
    pub(super) fn leave_lens(&mut self) {
        let back = self.lens_leads_back();
        if back {
            let of = self.lens_of();
            self.drop_lens();
            self.show_page();
            let page = self.overview.as_mut().map(|overview| overview.page());
            // One that `n` or the panel went on to since.
            if let (Some(of), Some(page)) = (of, page)
                && page.part_selected().is_some_and(|was| was != of)
            {
                page.select_part(&of);
            }
        } else {
            self.end_lens();
        }
    }

    /// Before code that a part names beside its change opens, from the
    /// overview's page with `on_page`: where `esc` goes back to.
    pub(super) fn keep_beside(&mut self, on_page: bool) {
        let from_overview = self.lens.as_ref().is_some_and(|lens| lens.from_overview);
        self.beside = self.place().map(|place| Beside {
            place,
            from_overview,
            on_page,
            jumps: None,
        });
    }

    /// The code at `path`, if a part named that, couldn't be opened: where it
    /// was to be opened from shows again.
    pub(super) fn beside_failed(&mut self, path: &BStr) {
        let wanted = self.land_outside.take_if(|(of, _)| of.as_bstr() == path);
        if wanted.is_some() && self.beside.take().is_some_and(|beside| beside.on_page) {
            let why = self.message.take();
            self.show_page();
            self.message = why;
        }
    }

    /// That code shows: until another jump, `esc` goes back.
    pub(super) fn shows_beside(&mut self) {
        let jumps = self.jumps.len();
        if let Some(beside) = &mut self.beside {
            beside.jumps = Some(jumps);
        }
    }

    /// Whether what shows is code that a part names beside its change, opened
    /// from that, with no jump made since.
    pub(super) fn is_beside(&self) -> bool {
        let now = Some(self.jumps.len());
        self.lens.is_none()
            && self
                .beside
                .as_ref()
                .is_some_and(|beside| beside.jumps == now)
    }

    /// Whether that was opened from the overview's page.
    pub(super) fn beside_page(&self) -> bool {
        self.beside.as_ref().is_some_and(|beside| beside.on_page)
    }

    /// `esc` from the code that a part names beside its change: the part again,
    /// as it was left, in the diff or on the overview's page.
    pub(super) fn back_to_part(&mut self) {
        let Some(beside) = self.beside.take() else {
            return;
        };
        self.go_to_place(beside.place);
        if let Some(lens) = &mut self.lens {
            lens.from_overview = beside.from_overview;
        }
        if beside.on_page {
            self.show_page();
        }
    }

    /// Whether the overview opened the lens that's on, and is still there.
    pub(super) fn lens_leads_back(&self) -> bool {
        let from = self.lens.as_ref().is_some_and(|lens| lens.from_overview);
        from && self.overview_open()
    }

    /// Whether the pages' row selected is what the lens that's on is of.
    pub(super) fn on_lens(&self) -> bool {
        let here = self.tree.lens_here().map(|(of, _)| of);
        here.is_some_and(|of| self.lens.as_ref().is_some_and(|lens| lens.of == of))
    }

    /// The panel's selection moved while a lens is on: to a change of it, to
    /// another page's, which it's of from now on, or to a row on none, which
    /// ends it.
    pub(super) fn move_lens(&mut self) {
        // Code that isn't of the change shows once it's opened.
        if self.tree.item() == Some(Item::Beside) && self.on_lens() {
            return;
        }
        match self.tree.lens_here() {
            Some((of, on)) => self.turn_lens(of, on),
            None => self.end_lens(),
        }
    }

    /// Shows the changes of `of` alone from the panel, the keys staying
    /// there: at its change `on`, or from its top.
    fn turn_lens(&mut self, of: LensOf, on: Option<usize>) {
        self.forget_land();
        self.browse_by(|app| {
            app.put_lens(of);
            app.go_in_lens(on.unwrap_or(0));
        });
        if on.is_none() {
            self.sync_threads();
            self.sync_page();
            self.go_to_words();
        }
    }

    /// Shows the changes of `of` alone from now on.
    fn put_lens(&mut self, of: LensOf) {
        if let Some(lens) = self.lens.as_mut().filter(|lens| lens.of == of) {
            lens.back.clear();
            lens.ahead.clear();
            return;
        }
        let changes = self.tree.lens_changes(&of).unwrap_or_default();
        self.lens = (!changes.is_empty()).then(|| Lens {
            changes,
            ..Lens::new(of)
        });
        self.fit_lens();
        self.doc.forget_seen();
    }

    /// Goes to the lens's change `i`, again once its lines are told apart.
    fn go_in_lens(&mut self, i: usize) {
        self.tighten_lens();
        let Some(seen) = self.lens.as_ref().and_then(|lens| lens.changes.get(i)) else {
            return;
        };
        let told = self.told(seen);
        if let Some(lens) = &mut self.lens {
            (lens.going, lens.top) = ((!told).then_some(i), None);
        }
        self.doc.goto_place(i);
        self.dirty = true;
        self.kept = false;
    }

    /// The diff's own moves went to one of the lens's changes: they go to it
    /// again once its lines are told apart.
    pub(super) fn go_on_in_lens(&mut self) {
        if self.lens.is_none() {
            return;
        }
        let on = self.doc.place_shown();
        let seen = self.lens.as_ref().zip(on);
        let seen = seen.and_then(|(lens, i)| lens.changes.get(i));
        let going = on.filter(|_| seen.is_some_and(|seen| !self.told(seen)));
        if let Some(lens) = &mut self.lens {
            (lens.going, lens.top) = (going, None);
        }
    }

    /// The user moved on from the change the lens was to go to.
    pub(super) fn forget_going(&mut self) {
        if let Some(lens) = &mut self.lens {
            lens.going = None;
        }
    }

    /// Shows the whole diff again, the line at the top staying there.
    pub(super) fn end_lens(&mut self) {
        if self.lens.is_some() {
            self.drop_lens();
            self.message("the whole diff again");
        }
    }

    /// [`App::end_lens`] without a word, for what says its own.
    fn drop_lens(&mut self) {
        self.lens = None;
        self.fit_lens();
    }

    /// The lens that's on, for a place to come back to.
    pub(super) fn lens_of(&self) -> Option<LensOf> {
        self.lens.as_ref().map(|lens| lens.of.clone())
    }

    /// Has the lens be of `of` again, or none be on, as when a place was left.
    pub(super) fn restore_lens(&mut self, of: Option<LensOf>) {
        match of {
            Some(of) if self.lens.as_ref().is_some_and(|lens| lens.of == of) => {}
            Some(of) => self.put_lens(of),
            None if self.lens.is_some() => self.drop_lens(),
            None => {}
        }
    }

    /// A file is about to show by itself: a lens that has nothing of it ends,
    /// and says so. Returns whether it did.
    pub(super) fn leave_lens_for(&mut self, file: usize) -> bool {
        let ends = self.lens.as_ref().is_some_and(|lens| !lens.has(file));
        if ends {
            self.end_lens();
        }
        ends
    }

    /// Takes what the outline has of the lens's changes now, after they were
    /// sorted again or their files moved. One that isn't what was sorted any
    /// more leaves it, which is said; a lens with none left ends.
    pub(super) fn lens_sorted(&mut self) {
        let Some(lens) = &mut self.lens else {
            return;
        };
        let stops = (
            std::mem::take(&mut lens.back),
            std::mem::take(&mut lens.ahead),
        );
        let now = self.tree.lens_changes(&lens.of).unwrap_or_default();
        let mut left = 0;
        // Those on no page only come and go with the pages' own.
        if matches!(lens.of, LensOf::Page(_)) {
            let held: HashSet<_> = now.iter().map(|seen| seen.change().name()).collect();
            let gone = lens.changes.iter().map(Seen::change);
            left = gone
                .filter(|change| !held.contains(&change.name()))
                .filter(|change| self.tree.not_covered(change))
                .count();
        }
        let rest = LensOf::Rest.title();
        let leaves =
            (left > 0).then(|| format!("{} went to {rest}", plural(left, "edited change")));
        if now.is_empty() {
            let of = lens.of.title();
            let paged = self.tree.paged();
            self.end_lens();
            if paged {
                let ends = format!("{of} has no changes left: the whole diff again");
                let words: Vec<String> = leaves.into_iter().chain([ends]).collect();
                self.message(words.join(" · "));
            }
            return;
        }
        let going = lens.going.map(|i| &lens.changes[i]);
        let going = going.and_then(|was| now.iter().position(|seen| seen.is(was)));
        self.lens = Some(Lens {
            changes: now,
            going,
            from_overview: lens.from_overview,
            top: lens.top,
            back: stops.0,
            ahead: stops.1,
            ..Lens::new(lens.of.clone())
        });
        self.fit_lens();
        if let Some(words) = leaves {
            // What took it out may just have been said.
            let said = self.message.take().map(|(said, _)| said);
            let words: Vec<String> = said.into_iter().chain([words]).collect();
            self.message(words.join(" · "));
        }
        self.keep_going();
    }

    /// Whether the lines of `seen` are told apart, as its file is now. Those
    /// that a page names are while its file is the one they were looked for
    /// in: moved with their text, they may be more than it named.
    fn told(&self, seen: &Seen) -> bool {
        let entry = &self.doc.document.files()[seen.file];
        if seen.lines.is_some() {
            let now = self.tree.outline_read_of(seen.file, entry);
            let of = now.zip(seen.outline.as_ref());
            return of.is_some_and(|(now, of)| Arc::ptr_eq(&now, of));
        }
        seen.change().what == What::File
            || (self.lens_lines.get(&entry.change().path)).is_some_and(|told| {
                Arc::ptr_eq(&told.entries, &seen.entries) && told.version == entry.version()
            })
    }

    /// Whether `file` has changes of the lens that aren't told apart as it
    /// is now, so that what shows of it may be more than theirs.
    pub(super) fn lens_unsure(&self, file: usize) -> bool {
        let mut seen = self.lens.iter().flat_map(|lens| &lens.changes);
        seen.any(|seen| seen.file == file && !self.told(seen))
    }

    /// Gives the diff the lens's changes as they're known, none without one.
    fn fit_lens(&mut self) {
        let changes = self.lens.iter().flat_map(|lens| &lens.changes);
        let places: Vec<Place> = changes
            .map(|seen| Place {
                file: seen.file,
                lines: self.lines_of(seen),
            })
            .collect();
        self.tree.lens_files = self.lens.as_ref().map(|lens| lens.files().len());
        if let Some(lens) = &mut self.lens {
            (lens.loose, lens.fitted) = (false, Instant::now());
        }
        self.dirty = true;
        if places != self.doc.document.places() {
            self.refit(|app| app.doc.set_places(places));
        }
        // Whose lines are the page's is another matter now.
        self.fit_skims();
    }

    /// Has `fit` change which lines show. The search's counts of files that
    /// show others are made again.
    pub(super) fn refit(&mut self, fit: impl FnOnce(&mut Self)) {
        self.kept = false;
        let files = self.doc.document.files().len();
        let chosen = |app: &Self| -> Vec<Option<Shows>> {
            let of = (0..files).filter(|_| app.search.is_some());
            of.map(|file| app.doc.document.chosen(file).cloned())
                .collect()
        };
        let before = chosen(self);
        let marks = (self.doc.document.search.as_ref())
            .and_then(|marks| Some((marks.file, marks.matches.get(marks.current?)?)));
        fit(self);
        let now = chosen(self);
        if let Some(search) = &mut self.search {
            let counts = search.counts.iter_mut().zip(before.iter().zip(&now));
            for (count, _) in counts.filter(|(_, (before, now))| before != now) {
                *count = None;
            }
            if self.doc.document.search.is_none() && marks.is_some() {
                search.resume = marks;
            }
        }
    }

    /// The files of the lens that's on, in its order.
    pub(super) fn lens_files(&self) -> Option<Vec<usize>> {
        self.lens.as_ref().map(Lens::files)
    }

    /// With a lens on, the lines of `file` that its page names as lines.
    pub(super) fn lens_names(&self, file: usize) -> Option<Lines> {
        let lens = self.lens.as_ref()?;
        let named = (lens.changes.iter())
            .filter(|seen| seen.file == file)
            .filter_map(|seen| seen.lines.as_deref());
        Some(named.fold(Lines::default(), |all, lines| all.and(lines)))
    }

    /// [`App::fit_lens`] with the lines told apart since it last did, before
    /// the diff moves on into another file.
    pub(super) fn tighten_lens(&mut self) {
        if self.lens.as_ref().is_some_and(|lens| lens.loose) {
            self.fit_lens();
        }
    }

    fn lines_of(&self, seen: &Seen) -> Option<Lines> {
        if let Some(lines) = &seen.lines {
            return Some(Lines::clone(lines));
        }
        let path = &self.doc.document.files()[seen.file].change().path;
        let told = self.lens_lines.get(path)?;
        let at = if Arc::ptr_eq(&told.entries, &seen.entries) {
            seen.at
        } else {
            (told.entries.iter()).position(|entry| entry.is(seen.change()))?
        };
        told.lines[at].clone()
    }

    /// The files of the lens whose lines to tell apart, the one to go to or
    /// shown first: those read as they are now that weren't since.
    pub(super) fn lens_jobs(&self) -> Vec<Job> {
        let Some(lens) = &self.lens else {
            return Vec::new();
        };
        let files = self.doc.document.files();
        let first = (lens.going).map_or(self.doc.document.pos.file, |i| lens.changes[i].file);
        let mut each: Vec<&Seen> = Vec::new();
        for seen in lens.changes.iter().filter(|seen| !self.told(seen)) {
            if each.last().is_none_or(|last| last.file != seen.file) {
                each.push(seen);
            }
        }
        each.sort_by_key(|seen| seen.file != first);
        (each.into_iter())
            .filter_map(|seen| {
                let entry = &files[seen.file];
                let outline = seen.outline.as_ref()?;
                let reads = self.tree.reads_as(seen.file, entry, &seen.entries);
                let loaded = (entry.file()).filter(|_| !entry.wants_diff());
                reads.then(|| {
                    Job::Lens(LensJob {
                        file: seen.file,
                        version: entry.version(),
                        change: entry.change().clone(),
                        // A preview of a conflict's choices is another diff.
                        diff: loaded
                            .filter(|_| entry.choices().is_none())
                            .map(|file| Arc::clone(model::line_diff(file))),
                        outline: Arc::clone(outline),
                        entries: Arc::clone(&seen.entries),
                    })
                })
            })
            .take(AT_ONCE)
            .collect()
    }

    /// Takes a worker's answer of which lines each of `entries`, all of
    /// `file`'s changes, is.
    pub(super) fn lens_told(
        &mut self,
        file: usize,
        entries: Arc<[Entry]>,
        lines: Option<&[Option<Lines>]>,
    ) {
        let Some(lines) = lines else {
            self.read_again(file);
            return;
        };
        let entry = &self.doc.document.files()[file];
        let told = Told {
            entries,
            lines: lines.to_vec(),
            version: entry.version(),
            moved: false,
        };
        self.lens_lines.insert(entry.change().path.clone(), told);
        self.dirty = true;
        let Some(lens) = &mut self.lens else {
            return;
        };
        // Each fits all of them: those of files not shown come together.
        let wanted = lens.going.map(|i| lens.changes[i].file) == Some(file)
            || self.doc.document.pos.file == file;
        lens.loose = true;
        if !wanted && lens.fitted.elapsed() < FIT_AFTER && !self.lens_jobs().is_empty() {
            return;
        }
        self.fit_lens();
        self.keep_going();
    }

    /// Goes to the change that the lens was to go to, if its lines are told
    /// apart by now.
    fn keep_going(&mut self) {
        let going = self.lens.as_ref().and_then(|lens| {
            let i = lens.going?;
            (lens.changes.get(i)).filter(|seen| self.told(seen))?;
            Some(i)
        });
        if let Some(i) = going {
            self.go_in_lens(i);
        }
    }

    /// The diff shown of `file` until the one about to load, when a lens is on
    /// and the lines of its changes are known, or what folds in it is. With no
    /// lens on, what's known of its changes as they were is let go.
    pub(super) fn lens_diff(&mut self, file: usize) -> Option<Arc<FileDiff>> {
        let entry = self.doc.document.files().get(file)?;
        let path = &entry.change().path;
        let told = self.lens_lines.get(path);
        let lens = self.lens.as_ref().is_some_and(|lens| {
            let mut some = lens.changes.iter().filter(|seen| seen.file == file);
            told.is_some() || some.any(|seen| seen.lines.is_some())
        });
        let diff = (lens || self.is_skimmed(path))
            .then(|| Some(Arc::clone(model::line_diff(entry.file()?))))
            .flatten();
        if self.lens.is_none() && told.is_some_and(|told| told.version != entry.version()) {
            self.lens_lines.remove(path);
        }
        diff
    }

    /// The diff of `file`, which was `before`, loaded again: until what it is
    /// now is read, the lines of its changes go with their text, and so does
    /// `top`, the line at the top of the screen and the rows down to it.
    pub(super) fn lens_reloaded(
        &mut self,
        file: usize,
        before: &FileDiff,
        top: Option<((Side, usize), isize)>,
    ) {
        let entry = &self.doc.document.files()[file];
        let Some(now) = entry.file().map(|f| Arc::clone(model::line_diff(f))) else {
            return;
        };
        self.skim_reloaded(file, before, &now);
        self.doc.document.seen_reloaded(file, before, &now);
        let entry = &self.doc.document.files()[file];
        let version = entry.version();
        let mut told = self.lens_lines.get_mut(&entry.change().path);
        if (&before.old, &before.new) == (&now.old, &now.new) {
            if let Some(told) = told.filter(|told| !told.moved) {
                told.version = version;
            }
            return;
        }
        // They may have been told of this diff before it came.
        if let Some(told) = told.as_mut().filter(|told| told.version != version) {
            for lines in told.lines.iter_mut().flatten() {
                *lines = lines.follow(before, &now);
            }
            told.moved = true;
        }
        let changes = self.lens.iter_mut().flat_map(|lens| &mut lens.changes);
        for seen in changes.filter(|seen| seen.file == file) {
            if let Some(lines) = &mut seen.lines {
                *lines = Arc::new(lines.follow(before, &now));
            }
        }
        self.fit_lens();
        if let Some(((side, line), shift)) = top {
            let on = |of: Side| (of == side).then_some(line..line + 1);
            let was = Lines::new(on(Side::Old), on(Side::New));
            let first = was.follow(before, &now).first(side);
            if first.is_some_and(|line| self.doc.line_to_top(file, side, line)) {
                self.doc.scroll(shift);
            }
        }
    }

    /// Which of the lens's changes the view is on, of how many, as `2/9`,
    /// and what it's of.
    pub(super) fn lens_status(&mut self) -> Option<(String, String)> {
        let on = self.lens.is_some().then(|| self.lens_place())?;
        let lens = self.lens.as_ref()?;
        let more = if self.tree.left_of().is_some_and(|(left, _)| left > 0) {
            "+"
        } else {
            ""
        };
        let count = match on {
            Some(i) => {
                let read = self.doc.place_read(i);
                let read = read.map_or_else(String::new, |read| format!(" · {read}%"));
                format!("{}/{}{more}{read}", i + 1, lens.changes.len())
            }
            None => format!("{}{more}", plural(lens.changes.len(), "change")),
        };
        Some((count, lens.of.title()))
    }

    /// Which of the lens's files the one shown is, of how many.
    pub(super) fn lens_position(&self) -> Option<String> {
        let files = self.lens.as_ref()?.files();
        let at = (files.iter()).position(|&file| file == self.doc.document.pos.file)?;
        Some(format!("{}/{}", at + 1, files.len()))
    }

    /// Says that there's no `what` further on in the lens, if one is on.
    pub(super) fn say_lens_edge(&mut self, forward: bool, what: &str) {
        if self.lens.is_some() {
            let edge = if forward { "last" } else { "first" };
            self.message(format!("that's the {edge} {what}"));
        }
    }

    /// Whether `file` is the one that the lens was opened at the top of, and
    /// nothing moved the view since.
    pub(super) fn opened_at(&self, file: usize) -> bool {
        self.lens
            .as_ref()
            .is_some_and(|lens| lens.top == Some(file))
    }

    /// Puts the panel's selection on what the diff shows: the lens's change,
    /// its page while the view is where it was opened, or with no lens a row
    /// of the file.
    pub(super) fn follow_tree(&mut self) {
        let on = self.lens.is_some().then(|| self.lens_place());
        let on = on.filter(|_| !self.at_lens_top());
        if let (Some(lens), true) = (&self.lens, self.tree.paged()) {
            let seen = on.flatten().and_then(|i| lens.changes.get(i));
            self.tree.follow_lens(&lens.of, seen);
        } else {
            self.tree.follow(self.doc.document.pos.file, false);
        }
    }
}

/// The lines told apart, by path: kept while the outline is, so a lens opened
/// again needs none of them told again.
pub(super) type LensLines = HashMap<BString, Told>;
