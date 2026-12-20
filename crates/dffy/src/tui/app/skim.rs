//! What shows of the changes, by one key: everything, all but tests, or the
//! declarations alone. Workers say what may fold of a file once it's about to
//! show ([`crate::tui::skim`]), and until then it shows whole. With
//! everything shown nothing is asked for.
//!
//! A walkthrough's page says which lines are its own, its tests too, so with
//! one shown only the bodies of its new functions fold.

use std::collections::HashMap;
use std::sync::Arc;

use clap::ValueEnum as _;
use dffy_core::bstr::BString;
use dffy_core::document::{Lines, Side, Source};
use dffy_core::git::FileDiff;

use super::App;
use crate::config::{self, Shows};
use crate::keys::Action as Act;
use crate::review::model;
use crate::tui::skim::{SkimJob, Skimmed};
use crate::tui::worker::Job;

/// Files of a lens asked for at a time.
const AT_ONCE: usize = 16;

/// What shows, and what's known to fold.
pub(super) struct Skims {
    pub(super) level: Shows,
    told: HashMap<BString, Told>,
}

struct Told {
    skimmed: Skimmed,
    /// The version of the entry whose diff it's of.
    version: u64,
    /// Where the file was in the list.
    file: usize,
}

impl Skims {
    pub(super) fn new(level: Shows) -> Self {
        Self {
            level,
            told: HashMap::new(),
        }
    }

    /// Whether anything may fold.
    pub(super) fn is_on(&self) -> bool {
        self.level != Shows::Everything
    }
}

impl App {
    /// `3`: the next of the levels.
    pub(super) fn cycle_shows(&mut self) {
        let levels = Shows::value_variants();
        let at = levels.iter().position(|of| *of == self.skims.level);
        self.skims.level = levels[(at.unwrap_or(0) + 1) % levels.len()];
        self.remember("shows", config::choice_name(&self.skims.level));
        self.fit_skims();
        if !self.skims.is_on() {
            self.skims.told.clear();
        }
        let note = if self.piped && self.skims.is_on() {
            Some("a piped diff has only its hunks, so nothing tells what to fold".to_owned())
        } else {
            self.state_note(Act::CycleShows)
        };
        if let Some(note) = note {
            self.message(note);
        }
        self.dirty = true;
    }

    /// What the status bar says of the level, unless everything shows.
    pub(super) fn skim_status(&self) -> Option<String> {
        match self.skims.level {
            Shows::Everything => None,
            Shows::NoTests => Some("no tests".to_owned()),
            Shows::Declarations => Some("declarations".to_owned()),
        }
    }

    /// The files to find what folds in, the one shown first: those near it
    /// once they're diffed, or the lens's.
    pub(super) fn skim_jobs(&self, near: std::ops::Range<usize>) -> Vec<Job> {
        if !self.skims.is_on() || self.piped {
            return Vec::new();
        }
        let files = self.doc.document.files();
        let wanted = |file: &usize| {
            let entry = &files[*file];
            let told = self.skims.told.get(&entry.change().path);
            matches!(entry.source(), Source::Repo)
                && told.is_none_or(|told| told.version != entry.version())
        };
        let job = |file: usize| {
            let entry = &files[file];
            // A preview of a conflict's choices is another diff.
            let loaded =
                (entry.file()).filter(|_| !entry.wants_diff() && entry.choices().is_none());
            let diff = loaded.map(|file| Arc::clone(model::line_diff(file)));
            let reads = diff.is_some() || self.lens.is_some();
            reads.then(|| {
                Job::Skim(SkimJob {
                    file,
                    version: entry.version(),
                    change: entry.change().clone(),
                    diff,
                    outline: self.tree.outline_read_of(file, entry),
                })
            })
        };
        let shown = self.doc.document.pos.file;
        match self.lens_files() {
            // The page says what's its own but for bodies.
            Some(_) if self.skims.level != Shows::Declarations => Vec::new(),
            Some(mut all) => {
                all.sort_by_key(|file| *file != shown);
                let wanted = all.into_iter().filter(wanted).take(AT_ONCE);
                wanted.filter_map(job).collect()
            }
            None => {
                let first = (shown < files.len()).then_some(shown);
                let near = near.filter(|file| *file != shown);
                let all = first.into_iter().chain(near);
                all.filter(wanted).filter_map(job).collect()
            }
        }
    }

    /// Takes a worker's answer of what may fold in `file`.
    pub(super) fn skimmed(&mut self, file: usize, skimmed: Option<Skimmed>) {
        if !self.skims.is_on() {
            return;
        }
        let Some(skimmed) = skimmed else {
            self.read_again(file);
            return;
        };
        let entry = &self.doc.document.files()[file];
        let told = Told {
            skimmed,
            version: entry.version(),
            file,
        };
        self.skims.told.insert(entry.change().path.clone(), told);
        self.fit_skim(file);
        self.dirty = true;
    }

    /// The lines of `file` that fold, by the kinds that
    /// [`crate::tui::skim::line_of`] words.
    fn aside(&self, file: usize) -> Arc<[Lines]> {
        let path = &self.doc.document.files()[file].change().path;
        let told = self.skims.told.get(path).filter(|_| self.skims.is_on());
        let Some(Told { skimmed, .. }) = told else {
            return Arc::default();
        };
        let bodies = if self.skims.level == Shows::Declarations {
            skimmed.bodies.clone()
        } else {
            Lines::default()
        };
        let aside = match self.lens_names(file) {
            // Lines of a body that the page names are what it's about.
            Some(named) => [Lines::default(), bodies.without(&named)],
            None => [skimmed.tests.clone(), bodies],
        };
        if aside.iter().all(Lines::is_empty) {
            return Arc::default();
        }
        Arc::new(aside)
    }

    /// Folds in `file` what the level says, the line at the top staying.
    fn fit_skim(&mut self, file: usize) {
        let aside = self.aside(file);
        self.refit(|app| app.doc.set_aside(file, &aside));
    }

    /// [`App::fit_skim`] of every file that something is known of.
    pub(super) fn fit_skims(&mut self) {
        let files = self.doc.document.files();
        let at = |(path, told): (&BString, &mut Told)| {
            let is = |file: usize| (files.get(file)).is_some_and(|e| e.change().path == *path);
            if !is(told.file) {
                told.file = (0..files.len()).find(|&file| is(file))?;
            }
            Some(told.file)
        };
        let all: Vec<usize> = self.skims.told.iter_mut().filter_map(at).collect();
        if all.is_empty() {
            return;
        }
        let aside: Vec<_> = all.iter().map(|&file| (file, self.aside(file))).collect();
        self.refit(|app| {
            for (file, aside) in &aside {
                app.doc.set_aside(*file, aside);
            }
        });
    }

    /// Whether what folds in `file` is known, so that its lines go with their
    /// text as it's diffed again.
    pub(super) fn is_skimmed(&self, path: &BString) -> bool {
        self.skims.told.contains_key(path)
    }

    /// The diff of `file`, which was `before`, is `now`: until a worker says
    /// what folds in that, the lines that did go with their text.
    pub(super) fn skim_reloaded(&mut self, file: usize, before: &FileDiff, now: &FileDiff) {
        let entry = &self.doc.document.files()[file];
        let version = entry.version();
        let Some(told) = self.skims.told.get_mut(&entry.change().path) else {
            return;
        };
        if told.version == version {
            return;
        }
        if (&before.old, &before.new) == (&now.old, &now.new) {
            told.version = version;
            return;
        }
        let Skimmed { tests, bodies } = &mut told.skimmed;
        for lines in [tests, bodies] {
            *lines = lines.follow(before, now);
        }
        self.fit_skim(file);
    }

    /// `6 bodies folded`, of the new functions of the lens's page, those
    /// opened in place aside.
    pub(super) fn bodies_folded(&self) -> Option<String> {
        let mut folded = 0;
        for file in self.lens_files()? {
            let path = &self.doc.document.files()[file].change().path;
            let aside = self.aside(file);
            let (Some(bodies), Some(_)) = (aside.get(1), self.skims.told.get(path)) else {
                continue;
            };
            let shows = self.doc.document.chosen(file);
            let own = |line: usize| {
                let lines = shows.and_then(|shows| shows.lines.as_ref());
                lines.is_none_or(|lines| lines.contains(Side::New, line))
            };
            let is_folded = |line| own(line) && !self.doc.document.is_opened(file, Side::New, line);
            let bodies = bodies.ranges(Side::New).iter();
            folded += bodies.filter(|body| is_folded(body.start)).count();
        }
        let bodies = if folded == 1 { "body" } else { "bodies" };
        (folded > 0).then(|| format!("{folded} {bodies} folded"))
    }
}
