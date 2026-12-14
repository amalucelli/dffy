//! The change outline with an agent's groups in place of its files: a row
//! saying who sorted the changes, each group with its changes under it, and
//! the changes in none of them, by file. A worker puts the changes in the
//! groups ([`SortJob`]), again whenever a file is read again or the groups
//! are others, so a frame only draws the rows on screen.
//!
//! The files' tree stays as it is meanwhile: the filter's matches are its.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use dffy_core::bstr::ByteSlice as _;
use dffy_core::document::Side;

use super::outline::{Held, Shown};
use super::{Item, Look, Tree, Under, draw_shown, fit_left, fit_right, letter, scrolled};
use crate::columns::Columns as _;
use crate::render::escape;
use crate::review::groups::{Entry as Change, Group, Groups, Sorted, What, Why};
use crate::review::model::text::{age, now, one_line};
use crate::review::session::plural;
use crate::term::Grid;
use crate::theme::{Role, Theme};
use crate::tui::comments::risk_role;
use crate::tui::view::Entry;
use crate::tui::worker::{Changed, SortJob};

/// The next [`SortJob::id`]: an answer for an outline turned off since is
/// never the next one's.
static NEXT_SORT: AtomicU64 = AtomicU64::new(0);

/// An agent's groups in the outline.
pub(super) struct Grouped {
    groups: Arc<Groups>,
    /// They show in place of the files, once the changes are in them.
    on: bool,
    placed: Option<Placed>,
    /// The groups unfolded: they start folded.
    open: Vec<Group>,
    /// `Not sorted` is unfolded.
    rest_open: bool,
    rows: Vec<Row>,
    selected: usize,
    /// What the selected row is of, to find it again as rows change.
    held: Option<Spot>,
    /// The first row shown.
    scroll: usize,
    /// They took the place of others, whose rows still show.
    others: bool,
    /// The file last looked for among the rows in vain.
    missed: Option<usize>,
    /// What a worker is to sort, when it was last asked to and as of which
    /// [`super::Outlines::given`].
    asking: Option<SortJob>,
    asked_at: Option<Instant>,
    asked: Option<u64>,
}

/// The changes as a worker put them in the groups.
struct Placed {
    files: Arc<Vec<Changed>>,
    /// Where each of `files` is in the list now, `None` once it isn't.
    now: Vec<Option<usize>>,
    sorted: Sorted,
    /// By change, its file among `files`, and that file's first change.
    of: Vec<(usize, usize)>,
    /// The files of each group's changes, ascending, as they are now.
    group_files: Vec<Vec<usize>>,
}

/// A row: changes by their index, groups by theirs in [`Sorted::groups`]
/// and changes in none by theirs in [`Sorted::rest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Who sorted the changes.
    Sorter,
    Group(usize),
    Change {
        group: usize,
        change: usize,
    },
    /// The heading of the changes in no group.
    Rest,
    /// The file of the change in no group at this index, the file's first,
    /// and that change itself when it's the whole file's.
    File(usize),
    Loose(usize),
}

impl Row {
    /// The group it is, or is in.
    fn group(self) -> Option<usize> {
        match self {
            Self::Group(group) | Self::Change { group, .. } => Some(group),
            Self::Sorter | Self::Rest | Self::File(_) | Self::Loose(_) => None,
        }
    }
}

/// What a row is of, to find it again as rows come and go.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    Sorter,
    Group(Group),
    Change(Change),
    Rest,
    /// The file of changes in no group, by one of them.
    File(Change),
}

impl Placed {
    fn new(files: Arc<Vec<Changed>>, sorted: Sorted, now: Vec<Option<usize>>) -> Self {
        let mut of = Vec::new();
        for (k, file) in files.iter().enumerate() {
            let first = of.len();
            of.extend(file.entries.iter().map(|_| (k, first)));
        }
        let mut placed = Self {
            files,
            now: Vec::new(),
            sorted,
            of,
            group_files: Vec::new(),
        };
        placed.locate(now);
        placed
    }

    /// The files are at `now` in the list.
    fn locate(&mut self, now: Vec<Option<usize>>) {
        self.now = now;
        self.group_files = (self.sorted.groups().iter())
            .map(|(_, changes)| {
                let mut files: Vec<usize> = changes.iter().filter_map(|&c| self.file(c)).collect();
                files.sort_unstable();
                files.dedup();
                files
            })
            .collect();
    }

    fn file(&self, change: usize) -> Option<usize> {
        self.now[self.of[change].0]
    }

    fn change(&self, change: usize) -> &Change {
        let (file, first) = self.of[change];
        &self.files[file].entries[change - first]
    }

    /// The changes there are.
    fn changes(&self) -> Range<usize> {
        0..self.of.len()
    }

    /// The lines of `change`, unless it's a whole file's.
    fn lines(&self, change: usize) -> Option<(Side, (usize, usize))> {
        let outline = self.files[self.of[change].0].outline.as_ref()?;
        let place = match self.change(change).what {
            What::Item(item) => &outline.items.get(item)?.place,
            What::Outside => outline.outside.first()?,
            What::File => return None,
        };
        Some((place.side, (place.lines.start, place.lines.end)))
    }

    fn item(&self, change: usize) -> Option<Item> {
        let file = self.file(change)?;
        Some(match self.lines(change) {
            Some((side, lines)) => Item::Under {
                file,
                at: Under::Change(side, lines),
            },
            None => Item::File(file),
        })
    }

    /// How many changes are in no group as they're new, or changed, since.
    fn since(&self) -> usize {
        (self.sorted.rest().iter())
            .filter(|(_, why)| *why == Why::Changed)
            .count()
    }
}

impl Grouped {
    fn new(groups: Arc<Groups>, on: bool) -> Self {
        Self {
            groups,
            on,
            placed: None,
            open: Vec::new(),
            rest_open: false,
            rows: Vec::new(),
            selected: 0,
            held: None,
            scroll: 0,
            others: false,
            missed: None,
            asking: None,
            asked_at: None,
            asked: None,
        }
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// The change row `row` is of, or the first of those under it.
    fn first_change(&self, row: Row) -> Option<usize> {
        let placed = self.placed.as_ref()?;
        match row {
            Row::Sorter | Row::Rest => None,
            Row::Group(group) => (placed.sorted.groups()[group].1.iter().copied())
                .find(|&change| placed.file(change).is_some()),
            Row::Change { change, .. } => Some(change),
            Row::File(at) | Row::Loose(at) => Some(placed.sorted.rest()[at].0),
        }
    }

    /// The file of the changes at row `row`, when they're all of one.
    fn file_at(&self, row: Row) -> Option<usize> {
        match row {
            Row::Group(_) => None,
            row => self.placed.as_ref()?.file(self.first_change(row)?),
        }
    }

    fn spot(&self, row: usize) -> Option<Spot> {
        let placed = self.placed.as_ref()?;
        let row = *self.rows.get(row)?;
        let change = self.first_change(row).map(|c| placed.change(c));
        Some(match row {
            Row::Sorter => Spot::Sorter,
            Row::Rest => Spot::Rest,
            Row::Group(group) => Spot::Group(placed.sorted.groups()[group].0.clone()),
            Row::File(_) if change.is_some_and(|c| c.what != What::File) => {
                Spot::File(change?.clone())
            }
            Row::Change { .. } | Row::File(_) | Row::Loose(_) => Spot::Change(change?.clone()),
        })
    }

    /// Which row is of `spot`.
    fn row_of(&self, spot: &Spot) -> Option<usize> {
        let placed = self.placed.as_ref()?;
        let of = |row: Row| self.first_change(row).map(|c| placed.change(c));
        self.rows.iter().position(|&row| match (row, spot) {
            (Row::Sorter, Spot::Sorter) | (Row::Rest, Spot::Rest) => true,
            (Row::Group(group), Spot::Group(held)) => placed.sorted.groups()[group].0 == *held,
            (Row::Change { .. } | Row::Loose(_), Spot::Change(held)) => {
                of(row).is_some_and(|change| change.is(held))
            }
            (Row::File(_), Spot::Change(held)) => {
                of(row).is_some_and(|c| c.what == What::File && c.is(held))
            }
            (Row::File(_), Spot::File(held)) => of(row).is_some_and(|c| c.path == held.path),
            _ => false,
        })
    }

    /// Unfolds what `held` is in. False when it's in nothing.
    fn unfold(&mut self, held: &Change) -> bool {
        let Some(placed) = &self.placed else {
            return false;
        };
        let Some(at) = placed.changes().find(|&c| placed.change(c).is(held)) else {
            return false;
        };
        match (placed.sorted.groups().iter()).find(|(_, changes)| changes.contains(&at)) {
            Some((group, _)) => self.open.push(group.clone()),
            None => self.rest_open = true,
        }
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
            // The first group, as `enter` on the row above asks again.
            self.selected = 1.min(last);
        } else if let Some(held) = self.held.take() {
            let mut row = self.row_of(&held);
            if row.is_none()
                && !filtered
                && let Spot::Change(change) = &held
                && self.unfold(change)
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
            // The first row isn't held for being the only one left: `enter`
            // there would ask again, unasked for.
            self.held = match self.spot(self.selected) {
                Some(Spot::Sorter) => Some(held),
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
        let mut rows = vec![Row::Sorter];
        let Some(placed) = &self.placed else {
            return rows;
        };
        let kept = |change: &usize| placed.file(*change).is_some_and(keeps);
        for (at, (group, changes)) in placed.sorted.groups().iter().enumerate() {
            let mut changes = changes.iter().copied().filter(kept).peekable();
            if changes.peek().is_none() {
                continue;
            }
            rows.push(Row::Group(at));
            if filtered || self.open.contains(group) {
                rows.extend(changes.map(|change| Row::Change { group: at, change }));
            }
        }
        let mut rest = (placed.sorted.rest().iter().enumerate())
            .filter(|(_, (change, _))| kept(change))
            .peekable();
        if rest.peek().is_some() {
            rows.push(Row::Rest);
        }
        if !(filtered || self.rest_open) {
            return rows;
        }
        let mut file = None;
        for (at, &(change, _)) in rest {
            if file.replace(placed.of[change].0) != Some(placed.of[change].0) {
                rows.push(Row::File(at));
                if placed.change(change).what == What::File {
                    continue;
                }
            }
            rows.push(Row::Loose(at));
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

    /// The first row was gone to: it isn't the one selected for want of
    /// others.
    fn on_sorter(&self) -> bool {
        self.held == Some(Spot::Sorter)
    }

    fn item(&self) -> Option<Item> {
        let placed = self.placed.as_ref()?;
        match *self.rows.get(self.selected)? {
            Row::Sorter => self.on_sorter().then_some(Item::Sorter),
            Row::Rest => Some(Item::Dir {
                open: self.rest_open,
            }),
            row @ Row::Group(group) => {
                let first = self.first_change(row)?;
                Some(Item::Group {
                    open: self.open.contains(&placed.sorted.groups()[group].0),
                    file: placed.file(first)?,
                    line: placed.lines(first).map(|(side, (line, _))| (side, line)),
                })
            }
            Row::File(at) => placed.file(placed.sorted.rest()[at].0).map(Item::File),
            row @ (Row::Change { .. } | Row::Loose(_)) => placed.item(self.first_change(row)?),
        }
    }

    /// Whether the selected row is of `file`, among others or alone.
    fn is_on_file(&self, file: usize) -> bool {
        let (Some(&row), Some(placed)) = (self.rows.get(self.selected), &self.placed) else {
            return false;
        };
        match row {
            Row::Group(group) => placed.group_files[group].binary_search(&file).is_ok(),
            row => self.file_at(row) == Some(file),
        }
    }

    /// The row of `file`: in the selected row's group if it's there, else
    /// the first, else the folded one it's under.
    fn row_for(&self, file: usize) -> Option<usize> {
        let placed = self.placed.as_ref()?;
        let group = self.rows.get(self.selected).and_then(|row| row.group());
        let of = |row: Row| self.file_at(row) == Some(file);
        let find = |is: &dyn Fn(Row) -> bool| self.rows.iter().position(|&row| is(row));
        find(&|row| group.is_some() && row.group() == group && of(row))
            .or_else(|| find(&of))
            .or_else(|| {
                find(&|row| {
                    matches!(row, Row::Group(g) if placed.group_files[g].binary_search(&file).is_ok())
                })
            })
            .or_else(|| {
                let rest = placed.sorted.rest();
                let loose = rest.iter().any(|(c, _)| placed.file(*c) == Some(file));
                find(&|row| loose && row == Row::Rest)
            })
    }
}

impl Tree {
    /// The groups, while they show in place of the files.
    fn shown_groups(&self) -> Option<&Grouped> {
        let groups = self.outline.as_ref()?.groups.as_ref()?;
        (groups.on && groups.placed.is_some()).then_some(groups)
    }

    fn shown_groups_mut(&mut self) -> Option<&mut Grouped> {
        let groups = self.outline.as_mut()?.groups.as_mut()?;
        (groups.on && groups.placed.is_some()).then_some(groups)
    }

    /// Whether the outline shows an agent's groups in place of its files.
    pub(in crate::tui) fn grouped(&self) -> bool {
        self.shown_groups().is_some()
    }

    /// Takes the groups the outline has from now on, shown in place of its
    /// files when `on`. Returns whether that's anything new.
    pub(in crate::tui) fn set_groups(&mut self, groups: Option<&Arc<Groups>>, on: bool) -> bool {
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let Some(groups) = groups else {
            return outline.groups.take().is_some();
        };
        match &mut outline.groups {
            Some(had) if Arc::ptr_eq(&had.groups, groups) => {
                std::mem::replace(&mut had.on, on) != on
            }
            had => {
                let before = had.take();
                let mut new = Grouped::new(Arc::clone(groups), on);
                // Those from before show until the changes are in these.
                if let Some(before) = before {
                    (new.placed, new.rows, new.held) = (before.placed, before.rows, before.held);
                    (new.selected, new.scroll) = (before.selected, before.scroll);
                    new.others = true;
                }
                *had = Some(new);
                true
            }
        }
    }

    /// For the benchmarks: puts the changes read in `n` groups.
    pub(in crate::tui) fn deal(&mut self, n: usize) {
        let files = self.outline.as_ref().map(|o| o.changed());
        let changes = files.iter().flatten().flat_map(|f| f.entries.iter());
        let groups = Arc::new(Groups::dealt(changes, n));
        self.set_groups(Some(&groups), true);
    }

    /// Asks for the changes in the groups, if need be, for
    /// [`Tree::sort_job`] to give.
    pub(super) fn ask_sort(&mut self) {
        let Some(outline) = &mut self.outline else {
            return;
        };
        let given = outline.given();
        let due = (outline.groups.as_ref()).is_some_and(|g| {
            g.on && g.asking.is_none() && g.asked != Some(given) && outline.settled(g.asked_at)
        });
        if !due {
            return;
        }
        let files = outline.changed();
        if let Some(groups) = outline.groups.as_mut().filter(|_| !files.is_empty()) {
            groups.asked = Some(given);
            groups.asked_at = Some(Instant::now());
            groups.asking = Some(SortJob {
                id: NEXT_SORT.fetch_add(1, Ordering::Relaxed),
                groups: Arc::clone(&groups.groups),
                files: Arc::new(files),
            });
        }
    }

    /// The work that puts the changes in the groups, until it's done.
    pub(in crate::tui) fn sort_job(&self) -> Option<SortJob> {
        let groups = self.outline.as_ref()?.groups.as_ref()?;
        groups.asking.clone().filter(|_| groups.on)
    }

    /// Takes the answer of [`Tree::sort_job`] `id`. The selection stays on
    /// its change. The first time it's on the group with changes of `file`,
    /// else on the first. Returns whether that put it on a group.
    pub(in crate::tui) fn sorted(&mut self, id: u64, sorted: Sorted, file: usize) -> bool {
        let height = self.height;
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let Some(job) = (outline.groups.as_mut()).and_then(|g| g.asking.take_if(|j| j.id == id))
        else {
            return false;
        };
        let now = outline.places(&job.files);
        let all_read = outline.left().is_none();
        let Some(groups) = &mut outline.groups else {
            return false;
        };
        let anchor = groups.anchor(height);
        let before = groups.held.clone();
        let others = std::mem::take(&mut groups.others);
        groups.placed = Some(Placed::new(job.files, sorted, now));
        self.list_groups(anchor);
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        if groups.held.is_none() {
            // Once the file is read: until then nothing is held.
            let row = match groups.row_for(file) {
                Some(row) if groups.rows[row] != Row::Rest => row,
                None if !all_read => return false,
                _ => groups.selected,
            };
            if groups.rows[row] == Row::Sorter {
                return false;
            }
            groups.select(row, height);
        } else if !others || groups.held == before {
            return false;
        }
        matches!(groups.rows[groups.selected], Row::Group(_))
    }

    /// The files are others, or at other places.
    pub(super) fn relocate_groups(&mut self) {
        let height = self.height;
        let Some(outline) = &mut self.outline else {
            return;
        };
        let Some(files) = (outline.groups.as_ref()).and_then(|g| Some(&g.placed.as_ref()?.files))
        else {
            return;
        };
        let now = outline.places(files);
        let Some(groups) = &mut outline.groups else {
            return;
        };
        let anchor = groups.anchor(height);
        if let Some(placed) = &mut groups.placed {
            placed.locate(now);
        }
        self.list_groups(anchor);
    }

    /// Lists the groups' rows again, `anchor`'s staying where it was.
    fn list_groups(&mut self, anchor: Option<(usize, Spot)>) {
        // For the filter's matches.
        self.refresh();
        let (filtered, hits, height) = (self.filtered(), &self.hits, self.height);
        let keeps =
            |file: usize| !filtered || hits.get(file).is_some_and(|hit: &Option<_>| hit.is_some());
        if let Some(groups) = self.outline.as_mut().and_then(|o| o.groups.as_mut()) {
            groups.list((&keeps, filtered), (anchor, height));
        }
    }

    /// [`Tree::list_groups`], the selection or the first row shown staying
    /// where it was.
    pub(super) fn relist_groups(&mut self) {
        let height = self.height;
        let Some(groups) = self.shown_groups() else {
            return;
        };
        let anchor = groups.anchor(height);
        self.list_groups(anchor);
    }

    /// The group selected, or that a change of is, when `file` has some of
    /// it, and whose it is.
    pub(in crate::tui) fn group_on(&self, file: usize) -> Option<(&Groups, &Group)> {
        let groups = self.shown_groups()?;
        let at = groups.rows.get(groups.selected)?.group()?;
        let placed = groups.placed.as_ref()?;
        placed.group_files[at].binary_search(&file).ok()?;
        Some((&groups.groups, &placed.sorted.groups()[at].0))
    }

    /// Whether a group is selected, rather than a change in one.
    pub(in crate::tui) fn on_group(&self) -> bool {
        (self.shown_groups()).is_some_and(|g| matches!(g.rows.get(g.selected), Some(Row::Group(_))))
    }

    /// What the groups' row selected is.
    pub(super) fn group_item(&self) -> Option<Item> {
        self.shown_groups()?.item()
    }

    /// Selects the groups' row `by` further, as far as there are rows; false
    /// when they don't show.
    pub(super) fn step_groups(&mut self, by: isize) -> bool {
        let height = self.height;
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        let row = groups.selected.saturating_add_signed(by);
        let row = row.min(groups.rows.len() - 1);
        // A key that goes nowhere, or the filter's, chooses nothing.
        let held = (row == groups.selected && by >= 0).then(|| groups.held.clone());
        groups.select(row, height);
        if let Some(held) = held {
            groups.held = held;
        }
        true
    }

    /// Selects the groups' row at line `y` of the panel; `None` when they
    /// don't show, else whether there's one.
    pub(super) fn click_groups(&mut self, y: usize) -> Option<bool> {
        let height = self.height;
        let groups = self.shown_groups_mut()?;
        let row = groups.scroll + y;
        let there = row < groups.rows.len() && y < height;
        if there {
            groups.select(row, height);
        }
        Some(there)
    }

    /// Scrolls the groups; false when they don't show.
    pub(super) fn scroll_groups(&mut self, by: isize) -> bool {
        let height = self.height;
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        groups.scroll = groups.scroll.saturating_add_signed(by);
        groups.clamp_scroll(height);
        true
    }

    pub(super) fn groups_scroll(&self) -> Option<usize> {
        self.shown_groups().map(|g| g.scroll)
    }

    /// Folds or unfolds the group selected, or those in none; false when
    /// the groups don't show.
    pub(super) fn fold_group(&mut self, open: bool) -> bool {
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        match groups.spot(groups.selected) {
            Some(Spot::Group(group)) => {
                groups.open.retain(|g| *g != group);
                groups.open.extend(open.then_some(group));
            }
            Some(Spot::Rest) => groups.rest_open = open,
            _ => return true,
        }
        self.relist_groups();
        true
    }

    /// Selects what the groups' row selected is under; false when they
    /// don't show.
    pub(super) fn group_parent(&mut self) -> bool {
        let height = self.height;
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        let above = |is: fn(Row) -> bool| {
            groups.rows[..groups.selected]
                .iter()
                .rposition(|&row| is(row))
        };
        let parent = match groups.rows.get(groups.selected) {
            Some(Row::Change { .. }) => above(|row| matches!(row, Row::Group(_))),
            Some(Row::Loose(_)) => above(|row| matches!(row, Row::File(_))),
            Some(Row::File(_)) => above(|row| row == Row::Rest),
            Some(Row::Sorter | Row::Group(_) | Row::Rest) | None => None,
        };
        if let Some(row) = parent {
            groups.select(row, height);
        }
        true
    }

    /// Selects a row of `file`, unless one is or the groups have the
    /// `keys`; false when the groups don't show.
    pub(super) fn follow_groups(&mut self, file: usize, keys: bool) -> bool {
        let height = self.height;
        let Some(groups) = self.shown_groups_mut() else {
            return false;
        };
        if !keys && groups.missed != Some(file) && !groups.is_on_file(file) {
            match groups.row_for(file) {
                Some(row) => groups.select(row, height),
                None => groups.missed = Some(file),
            }
        }
        true
    }

    /// The files of the groups' rows `rows`, when the groups show.
    pub(super) fn group_rows_files(&self, rows: Range<usize>) -> Option<Vec<usize>> {
        let groups = self.shown_groups()?;
        let end = rows.end.min(groups.rows.len());
        let rows = &groups.rows[rows.start.min(end)..end];
        let mut files: Vec<usize> = rows.iter().filter_map(|&row| groups.file_at(row)).collect();
        files.dedup();
        Some(files)
    }

    /// The definition selected in the groups: its file, its name and where
    /// it is.
    pub(super) fn group_definition(&self) -> Option<(usize, String, Side, Range<usize>)> {
        let groups = self.shown_groups()?;
        let placed = groups.placed.as_ref()?;
        let change = match *groups.rows.get(groups.selected)? {
            Row::Change { change, .. } => change,
            Row::Loose(at) => placed.sorted.rest()[at].0,
            _ => return None,
        };
        let What::Item(item) = placed.change(change).what else {
            return None;
        };
        let outline = placed.files[placed.of[change].0].outline.as_ref()?;
        let item = outline.items.get(item)?;
        let place = &item.place;
        let name = item.id.name.to_string();
        Some((placed.file(change)?, name, place.side, place.lines.clone()))
    }

    /// The change selected in the groups, as [`super::Outlines::place`] finds
    /// it.
    pub(super) fn group_change(&self) -> Option<Held> {
        let groups = self.shown_groups()?;
        let placed = groups.placed.as_ref()?;
        let change = match *groups.rows.get(groups.selected)? {
            Row::Change { change, .. } => change,
            Row::Loose(at) => placed.sorted.rest()[at].0,
            _ => return None,
        };
        match placed.change(change).what {
            What::Item(item) => {
                let outline = placed.files[placed.of[change].0].outline.as_ref()?;
                Some(Held::Item(outline.items.get(item)?.id.clone()))
            }
            What::Outside => Some(Held::Outside),
            What::File => None,
        }
    }

    /// What the status bar says of the groups' row selected.
    pub(super) fn group_note(&self) -> Option<String> {
        let groups = self.shown_groups()?;
        let placed = groups.placed.as_ref()?;
        let agent = escape(groups.groups.agent.as_bytes());
        match *groups.rows.get(groups.selected)? {
            Row::Sorter => {
                let when = age(&groups.groups.at, now());
                let since = match placed.since() {
                    0 => String::new(),
                    n => format!(" · {} since in no group", plural(n, "change")),
                };
                let again = if groups.on_sorter() {
                    " · enter asks again"
                } else {
                    ""
                };
                Some(format!("sorted by {agent} {when}{since}{again}"))
            }
            Row::Group(group) => {
                let group = &placed.sorted.groups()[group].0;
                let title = one_line(&group.title);
                Some(format!("{} risk · {title}", group.risk.name()))
            }
            Row::Change { change, .. } => {
                let What::Item(item) = placed.change(change).what else {
                    return None;
                };
                let outline = placed.files[placed.of[change].0].outline.as_ref()?;
                (self.outline.as_ref()?).item_uses(placed.file(change)?, outline, item)
            }
            Row::Rest => None,
            Row::File(at) | Row::Loose(at) => Some(match placed.sorted.rest()[at].1 {
                Why::LeftOut => format!("{agent} put it in no group"),
                Why::NotSent => format!("{agent} wasn't sent its code"),
                Why::Changed => format!("new or changed since {agent} sorted"),
            }),
        }
    }

    /// Draws the groups' rows in columns `1..end`, from screen line `top`.
    pub(super) fn draw_groups(
        &self,
        grid: &mut Grid,
        (top, end): (usize, usize),
        files: &[Entry],
        (theme, focused): (&Theme, bool),
    ) {
        let Some(groups) = self.shown_groups() else {
            return;
        };
        for y in groups.scroll..(groups.scroll + self.height).min(groups.rows.len()) {
            let line = top + y - groups.scroll;
            let selected = (y == groups.selected).then_some(focused);
            let look = Look { theme, selected };
            look.fill(grid, line, end);
            self.draw_group_row(grid, (line, end), (groups, y), files, &look);
        }
    }

    fn draw_group_row(
        &self,
        grid: &mut Grid,
        (line, end): (usize, usize),
        (groups, y): (&Grouped, usize),
        files: &[Entry],
        look: &Look<'_>,
    ) {
        let Some(placed) = &groups.placed else {
            return;
        };
        let row = groups.rows[y];
        let dim = (groups.file_at(row).and_then(|file| files.get(file))).is_some_and(Entry::viewed);
        let fold = |grid: &mut Grid, open: bool| {
            let glyph = if open { "▼ " } else { "▶ " };
            grid.put_str(2, line, end, glyph, look.style(Role::Dim, false))
        };
        // Short of room the words are cut, never the count.
        let counted = |grid: &mut Grid, x: usize, words: &str, n: usize, role: Role| {
            let count = format!(" ({n})");
            let room = end.saturating_sub(x + 1 + count.len());
            let x = grid.put_str(
                x,
                line,
                end,
                &fit_right(words, room),
                look.named(role, false),
            );
            grid.put_str(x, line, end, &count, look.style(Role::Dim, false));
        };
        match row {
            Row::Sorter => {
                let agent = escape(groups.groups.agent.as_bytes());
                let when = format!(" · {}", age(&groups.groups.at, now()));
                let x = grid.put_str(2, line, end, &agent, look.named(Role::Plain, false));
                let x = grid.put_str(x, line, end, &when, look.style(Role::Dim, false));
                if placed.since() > 0 {
                    let since = format!(" · {} changed", placed.since());
                    grid.put_str(x, line, end, &since, look.style(Role::Warn, false));
                }
            }
            Row::Group(at) => {
                let (group, changes) = &placed.sorted.groups()[at];
                let x = fold(grid, groups.open.contains(group) || self.filtered());
                let risk = look.style(risk_role(group.risk), false);
                let x = grid.put_str(x, line, end, group.risk.name(), risk) + 1;
                let title = one_line(&group.title);
                counted(grid, x, &title, changes.len(), Role::Plain);
            }
            Row::Rest => {
                let x = fold(grid, groups.rest_open || self.filtered());
                counted(grid, x, "Not sorted", placed.sorted.rest().len(), Role::Dim);
            }
            Row::Change { change, .. } => {
                // Named where the row above doesn't say it.
                let above = groups.rows[..y].last();
                let same = above.is_some_and(|&above| {
                    matches!(above, Row::Change { .. })
                        && groups.file_at(above) == groups.file_at(row)
                });
                if let Some(shown) = self.change_shown(placed, change, files) {
                    let file = (!same && placed.change(change).what != What::File)
                        .then(|| file_name(placed.change(change)));
                    draw_shown(grid, (4, line, end), &shown, file, look, dim);
                }
            }
            Row::File(at) => {
                let (change, why) = placed.sorted.rest()[at];
                let path = escape(&placed.change(change).path);
                let whole = placed.change(change).what == What::File;
                let why = if whole { said(why) } else { "" };
                let room = end.saturating_sub(7 + why.width() + usize::from(whole));
                let (letter, role) = (placed.file(change).and_then(|file| files.get(file)))
                    .map_or(("·", Role::Dim), letter);
                grid.put_str(4, line, end, letter, look.style(role, dim));
                let name = fit_left(&path, room);
                let x = grid.put_str(6, line, end, &name, look.named(Role::Plain, dim));
                grid.put_str(x + 1, line, end, why, look.style(Role::Dim, dim));
            }
            Row::Loose(at) => {
                let (change, why) = placed.sorted.rest()[at];
                if let Some(mut shown) = self.change_shown(placed, change, files) {
                    shown.uses = Some(said(why).to_owned());
                    draw_shown(grid, (6, line, end), &shown, None, look, dim);
                }
            }
        }
    }

    /// How a change reads.
    fn change_shown<'a>(
        &'a self,
        placed: &'a Placed,
        change: usize,
        files: &[Entry],
    ) -> Option<Shown<'a>> {
        let plain = |letter, letter_role, name, name_role| Shown {
            letter,
            letter_role,
            name,
            name_role,
            container: None,
            uses: None,
            gone: None,
        };
        let file = placed.file(change)?;
        match placed.change(change).what {
            What::Item(item) => {
                let outline = placed.files[placed.of[change].0].outline.as_ref()?;
                self.outline.as_ref()?.item_shown(file, outline, item)
            }
            What::Outside => {
                let name = "other lines".to_owned();
                Some(plain("·", Role::Dim, name, Role::Dim))
            }
            What::File => {
                let (letter, role) = letter(files.get(file)?);
                let change = placed.change(change);
                let folder = change.path.rfind_byte(b'/');
                Some(Shown {
                    uses: folder.map(|end| escape(&change.path[..end])),
                    ..plain(letter, role, file_name(change), Role::Plain)
                })
            }
        }
    }
}

/// Why a change is in no group, as its row says it.
fn said(why: Why) -> &'static str {
    match why {
        Why::LeftOut => "left out",
        Why::NotSent => "not sent",
        Why::Changed => "changed",
    }
}

fn file_name(change: &Change) -> String {
    let name = change.path.rsplit(|&b| b == b'/').next();
    escape(name.unwrap_or_default())
}
