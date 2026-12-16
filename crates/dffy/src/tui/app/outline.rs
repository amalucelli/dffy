//! The change outline in the tree: turning it on and off, the outlines
//! the workers read for it, and what its rows show in the diff.

use std::thread;

use dffy_core::highlight::Language;
use dffy_core::navigate;

use super::App;
use super::groups::{Sorting, Then};
use super::overview::WHOLE_FILES;
use crate::keys::Action as Act;
use crate::render::escape;
use crate::tui::tree::{Item, Under};
use crate::tui::uses::Answer;
use crate::tui::worker::{Counted, Done, Job, Read};

/// Outlines asked for at a time: each that comes draws a frame, which asks
/// for the next.
const AT_ONCE: usize = 16;

/// `name`, a definition's, as the code that uses it writes it: without the
/// marks around it that make it another name, as of Ruby's `save!` and
/// `x=` or JavaScript's `#x`. `None` for one no code writes by name, as an
/// operator's or a JavaScript module's `default`.
pub(super) fn named_in_code<'a>(name: &'a str, language: &str) -> Option<&'a str> {
    let word = name.trim_matches(|c: char| !(c.is_alphanumeric() || "_$".contains(c)));
    // Core's names are ASCII.
    let named = !word.is_ascii() || !navigate::names(word.as_bytes(), language).is_empty();
    named.then_some(word)
}

impl App {
    /// Says that the outline shows, and the key back.
    pub(super) fn say_outline(&mut self) {
        let back = (self.key_for(true, Act::CycleOverview))
            .map(|k| format!(" · {k} back to the files"))
            .unwrap_or_default();
        self.message(format!("outline{back}"));
    }

    /// From the outline to the files.
    pub(super) fn leave_outline(&mut self) {
        let over = self.outline_over;
        self.end_outline();
        if let Some(side) = over {
            self.enter_all_files(side);
        }
        // A run goes on: what it was sent is paid for.
        let note = match self.sorting_status() {
            Some(sorting) => {
                let stops =
                    (self.stops_it()).map_or_else(String::new, |stops| format!(" · {stops}"));
                format!("the files · still {sorting}{stops}")
            }
            None => "the files".to_owned(),
        };
        self.message(note);
        self.focus_tree();
    }

    /// Shows the outline with the keys, turning the tree into it unless it
    /// is. False when it showed already, or for a piped diff, which says it
    /// has none.
    pub(super) fn show_outline(&mut self) -> bool {
        if self.piped {
            self.message(WHOLE_FILES);
            return false;
        }
        let covered = self.close_panel() || self.overview_shown();
        let hidden = covered || !self.tree_shown;
        let on = self.tree.outlined();
        let opens = !on || self.overview_shown();
        if !on {
            self.start_outline();
        }
        self.focus_tree();
        // The groups come last: a file in one would open a large diff's
        // outline at its end.
        if opens && self.tree.folds_away(self.doc.document.pos.file) {
            self.tree.step(isize::MIN);
        }
        hidden || !on
    }

    /// Turns the tree into the outline, wherever the keys are.
    pub(super) fn start_outline(&mut self) {
        self.outline_over = self.leave_all_files();
        self.tree.set_outline(true);
        self.resort_tree();
        self.tree.set_groups(self.grouping.shared(), self.by_group);
        self.read_uses();
        self.sorting.push(Sorting::Kept(Then::Opened));
    }

    /// The tree lists only files again, if it's the outline.
    pub(super) fn end_outline(&mut self) {
        self.end_overview();
        self.outline_over = None;
        if self.tree.outlined() {
            let gone = self.tree.set_outline(false);
            self.outline_pass = true;
            self.resort_tree();
            // After the rebuild, which would wait on the allocator.
            let free = thread::Builder::new().name("dffy-free".into());
            drop(free.spawn(move || drop(gone)));
        }
    }

    /// Has the pool read the rest of the diff for what its files use, in
    /// place of what it was reading, while the tree is the outline: once
    /// the diff is listed, and again as files change.
    pub(super) fn read_uses(&mut self) {
        self.outline_pass |= !self.enumerating && self.tree.outlined();
    }

    /// The files for the pool to read behind all its other work, none to
    /// stop; once per [`App::read_uses`]. It looks at every file, so it's
    /// for once a frame is out.
    pub(crate) fn take_outline_pass(&mut self) -> Option<Vec<Counted>> {
        if !std::mem::take(&mut self.outline_pass) {
            return None;
        }
        if self.enumerating || !self.tree.outlined() {
            return Some(Vec::new());
        }
        let files = self.doc.document.files();
        let unread = self.tree.uses_unread(files).into_iter();
        let pass: Vec<Counted> = unread
            .map(|file| (file, files[file].version(), files[file].change().clone()))
            .collect();
        // The groups' title counts them.
        self.dirty |= self.tree.grouped() && !pass.is_empty();
        Some(pass)
    }

    /// What the outline's rows want of the pool: what they say of uses,
    /// then the outlines to read for the files the tree shows or is about
    /// to, and the open ones. While something covers it, only the outline
    /// of a change to go to.
    pub(super) fn outline_jobs(&self) -> Vec<Job> {
        let files = self.doc.document.files();
        let landing = self.landing();
        let covered = !self.tree_shown
            || self.panel.is_some()
            || self.picker.is_some()
            || self.overview_shown();
        let mut jobs = Vec::new();
        let mut wanted: Vec<usize> = landing.into_iter().collect();
        if !covered {
            jobs.extend(self.tree.uses_job().map(Job::Uses));
            jobs.extend(self.tree.sort_job().map(Job::Sort));
            let others = self.tree.outlines_wanted(files).into_iter();
            wanted.extend(others.filter(|file| Some(*file) != landing));
        }
        jobs.extend(wanted.into_iter().take(AT_ONCE).map(|file| Job::Outline {
            file,
            version: files[file].version(),
            change: files[file].change().clone(),
            sides: self.overview_sides(),
        }));
        jobs
    }

    /// Takes a worker's outline of `file`.
    pub(super) fn outline_read(&mut self, file: usize, mut read: Result<Read, String>) {
        if !self.overview_read(file, &mut read) {
            self.read_uses();
            return;
        }
        let entry = &self.doc.document.files()[file];
        self.dirty |= self.tree.outline_read(file, entry, read) && self.tree_shown;
        // Its content may say it's tests, which its path doesn't.
        let path = entry.change().path.as_ref();
        if self.tree.misplaced(file, path) {
            self.resort_tree();
            self.dirty |= self.tree_shown;
        }
    }

    /// `done` is of a file that changed since: if it's an outline, the file
    /// as it is now is left to read.
    pub(super) fn outline_dropped(&mut self, done: &Done) {
        if matches!(done, Done::Outline { .. }) {
            self.read_uses();
        }
    }

    /// Takes a worker's answer of what rows say of uses.
    pub(super) fn uses_said(&mut self, id: u64, answers: Vec<Answer>) {
        self.tree.uses_said(id, answers);
        self.dirty |= self.tree_shown && self.tree.outlined();
    }

    /// Shows what the tree's selection moved onto: a file, a commit, or a
    /// change's lines.
    pub(super) fn show_row(&mut self, item: Item) {
        match item {
            Item::File(file) | Item::Commit { file, .. } => {
                self.forget_land();
                self.browse(file);
            }
            Item::Under { file, at } => {
                self.forget_land();
                self.browse(file);
                // A group's block is there before its change is looked for:
                // it takes rows above it.
                self.sync_threads();
                self.sync_group();
                if let Under::Change(side, (start, end)) = at {
                    self.land_at(side, start..end, None);
                }
            }
            Item::Group { file, line, .. } => self.show_group(file, line),
            Item::Path(_) | Item::Dir { .. } | Item::Sorter => {}
        }
    }

    /// `enter` or a tap on `file`'s row, the one selected: in the outline,
    /// opens it to its changes or closes it again, as a folder, else goes
    /// to it.
    pub(super) fn open_file_row(&mut self, file: usize) {
        if (self.tree).open_file(file, &self.doc.document.files()[file]) || self.tree.close_file() {
            self.show_row(Item::File(file));
        } else {
            self.open(file);
        }
    }

    /// Shows the outline, for the benchmarks.
    pub(crate) fn outline_at_once(&mut self) {
        self.show_outline();
        self.say_outline();
    }

    /// Opens `files` in the outline, for the benchmarks.
    pub(crate) fn open_in_outline(&mut self, files: &[usize]) {
        for &file in files {
            (self.tree).open_file(file, &self.doc.document.files()[file]);
        }
    }

    /// `enter` or a tap on a row under `file`: goes to a change, opens the
    /// rest of them or closes them again.
    pub(super) fn open_under(&mut self, file: usize, at: Under) {
        match at {
            Under::Change(side, (start, end)) => {
                self.leave();
                self.show_entry(file);
                self.land_at(side, start..end, None);
            }
            Under::More => self.tree.toggle_rest(file),
            Under::Tests => self.tree.toggle_tests(file),
            Under::Note => self.open(file),
        }
    }

    /// `K` on a definition's row: goes to it and peeks at the lines of the
    /// repository using it, or, of one removed, its name, unless code can't
    /// name it. False on any other row.
    pub(super) fn peek_row(&mut self) -> bool {
        let Some((file, name, side, lines)) = self.tree.definition() else {
            return false;
        };
        self.leave();
        self.show_entry(file);
        let path = &self.doc.document.files()[file].change().path;
        let language = crate::grammars()
            .detect(path, b"")
            .map_or("", Language::name);
        let named = named_in_code(&name, language).map(str::to_owned);
        if named.is_none() {
            let name = escape(name.as_bytes());
            self.message(format!("{name} isn't a name code uses: nothing to look up"));
        }
        self.land_at(side, lines, named);
        true
    }

    /// What the status bar says of the outline's selected row: what's known
    /// of its uses, which the row itself may have no room for.
    pub(super) fn uses_note(&self) -> Option<String> {
        let note = self.tree.uses_note().filter(|_| self.panel.is_none())?;
        // There the panel is over what's said of the group.
        let key = (!self.side_tree() && self.tree.on_group())
            .then(|| self.key_for(true, Act::SwitchPane))
            .flatten();
        Some(match key {
            Some(key) => format!("{key} explains it · {note}"),
            None => note,
        })
    }
}
