//! What the file tree holds while it's the change outline: each file's
//! outline as the workers read it, whether the file is open, the rows it
//! opens to and what they say of uses. With the outline off there's none of
//! this.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dffy_core::bstr::{BStr, BString};
use dffy_core::document::{Side, Source};
use dffy_core::highlight::Language;
use dffy_core::outline::{Id, Mark, Outline, Unlisted};

use super::groups::Grouped;
use super::{Section, Under};
use crate::review::groups;
use crate::theme::Role;
use crate::tui::uses::{Answer, Ask, Links, Moved, Said, Used};
use crate::tui::view::Entry;
use crate::tui::worker::{Changed, Read, UsesJob};

/// Under a file some of whose code doesn't parse (see [`unparsed`]).
const UNPARSED: &str = "some code doesn't parse";

/// How often, while the diff's files are read for their uses, what's known
/// so far is put together and how far that is said.
const WHILE_READING: Duration = Duration::from_millis(250);

/// Fewer files than this are read without saying so.
const FEW: usize = 16;

#[derive(Default)]
pub(super) struct Outlines {
    /// By the file's index in the document.
    files: HashMap<usize, Listed>,
    /// The open ones of `files`, which a frame goes through.
    open: Vec<usize>,
    /// The groups opened: they start folded.
    pub opened: Vec<Section>,
    /// The row selected under the selected file, if it's one of those.
    pub held: Option<Held>,
    links: Arc<Links>,
    /// How many times `links` was given something, and as of when it was
    /// last put together.
    given: u64,
    joined: u64,
    /// Of the diff's files read for their uses, how many still are, and how
    /// many there were as that started; `None` until the diff is listed.
    reading: Option<(usize, usize)>,
    /// What a worker is to say of uses, and when it was last asked.
    asking: Option<UsesJob>,
    asked_at: Option<Instant>,
    /// An agent's groups, once there are any.
    pub groups: Option<Grouped>,
    /// Every file of the diff is read, whatever it is.
    pub whole: bool,
}

/// The next [`UsesJob::id`]: an answer for an outline turned off since is
/// never the next one's.
static NEXT_ASK: AtomicU64 = AtomicU64::new(0);

/// A file of the outline that was read, or opened before it was.
pub(super) struct Listed {
    path: BString,
    /// The version of the entry `read` is of. Once the entry has another,
    /// `read` shows until the new one's comes.
    version: Option<u64>,
    /// `None` until it comes; why there's none when reading it failed.
    read: Option<Result<Arc<Outline>, String>>,
    /// Its changes, as an agent's groups have them; none until it's read.
    entries: Arc<[groups::Entry]>,
    /// What's said of each of its items; empty until that's known.
    said: Vec<Said>,
    /// [`Outlines::given`] as `said` was asked for.
    said_of: Option<u64>,
    /// How many of its items are new, changed and removed, and moved.
    counts: [usize; 3],
    moved: usize,
    open: bool,
    /// The changes under its "more" row show.
    rest: bool,
    /// Its rows, while it's open.
    lines: Vec<Line>,
}

/// A row under an open file.
pub(super) enum Line {
    /// The outline's item at this index, this far under others.
    Item { item: usize, depth: u32 },
    /// The changed lines outside every definition.
    Outside,
    /// What the rest of the changes, so many, are under.
    More(usize),
    /// Why there are no changes to list, or may be more.
    Note(String),
}

impl Line {
    pub(super) fn depth(&self) -> u32 {
        match self {
            Self::Item { depth, .. } => *depth,
            Self::Outside | Self::More(_) | Self::Note(_) => 0,
        }
    }
}

/// A row under a file, to find it again among the file's rows as they
/// change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum Held {
    Item(Id),
    Outside,
    More,
    Note,
}

/// How a row under a file reads.
pub(super) struct Shown<'a> {
    /// The mark, or a fold's arrow.
    pub letter: &'static str,
    pub letter_role: Role,
    pub name: String,
    pub name_role: Role,
    /// The type a member is in, where the rows above don't say it.
    pub container: Option<&'a str>,
    /// What's said after it of its uses.
    pub uses: Option<String>,
}

/// A mark as a row shows it, a letter each, so color alone never tells two
/// apart.
fn letter(mark: Option<Mark>) -> (&'static str, Role) {
    match mark {
        Some(Mark::New) => ("A", Role::Added),
        Some(Mark::Removed) => ("D", Role::Removed),
        Some(Mark::DeclarationChanged) => ("M", Role::Warn),
        Some(Mark::BodyOnly) => ("b", Role::Warn),
        Some(Mark::Changed) => ("m", Role::Warn),
        None => ("·", Role::Dim),
    }
}

/// [`letter`] of an item that moved.
const MOVED: (&str, Role) = ("»", Role::Moved);

/// Whether the new side alone has code that doesn't parse, as while it's
/// being written: definitions there may be missing. Macros the grammar
/// can't read do it to both sides alike.
fn unparsed(outline: &Outline) -> bool {
    outline.parse_errors == [false, true]
}

fn unlisted(why: Unlisted) -> &'static str {
    match why {
        Unlisted::Conflicted => "conflicted, no outline yet",
        Unlisted::NoLanguage => "no outline for this language",
        Unlisted::Binary => "binary, no outline",
        Unlisted::TooLarge => "too large to outline",
        Unlisted::TimedOut => "too slow to parse",
    }
}

/// Whether `entry` is one of the diff's whose code is read for uses: one in
/// a language whose definitions are known, by its name alone.
fn has_uses(entry: &Entry) -> bool {
    matches!(entry.source(), Source::Repo)
        && (crate::grammars().detect(&entry.change().path, b"")).is_some_and(Language::has_tags)
}

/// The rows of the items of `outline` that show first, as `shown` says, or
/// of the rest: each as far under as it has items it's a member of among
/// them.
fn items(outline: &Outline, shown: &[bool], first: bool) -> Vec<Line> {
    let mut depths = vec![0; outline.items.len()];
    let mut lines = Vec::new();
    for (i, item) in outline.items.iter().enumerate() {
        if shown[i] == first {
            let parent = item.parent.filter(|&p| shown[p] == first);
            depths[i] = parent.map_or(0, |p| depths[p] + 1);
            lines.push(Line::Item {
                item: i,
                depth: depths[i],
            });
        }
    }
    lines
}

/// What was `said` of `before`'s items, of those that `outline` still has,
/// changed as they were: until it's known for the outline itself.
fn carry(before: &Outline, said: &[Said], outline: &Outline) -> Vec<Said> {
    let known: HashMap<_, _> = (before.items.iter().zip(said))
        .map(|(item, said)| (&item.id, (item.mark, said)))
        .collect();
    let mut out: Vec<Said> = (outline.items.iter().zip(outline.shown_first()))
        .map(|(item, first)| match known.get(&item.id) {
            Some((mark, said)) if *mark == item.mark => (*said).clone(),
            _ => Said {
                first,
                ..Said::default()
            },
        })
        .collect();
    // The types they're members of show with them.
    for i in 0..out.len() {
        let mut above = outline.items[i].parent.filter(|_| out[i].first);
        while let Some(p) = above {
            out[p].first = true;
            above = outline.items[p].parent;
        }
    }
    out
}

impl Listed {
    fn new(path: BString) -> Self {
        Self {
            path,
            version: None,
            read: None,
            entries: Arc::new([]),
            said: Vec::new(),
            said_of: None,
            counts: [0; 3],
            moved: 0,
            open: false,
            rest: false,
            lines: Vec::new(),
        }
    }

    fn outline(&self) -> Option<&Arc<Outline>> {
        self.read.as_ref()?.as_ref().ok()
    }

    /// Which of its `outline`'s items show before its "more" row.
    fn first(&self, outline: &Outline) -> Vec<bool> {
        if self.said.is_empty() {
            outline.shown_first()
        } else {
            self.said.iter().map(|said| said.first).collect()
        }
    }

    /// Lists its rows again, after what they're of changed.
    fn list(&mut self) {
        self.lines = if self.open { self.rows() } else { Vec::new() };
    }

    fn rows(&self) -> Vec<Line> {
        let note = |why: &str| vec![Line::Note(why.to_owned())];
        let outline = match &self.read {
            None => return note("reading…"),
            Some(Err(why)) => return note(why),
            Some(Ok(outline)) => outline,
        };
        if let Some(why) = outline.unlisted {
            return note(unlisted(why));
        }
        let first = self.first(outline);
        let mut lines = items(outline, &first, true);
        let mut rest = items(outline, &first, false);
        if !outline.outside.is_empty() {
            rest.push(Line::Outside);
        }
        if lines.is_empty() {
            lines = rest;
        } else if !rest.is_empty() {
            // A type listed only for its members isn't a change.
            let changed = |line: &&Line| match line {
                Line::Item { item, .. } => outline.items[*item].mark.is_some(),
                _ => true,
            };
            lines.push(Line::More(rest.iter().filter(changed).count()));
            if self.rest {
                lines.append(&mut rest);
            }
        }
        if unparsed(outline) {
            lines.push(Line::Note(UNPARSED.to_owned()));
        }
        if lines.is_empty() {
            return note("no definition changed");
        }
        lines
    }

    fn held(&self, line: &Line) -> Option<Held> {
        Some(match line {
            Line::Item { item, .. } => Held::Item(self.outline()?.items[*item].id.clone()),
            Line::Outside => Held::Outside,
            Line::More(_) => Held::More,
            Line::Note(_) => Held::Note,
        })
    }

    /// Takes what came of reading `entry`'s outline at its version.
    fn take(&mut self, entry: &Entry, read: Result<Arc<Outline>, String>) {
        self.version = Some(entry.version());
        self.said = match (self.outline(), &read) {
            (Some(before), Ok(outline)) if !self.said.is_empty() => {
                carry(before, &self.said, outline)
            }
            _ => Vec::new(),
        };
        self.said_of = None;
        self.read = Some(read);
        self.count();
        self.list();
    }

    fn count(&mut self) {
        let (mut counts, mut moved) = ([0; 3], 0);
        let items = self.outline().into_iter().flat_map(|o| &o.items);
        for (i, item) in items.enumerate() {
            match item.mark {
                _ if self.said.get(i).is_some_and(|s| s.moved.is_some()) => moved += 1,
                Some(Mark::New) => counts[0] += 1,
                Some(Mark::DeclarationChanged | Mark::BodyOnly | Mark::Changed) => counts[1] += 1,
                Some(Mark::Removed) => counts[2] += 1,
                None => {}
            }
        }
        (self.counts, self.moved) = (counts, moved);
    }
}

impl Outlines {
    /// The rows under `file`, none while it's closed.
    pub(super) fn lines(&self, file: usize) -> &[Line] {
        self.files.get(&file).map_or(&[], |l| &l.lines)
    }

    /// Whether `file`, `entry` now, has an outline to read: it's one of the
    /// diff's, not read at its version.
    pub(super) fn wants(&self, file: usize, entry: &Entry) -> bool {
        matches!(entry.source(), Source::Repo)
            && (self.files.get(&file)).is_none_or(|l| l.version != Some(entry.version()))
    }

    /// Whether `entry` is read wherever it is: for its uses, or when all are,
    /// as with the groups shown, where every change has its place.
    fn reads(&self, entry: &Entry) -> bool {
        has_uses(entry)
            || (matches!(entry.source(), Source::Repo)
                && (self.whole || self.groups.as_ref().is_some_and(Grouped::is_on)))
    }

    /// The files of `files`, the whole diff's, left to read for their uses.
    /// From now on they're what [`Outlines::progress`] is of.
    pub(super) fn unread(&mut self, files: &[Entry]) -> Vec<usize> {
        let unread: Vec<usize> = (files.iter().enumerate())
            .filter(|(i, entry)| self.wants(*i, entry) && self.reads(entry))
            .map(|(i, _)| i)
            .collect();
        self.reading = Some((unread.len(), unread.len()));
        unread
    }

    /// Files are still read for their uses: what's said of those is only of
    /// the files read so far.
    fn reading_uses(&self) -> bool {
        self.reading.is_none_or(|(left, _)| left > 0)
    }

    /// How many files are still to read, unless none are.
    pub(super) fn left(&self) -> Option<usize> {
        self.reading.map(|(left, _)| left).filter(|&left| left > 0)
    }

    /// How many files are still to read, of how many, once the diff is
    /// listed.
    pub(super) fn left_of(&self) -> Option<(usize, usize)> {
        self.reading
    }

    /// What its files say of uses.
    pub(super) fn links(&self) -> &Arc<Links> {
        &self.links
    }

    /// How much of the diff is read for its uses, in percent, while many
    /// files are left.
    pub(super) fn progress(&self) -> Option<usize> {
        let (left, of) = self.reading?;
        (left > 0 && of >= FEW).then(|| (of - left) * 100 / of)
    }

    /// What's read since is worth a frame that shows none of it: a worker
    /// hasn't put it together for a while, or has it all now.
    pub(super) fn due(&self) -> bool {
        !self.reading_uses() || self.asked_at.is_none_or(|at| at.elapsed() >= WHILE_READING)
    }

    /// The open files.
    pub(super) fn open_files(&self) -> &[usize] {
        &self.open
    }

    /// Takes what came of reading the outline of `file`, `entry` at its
    /// version. Returns whether its rows changed.
    pub(super) fn read(&mut self, file: usize, entry: &Entry, read: Result<Read, String>) -> bool {
        let first = self.wants(file, entry) && self.reads(entry);
        if let Some((left, _)) = &mut self.reading
            && first
        {
            *left = left.saturating_sub(1);
        }
        self.given += 1;
        let path = entry.change().path.clone();
        let (read, entries) = match read {
            Ok(Read {
                outline,
                mentions,
                entries,
                ..
            }) => {
                let outline = Arc::new(outline);
                self.links.read(path, Arc::clone(&outline), mentions);
                (Ok(outline), entries)
            }
            Err(why) => {
                self.links.gone(path.clone());
                (Err(why), vec![groups::unread(path)])
            }
        };
        let listed = self.listed(file, entry);
        listed.take(entry, read);
        listed.entries = entries.into();
        listed.open
    }

    /// [`Outlines::given`].
    pub(super) fn given(&self) -> u64 {
        self.given
    }

    /// Whether enough was read since `asked` to put what's known together
    /// again: while files are read, that's only now and then.
    pub(super) fn settled(&self, asked: Option<Instant>) -> bool {
        !self.reading_uses() || asked.is_none_or(|at| at.elapsed() >= WHILE_READING)
    }

    /// The changes of the files read, in the list's order.
    pub(super) fn changed(&self) -> Vec<Changed> {
        let mut files: Vec<Changed> = (self.files.iter())
            .filter(|(_, listed)| !listed.entries.is_empty())
            .map(|(&file, listed)| Changed {
                file,
                entries: Arc::clone(&listed.entries),
                outline: listed.outline().cloned(),
            })
            .collect();
        files.sort_unstable_by_key(|changed| changed.file);
        files
    }

    /// Where each of `files` is now, in the list that may have changed
    /// since.
    pub(super) fn places(&self, files: &[Changed]) -> Vec<Option<usize>> {
        let path = |changed: &Changed| changed.entries.first().map(|entry| entry.path.clone());
        let stays = |changed: &Changed| {
            (self.files.get(&changed.file)).is_some_and(|l| Some(&l.path) == path(changed).as_ref())
        };
        if files.iter().all(stays) {
            return files.iter().map(|changed| Some(changed.file)).collect();
        }
        let now: HashMap<&BString, usize> = (self.files.iter())
            .map(|(file, l)| (&l.path, *file))
            .collect();
        (files.iter())
            .map(|changed| now.get(&path(changed)?).copied())
            .collect()
    }

    /// How item `item` of `file` reads, as it was in `outline`, with what's
    /// said of its uses if that's the file's outline still.
    pub(super) fn item_shown<'a>(
        &self,
        file: usize,
        outline: &'a Arc<Outline>,
        item: usize,
    ) -> Option<Shown<'a>> {
        shown_item(outline, self.item_said(file, outline, item), item, false)
    }

    /// What's said of item `item` of `file`, while `outline` is its outline.
    fn item_said(&self, file: usize, outline: &Arc<Outline>, item: usize) -> Option<&Said> {
        (self.files.get(&file)?.said.get(item))
            .filter(|_| (self.files[&file].outline()).is_some_and(|now| Arc::ptr_eq(now, outline)))
    }

    /// What's known of the uses of item `item` of `file`, whose outline is
    /// `outline`, where there's room for all of it.
    pub(super) fn item_uses(
        &self,
        file: usize,
        outline: &Arc<Outline>,
        item: usize,
    ) -> Option<String> {
        let said = self.item_said(file, outline, item)?;
        let item = outline.items.get(item)?;
        let name = || crate::render::escape(item.id.name.as_bytes());
        let used = said.used.as_ref().map(|used| {
            let words = match used {
                Used::By(names) => format!("used by {names}"),
                Used::Shared(others) => crate::tui::uses::shared(*others),
                Used::Common => format!("{} is in too many places to tell what uses it", name()),
                Used::Still(names) => format!("still named in changed code, in {names}"),
            };
            let reading = if self.reading_uses() {
                " · still reading"
            } else {
                ""
            };
            format!("by name: {words}{reading}")
        });
        let moved = (said.moved.as_ref()).map(|moved| format!("moved {}", place(moved, item.mark)));
        match (moved, used) {
            (Some(moved), Some(used)) => Some(format!("{moved} · {used}")),
            (moved, used) => moved.or(used),
        }
    }

    fn listed(&mut self, file: usize, entry: &Entry) -> &mut Listed {
        (self.files.entry(file)).or_insert_with(|| Listed::new(entry.change().path.clone()))
    }

    /// Has a worker say what's known of the uses of the files open and
    /// those `near` the screen, as far as that's not asked already or may
    /// be out of date, and put together what was read since. While files
    /// are read that's only now and then, and what's said of a file stays
    /// until they all are.
    pub(super) fn ask(&mut self, near: &[usize]) {
        if self.asking.is_some() {
            return;
        }
        let reading = self.reading_uses();
        let due = |file: &usize| match self.files.get(file).map(|l| (l.outline(), l.said_of)) {
            Some((Some(_), Some(of))) => !reading && of != self.given,
            Some((Some(_), None)) => true,
            _ => false,
        };
        let mut asks: Vec<usize> = self.open.iter().copied().filter(due).collect();
        let opened = (asks.iter()).any(|file| self.files[file].said_of.is_none());
        for file in near.iter().filter(|file| due(file)) {
            if !self.files[file].open {
                asks.push(*file);
            }
        }
        if (asks.is_empty() && self.joined == self.given) || !(opened || self.due()) {
            return;
        }
        let given = self.given;
        let asks = (asks.into_iter())
            .filter_map(|file| {
                let listed = self.files.get_mut(&file)?;
                listed.said_of = Some(given);
                Some(Ask {
                    file,
                    path: listed.path.clone(),
                    outline: Arc::clone(listed.outline()?),
                })
            })
            .collect();
        self.joined = given;
        self.asked_at = Some(Instant::now());
        self.asking = Some(UsesJob {
            id: NEXT_ASK.fetch_add(1, Ordering::Relaxed),
            links: Arc::clone(&self.links),
            asks: Arc::new(asks),
        });
    }

    pub(super) fn asking(&self) -> Option<&UsesJob> {
        self.asking.as_ref()
    }

    /// Takes a worker's answer to ask `id`, unless it's of a list since
    /// replaced. Returns the files open whose rows changed.
    pub(super) fn answered(&mut self, id: u64, answers: Vec<Answer>) -> Vec<usize> {
        if self.asking.take_if(|asking| asking.id == id).is_none() {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for answer in answers {
            // A file edited as it's read may be read twice at one version.
            let of = |l: &Listed| (l.outline()).is_some_and(|o| Arc::ptr_eq(o, &answer.outline));
            let Some(listed) =
                (self.files.get_mut(&answer.file)).filter(|l| of(l) && l.said != answer.items)
            else {
                continue;
            };
            listed.said = answer.items;
            listed.count();
            listed.list();
            changed.extend(listed.open.then_some(answer.file));
        }
        changed
    }

    /// The item held under `file` shows, wherever its outline lists it now.
    pub(super) fn show_held(&mut self, file: usize) {
        let Some(Held::Item(id)) = &self.held else {
            return;
        };
        let Some(listed) = self.files.get_mut(&file).filter(|l| l.open) else {
            return;
        };
        let under_more = (listed.outline()).is_some_and(|o| {
            let at = o.items.iter().position(|item| item.id == *id);
            at.is_some_and(|i| !listed.first(o)[i])
        });
        if under_more {
            listed.rest = true;
            listed.list();
        }
    }

    /// Opens `file`, `entry`. False when it's open, or has nothing to open
    /// to.
    pub(super) fn open(&mut self, file: usize, entry: &Entry) -> bool {
        if !matches!(entry.source(), Source::Repo) {
            return false;
        }
        let listed = self.listed(file, entry);
        let nothing = (listed.outline())
            .is_some_and(|o| o.items.is_empty() && o.unlisted.is_none() && !unparsed(o));
        if listed.open || nothing {
            return false;
        }
        listed.open = true;
        // What's known of its uses may be from before more was read.
        listed.said_of = None;
        listed.list();
        self.open.push(file);
        true
    }

    /// Closes `file`. False when it isn't open.
    pub(super) fn close(&mut self, file: usize) -> bool {
        let Some(listed) = self.files.get_mut(&file).filter(|l| l.open) else {
            return false;
        };
        (listed.open, listed.rest) = (false, false);
        listed.list();
        self.open.retain(|f| *f != file);
        true
    }

    /// Opens or closes what's under the "more" row of `file`.
    pub(super) fn toggle_rest(&mut self, file: usize) {
        if let Some(listed) = self.files.get_mut(&file) {
            listed.rest = !listed.rest;
            listed.list();
        }
    }

    /// How many of `file`'s items are new, changed and removed, once it's
    /// read and any is. Those that moved are none of them.
    pub(super) fn counts(&self, file: usize) -> Option<[usize; 3]> {
        let counts = self.files.get(&file)?.counts;
        (counts != [0; 3]).then_some(counts)
    }

    /// How many of `file`'s items moved.
    pub(super) fn moved(&self, file: usize) -> usize {
        self.files.get(&file).map_or(0, |l| l.moved)
    }

    /// `file` is code whose outline was read and couldn't be had, so what
    /// it changes isn't known.
    pub(super) fn unknown(&self, file: usize) -> bool {
        match self.files.get(&file).and_then(|l| l.read.as_ref()) {
            Some(Ok(outline)) => matches!(
                outline.unlisted,
                Some(Unlisted::Conflicted | Unlisted::TooLarge | Unlisted::TimedOut)
            ),
            Some(Err(_)) => true,
            None => false,
        }
    }

    /// The outline of `file` is on its way.
    pub(super) fn reading(&self, file: usize, entry: &Entry) -> bool {
        self.wants(file, entry) && (self.files.get(&file)).is_none_or(|l| l.read.is_none())
    }

    /// Where row `line` under `file` goes.
    pub(super) fn under(&self, file: usize, line: usize) -> Option<Under> {
        let listed = self.files.get(&file)?;
        let place = match listed.lines.get(line)? {
            Line::Item { item, .. } => &listed.outline()?.items[*item].place,
            Line::Outside => listed.outline()?.outside.first()?,
            Line::More(_) => return Some(Under::More),
            Line::Note(_) => return Some(Under::Note),
        };
        let lines = (place.lines.start, place.lines.end);
        Some(Under::Change(place.side, lines))
    }

    /// The name of the item at row `line` under `file`, with where it is,
    /// when the row is an item's.
    pub(super) fn definition(
        &self,
        file: usize,
        line: usize,
    ) -> Option<(String, Side, std::ops::Range<usize>)> {
        let listed = self.files.get(&file)?;
        let Line::Item { item, .. } = listed.lines.get(line)? else {
            return None;
        };
        let item = &listed.outline()?.items[*item];
        Some((
            item.id.name.to_string(),
            item.place.side,
            item.place.lines.clone(),
        ))
    }

    /// Where the change `held` of `file` is.
    pub(super) fn place(&self, file: usize, held: &Held) -> Option<(Side, std::ops::Range<usize>)> {
        let outline = self.files.get(&file)?.outline()?;
        let place = match held {
            Held::Item(id) => &outline.items.iter().find(|item| item.id == *id)?.place,
            Held::Outside => outline.outside.first()?,
            Held::More | Held::Note => return None,
        };
        Some((place.side, place.lines.clone()))
    }

    /// Row `line` under `file`, for [`Outlines::row_of`] to find.
    pub(super) fn hold(&self, file: usize, line: usize) -> Option<Held> {
        let listed = self.files.get(&file)?;
        listed.held(listed.lines.get(line)?)
    }

    /// Which row under `file` is `held`.
    pub(super) fn row_of(&self, file: usize, held: &Held) -> Option<usize> {
        let listed = self.files.get(&file)?;
        (listed.lines.iter()).position(|line| match (line, held) {
            (Line::Item { item, .. }, Held::Item(id)) => {
                (listed.outline()).is_some_and(|o| o.items[*item].id == *id)
            }
            (Line::Outside, Held::Outside)
            | (Line::More(_), Held::More)
            | (Line::Note(_), Held::Note) => true,
            _ => false,
        })
    }

    /// How row `line` under `file` reads.
    pub(super) fn shown(&self, file: usize, line: usize) -> Option<Shown<'_>> {
        let listed = self.files.get(&file)?;
        let at = listed.lines.get(line)?;
        let plain = |letter, name: &str| Shown {
            letter,
            letter_role: Role::Dim,
            name: name.to_owned(),
            name_role: Role::Dim,
            container: None,
            uses: None,
        };
        Some(match at {
            Line::Item { item, depth } => {
                let said = listed.said.get(*item);
                shown_item(listed.outline()?, said, *item, *depth > 0)?
            }
            Line::Outside => plain("·", "other lines"),
            Line::More(n) => plain(if listed.rest { "▼" } else { "▶" }, &format!("{n} more")),
            Line::Note(why) => plain("", &crate::render::escape(why.as_bytes())),
        })
    }

    /// What's known of the uses of the item at row `line` under `file`,
    /// where there's room for all of it.
    pub(super) fn uses(&self, file: usize, line: usize) -> Option<String> {
        let listed = self.files.get(&file)?;
        match listed.lines.get(line)? {
            Line::Item { item, .. } => self.item_uses(file, listed.outline()?, *item),
            _ => None,
        }
    }

    /// Takes its files out, by path, for a list whose files are at other
    /// places (see [`Outlines::put`]).
    pub(super) fn take(&mut self) -> HashMap<BString, Listed> {
        self.open.clear();
        // An answer on its way names the files by their old places: it's
        // asked again.
        for ask in self.asking.take().iter().flat_map(|job| &*job.asks) {
            if let Some(listed) = self.files.get_mut(&ask.file) {
                listed.said_of = None;
            }
        }
        (self.files.drain())
            .map(|(_, l)| (l.path.clone(), l))
            .collect()
    }

    /// Puts back what was taken out of the file that's `entry` now, at
    /// `file`.
    pub(super) fn put(&mut self, file: usize, entry: &Entry, listed: Listed) {
        if matches!(entry.source(), Source::Repo) {
            self.open.extend(listed.open.then_some(file));
            self.files.insert(file, listed);
        } else {
            self.gone(entry.change().path.as_ref());
        }
    }

    /// The file at `path` isn't one of the diff's any more.
    pub(super) fn gone(&mut self, path: &BStr) {
        self.given += 1;
        self.links.gone(path.to_owned());
    }
}

/// How item `item` of `outline` reads, with what's `said` of it; `nested`
/// when what it's under is among the rows above.
fn shown_item<'a>(
    outline: &'a Outline,
    said: Option<&Said>,
    item: usize,
    nested: bool,
) -> Option<Shown<'a>> {
    let items = &outline.items;
    let item = items.get(item)?;
    let moved = said.and_then(|s| s.moved.as_ref());
    let (letter, letter_role) = moved.map_or_else(|| letter(item.mark), |_| MOVED);
    let over = (item.parent.filter(|_| nested)).map(|p| &*items[p].id.name);
    Some(Shown {
        letter,
        letter_role,
        name: crate::render::escape(item.id.name.as_bytes()),
        name_role: Role::Plain,
        container: item.id.container.as_deref().filter(|c| over != Some(*c)),
        uses: said.and_then(|said| brief(said, item.mark)),
    })
}

/// What a row says after its name of the uses it has.
fn brief(said: &Said, mark: Option<Mark>) -> Option<String> {
    if let Some(moved) = &said.moved {
        let file = moved.path.as_deref().and_then(|p| p.rsplit('/').next());
        let near = Moved {
            path: file.map(str::to_owned),
            ..moved.clone()
        };
        return Some(place(&near, mark));
    }
    Some(match said.used.as_ref()? {
        Used::By(names) => format!("← {names}"),
        Used::Shared(others) => format!("← {}", crate::tui::uses::shared(*others)),
        Used::Common => "← too many places".to_owned(),
        Used::Still(_) => "still named in changed code".to_owned(),
    })
}

/// Where an item that's `mark` moved `to a.rs:12`, or `from`.
fn place(moved: &Moved, mark: Option<Mark>) -> String {
    let way = if mark == Some(Mark::Removed) {
        "to"
    } else {
        "from"
    };
    match &moved.path {
        Some(path) => format!("{way} {path}:{}", moved.line),
        None => format!("{way} line {}", moved.line),
    }
}
