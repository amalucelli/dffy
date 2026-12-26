//! What the user read of the change, in the viewer: the one kind of mark
//! that a page, a change, a file in the tree and a place to look at on the
//! overview all set ([`ReadMarks`]). They're kept one at a time on another
//! thread, so that the last mark of something is the one that's left, and
//! read again whenever another viewer keeps some.
//!
//! Whether a file was read is known by its changes, which the outline has
//! while it's on. Without it, they're read for the files with marks alone.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::Options;
use dffy_core::document::Source;
use dffy_core::git::{FileChange, FileDiff, Repo};
use dffy_core::overview::At;

use super::App;
use super::deciding::Errand;
use super::walk::Walking;
use crate::encode;
use crate::review::groups::Entry;
use crate::review::groups::read::{self, ReadMarks, State, What};
use crate::review::groups::sorted::Changed;
use crate::review::groups::walkthrough::Walkthrough;
use crate::tui::tree::{Item, LensOf, Marked};
use crate::tui::worker::Read;

/// What's read, and what's still to keep of it.
#[derive(Default)]
pub(super) struct Marks {
    read: Arc<ReadMarks>,
    /// The change that's of.
    of: Option<Walking>,
    /// The marks to keep, the first of which is being kept.
    keeping: VecDeque<Marking>,
    /// The changes of files that the outline doesn't have, by path, each as
    /// of a version of its entry.
    known: HashMap<BString, (u64, Arc<[Entry]>)>,
    /// The versions asked for, by path.
    asked: HashMap<BString, u64>,
    /// Why what's kept can't be read, once that was said.
    failed: Option<String>,
    /// The files with code that was read and is other code now; `None` until
    /// what changes in every file with marks is known.
    pub(super) reread: Option<Vec<BString>>,
    /// How often a file came to be read, or not to be.
    pub(super) viewed: u64,
    /// How many marks the user made.
    pub(super) made: u64,
}

/// A mark to keep.
#[derive(Debug, Clone)]
pub(crate) struct Marking {
    of: Walking,
    what: Wanted,
    read: bool,
}

#[derive(Debug, Clone)]
enum Wanted {
    These(What),
    /// All that changes in a file, which is still to be read.
    File(Box<ToRead>),
}

/// A file whose changes to read.
#[derive(Debug, Clone)]
pub(crate) struct ToRead {
    version: u64,
    change: FileChange,
    /// What shows of it, if that's at hand: what's marked is that, whatever
    /// the file is by now.
    diff: Option<Arc<FileDiff>>,
    options: Options,
}

/// A file's changes, as of a version of its entry.
pub(crate) struct Known {
    path: BString,
    version: u64,
    entries: Arc<[Entry]>,
}

/// What came of keeping a mark.
pub(crate) struct Done {
    /// All that's marked, where that's kept.
    marks: Option<ReadMarks>,
    /// The file that it's of, when that was read for it.
    file: Option<Known>,
}

impl ToRead {
    /// Its work, for [`Errand::Changes`].
    pub(crate) fn read(&self, repo: &Repo) -> Result<Known, String> {
        let mut diff = match &self.diff {
            Some(diff) => FileDiff::clone(diff),
            None => {
                (repo.file_diff(self.change.clone(), &self.options)).map_err(|e| e.to_string())?
            }
        };
        repo.identify(&mut diff);
        Ok(Known {
            path: self.change.path.clone(),
            version: self.version,
            entries: Read::of(&diff, crate::grammars())?.entries.into(),
        })
    }
}

impl Marks {
    /// [`ReadMarks::had_all`].
    pub(super) fn had_all(&self, walk: &Walkthrough) -> bool {
        self.read.had_all(walk)
    }
}

impl Marking {
    /// Its work, for [`Errand::Mark`]: it waits for the file's lock.
    pub(crate) fn keep(&self, repo: &Repo) -> Result<Done, String> {
        let (what, file) = match &self.what {
            Wanted::These(what) => (what.clone(), None),
            Wanted::File(file) => {
                let file = file.read(repo)?;
                (read::all_of(&file.entries), Some(file))
            }
        };
        let marks = self.of.of(repo).mark(&what, self.read)?;
        Ok(Done { marks, file })
    }
}

impl App {
    /// The change shown may be another, which the marks there are say nothing
    /// of: its own are read.
    pub(super) fn turn_marks(&mut self) {
        let now = self.walking();
        let same = match (&self.marks.of, &now) {
            (Some(was), Some(now)) => was.is(now),
            (None, None) => true,
            _ => false,
        };
        self.marks.of = now;
        if !same {
            self.marks.read = Arc::default();
            self.marks_changed();
        }
    }

    /// The marks still to be kept of the change shown.
    fn keeping_shown(&self) -> impl Iterator<Item = &Marking> {
        let of = (!self.marks.keeping.is_empty()).then(|| self.walking());
        let of = of.flatten();
        let shown = move |marking: &&Marking| of.as_ref().is_some_and(|of| of.is(&marking.of));
        self.marks.keeping.iter().filter(shown)
    }

    /// Takes what's kept of the change that was shown as [`App::diffs`] was
    /// `diff`. Marks still to be kept aren't in that.
    pub(super) fn marks_kept(&mut self, diff: u64, kept: Result<ReadMarks, String>) {
        if diff != self.diffs() || self.keeping_shown().next().is_some() {
            return;
        }
        match kept {
            Ok(kept) => {
                self.marks.failed = None;
                if *self.marks.read != kept {
                    self.marks.read = Arc::new(kept);
                    self.marks_changed();
                }
            }
            Err(why) => {
                if self.marks.failed.as_ref() != Some(&why) && self.message.is_none() {
                    self.message(why.clone());
                }
                self.marks.failed = Some(why);
            }
        }
    }

    /// Marks `what` as read or not, and has that kept.
    pub(super) fn mark(&mut self, what: What, read: bool) {
        Arc::make_mut(&mut self.marks.read).mark(&what, read);
        self.marks.made += 1;
        if let Some(of) = self.walking() {
            let what = Wanted::These(what);
            self.keep_mark(Marking { of, what, read });
        }
        self.marks_changed();
    }

    fn keep_mark(&mut self, marking: Marking) {
        self.marks.keeping.push_back(marking);
        if self.marks.keeping.len() == 1 {
            self.keep_next_mark();
        }
    }

    fn keep_next_mark(&mut self) {
        let next = self.marks.keeping.front().cloned();
        (self.errands).extend(next.map(|marking| Errand::Mark(Box::new(marking))));
    }

    /// A mark was kept, or couldn't be: the next is. One of a change that was
    /// shown before says nothing of this one.
    pub(super) fn marked(&mut self, kept: Result<Done, String>) {
        let was = self.marks.keeping.pop_front();
        let last = self.keeping_shown().next().is_none();
        let now = self.walking();
        let was = was.filter(|was| now.is_some_and(|now| now.is(&was.of)));
        match kept {
            Ok(Done { marks, file }) => {
                if let (Some(file), Some(was)) = (file, &was) {
                    let what = read::all_of(&file.entries);
                    Arc::make_mut(&mut self.marks.read).mark(&what, was.read);
                    self.marks
                        .known
                        .insert(file.path, (file.version, file.entries));
                }
                if let Some(marks) = marks.filter(|_| last && was.is_some()) {
                    self.marks.read = Arc::new(marks);
                }
            }
            Err(why) => self.failed(format!("the mark isn't kept: {why}")),
        }
        self.keep_next_mark();
        self.marks_changed();
    }

    /// The marks that may not be kept yet, for a viewer that ends.
    pub(crate) fn unkept_marks(&mut self) -> Vec<Marking> {
        std::mem::take(&mut self.marks.keeping).into()
    }

    /// Has all that says what's read say it again.
    fn marks_changed(&mut self) {
        let read = Arc::clone(&self.marks.read);
        // All files listed, the diff's own wait with the walkthrough's parts.
        self.changed_tree().set_read(read);
        self.sync_viewed();
        self.sync_looked();
        self.make_walk();
        self.dirty = true;
    }

    /// The changes of `file` as it is now, when they're known.
    fn changes_of(&self, file: usize) -> Option<Arc<[Entry]>> {
        let entry = self.doc.document.files().get(file)?;
        self.tree.changes_of(file, entry).or_else(|| {
            let (version, entries) = self.marks.known.get(&entry.change().path)?;
            (*version == entry.version()).then(|| Arc::clone(entries))
        })
    }

    /// The files that a mark of all of them is still to be kept of, by path,
    /// and which.
    fn marking_files(&self) -> HashMap<&BStr, bool> {
        let marks = self
            .keeping_shown()
            .filter_map(|marking| match &marking.what {
                Wanted::File(file) => Some((file.change.path.as_bstr(), marking.read)),
                Wanted::These(_) => None,
            });
        marks.collect()
    }

    /// Says of each file whether all that changes in it was read, and asks
    /// for the changes of those with marks that aren't known.
    pub(super) fn sync_viewed(&mut self) {
        let kept = self.walking().is_some();
        let files = self.doc.document.files();
        let (mut viewed, mut unknown) = (Vec::new(), Vec::new());
        let mut reread = Vec::new();
        let marking = self.marking_files();
        for (i, entry) in files.iter().enumerate() {
            if !matches!(entry.source(), Source::Repo) {
                continue;
            }
            let path = &entry.change().path;
            let marked = self.marks.read.has(&path.to_str_lossy());
            let read = if let Some(&read) = marking.get(path.as_bstr()) {
                read
            } else if !marked {
                entry.viewed() && !kept
            } else if let Some(changes) = self.changes_of(i) {
                let states = changes.iter().map(|of| self.marks.read.state(of, None));
                if State::all(states) == State::Changed {
                    reread.push(path.clone());
                }
                self.marks.read.all(&changes)
            } else {
                unknown.push(i);
                entry.viewed()
            };
            if entry.viewed() != read {
                viewed.push((i, read));
            }
        }
        for (file, read) in viewed {
            self.view(file, read);
        }
        let reread = unknown.is_empty().then_some(reread);
        if self.marks.reread != reread {
            self.marks.reread = reread;
            self.dirty = true;
        }
        // The outline's own pass reads them.
        let passes = self.tree.left_of().is_none_or(|(left, _)| left > 0);
        if !kept || self.tree.outlined() && passes {
            return;
        }
        let options = self.diff_shown_options();
        let files = self.doc.document.files();
        let mut wanted = Vec::new();
        for (i, entry) in unknown.into_iter().map(|i| (i, &files[i])) {
            let (path, version) = (&entry.change().path, entry.version());
            if self.marks.asked.insert(path.clone(), version) != Some(version) {
                wanted.push(ToRead {
                    version,
                    change: entry.change().clone(),
                    diff: self.line_diff(i),
                    options,
                });
            }
        }
        if !wanted.is_empty() {
            self.errands.push(Errand::Changes(wanted));
        }
    }

    /// Takes the changes of files that were asked for.
    pub(super) fn changes_read(&mut self, files: Vec<Known>) {
        let known = files
            .into_iter()
            .map(|file| (file.path, (file.version, file.entries)));
        self.marks.known.extend(known);
        self.sync_viewed();
    }

    /// The outline read `file`, the last of them or not.
    pub(super) fn marks_outlined(&mut self, file: usize) {
        if self.tree.left_of().is_none_or(|(left, _)| left == 0) {
            self.sync_viewed();
            return self.sync_looked();
        }
        let path = &self.doc.document.files()[file].change().path;
        if self.marks.read.has(&path.to_str_lossy())
            && let Some(changes) = self.changes_of(file)
        {
            let read = self.marks.read.all(&changes);
            self.view(file, read);
        }
    }

    fn view(&mut self, file: usize, read: bool) {
        if self.doc.document.files()[file].viewed() != read {
            self.doc.document.set_viewed(file, read);
            self.marks.viewed += 1;
            self.dirty = true;
        }
    }

    /// `v` on a row of the tree: what it's of is read, or not any more. From
    /// a page it goes on to the next one that isn't, which is returned to
    /// show.
    pub(super) fn mark_row(&mut self) -> Option<Item> {
        match self.tree.marks_here() {
            Some(Ok(marked)) => return self.mark_on_row(marked),
            Some(Err(why)) => {
                self.message(why);
                return None;
            }
            None => {}
        }
        match self.tree.item()? {
            Item::Under { file, .. } => match self.tree.held_change(file) {
                Some(entry) => {
                    let what = vec![(entry, None)];
                    let read = self.is_unread(&what);
                    self.mark(what, read);
                }
                None => self.mark_file(file),
            },
            Item::File(file) => self.mark_file(file),
            _ => {}
        }
        None
    }

    fn mark_on_row(&mut self, marked: Marked) -> Option<Item> {
        let read = marked.state != State::Read;
        self.mark(marked.what, read);
        let of = marked.page.filter(|_| read)?;
        self.go_on_from(&of)
    }

    /// Selects the page that's next to read after `of`, or says that there's
    /// none.
    fn go_on_from(&mut self, of: &LensOf) -> Option<Item> {
        if let Some(next) = self.tree.next_unread(of) {
            self.tree.select_row_of(&next);
            return self.tree.item();
        }
        if self.tree.all_read() {
            let shows = self.shows_overview();
            let shows = shows.map_or_else(String::new, |key| format!("{key} shows what's next · "));
            self.message(format!("{shows}every part is read"));
        }
        None
    }

    fn is_unread(&self, what: &What) -> bool {
        (what.iter())
            .any(|(entry, few)| self.marks.read.state(entry, few.as_deref()) != State::Read)
    }

    /// Marks all that changes in `file` as read, or not any more.
    fn mark_file(&mut self, file: usize) {
        let entry = &self.doc.document.files()[file];
        let (viewed, changed) = (entry.viewed(), matches!(entry.source(), Source::Repo));
        if let Some(changes) = self.changes_of(file) {
            return self.mark(read::all_of(&changes), !viewed);
        }
        let of = self.walking().filter(|_| changed);
        let Some(of) = of else {
            // Of no change that's kept, it's only for as long as this runs.
            return self.view(file, !viewed);
        };
        let wanted = ToRead {
            version: entry.version(),
            change: entry.change().clone(),
            diff: self.line_diff(file),
            options: self.diff_shown_options(),
        };
        self.keep_mark(Marking {
            of,
            what: Wanted::File(Box::new(wanted)),
            read: !viewed,
        });
        self.view(file, !viewed);
    }

    /// What the place to look at `at` is of, among the `changes` of every
    /// file.
    fn place_of(&self, at: &At, changes: &HashMap<&BStr, &Changed>) -> Option<What> {
        match at {
            At::Definition { path, id, .. } => {
                let (file, id) = (changes.get(path.as_bstr())?, encode::item_id(id));
                let is = |entry: &&Entry| entry.name().1 == id;
                let entry = file.entries.iter().find(is)?;
                Some(vec![(entry.clone(), None)])
            }
            At::File(path) => Some(read::all_of(&changes.get(path.as_bstr())?.entries)),
            At::Part(path) => {
                let paths = self.overview.as_ref()?.part_files(path)?;
                let mut what = What::new();
                for path in paths.iter() {
                    what.extend(read::all_of(&changes.get(path.as_bstr())?.entries));
                }
                Some(what)
            }
        }
    }

    /// Tells the overview which of its places to look at were read.
    pub(super) fn sync_looked(&mut self) {
        let places = self.overview.as_ref().map(|overview| overview.places());
        let Some(places) = places.filter(|places| !places.is_empty()) else {
            return;
        };
        let changes = self.tree.changes();
        let by_path = by_path(&changes);
        let read = |at: &At| {
            let what = self.place_of(at, &by_path);
            what.is_some_and(|what| !what.is_empty() && !self.is_unread(&what))
        };
        let looked = places.into_iter().filter(read).collect();
        if let Some(overview) = &mut self.overview {
            overview.page().set_looked(looked);
        }
    }

    /// `v` on the overview: the part of the walkthrough selected is read, or
    /// the place to look at, or not any more.
    pub(super) fn mark_place(&mut self) {
        let Some(overview) = &mut self.overview else {
            return;
        };
        let page = overview.page();
        if page.decides() {
            return match page.part_selected() {
                Some(part) => self.mark_part(&part),
                None => self.message("only a part of a walkthrough can be marked read here"),
            };
        }
        let Some(at) = page.place().map(|spot| spot.at.clone()) else {
            self.message("only a place to look at can be marked");
            return;
        };
        let left = page.place_left();
        let changes = self.tree.changes();
        let what = self.place_of(&at, &by_path(&changes));
        let Some(what) = what.filter(|what| !what.is_empty()) else {
            self.message("not all of its code could be read, so it can't be marked");
            return;
        };
        let read = self.is_unread(&what);
        self.mark(what, read);
        if let (true, Some(left), Some(overview)) = (read, left, &mut self.overview) {
            overview.page().select_left(left);
        }
    }

    /// Marks `part` from the overview, and goes on to the next that isn't
    /// read.
    fn mark_part(&mut self, part: &LensOf) {
        let marked = match self.tree.marks_of(part) {
            Some(Ok(marked)) => marked,
            Some(Err(why)) => return self.message(why),
            None => return self.message(format!("{} to mark it read", self.walk_reading())),
        };
        let read = marked.state != State::Read;
        self.mark(marked.what, read);
        if !read {
            return;
        }
        let next = self.tree.next_unread(part);
        let all = self.tree.all_read();
        if let Some(overview) = &mut self.overview {
            match next {
                Some(next) => overview.page().select_part(&next),
                None if all => drop(overview.page().select_change()),
                None => {}
            }
        }
    }
}

fn by_path(changes: &[Changed]) -> HashMap<&BStr, &Changed> {
    changes.iter().map(|of| (of.path(), of)).collect()
}
