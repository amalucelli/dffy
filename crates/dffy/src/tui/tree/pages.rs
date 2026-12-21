//! The change outline with the pages of a walkthrough in place of its
//! files: a row saying whose it is, the pages, each with what it names under
//! it, and the changes on none of them, by file. A worker finds where the
//! changes are ([`SortJob`]), again whenever a file is read again or the
//! walkthrough is another, so a frame only draws the rows on screen.
//!
//! The files' tree stays as it is meanwhile: the filter's matches are its.

mod placing;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::document::{Lines, Side};
use dffy_core::outline::{Group as Kind, Outline, Place};

pub(in crate::tui) use self::placing::Placing;
use self::placing::Says;
use super::outline::{Held, Shown};
use super::{Item, Look, Tree, Under, cut_right, draw_shown, fit_left, letter, scrolled};
use crate::columns::Columns as _;
use crate::render::escape;
use crate::review::groups::read::{Cover, ReadMarks, State, What as ToMark};
use crate::review::groups::sorted::{Beside, OnPage, Part, Unsaid};
use crate::review::groups::walkthrough::{NamesIn, Page, Walkthrough};
use crate::review::groups::{Entry as Change, What};
use crate::review::model::text::{age, now, unmarked};
use crate::review::session::plural;
use crate::term::Grid;
use crate::theme::{Role, Theme};
use crate::tui::view::Entry;
use crate::tui::worker::{FoundIn, SortJob};

/// The next [`SortJob::id`]: an answer for an outline turned off since is
/// never the next one's.
static NEXT_SORT: AtomicU64 = AtomicU64::new(0);

/// A walkthrough, and the files that it's of when that's a piece's.
type ByOf = (Arc<Walkthrough>, Option<Arc<HashSet<BString>>>);

/// The walkthrough whose pages the outline's changes are on.
pub(super) struct Paged {
    by: Arc<Walkthrough>,
    names: Arc<NamesIn>,
    /// It's of these files alone, of a piece of the change.
    only: Option<Arc<HashSet<BString>>>,
    /// It shows in place of the files, once the changes are on it.
    on: bool,
    placed: Option<Placed>,
    /// The pages unfolded, by title: they start folded.
    open: Vec<String>,
    /// `Not covered` is unfolded, and these of its kinds of files.
    rest_open: bool,
    kinds_open: Vec<Kind>,
    rows: Vec<Row>,
    selected: usize,
    /// What the selected row is of, to find it again as rows change.
    held: Option<Spot>,
    /// The first row shown.
    scroll: usize,
    /// It took the place of another, whose rows still show.
    others: bool,
    /// The file last looked for among the rows in vain.
    missed: Option<usize>,
    /// What a worker is to find, when it was last asked to and as of which
    /// [`super::Outlines::given`].
    asking: Option<SortJob>,
    asked_at: Option<Instant>,
    asked: Option<u64>,
    /// What a worker found of the pages in the files read so far.
    found: Arc<FoundIn>,
    states: States,
    /// How many things there are to decide in which of them.
    to_decide: Vec<(LensOf, ToSettle)>,
}

/// The changes as a worker put them.
struct Placed {
    on: Placing,
    /// Where each of its files is in the list now, `None` once it isn't.
    now: Vec<Option<usize>>,
    /// Some file isn't in the list any more.
    gone: bool,
    /// The files of each page's changes, ascending, as they are now.
    page_files: Vec<Vec<usize>>,
    /// Every file of the diff was read for it.
    whole: bool,
    /// The [`SortJob::id`] it's the answer of.
    id: u64,
    /// What's said of the changes on none, as a page says what it's of.
    rest_says: (Arc<Walkthrough>, Arc<Page>),
}

/// Which of the changes a lens shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum LensOf {
    /// Those of the page with this title.
    Page(String),
    /// Those on none.
    Rest,
}

impl LensOf {
    /// What its row says, escaped.
    pub(in crate::tui) fn title(&self) -> String {
        match self {
            Self::Page(title) => unmarked(title),
            Self::Rest => REST.to_owned(),
        }
    }
}

/// What the changes on no page are under.
const REST: &str = "Not covered";

/// In place of the number of a page that was read.
pub(in crate::tui) const READ_SIGN: &str = "✓";

/// How much there's left to settle of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) struct ToSettle {
    /// What's to decide.
    pub decide: usize,
    /// What a reviewer found wrong.
    pub problems: usize,
}

impl ToSettle {
    /// `1 to decide, 2 problems` in full, or `3 issues` where that has no
    /// room; `None` with nothing.
    pub(in crate::tui) fn words(self, in_full: bool) -> Option<String> {
        let all = self.decide + self.problems;
        if all == 0 {
            return None;
        }
        if !in_full {
            return Some(plural(all, "issue"));
        }
        let decide = (self.decide > 0).then(|| format!("{} to decide", self.decide));
        let problems = (self.problems > 0).then(|| plural(self.problems, "problem"));
        let all: Vec<String> = decide.into_iter().chain(problems).collect();
        Some(all.join(", "))
    }
}

/// What the files of a kind that no page names are under.
fn kind_title(kind: Kind) -> &'static str {
    match kind {
        Kind::Code => "Code",
        Kind::Tests => "Tests",
        Kind::Docs => "Docs",
        Kind::Other => "Other files",
    }
}

/// A change that a lens shows: one of its file's, or some of its lines.
#[derive(Clone)]
pub(in crate::tui) struct Seen {
    pub file: usize,
    /// All of the file's, as last read, or the file as the one change, and
    /// which it is.
    pub entries: Arc<[Change]>,
    pub at: usize,
    /// What they're of, unless it couldn't be read.
    pub outline: Option<Arc<Outline>>,
    /// `None` for all of its lines.
    pub lines: Option<Arc<Lines>>,
}

impl Seen {
    pub(in crate::tui) fn change(&self) -> &Change {
        &self.entries[self.at]
    }

    /// Whether `other` is of the same change, whatever it's like now.
    pub(in crate::tui) fn is(&self, other: &Self) -> bool {
        self.change().is(other.change()) && self.lines.is_some() == other.lines.is_some()
    }
}

/// What a mark on a row is of.
pub(in crate::tui) struct Marked {
    pub what: ToMark,
    pub state: State,
    /// The row is a page's, or that of what's on none.
    pub page: Option<LensOf>,
}

/// How a walkthrough's pages are in the diff shown, in their order.
pub(in crate::tui) struct Pages {
    pub each: Vec<(Arc<Page>, Has)>,
    /// The files with what no page names, by path, escaped, each with how many
    /// lines, what kinds they are, in words, and what's read of it.
    pub left: Arc<[(String, usize)]>,
    pub left_kinds: String,
    pub left_read: HasRead,
    pub unsaid: Option<Unsaid>,
    pub progress: Option<Progress>,
    /// Every file of the diff was read for it.
    pub whole: bool,
}

/// How far a walkthrough is read, once something of it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct Progress {
    /// How many of its parts are left, of how many.
    pub left: usize,
    pub of: usize,
    /// So is something that none of them covers.
    pub rest: bool,
}

impl Progress {
    pub(in crate::tui) fn is_all(self) -> bool {
        self.left == 0 && !self.rest
    }

    /// `3 left`, the parts alone.
    pub(in crate::tui) fn says(self) -> String {
        match self {
            Self { left: 0, of, rest } => {
                let all = if of == 1 || !rest {
                    "all read".to_owned()
                } else {
                    format!("all {of} read")
                };
                let rest = if rest { " · not covered left" } else { "" };
                format!("{all}{rest}")
            }
            Self { left, .. } => format!("{left} left"),
        }
    }
}

/// What a diff has of a page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::tui) struct Has {
    /// Its changes, and the files they're in.
    pub changes: usize,
    pub files: usize,
    /// How many of its names are in the diff, of those that can be.
    pub names: usize,
    /// How many of its changes are other code since it was written.
    pub changed: usize,
    pub read: HasRead,
}

/// What was read of the changes as they're placed.
#[derive(Default)]
struct States {
    /// Of each page's changes.
    pages: Vec<Weighed>,
    /// Of those on none, and of each of [`Placing::kinds`].
    rest: Weighed,
    kinds: Vec<State>,
}

/// What was read of some changes, each of them and together.
struct Weighed {
    each: Vec<State>,
    all: State,
    /// How many are other code since, and how many were read.
    changed: usize,
    read: usize,
    /// Something of them was read.
    begun: bool,
}

impl Default for Weighed {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Weighed {
    fn new(each: Vec<State>) -> Self {
        let count = |is: State| each.iter().filter(|state| **state == is).count();
        Self {
            all: all_of(&each),
            changed: count(State::Changed),
            read: count(State::Read),
            begun: count(State::Unread) < each.len(),
            each,
        }
    }

    /// How many of the changes of a row are left to read, or what changed of
    /// them; with none read, how many there are, unless they're listed under
    /// it, `open`.
    fn count(&self, open: bool) -> String {
        if self.changed > 0 {
            format!(" · {} changed", self.changed)
        } else if self.read > 0 && self.read < self.each.len() {
            format!(" · {} left", self.each.len() - self.read)
        } else if open {
            String::new()
        } else {
            format!(" ({})", self.each.len())
        }
    }
}

/// What was read of some changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) struct HasRead {
    /// All of them.
    pub all: bool,
    /// How many are other code since.
    pub changed: usize,
}

impl HasRead {
    fn new(of: &Weighed) -> Self {
        Self {
            all: !of.each.is_empty() && of.all == State::Read,
            changed: of.changed,
        }
    }

    /// `1 changed since you read it`.
    pub(in crate::tui) fn says(self) -> Option<String> {
        (self.changed > 0).then(|| format!("{} changed since you read it", self.changed))
    }
}

impl Has {
    fn new((on, says): (&OnPage, &Says), read: &Weighed) -> Self {
        Self {
            changes: on.parts.len(),
            files: says.files.len(),
            names: on.names,
            changed: says.changed,
            read: HasRead::new(read),
        }
    }

    /// `2 of 8 in this diff`, when not all that `page` names is.
    pub(in crate::tui) fn some_of(&self, page: &Page) -> Option<String> {
        let all = page.named();
        (self.names < all).then(|| format!("{} of {all} in this diff", self.names))
    }
}

/// The panel's column of the sign that folds a page's row.
const FOLD_SIGN: usize = 2;

/// A row: pages by their index in [`Sorted::pages`], what's on them by its
/// own there, and changes on none by theirs in [`Sorted::rest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Whose words they are.
    Author,
    Page(usize),
    Change {
        page: usize,
        at: usize,
    },
    /// Code to read beside them.
    Beside {
        page: usize,
        at: usize,
    },
    /// The heading of the changes on no page.
    Rest,
    /// The heading of those in tests, docs or other files, the first of
    /// which is at this index.
    Kind(usize, Kind),
    /// The file of the change on no page at this index, the file's first,
    /// and that change itself when it's the whole file's.
    File(usize),
    Loose(usize),
}

impl Row {
    /// The page it is, or is on.
    fn page(self) -> Option<usize> {
        match self {
            Self::Page(page) | Self::Change { page, .. } | Self::Beside { page, .. } => Some(page),
            Self::Author | Self::Rest | Self::Kind(..) | Self::File(_) | Self::Loose(_) => None,
        }
    }
}

/// What a row is of, to find it again as rows come and go.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    Author,
    /// A page by its title.
    Page(String),
    /// A change, on which page and how many of it are above it there, as a
    /// page may hold it twice.
    Change(Change, Option<String>, usize),
    /// What the page with this title names there.
    Beside(String, usize),
    Rest,
    Kind(Kind),
    /// The file of changes on no page, by one of them.
    File(Change),
}

/// The pages' selection at a moment, with how far they're scrolled.
pub(in crate::tui) struct PagesHeld {
    selected: usize,
    held: Option<Spot>,
    scroll: usize,
}

impl Placed {
    fn new(id: u64, (on, whole): (Placing, bool), now: Vec<Option<usize>>) -> Self {
        let kinds = &on.left_kinds;
        let unsaid = on.sorted.unsaid().map(Unsaid::words);
        let left = match unsaid {
            _ if !whole => "dffy is still reading what they leave out".to_owned(),
            Some(unsaid) if kinds.is_empty() => unsaid,
            Some(unsaid) => format!("{kinds}, and {unsaid}"),
            None => kinds.clone(),
        };
        let rest_says = Page::of_dffy(REST, &format!("What none of the parts is about: {left}."));
        let mut placed = Self {
            on,
            now: Vec::new(),
            gone: false,
            page_files: Vec::new(),
            whole,
            id,
            rest_says,
        };
        placed.locate(now);
        placed
    }

    /// The files are at `now` in the list.
    fn locate(&mut self, now: Vec<Option<usize>>) {
        self.gone = now.contains(&None);
        self.now = now;
        self.page_files = (self.on.pages.iter())
            .map(|says| {
                let mut files: Vec<usize> =
                    says.files.iter().filter_map(|&k| self.now[k]).collect();
                files.sort_unstable();
                files
            })
            .collect();
    }

    fn pages(&self) -> &[OnPage] {
        self.on.sorted.pages()
    }

    /// What's on no page.
    fn rest(&self) -> &[Part] {
        self.on.sorted.rest()
    }

    /// The changes on no page from `at` on that are of the same file.
    fn rest_of_file(&self, at: usize) -> Range<usize> {
        let file = self.rest()[at].file;
        let parts = self.rest()[at..].iter();
        at..at + parts.take_while(|part| part.file == file).count()
    }

    fn file(&self, part: &Part) -> Option<usize> {
        self.now[part.file]
    }

    fn outline(&self, part: &Part) -> Option<&Arc<Outline>> {
        self.on.outline(part)
    }

    fn title(&self, page: usize) -> &str {
        &self.pages()[page].page.title
    }

    /// The lines of `part`, unless it's a whole file's.
    fn lines(&self, part: &Part) -> Option<(Side, (usize, usize))> {
        if let Some(lines) = &part.lines {
            let first = |side| Some((side, lines.first(side)?));
            let (side, line) = first(Side::New).or_else(|| first(Side::Old))?;
            return Some((side, (line, line + 1)));
        }
        let outline = self.outline(part)?;
        let place = match part.change().what {
            What::Item(item) => &outline.items.get(item)?.place,
            What::Outside => outline.outside.first()?,
            What::File => return None,
        };
        Some((place.side, (place.lines.start, place.lines.end)))
    }

    /// The pages, and what's on none, with a change that lines `lines` of
    /// `side` of the file at `path` are in: of a method in a type, that's the
    /// method's. Lines that the outline has none for, as those removed from
    /// what's still there, are of the page with all of the file's changes,
    /// if one has.
    fn with_lines(&self, (path, side, lines): (&BStr, Side, &Range<usize>)) -> Vec<LensOf> {
        let Some(file) = self.on.files.iter().position(|of| of.path() == path) else {
            return Vec::new();
        };
        let changed = &self.on.files[file];
        let outline = changed.outline.as_deref();
        let places = |what: What| match (what, outline) {
            (What::Item(item), Some(outline)) => {
                let item = outline.items.get(item);
                item.map_or(&[][..], |item| std::slice::from_ref(&item.place))
            }
            (What::Outside, Some(outline)) => &outline.outside[..],
            _ => &[],
        };
        let in_range = |place: &Place| {
            let (from, to) = (
                place.lines.start.max(lines.start),
                place.lines.end.min(lines.end),
            );
            (place.side == side && from < to).then_some(from..to)
        };
        // Those of `lines` that a change has, without what's in it.
        let own = |what: What| {
            let here = |what: What| on_side(side, places(what).iter().filter_map(in_range));
            let all = here(what);
            if all.is_empty() {
                return all;
            }
            let inner = changed.entries.iter().map(|entry| entry.what);
            let inner = inner.filter(|&of| match (places(of), places(what)) {
                ([of], [what]) => {
                    let (of, what) = (&of.lines, &what.lines);
                    of != what && what.start <= of.start && of.end <= what.end
                }
                _ => false,
            });
            let inner = inner.fold(Lines::default(), |all, of| all.and(&here(of)));
            all.without(&inner)
        };
        let has = |part: &Part| {
            part.file == file
                && match part.change().what {
                    What::File => true,
                    what => {
                        let own = own(what);
                        let named = |lines: &Lines| own.without(lines) != own;
                        !own.is_empty() && part.lines.as_deref().is_none_or(named)
                    }
                }
        };
        let of = |is: &dyn Fn(&Part) -> bool| -> Vec<LensOf> {
            let pages = self.pages().iter();
            let pages = pages.filter(|on| on.parts.iter().any(is));
            let rest = self.rest().iter().any(is);
            (pages.map(|on| LensOf::Page(on.page.title.clone())))
                .chain(rest.then_some(LensOf::Rest))
                .collect()
        };
        let found = of(&has);
        if !found.is_empty() {
            return found;
        }
        let all = of(&|part| part.file == file);
        if all.len() == 1 { all } else { Vec::new() }
    }

    fn item(&self, part: &Part) -> Option<Item> {
        let file = self.file(part)?;
        Some(match self.lines(part) {
            Some((side, lines)) => Item::Under {
                file,
                at: Under::Change(side, lines),
            },
            None => Item::File(file),
        })
    }

    /// What the row of those on no page says after its name in place of how
    /// many they are: that's known once every file is read.
    fn rest_note(&self) -> Option<String> {
        if !self.whole {
            return Some(" · still reading".to_owned());
        }
        let unsaid = self.on.sorted.unsaid().filter(|unsaid| unsaid.alone)?;
        Some(format!(" · only {}", unsaid.what))
    }

    /// Whether something on none of the pages is left to read.
    fn has_rest(&self) -> bool {
        let alone = (self.on.sorted.unsaid()).is_some_and(|unsaid| unsaid.alone);
        !(self.rest().is_empty() || alone)
    }

    /// The changes of `of`, of the files listed now; `None` when there's no
    /// such page.
    fn of_lens(&self, of: &LensOf) -> Option<Vec<&Part>> {
        let parts = match of {
            LensOf::Page(title) => {
                let mut pages = self.pages().iter();
                &pages.find(|on| on.page.title == *title)?.parts[..]
            }
            LensOf::Rest => self.rest(),
        };
        let listed = |part: &&Part| self.file(part).is_some();
        Some(parts.iter().filter(listed).collect())
    }
}

impl Paged {
    fn new(by: Arc<Walkthrough>, only: Option<Arc<HashSet<BString>>>, on: bool) -> Self {
        Self {
            names: Arc::new(NamesIn::new(&by)),
            by,
            only,
            on,
            placed: None,
            open: Vec::new(),
            rest_open: false,
            kinds_open: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            held: None,
            scroll: 0,
            others: false,
            missed: None,
            asking: None,
            asked_at: None,
            asked: None,
            found: Arc::default(),
            states: States::default(),
            to_decide: Vec::new(),
        }
    }

    /// Finds which of the changes were `read`.
    fn weigh(&mut self, read: &ReadMarks) {
        let Some(placed) = &self.placed else {
            return;
        };
        let states = |parts: &[Part]| {
            // One file's changes mostly come after each other.
            let mut marked = None;
            let each = parts.iter().map(|part| {
                let file = &placed.on.files[part.file];
                let marks = match marked {
                    Some((of, marks)) if of == part.file => marks,
                    _ => read.has(&file.path().to_str_lossy()),
                };
                marked = Some((part.file, marks));
                if marks || part.covers.is_empty() {
                    read.of(&file.entries, &part.covers)
                } else {
                    State::Unread
                }
            });
            Weighed::new(each.collect())
        };
        let pages = placed.pages().iter();
        let rest = states(placed.rest());
        let kinds = placed.on.kinds.iter();
        self.states = States {
            pages: pages.map(|on| states(&on.parts)).collect(),
            kinds: kinds
                .map(|of| all_of(&rest.each[of.parts.clone()]))
                .collect(),
            rest,
        };
    }

    /// Which changes of the page at `page` were read, or of those on none.
    fn states_of(&self, page: Option<usize>) -> &Weighed {
        match page {
            Some(page) => &self.states.pages[page],
            None => &self.states.rest,
        }
    }

    /// Whether what's on row `row` was read.
    fn state_at(&self, row: Row) -> State {
        let Some(placed) = &self.placed else {
            return State::Unread;
        };
        match row {
            Row::Author | Row::Beside { .. } => State::Unread,
            Row::Page(page) => self.states.pages[page].all,
            Row::Change { page, at } => self.states.pages[page].each[at],
            Row::Rest => self.states.rest.all,
            Row::Kind(_, kind) => {
                let mut kinds = placed.on.kinds.iter().zip(&self.states.kinds);
                let of = kinds.find(|(of, _)| of.kind == kind);
                of.map_or(State::Unread, |(_, state)| *state)
            }
            Row::File(at) => all_of(&self.states.rest.each[placed.rest_of_file(at)]),
            Row::Loose(at) => self.states.rest.each[at],
        }
    }

    /// `None` until every file is read, and while nothing was marked.
    fn progress(&self) -> Option<Progress> {
        let placed = self.placed.as_ref().filter(|placed| placed.whole)?;
        let rest = placed.has_rest().then_some(&self.states.rest);
        let pages = &self.states.pages;
        let begun = pages.iter().chain(rest).any(|of| of.begun);
        let unread = |of: &Weighed| of.all != State::Read;
        begun.then(|| Progress {
            left: pages.iter().filter(|of| unread(of)).count(),
            of: pages.len(),
            rest: rest.is_some_and(unread),
        })
    }

    /// What the parts of `of` are of, to mark them all.
    fn what<'a>(&'a self, of: impl IntoIterator<Item = &'a Part>) -> ToMark {
        let Some(placed) = &self.placed else {
            return ToMark::new();
        };
        let covers = of.into_iter().flat_map(|part| {
            let entries = &placed.on.files[part.file].entries;
            let cover = |cover: &Cover| (entries[cover.at].clone(), cover.few.clone());
            part.covers.iter().map(cover)
        });
        covers.collect()
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// The change row `row` is of, or the first of those under it.
    fn first_part(&self, row: Row) -> Option<&Part> {
        let placed = self.placed.as_ref()?;
        match row {
            Row::Author | Row::Beside { .. } => None,
            Row::Rest => {
                let mut parts = placed.rest().iter();
                parts.find(|part| placed.file(part).is_some())
            }
            Row::Page(page) => {
                let mut parts = placed.pages()[page].parts.iter();
                parts.find(|part| placed.file(part).is_some())
            }
            Row::Change { page, at } => Some(&placed.pages()[page].parts[at]),
            Row::Kind(at, _) | Row::File(at) | Row::Loose(at) => Some(&placed.rest()[at]),
        }
    }

    fn beside(&self, row: Row) -> Option<&Beside> {
        let Row::Beside { page, at } = row else {
            return None;
        };
        self.placed.as_ref()?.pages()[page].beside.get(at)
    }

    /// The file of the changes at row `row`, when they're all of one.
    fn file_at(&self, row: Row) -> Option<usize> {
        match row {
            Row::Page(_) | Row::Rest | Row::Kind(..) => None,
            row => self.placed.as_ref()?.file(self.first_part(row)?),
        }
    }

    fn spot(&self, row: usize) -> Option<Spot> {
        let placed = self.placed.as_ref()?;
        let row = *self.rows.get(row)?;
        let change = self.first_part(row).map(Part::change);
        Some(match row {
            Row::Author => Spot::Author,
            Row::Rest => Spot::Rest,
            Row::Kind(_, kind) => Spot::Kind(kind),
            Row::Page(page) => Spot::Page(placed.title(page).to_owned()),
            Row::File(_) if change.is_some_and(|c| c.what != What::File) => {
                Spot::File(change?.clone())
            }
            Row::Change { page, at } => {
                let above = placed.on.pages[page].alike[at].above;
                let title = placed.title(page).to_owned();
                Spot::Change(change?.clone(), Some(title), above)
            }
            Row::Beside { page, .. } => {
                Spot::Beside(placed.title(page).to_owned(), self.beside(row)?.name)
            }
            Row::File(_) | Row::Loose(_) => Spot::Change(change?.clone(), None, 0),
        })
    }

    /// Which row is of `spot`: of a change, the one on its page, or else
    /// wherever it went.
    fn row_of(&self, spot: &Spot) -> Option<usize> {
        let placed = self.placed.as_ref()?;
        let of = |row: Row| self.first_part(row).map(Part::change);
        let same = self.rows.iter().position(|&row| match (row, spot) {
            (Row::Change { page, at }, Spot::Change(held, Some(title), above)) => {
                placed.on.pages[page].alike[at].above == *above
                    && placed.title(page) == title
                    && of(row) == Some(held)
            }
            (Row::Beside { page, .. }, Spot::Beside(title, name)) => {
                placed.title(page) == title && self.beside(row).is_some_and(|of| of.name == *name)
            }
            _ => false,
        });
        if same.is_some() {
            return same;
        }
        self.rows.iter().position(|&row| match (row, spot) {
            (Row::Author, Spot::Author) | (Row::Rest, Spot::Rest) => true,
            (Row::Kind(_, kind), Spot::Kind(held)) => kind == *held,
            (Row::Page(page), Spot::Page(held)) => placed.title(page) == held,
            (Row::Change { .. } | Row::Loose(_), Spot::Change(held, ..)) => {
                of(row).is_some_and(|change| change.is(held))
            }
            (Row::File(_), Spot::Change(held, ..)) => {
                of(row).is_some_and(|c| c.what == What::File && c.is(held))
            }
            (Row::File(_), Spot::File(held)) => of(row).is_some_and(|c| c.path == held.path),
            _ => false,
        })
    }

    /// Unfolds what `held`, which was on the page `was`, is under. False
    /// when it's under nothing.
    fn unfold(&mut self, held: &Change, was: Option<&String>) -> bool {
        let Some(placed) = &self.placed else {
            return false;
        };
        let holds = |parts: &[Part]| parts.iter().any(|part| part.change().is(held));
        let mut pages: Vec<&OnPage> = placed.pages().iter().collect();
        pages.sort_by_key(|on| Some(&on.page.title) != was);
        if let Some(on) = pages.into_iter().find(|on| holds(&on.parts)) {
            self.open.push(on.page.title.clone());
            return true;
        }
        let mut rest = placed.rest().iter();
        let Some(at) = rest.position(|part| part.change().is(held)) else {
            return false;
        };
        let kind = placed.on.kind_at(at);
        self.rest_open = true;
        self.kinds_open.push(kind);
        true
    }

    /// The row that rows coming and going don't move on a screen of `height`
    /// rows: the selected one, or the first shown while that isn't.
    fn anchor(&self, height: usize) -> Option<(usize, Spot)> {
        let shown = (self.scroll..self.scroll + height).contains(&self.selected);
        let row = if shown { self.selected } else { self.scroll };
        Some((row, self.spot(row)?))
    }

    /// Lists the rows again, those of the files `keeps` takes; `filtered`
    /// when it's the filter's, which shows what it keeps folded or not. The
    /// selection stays on what it was on, and `anchor` where it was.
    fn list(
        &mut self,
        (keeps, filtered): (&dyn Fn(usize) -> bool, bool),
        (anchor, height): (Option<(usize, Spot)>, usize),
    ) {
        self.missed = None;
        self.rows = self.flatten(keeps, filtered);
        let last = self.rows.len() - 1;
        if self.held.is_none() {
            self.selected = 1.min(last);
        } else if let Some(held) = self.held.take() {
            let mut row = self.row_of(&held);
            if row.is_none()
                && !filtered
                && let Spot::Change(change, was, _) = &held
                && self.unfold(change, was.as_ref())
            {
                self.rows = self.flatten(keeps, filtered);
                row = self.row_of(&held);
            }
            let first = || {
                let mut rows = self.rows.iter();
                rows.position(|&row| self.file_at(row).is_some())
            };
            let instead = if filtered { first() } else { None };
            let same = self.selected.clamp(1.min(last), last);
            self.selected = row.or(instead).unwrap_or(same);
            // The first row isn't held for being the only one left.
            self.held = match self.spot(self.selected) {
                Some(Spot::Author) => Some(held),
                spot => spot,
            };
        }
        if let Some((was, spot)) = anchor
            && let Some(row) = self.row_of(&spot)
        {
            let by = row.cast_signed() - was.cast_signed();
            self.scroll = self.scroll.saturating_add_signed(by);
        }
        self.clamp_scroll(height);
    }

    fn flatten(&self, keeps: &dyn Fn(usize) -> bool, filtered: bool) -> Vec<Row> {
        let mut rows = vec![Row::Author];
        let Some(placed) = &self.placed else {
            return rows;
        };
        let kept = |part: &Part| placed.file(part).is_some_and(keeps);
        for (page, on) in placed.pages().iter().enumerate() {
            let parts = on.parts.iter().enumerate();
            let mut parts = parts.filter(|(_, part)| kept(part)).peekable();
            if parts.peek().is_none() {
                continue;
            }
            rows.push(Row::Page(page));
            if !filtered && !self.open.contains(&on.page.title) {
                continue;
            }
            let parts = parts.map(|(at, part)| (part.name, Row::Change { page, at }));
            let mut under: Vec<(usize, Row)> = parts.collect();
            if !filtered {
                let beside = on.beside.iter().enumerate();
                under.extend(beside.map(|(at, of)| (of.name, Row::Beside { page, at })));
                under.sort_by_key(|(name, _)| *name);
            }
            rows.extend(under.into_iter().map(|(_, row)| row));
        }
        if placed.rest().iter().any(kept) {
            rows.push(Row::Rest);
        }
        if !(filtered || self.rest_open) {
            return rows;
        }
        for of in &placed.on.kinds {
            let parts = of.parts.clone().zip(&placed.rest()[of.parts.clone()]);
            let mut parts = parts.filter(|(_, part)| kept(part)).peekable();
            if of.kind != Kind::Code {
                rows.extend(parts.peek().map(|(at, _)| Row::Kind(*at, of.kind)));
                if !filtered && !self.kinds_open.contains(&of.kind) {
                    continue;
                }
            }
            let mut file = None;
            for (at, part) in parts {
                if file.replace(part.file) != Some(part.file) {
                    rows.push(Row::File(at));
                    if part.change().what == What::File {
                        continue;
                    }
                }
                rows.push(Row::Loose(at));
            }
        }
        rows
    }

    fn clamp_scroll(&mut self, height: usize) {
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
    }

    /// Selects `row`, scrolling as far as it takes.
    fn select(&mut self, row: usize, height: usize) {
        if row >= self.rows.len() {
            return;
        }
        self.selected = row;
        self.held = self.spot(row);
        self.scroll = scrolled(self.scroll, row, height);
        self.clamp_scroll(height);
    }

    fn item(&self) -> Option<Item> {
        let placed = self.placed.as_ref()?;
        match *self.rows.get(self.selected)? {
            // It isn't the one selected for want of others.
            Row::Author => (self.held == Some(Spot::Author)).then_some(Item::Author),
            row @ Row::Rest => Some(Item::Page {
                open: self.rest_open,
                file: placed.file(self.first_part(row)?)?,
                line: None,
            }),
            Row::Kind(_, kind) => Some(Item::Dir {
                open: self.kinds_open.contains(&kind),
            }),
            row @ Row::Page(page) => {
                let first = self.first_part(row)?;
                let title = &placed.pages()[page].page.title;
                Some(Item::Page {
                    open: self.open.contains(title),
                    file: placed.file(first)?,
                    line: placed.lines(first).map(|(side, (line, _))| (side, line)),
                })
            }
            Row::Beside { .. } => Some(Item::Beside),
            row @ Row::File(_) => placed.file(self.first_part(row)?).map(Item::File),
            row @ (Row::Change { .. } | Row::Loose(_)) => placed.item(self.first_part(row)?),
        }
    }

    /// Whether the selected row is of `file`, among others or alone.
    fn is_on_file(&self, file: usize) -> bool {
        let (Some(&row), Some(placed)) = (self.rows.get(self.selected), &self.placed) else {
            return false;
        };
        match row {
            Row::Page(page) => placed.page_files[page].binary_search(&file).is_ok(),
            row => self.file_at(row) == Some(file),
        }
    }

    /// The row of `file`: on the selected row's page if it's there, else
    /// the first, else the folded one it's under.
    fn row_for(&self, file: usize) -> Option<usize> {
        let placed = self.placed.as_ref()?;
        let page = self.rows.get(self.selected).and_then(|row| row.page());
        let of = |row: Row| self.file_at(row) == Some(file);
        let find = |is: &dyn Fn(Row) -> bool| self.rows.iter().position(|&row| is(row));
        find(&|row| page.is_some() && row.page() == page && of(row))
            .or_else(|| find(&of))
            .or_else(|| {
                find(&|row| {
                    matches!(row, Row::Page(p) if placed.page_files[p].binary_search(&file).is_ok())
                })
            })
            .or_else(|| {
                let mut rest = placed.rest().iter();
                let loose = rest.any(|part| placed.file(part) == Some(file));
                find(&|row| loose && row == Row::Rest)
            })
    }
}

/// `lines`, all on `side`.
fn on_side(side: Side, lines: impl Iterator<Item = Range<usize>>) -> Lines {
    match side {
        Side::Old => Lines::new(lines, []),
        Side::New => Lines::new([], lines),
    }
}

fn all_of<'a>(states: impl IntoIterator<Item = &'a State>) -> State {
    State::all(states.into_iter().copied())
}

impl Tree {
    /// The pages, while they show in place of the files.
    fn shown_pages(&self) -> Option<&Paged> {
        let pages = self.outline.as_ref()?.pages.as_ref()?;
        (pages.on && pages.placed.is_some()).then_some(pages)
    }

    fn shown_pages_mut(&mut self) -> Option<&mut Paged> {
        let pages = self.outline.as_mut()?.pages.as_mut()?;
        (pages.on && pages.placed.is_some()).then_some(pages)
    }

    /// Whether the outline shows a walkthrough's pages in place of its
    /// files.
    pub(in crate::tui) fn paged(&self) -> bool {
        self.shown_pages().is_some()
    }

    /// Takes the walkthrough whose pages the outline's changes are on from
    /// now on, of `only` these files if it's a piece's, shown in place of
    /// its files when `on`. Returns whether that's anything new.
    pub(in crate::tui) fn set_pages(&mut self, by: Option<ByOf>, on: bool) -> bool {
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let Some((by, only)) = by else {
            return outline.pages.take().is_some();
        };
        match &mut outline.pages {
            Some(had) if Arc::ptr_eq(&had.by, &by) && had.only == only => {
                std::mem::replace(&mut had.on, on) != on
            }
            had => {
                let before = had.take();
                let mut new = Paged::new(by, only, on);
                // Those from before show until the changes are on these.
                if let Some(before) = before {
                    (new.placed, new.states) = (before.placed, before.states);
                    (new.rows, new.held) = (before.rows, before.held);
                    (new.selected, new.scroll) = (before.selected, before.scroll);
                    (new.open, new.others) = (before.open, true);
                    (new.rest_open, new.kinds_open) = (before.rest_open, before.kinds_open);
                }
                *had = Some(new);
                true
            }
        }
    }

    /// For the benchmarks: puts the changes read on `n` pages.
    pub(in crate::tui) fn deal(&mut self, n: usize) {
        let files = self.outline.as_ref().map(|o| o.changed());
        let changes = files.iter().flatten().flat_map(|f| f.entries.iter());
        let dealt = Arc::new(Walkthrough::dealt(changes, n));
        self.set_pages(Some((dealt, None)), true);
    }

    /// Asks for the changes to be put on their pages, if need be, for
    /// [`Tree::sort_job`] to give. `files` is the list.
    pub(in crate::tui) fn ask_sort(&mut self, files: &[Entry]) {
        let Some(outline) = &mut self.outline else {
            return;
        };
        let given = outline.given();
        let due = (outline.pages.as_ref()).is_some_and(|pages| {
            pages.asking.is_none() && pages.asked != Some(given) && outline.settled(pages.asked_at)
        });
        if !due {
            return;
        }
        let mut changed = outline.changed();
        if let Some(pages) = outline.pages.as_mut().filter(|_| !changed.is_empty()) {
            if let Some(only) = &pages.only {
                changed.retain(|of| only.contains(of.path()));
            }
            let named = (changed.iter().enumerate())
                .filter(|(_, of)| pages.names.has(&of.path().to_str_lossy()))
                .filter_map(|(k, of)| Some((k, files.get(of.file)?.change().clone())))
                .collect();
            pages.asked = Some(given);
            pages.asked_at = Some(Instant::now());
            pages.asking = Some(SortJob {
                id: NEXT_SORT.fetch_add(1, Ordering::Relaxed),
                by: Arc::clone(&pages.by),
                names: Arc::clone(&pages.names),
                files: Arc::new(changed),
                named: Arc::new(named),
                diffs: HashMap::new(),
                found: Arc::clone(&pages.found),
                side: None,
            });
        }
    }

    /// The work that puts the changes where they are, until it's done.
    pub(in crate::tui) fn sort_job(&self) -> Option<SortJob> {
        self.outline.as_ref()?.pages.as_ref()?.asking.clone()
    }

    /// [`Tree::sort_job`] `id` has no answer: the changes stay where they are
    /// until another file is read.
    pub(in crate::tui) fn sort_dropped(&mut self, id: u64) {
        if let Some(pages) = self.outline.as_mut().and_then(|o| o.pages.as_mut()) {
            pages.asking.take_if(|job| job.id == id);
        }
    }

    /// Takes the answer of [`Tree::sort_job`] `id`. The selection stays on
    /// its change. The first time it's on the page with changes of `file`,
    /// else on the first. Returns whether that put it on a page.
    pub(in crate::tui) fn sorted(&mut self, id: u64, on: Placing, file: usize) -> bool {
        let height = self.height;
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let Some(job) = (outline.pages.as_mut()).and_then(|p| p.asking.take_if(|j| j.id == id))
        else {
            return false;
        };
        let now = outline.places(&job.files);
        let all_read = outline.left().is_none();
        let (given, listed) = (outline.given(), outline.left_of().is_some());
        let Some(pages) = &mut outline.pages else {
            return false;
        };
        let anchor = pages.anchor(height);
        let before = pages.held.clone();
        let others = std::mem::take(&mut pages.others);
        let whole = all_read && listed && pages.asked == Some(given);
        let placed = Placed::new(id, (on, whole), now);
        self.replaced
            .push(Box::new((pages.placed.replace(placed), job)));
        pages.weigh(&self.read);
        self.list_pages(anchor);
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        if pages.held.is_none() {
            // Once the file is read: until then nothing is held.
            let row = match pages.row_for(file) {
                Some(row) if pages.rows[row] != Row::Rest => row,
                None if !all_read => return false,
                _ => pages.selected,
            };
            if pages.rows[row] == Row::Author {
                return false;
            }
            pages.select(row, height);
        } else if !others || pages.held == before {
            return false;
        }
        matches!(pages.rows[pages.selected], Row::Page(_))
    }

    /// The files are others, or at other places.
    pub(super) fn relocate_pages(&mut self) {
        let height = self.height;
        let Some(outline) = &mut self.outline else {
            return;
        };
        let Some(files) = (outline.pages.as_ref()).and_then(|p| Some(&p.placed.as_ref()?.on.files))
        else {
            return;
        };
        let now = outline.places(files);
        let Some(pages) = &mut outline.pages else {
            return;
        };
        let anchor = pages.anchor(height);
        if let Some(placed) = &mut pages.placed {
            placed.locate(now);
        }
        self.list_pages(anchor);
    }

    /// Lists the pages' rows again, `anchor`'s staying where it was.
    fn list_pages(&mut self, anchor: Option<(usize, Spot)>) {
        // For the filter's matches.
        self.refresh();
        let (filtered, hits, height) = (self.filtered(), &self.hits, self.height);
        let keeps =
            |file: usize| !filtered || hits.get(file).is_some_and(|hit: &Option<_>| hit.is_some());
        if let Some(pages) = self.outline.as_mut().and_then(|o| o.pages.as_mut()) {
            pages.list((&keeps, filtered), (anchor, height));
        }
    }

    /// [`Tree::list_pages`], the selection or the first row shown staying
    /// where it was.
    pub(super) fn relist_pages(&mut self) {
        let height = self.height;
        let Some(pages) = self.shown_pages() else {
            return;
        };
        let anchor = pages.anchor(height);
        self.list_pages(anchor);
    }

    /// The page selected, or that a change of is, when `file` is the first
    /// that has some of it, and whose it is. What's on none has one of
    /// dffy's, which says how much that is.
    pub(in crate::tui) fn page_on(&self, file: usize) -> Option<(&Arc<Walkthrough>, &Arc<Page>)> {
        let pages = self.shown_pages()?;
        let placed = pages.placed.as_ref()?;
        let (row, says) = match *pages.rows.get(pages.selected)? {
            Row::Author => return None,
            Row::Page(at) | Row::Change { page: at, .. } | Row::Beside { page: at, .. } => {
                let page = &placed.pages()[at].page;
                (Row::Page(at), (&pages.by, page))
            }
            _ => (Row::Rest, (&placed.rest_says.0, &placed.rest_says.1)),
        };
        let first = pages.first_part(row)?;
        (placed.file(first) == Some(file)).then_some(says)
    }

    /// How the walkthrough's pages are in the diff, once a worker found
    /// them; `None` without one.
    pub(in crate::tui) fn pages(&self) -> Option<Pages> {
        let pages = self.outline.as_ref()?.pages.as_ref()?;
        let placed = pages.placed.as_ref()?;
        // Until they're found, those of the one before are there.
        if pages.others {
            return None;
        }
        let each = placed.pages().iter().zip(&placed.on.pages);
        Some(Pages {
            each: each
                .zip(&pages.states.pages)
                .map(|(on, read)| (Arc::clone(&on.0.page), Has::new(on, read)))
                .collect(),
            left_read: HasRead::new(&pages.states.rest),
            unsaid: placed.on.sorted.unsaid(),
            progress: pages.progress(),
            left: Arc::clone(&placed.on.left),
            left_kinds: placed.on.left_kinds.clone(),
            whole: placed.whole,
        })
    }

    /// What's read of the change is this from now on.
    pub(in crate::tui) fn set_read(&mut self, read: Arc<ReadMarks>) {
        self.read = read;
        if let Some(pages) = self.outline.as_mut().and_then(|o| o.pages.as_mut()) {
            pages.weigh(&self.read);
        }
    }

    /// The changes of `file`, when the outline read it as `entry` is now.
    pub(in crate::tui) fn changes_of(&self, file: usize, entry: &Entry) -> Option<Arc<[Change]>> {
        self.outline.as_ref()?.entries(file, entry)
    }

    /// The pages with their changes found in the diff shown.
    fn placed_pages(&self) -> Option<(&Paged, &Placed)> {
        let pages = self.outline.as_ref()?.pages.as_ref()?;
        let placed = pages.placed.as_ref().filter(|_| !pages.others)?;
        Some((pages, placed))
    }

    /// Which pages are found where, another number once they are elsewhere;
    /// `None` without any.
    pub(in crate::tui) fn pages_found(&self) -> Option<u64> {
        self.placed_pages().map(|(_, placed)| placed.id)
    }

    /// The pages, and what's on none, whose changes have any of these lines
    /// of a side of the file at a path, in their order.
    pub(in crate::tui) fn pages_with(&self, of: &[(BString, Side, Range<usize>)]) -> Vec<LensOf> {
        let Some((_, placed)) = self.placed_pages() else {
            return Vec::new();
        };
        let mut out: Vec<LensOf> = Vec::new();
        for (path, side, lines) in of {
            let with = placed.with_lines((path.as_ref(), *side, lines));
            out.extend(
                with.into_iter()
                    .filter(|of| !out.contains(of))
                    .collect::<Vec<_>>(),
            );
        }
        let at = |of: &LensOf| match of {
            LensOf::Page(title) => (0..placed.pages().len()).find(|&at| placed.title(at) == title),
            LensOf::Rest => None,
        };
        out.sort_by_key(|of| at(of).unwrap_or(usize::MAX));
        out
    }

    /// The files of the changes that are on page `of`, or on none, by their
    /// place in the list.
    pub(in crate::tui) fn files_of(&self, of: &LensOf) -> Vec<usize> {
        let Some((_, placed)) = self.placed_pages() else {
            return Vec::new();
        };
        match of {
            LensOf::Page(title) => {
                let at = (0..placed.pages().len()).find(|&at| placed.title(at) == title);
                at.map_or_else(Vec::new, |at| placed.page_files[at].clone())
            }
            LensOf::Rest => {
                let files = placed.rest().iter().filter_map(|part| placed.file(part));
                let mut files: Vec<usize> = files.collect();
                files.dedup();
                files
            }
        }
    }

    /// How many things there are to decide in each of these pages, from now
    /// on.
    pub(in crate::tui) fn set_to_decide(&mut self, of: Vec<(LensOf, ToSettle)>) {
        if let Some(pages) = self.outline.as_mut().and_then(|o| o.pages.as_mut()) {
            pages.to_decide = of;
        }
    }

    /// What a mark of the pages' row selected is of, or why it can't be
    /// marked; `None` when the pages don't show.
    pub(in crate::tui) fn marks_here(&self) -> Option<Result<Marked, String>> {
        let pages = self.shown_pages()?;
        let placed = pages.placed.as_ref()?;
        let row = *pages.rows.get(pages.selected)?;
        let rest = |parts: Range<usize>| pages.what(&placed.rest()[parts]);
        let what = match row {
            Row::Author => return Some(Err("only a part or a change can be marked read".into())),
            Row::Beside { .. } => {
                return Some(Err("it's unchanged, to read beside the change".to_owned()));
            }
            Row::Page(_) | Row::Rest => {
                let (of, _) = self.lens_here()?;
                return self.marks_of(&of);
            }
            Row::Change { page, at } => pages.what([&placed.pages()[page].parts[at]]),
            Row::Kind(_, kind) => rest(placed.on.of_kind(kind)),
            Row::File(at) => rest(placed.rest_of_file(at)),
            Row::Loose(at) => rest(at..at + 1),
        };
        Some(Ok(Marked {
            what,
            state: pages.state_at(row),
            page: None,
        }))
    }

    /// What a mark of all of `of` is of, or why it can't be marked yet;
    /// `None` when it isn't in the diff, or not found yet.
    pub(in crate::tui) fn marks_of(&self, of: &LensOf) -> Option<Result<Marked, String>> {
        let (pages, placed) = self.placed_pages()?;
        let (at, parts) = match of {
            LensOf::Page(title) => {
                let at = (0..placed.pages().len()).find(|&at| placed.title(at) == title)?;
                (Some(at), &placed.pages()[at].parts[..])
            }
            LensOf::Rest if !placed.whole => {
                let why = "more may come: not every file is read yet";
                return Some(Err(why.to_owned()));
            }
            LensOf::Rest if placed.rest().is_empty() => return None,
            LensOf::Rest => (None, placed.rest()),
        };
        Some(Ok(Marked {
            what: pages.what(parts),
            state: pages.states_of(at).all,
            page: Some(of.clone()),
        }))
    }

    /// The page to read after `of`, the first before it when none is after,
    /// or what's on none once every file is read. `None` when no other is
    /// left.
    pub(in crate::tui) fn next_unread(&self, of: &LensOf) -> Option<LensOf> {
        let (pages, placed) = self.placed_pages()?;
        let mut all: Vec<(LensOf, State)> = (pages.states.pages.iter().enumerate())
            .map(|(at, states)| (LensOf::Page(placed.title(at).to_owned()), states.all))
            .collect();
        if placed.whole && placed.has_rest() {
            all.push((LensOf::Rest, pages.states.rest.all));
        }
        let at = all.iter().position(|(page, _)| page == of);
        let after = at.map_or(0, |at| at + 1);
        all.rotate_left(after);
        let mut unread = all.into_iter().filter(|(_, state)| *state != State::Read);
        unread.find(|(page, _)| page != of).map(|(page, _)| page)
    }

    /// Whether every page was read, and what's on none.
    pub(in crate::tui) fn all_read(&self) -> bool {
        let pages = self.placed_pages();
        let progress = pages.and_then(|(pages, _)| pages.progress());
        progress.is_some_and(Progress::is_all)
    }

    /// `of` as it's called: `3 Turning plugins off`.
    pub(in crate::tui) fn numbered(&self, of: &LensOf) -> String {
        let pages = self.placed_pages().map(|(_, placed)| placed.pages());
        let at = pages.and_then(|pages| {
            let mut pages = pages.iter();
            pages.position(|on| matches!(of, LensOf::Page(title) if on.page.title == *title))
        });
        at.map_or_else(|| of.title(), |at| format!("{} {}", at + 1, of.title()))
    }

    /// The place among the changes of `of` of the first that's other code
    /// since it was read.
    pub(in crate::tui) fn first_changed(&self, of: &LensOf) -> Option<usize> {
        let (pages, placed) = self.placed_pages()?;
        let states = match of {
            LensOf::Page(title) => {
                let at = (0..placed.pages().len()).find(|&at| placed.title(at) == title)?;
                &pages.states_of(Some(at)).each
            }
            LensOf::Rest => &pages.states_of(None).each,
        };
        let parts = placed.of_lens(of)?.len();
        // A lens has only those of files that are listed still.
        (parts == states.len()).then(|| states.iter().position(|s| *s == State::Changed))?
    }

    /// Where what's other code since it was read starts in the change at place
    /// `at` of `of`, when that's all of a file: the version and the line.
    pub(in crate::tui) fn changed_line(&self, of: &LensOf, at: usize) -> Option<(Side, usize)> {
        let (_, placed) = self.placed_pages()?;
        let part = *placed.of_lens(of)?.get(at)?;
        let entries = &placed.on.files[part.file].entries;
        let mut covers = part
            .covers
            .iter()
            .filter(|_| part.change().what == What::File);
        let changed = covers.find(|cover| {
            let state = self.read.of(entries, std::slice::from_ref(cover));
            state == State::Changed
        })?;
        let outline = placed.outline(part)?;
        let place = match entries[changed.at].what {
            What::Item(item) => &outline.items.get(item)?.place,
            What::Outside => outline.outside.first()?,
            What::File => return None,
        };
        Some((place.side, place.lines.start))
    }

    /// Selects the row of `of`, folded or not as it is.
    pub(in crate::tui) fn select_row_of(&mut self, of: &LensOf) {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return;
        };
        let spot = match of {
            LensOf::Page(title) => Spot::Page(title.clone()),
            LensOf::Rest => Spot::Rest,
        };
        if let Some(row) = pages.row_of(&spot) {
            pages.select(row, height);
        }
    }

    /// Folds the row of `of`, which was read.
    pub(in crate::tui) fn fold_row_of(&mut self, of: &LensOf) {
        let Some(pages) = self.shown_pages_mut() else {
            return;
        };
        match of {
            LensOf::Page(title) => pages.open.retain(|open| open != title),
            LensOf::Rest => pages.rest_open = false,
        }
        self.relist_pages();
    }

    /// Selects the row of the page whose title is `page`, or of what's on
    /// none, unfolding it: with `name`, that of what the page names there.
    /// False when there's no such row.
    pub(in crate::tui) fn select_page(&mut self, page: Option<&str>, name: Option<usize>) -> bool {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        let all = pages.placed.as_ref().map(Placed::pages);
        let at = all.and_then(|of| of.iter().position(|on| Some(&*on.page.title) == page));
        if page.is_some() && at.is_none() {
            return false;
        }
        pages.held = Some(page.map_or(Spot::Rest, |page| Spot::Page(page.to_owned())));
        self.fold_held(true);
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        let on = pages.rows.iter().position(|&row| {
            let is = match row {
                Row::Change { .. } => pages.first_part(row).map(|part| part.name),
                Row::Beside { .. } => pages.beside(row).map(|of| of.name),
                _ => None,
            };
            name.is_some() && is == name && row.page() == at
        });
        let row = on.or_else(|| pages.row_of(pages.held.as_ref()?));
        if let Some(row) = row {
            pages.select(row, height);
        }
        row.is_some()
    }

    /// Where the code that the row selected has beside the change is now:
    /// the path and the lines.
    pub(in crate::tui) fn beside(&self) -> Option<(BString, Range<usize>)> {
        let pages = self.shown_pages()?;
        let of = pages.beside(*pages.rows.get(pages.selected)?)?;
        Some((of.path.clone(), of.line..of.line + of.lines.max(1)))
    }

    /// What a lens opened at the pages' row selected shows, and the index
    /// among its changes of the row's own, if it's one of a change. `None`
    /// on the first row, and when the pages don't show.
    pub(in crate::tui) fn lens_here(&self) -> Option<(LensOf, Option<usize>)> {
        let pages = self.shown_pages()?;
        let placed = pages.placed.as_ref()?;
        let row = *pages.rows.get(pages.selected)?;
        let of = match row {
            Row::Author => return None,
            Row::Page(page) | Row::Change { page, .. } | Row::Beside { page, .. } => {
                LensOf::Page(placed.title(page).to_owned())
            }
            Row::Rest | Row::Kind(..) | Row::File(_) | Row::Loose(_) => LensOf::Rest,
        };
        let (parts, at) = match row {
            Row::Change { page, at } => (&placed.pages()[page].parts[..], at),
            Row::Kind(at, _) | Row::File(at) | Row::Loose(at) => (placed.rest(), at),
            Row::Author | Row::Page(_) | Row::Beside { .. } | Row::Rest => return Some((of, None)),
        };
        let listed = |part: &Part| placed.file(part).is_some();
        // A lens has only those of files that are listed still.
        let on = if placed.gone {
            listed(&parts[at]).then(|| parts[..at].iter().filter(|part| listed(part)).count())
        } else {
            Some(at)
        };
        Some((of, on))
    }

    /// The changes a lens of `of` goes through, in order; `None` when the
    /// pages don't show or there's no such one.
    pub(in crate::tui) fn lens_changes(&self, of: &LensOf) -> Option<Vec<Seen>> {
        let placed = self.shown_pages()?.placed.as_ref()?;
        let seen = placed.of_lens(of)?.into_iter().filter_map(|part| {
            Some(Seen {
                file: placed.file(part)?,
                entries: Arc::clone(&part.entries),
                at: part.at,
                outline: placed.outline(part).cloned(),
                lines: part.lines.clone(),
            })
        });
        Some(seen.collect())
    }

    /// The outline of `file`, when it was read as `entry` is now.
    pub(in crate::tui) fn outline_read_of(
        &self,
        file: usize,
        entry: &Entry,
    ) -> Option<Arc<Outline>> {
        self.outline.as_ref()?.outline(file, entry)
    }

    /// Whether `entries` are the changes of `file` as `entry` is now.
    pub(in crate::tui) fn reads_as(
        &self,
        file: usize,
        entry: &Entry,
        entries: &Arc<[Change]>,
    ) -> bool {
        (self.outline.as_ref()).is_some_and(|outline| outline.reads_as(file, entry, entries))
    }

    /// Has the outline of `file` read again: it's of other text than the
    /// file's.
    pub(in crate::tui) fn forget_outline(&mut self, file: usize) {
        if let Some(outline) = &mut self.outline {
            outline.forget(file);
        }
    }

    /// Whether `change`, of a diff before, is among those on no page now,
    /// as it is or as it became.
    pub(in crate::tui) fn not_covered(&self, change: &Change) -> bool {
        (self.shown_pages())
            .and_then(|pages| pages.placed.as_ref())
            .is_some_and(|placed| placed.on.is_rest(change))
    }

    /// Selects the row of `seen`, one of `of`'s that a lens is on, or
    /// `of`'s own while that's folded.
    pub(in crate::tui) fn follow_lens(&mut self, of: &LensOf, seen: Option<&Seen>) {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return;
        };
        let Some(placed) = &pages.placed else {
            return;
        };
        let is = |row: Row| {
            let part = pages.first_part(row).zip(seen);
            part.is_some_and(|(part, seen)| {
                part.change() == seen.change() && part.lines == seen.lines
            })
        };
        let own = |row: Row| match (row, of) {
            (Row::Page(page), LensOf::Page(of)) => placed.title(page) == of,
            (Row::Rest, LensOf::Rest) => true,
            _ => false,
        };
        let on = |row: Row| match (row, of) {
            (Row::Change { page, .. }, LensOf::Page(_)) => own(Row::Page(page)) && is(row),
            (Row::Loose(_), LensOf::Rest) => is(row),
            (Row::File(_), LensOf::Rest) => {
                seen.is_some_and(|seen| seen.change().what == What::File) && is(row)
            }
            _ => false,
        };
        if (pages.rows.get(pages.selected)).is_some_and(|&row| on(row)) {
            return;
        }
        let mut rows = pages.rows.iter();
        let row =
            (rows.position(|&row| on(row))).or_else(|| pages.rows.iter().position(|&row| own(row)));
        if let Some(row) = row.filter(|&row| row != pages.selected) {
            pages.select(row, height);
        }
    }

    /// Whether a page is selected, or what's on none, rather than a change on
    /// one.
    pub(in crate::tui) fn on_page(&self) -> bool {
        let row = (self.shown_pages()).and_then(|pages| pages.rows.get(pages.selected));
        matches!(row, Some(Row::Page(_) | Row::Rest))
    }

    /// What the pages' row selected is.
    pub(super) fn page_item(&self) -> Option<Item> {
        self.shown_pages()?.item()
    }

    /// Selects the pages' row `by` further, as far as there are rows; false
    /// when they don't show.
    pub(super) fn step_pages(&mut self, by: isize) -> bool {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        let row = pages.selected.saturating_add_signed(by);
        let row = row.min(pages.rows.len() - 1);
        // A key that goes nowhere, or the filter's, chooses nothing.
        let held = (row == pages.selected && by >= 0).then(|| pages.held.clone());
        pages.select(row, height);
        if let Some(held) = held {
            pages.held = held;
        }
        true
    }

    /// What's selected of the pages, for [`Tree::hold_pages`].
    pub(in crate::tui) fn pages_held(&self) -> Option<PagesHeld> {
        let pages = self.shown_pages()?;
        Some(PagesHeld {
            selected: pages.selected,
            held: pages.held.clone(),
            scroll: pages.scroll,
        })
    }

    /// Selects `held` again, with nothing folded or listed since.
    pub(in crate::tui) fn hold_pages(&mut self, held: Option<PagesHeld>) {
        if let Some((pages, was)) = self.shown_pages_mut().zip(held) {
            (pages.selected, pages.held, pages.scroll) = (was.selected, was.held, was.scroll);
        }
    }

    /// Selects the row that `held` was on, wherever it is now; `None` once
    /// it's gone.
    pub(in crate::tui) fn select_held(&mut self, held: &PagesHeld) -> Option<Item> {
        let height = self.height;
        let pages = self.shown_pages_mut()?;
        let row = pages.row_of(held.held.as_ref()?)?;
        pages.select(row, height);
        pages.item()
    }

    /// Selects the pages' row at line `y` of the panel; `None` when they
    /// don't show, else whether there's one.
    pub(super) fn click_pages(&mut self, y: usize) -> Option<bool> {
        let height = self.height;
        let pages = self.shown_pages_mut()?;
        let row = pages.scroll + y;
        let there = row < pages.rows.len() && y < height;
        if there {
            pages.select(row, height);
        }
        Some(there)
    }

    /// A click at column `x` of line `y` of the panel: on the sign that folds
    /// a page's row it folds or unfolds that and leaves the selection, which
    /// goes to the row only from what it folds away. False anywhere else.
    pub(in crate::tui) fn tap_fold(&mut self, x: usize, y: usize) -> bool {
        let inside = y < self.height;
        let Some(pages) = self.shown_pages_mut().filter(|_| inside) else {
            return false;
        };
        let at = pages.scroll + y;
        let Some(&row) = pages.rows.get(at) else {
            return false;
        };
        let (sign, open) = match row {
            Row::Page(page) => {
                let title = pages.placed.as_ref().map(|placed| placed.title(page));
                (
                    FOLD_SIGN,
                    title.is_some_and(|of| pages.open.iter().any(|open| open == of)),
                )
            }
            Row::Rest => (FOLD_SIGN, pages.rest_open),
            Row::Kind(_, kind) => (FOLD_SIGN + 2, pages.kinds_open.contains(&kind)),
            _ => return false,
        };
        // The sign and the blank column after it.
        if x > sign + 1 {
            return false;
        }
        let Some(spot) = pages.spot(at) else {
            return false;
        };
        // What's under it comes right after it, up to the next of its like.
        let mut after = pages.rows[at + 1..].iter();
        let ends = |of: &Row| match row {
            Row::Kind(..) => matches!(of, Row::Kind(..)),
            _ => matches!(of, Row::Page(_) | Row::Rest),
        };
        let under = after.position(ends).unwrap_or(pages.rows.len() - at - 1);
        if open && (at + 1..=at + under).contains(&pages.selected) {
            pages.held = Some(spot.clone());
        } else if let Some(held) = pages.held.take() {
            pages.held = pages.spot(pages.selected).or(Some(held));
        }
        self.fold(&spot, !open);
        true
    }

    /// Scrolls the pages; false when they don't show.
    pub(super) fn scroll_pages(&mut self, by: isize) -> bool {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        pages.scroll = pages.scroll.saturating_add_signed(by);
        pages.clamp_scroll(height);
        true
    }

    pub(super) fn pages_scroll(&self) -> Option<usize> {
        self.shown_pages().map(|pages| pages.scroll)
    }

    /// Folds or unfolds the page selected, or what's on none; false when
    /// the pages don't show.
    pub(super) fn fold_page(&mut self, open: bool) -> bool {
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        pages.held = (pages.spot(pages.selected)).or_else(|| pages.held.take());
        self.fold_held(open);
        true
    }

    /// [`Tree::fold_page`] of what's held.
    fn fold_held(&mut self, open: bool) {
        let held = self.shown_pages().and_then(|pages| pages.held.clone());
        if let Some(held) = held {
            self.fold(&held, open);
        }
    }

    /// Folds or unfolds the row of `spot`, if it's one that others are under.
    fn fold(&mut self, spot: &Spot, open: bool) {
        let Some(pages) = self.shown_pages_mut() else {
            return;
        };
        match spot {
            Spot::Page(page) => {
                pages.open.retain(|of| of != page);
                pages.open.extend(open.then(|| page.clone()));
            }
            Spot::Rest => pages.rest_open = open,
            Spot::Kind(kind) => {
                pages.kinds_open.retain(|k| k != kind);
                pages.kinds_open.extend(open.then_some(*kind));
            }
            _ => return,
        }
        self.relist_pages();
    }

    /// Selects what the pages' row selected is under; false when they
    /// don't show.
    pub(super) fn page_parent(&mut self) -> bool {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        let above = |is: fn(Row) -> bool| {
            pages.rows[..pages.selected]
                .iter()
                .rposition(|&row| is(row))
        };
        let parent = match pages.rows.get(pages.selected) {
            Some(Row::Change { .. } | Row::Beside { .. }) => {
                above(|row| matches!(row, Row::Page(_)))
            }
            Some(Row::Loose(_)) => above(|row| matches!(row, Row::File(_))),
            Some(Row::File(_)) => above(|row| matches!(row, Row::Rest | Row::Kind(..))),
            Some(Row::Kind(..)) => above(|row| row == Row::Rest),
            Some(Row::Author | Row::Page(_) | Row::Rest) | None => None,
        };
        if let Some(row) = parent {
            pages.select(row, height);
        }
        true
    }

    /// Selects a row of `file`, unless one is or the pages have the `keys`;
    /// false when the pages don't show.
    pub(super) fn follow_pages(&mut self, file: usize, keys: bool) -> bool {
        let height = self.height;
        let Some(pages) = self.shown_pages_mut() else {
            return false;
        };
        if !keys && pages.missed != Some(file) && !pages.is_on_file(file) {
            match pages.row_for(file) {
                Some(row) => pages.select(row, height),
                None => pages.missed = Some(file),
            }
        }
        true
    }

    /// The files of the pages' rows `rows`, when the pages show.
    pub(super) fn page_rows_files(&self, rows: Range<usize>) -> Option<Vec<usize>> {
        let pages = self.shown_pages()?;
        let end = rows.end.min(pages.rows.len());
        let rows = &pages.rows[rows.start.min(end)..end];
        let mut files: Vec<usize> = rows.iter().filter_map(|&row| pages.file_at(row)).collect();
        files.dedup();
        Some(files)
    }

    /// The change selected on the pages, if a row of one is.
    fn part_selected(&self) -> Option<(&Placed, &Part)> {
        let pages = self.shown_pages()?;
        let row = *pages.rows.get(pages.selected)?;
        let placed = pages.placed.as_ref()?;
        matches!(row, Row::Change { .. } | Row::Loose(_))
            .then(|| pages.first_part(row))
            .flatten()
            .map(|part| (placed, part))
    }

    /// The definition selected on the pages: its file, its name and where
    /// it is.
    pub(super) fn page_definition(&self) -> Option<(usize, String, Side, Range<usize>)> {
        let (placed, part) = self.part_selected()?;
        let What::Item(item) = part.change().what else {
            return None;
        };
        let item = placed.outline(part)?.items.get(item)?;
        let place = &item.place;
        let name = item.id.name.to_string();
        Some((placed.file(part)?, name, place.side, place.lines.clone()))
    }

    /// The change selected on the pages, as [`super::Outlines::place`] finds
    /// it.
    pub(super) fn page_change(&self) -> Option<Held> {
        let (placed, part) = self.part_selected()?;
        match part.change().what {
            What::Item(item) => {
                let item = placed.outline(part)?.items.get(item)?;
                Some(Held::Item(item.id.clone()))
            }
            What::Outside => Some(Held::Outside),
            What::File => None,
        }
    }

    /// What the status bar says of the pages' row selected.
    pub(super) fn page_note(&self) -> Option<String> {
        let pages = self.shown_pages()?;
        let placed = pages.placed.as_ref()?;
        let agent = escape(pages.by.agent.as_bytes());
        let row = *pages.rows.get(pages.selected)?;
        let path = || Some(escape(&pages.first_part(row)?.change().path));
        match row {
            Row::Author => Some(format!("written by {agent} {}", age(&pages.by.at, now()))),
            Row::Page(page) => {
                let on = &placed.pages()[page];
                let line = unmarked(&on.page.line);
                let has = Has::new((on, &placed.on.pages[page]), &pages.states.pages[page]);
                let some = has.some_of(&on.page).filter(|_| placed.whole);
                let says = has.read.says().into_iter().chain(some).chain([line]);
                Some(says.collect::<Vec<_>>().join(" · "))
            }
            Row::Change { .. } if pages.state_at(row) == State::Changed => {
                Some("changed since you read it".to_owned())
            }
            Row::Change { .. } if pages.state_at(row) == State::Partly => {
                Some("you read only some of what changes in it".to_owned())
            }
            Row::Change { .. } if pages.first_part(row)?.changed => {
                Some(format!("changed since {agent} wrote this"))
            }
            Row::Change { .. } => path(),
            Row::Beside { .. } => {
                let of = pages.beside(row)?;
                let path = escape(&of.path);
                Some(format!(
                    "{path} · unchanged, to read beside it · enter opens it"
                ))
            }
            Row::Rest | Row::Kind(..) => None,
            Row::File(_) | Row::Loose(_) => Some("in none of the parts".to_owned()),
        }
    }

    /// Draws the pages' rows in columns `1..end`, from screen line `top`.
    pub(super) fn draw_pages(
        &self,
        grid: &mut Grid,
        (top, end): (usize, usize),
        files: &[Entry],
        (theme, focused): (&Theme, bool),
    ) {
        let Some(pages) = self.shown_pages() else {
            return;
        };
        let in_words = self.decides_in_words(pages, end);
        for y in pages.scroll..(pages.scroll + self.height).min(pages.rows.len()) {
            let line = top + y - pages.scroll;
            let selected = (y == pages.selected).then_some(focused);
            let look = Look { theme, selected };
            look.fill(grid, line, end);
            self.draw_page_row(grid, (line, end, in_words), (pages, y), files, &look);
        }
    }

    /// How much there is to decide in the page titled `of`, or in what's on
    /// none.
    fn decides(&self, pages: &Paged, of: Option<&str>) -> ToSettle {
        let mut left = pages.to_decide.iter().filter(|_| !self.filtered());
        let is = |page: &LensOf| match page {
            LensOf::Page(title) => of == Some(title),
            LensOf::Rest => of.is_none(),
        };
        left.find(|(page, _)| is(page))
            .map_or_else(ToSettle::default, |(_, left)| *left)
    }

    /// Whether each part with something to decide has room up to column `end`
    /// to say so in words: it's that way on all of them, or on none.
    fn decides_in_words(&self, pages: &Paged, end: usize) -> bool {
        let Some(placed) = &pages.placed else {
            return true;
        };
        let fits = |sign: usize, title: &str, count: &str, left: ToSettle| {
            let wide = FOLD_SIGN + 2 + sign + 1 + title.width() + count.width();
            let says = to_decide(left, true);
            says.is_empty() || wide + says.width() < end
        };
        let page = |at: usize| {
            let left = self.decides(pages, Some(placed.title(at)));
            let count = pages.states.pages[at].count(false);
            fits(
                (at + 1).to_string().width(),
                &placed.on.pages[at].title,
                &count,
                left,
            )
        };
        // Without a row none has anything to decide: it's the filter's then.
        pages.to_decide.is_empty()
            || (0..placed.pages().len()).all(page)
                && fits(
                    1,
                    REST,
                    &pages.states.rest.count(false),
                    self.decides(pages, None),
                )
    }

    fn draw_page_row(
        &self,
        grid: &mut Grid,
        (line, end, in_words): (usize, usize, bool),
        (pages, y): (&Paged, usize),
        files: &[Entry],
        look: &Look<'_>,
    ) {
        let Some(placed) = &pages.placed else {
            return;
        };
        let row = pages.rows[y];
        let entry = |part: &Part| files.get(placed.file(part)?);
        let state = pages.state_at(row);
        let dim = state == State::Read;
        let role = |role: Role| if dim { Role::Dim } else { role };
        let fold = |grid: &mut Grid, x: usize, open: bool| {
            let glyph = if open { "▼ " } else { "▶ " };
            grid.put_str(x, line, end, glyph, look.style(Role::Dim, false))
        };
        let counted =
            |grid: &mut Grid, x, words: &str, count: &str, (left, role): (ToSettle, _)| {
                let says = [words, &to_decide(left, in_words), count];
                draw_counted(grid, (x, line, end), says, (role, dim), look);
            };
        // Parts have it in place of their number.
        if dim && !matches!(row, Row::Page(_) | Row::Rest) {
            let style = look.style(Role::Dim, false);
            grid.put_str(FOLD_SIGN, line, end, READ_SIGN, style);
        }
        match row {
            Row::Author => draw_author(grid, (line, end), (&pages.by, pages.progress()), look),
            Row::Page(at) => {
                let title = placed.title(at);
                let open = pages.open.iter().any(|open| open == title) || self.filtered();
                let x = fold(grid, FOLD_SIGN, open);
                let number = if dim {
                    READ_SIGN.to_owned()
                } else {
                    (at + 1).to_string()
                };
                let x = grid.put_str(x, line, end, &number, look.style(Role::Dim, false)) + 1;
                let count = pages.states.pages[at].count(open);
                let left = (self.decides(pages, Some(title)), role(Role::Plain));
                counted(grid, x, &placed.on.pages[at].title, &count, left);
            }
            Row::Rest => {
                let open = pages.rest_open || self.filtered();
                let mut x = fold(grid, FOLD_SIGN, open);
                if dim && placed.whole {
                    x = grid.put_str(x, line, end, READ_SIGN, look.style(Role::Dim, false)) + 1;
                }
                let count = placed.rest_note();
                let count = count.unwrap_or_else(|| pages.states.rest.count(open));
                let left = (self.decides(pages, None), Role::Dim);
                counted(grid, x, REST, &count, left);
            }
            Row::Kind(_, kind) => {
                let open = pages.kinds_open.contains(&kind) || self.filtered();
                let x = fold(grid, FOLD_SIGN + 2, open);
                let mut kinds = placed.on.kinds.iter();
                let files = kinds.find(|of| of.kind == kind).map_or(0, |of| of.files);
                let count = format!(" ({files})");
                let none = ToSettle::default();
                counted(grid, x, kind_title(kind), &count, (none, Role::Dim));
            }
            Row::Change { page, at } => {
                let part = &placed.pages()[page].parts[at];
                if let Some(mut shown) = self.change_shown(placed, part, files) {
                    // What it's in tells it from one that reads the same.
                    if !placed.on.pages[page].alike[at].twin {
                        shown.container = None;
                    }
                    draw_change(grid, (line, end), (shown, part, state), placed, look);
                }
            }
            Row::Beside { .. } => {
                if let Some(of) = pages.beside(row) {
                    let (first, last) = (of.line + 1, of.line + of.lines);
                    let lines = format!("{}:{first}-{last}", placed.on.label_of(of.path.as_ref()));
                    let shown = Shown {
                        uses: Some("unchanged".to_owned()),
                        ..plain(("·", Role::Dim), lines, Role::Plain)
                    };
                    draw_shown(grid, (4, line, end), &shown, None, look, false);
                }
            }
            Row::File(at) => {
                let part = &placed.rest()[at];
                let path = escape(&part.change().path);
                let (letter, role) = entry(part).map_or(("·", Role::Dim), letter);
                grid.put_str(4, line, end, letter, look.style(role, dim));
                let name = fit_left(&path, end.saturating_sub(7));
                grid.put_str(6, line, end, &name, look.named(Role::Plain, dim));
            }
            Row::Loose(at) => {
                let part = &placed.rest()[at];
                if let Some(mut shown) = self.change_shown(placed, part, files) {
                    shown.container = None;
                    shown.uses = (part.lines.as_ref()).map(|_| "the rest of it".to_owned());
                    draw_shown(grid, (6, line, end), &shown, None, look, dim);
                }
            }
        }
    }

    /// How a change reads: its mark, its name and what that's in, and of a
    /// whole file, the folders it's in. What uses it is for the outline by
    /// files to say.
    fn change_shown<'a>(
        &'a self,
        placed: &'a Placed,
        part: &'a Part,
        files: &[Entry],
    ) -> Option<Shown<'a>> {
        let file = placed.file(part)?;
        let change = part.change();
        match change.what {
            What::Item(item) => {
                let outline = placed.outline(part)?;
                self.outline.as_ref()?.item_shown(file, outline, item)
            }
            What::Outside => {
                let name = "other lines".to_owned();
                Some(plain(("·", Role::Dim), name, Role::Dim))
            }
            What::File => {
                let folder = change.path.rfind_byte(b'/');
                let folder = folder.map(|end| near(change.path[..end].as_bstr(), 2));
                let name = escape(last_name(change.path.as_ref()));
                Some(Shown {
                    uses: folder,
                    ..plain(letter(files.get(file)?), name, Role::Plain)
                })
            }
        }
    }
}

/// A row with a letter and a name, and no more.
fn plain<'a>(
    (letter, letter_role): (&'static str, Role),
    name: String,
    name_role: Role,
) -> Shown<'a> {
    Shown {
        letter,
        letter_role,
        name,
        name_role,
        container: None,
        uses: None,
        gone: None,
    }
}

/// How much is `left` to decide of a part, after its title.
fn to_decide(left: ToSettle, in_full: bool) -> String {
    left.words(in_full)
        .map_or_else(String::new, |words| format!(" · {words}"))
}

/// Draws `words` in `role` from column `x` up to `end`, how much there is to
/// `decide` of what they're of, and how many changes that has. Short of room
/// the words are cut, and never the other two.
fn draw_counted(
    grid: &mut Grid,
    (x, line, end): (usize, usize, usize),
    [words, decide, count]: [&str; 3],
    (role, dim): (Role, bool),
    look: &Look<'_>,
) {
    let room = end.saturating_sub(x + 1 + decide.width() + count.width());
    let words = cut_right(words, room);
    let x = grid.put_str(x, line, end, &words, look.named(role, false));
    let x = grid.put_str(x, line, end, decide, look.style(Role::Warn, dim));
    grid.put_str(x, line, end, count, look.style(Role::Dim, false));
}

/// Draws a page's change: its file, and whether it's other code than was
/// read or written of.
fn draw_change(
    grid: &mut Grid,
    (line, end): (usize, usize),
    (mut shown, part, state): (Shown<'_>, &Part, State),
    placed: &Placed,
    look: &Look<'_>,
) {
    let change = part.change();
    let mut file = (change.what != What::File).then(|| placed.on.label(part));
    let says = match state {
        State::Changed => Some("changed since read"),
        State::Partly => Some("partly read"),
        State::Read | State::Unread => part.changed.then_some("changed since"),
    };
    if let Some(says) = says {
        // It matters more than the file, short of room.
        let name = 6 + shown.name.width() + 2 + says.width();
        file = file.filter(|file| name + file.width() < end);
        shown.uses = Some(says.to_owned());
    }
    draw_shown(
        grid,
        (4, line, end),
        &shown,
        file,
        look,
        state == State::Read,
    );
}

/// Draws the first row: whose the pages are, and since when, or once some
/// are read, how many are left.
fn draw_author(
    grid: &mut Grid,
    (line, end): (usize, usize),
    (by, progress): (&Walkthrough, Option<Progress>),
    look: &Look<'_>,
) {
    let agent = escape(by.agent.as_bytes());
    let mark = by.mark();
    let mark = mark.map_or(String::new(), |mark| format!(" · {mark}"));
    let when = match progress {
        Some(progress) => {
            let says = progress.says();
            let room = end.saturating_sub(2 + agent.width() + 3);
            match says.split_once(" · ") {
                Some((_, rest)) if says.width() > room => format!(" · {rest}"),
                _ => format!(" · {says}"),
            }
        }
        None => format!("{mark} · {}", age(&by.at, now())),
    };
    let x = grid.put_str(2, line, end, &agent, look.named(Role::Plain, false));
    grid.put_str(x, line, end, &when, look.style(Role::Dim, false));
}

fn last_name(path: &BStr) -> &BStr {
    let name = path.rsplit(|&b| b == b'/').next();
    name.unwrap_or_default().as_bstr()
}

/// The last `n` names of `path`, escaped.
fn near(path: &BStr, n: usize) -> String {
    let names: Vec<&[u8]> = path.split_str("/").collect();
    escape(&names[names.len().saturating_sub(n)..].join(&b'/'))
}
