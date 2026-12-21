//! The file tree beside the diff: directories that collapse, chains of
//! single-child directories shown as one row, a status letter and line
//! counts per file, in a bordered panel titled with the totals.
//!
//! It grows as files stream in and is rebuilt when the list is replaced.
//! Rows are flattened once per change to the tree, not per frame, and only
//! the rows on screen are drawn. Children keep git's path order, the
//! document's order, so moving down the tree moves down the diff.
//!
//! Nothing here reflows as counts arrive: the counts column has one width
//! for every row, and names are cut to fit it whether or not their own
//! counts are known. The column changes width once, when every file is
//! counted.
//!
//! It turns into the change outline and back ([`Tree::set_outline`]): its
//! code files come first, tests, docs and other files in groups below, and
//! a file opens to the definitions it changes. The pages of a walkthrough
//! can take the files' place ([`Tree::set_pages`]).

mod outline;
mod pages;

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use dffy_core::bstr::{BStr, BString, ByteSlice};
use dffy_core::document::{Counts, Side};
use dffy_core::outline::{Group, Id};
use dffy_core::view::Attributes;

pub(super) use self::outline::Held;
use self::outline::{Outlines, Shown};
pub(super) use self::pages::{
    Has, LensOf, Marked, Pages, PagesHeld, Placing, Progress, READ_SIGN, Seen, ToSettle,
};
use super::comments::look_role;
use super::fuzzy;
use super::picker::Paths;
use super::uses::{Answer, Links};
use super::view::Entry;
use super::worker::{Changed, Read, UsesJob};
use crate::columns::Columns as _;
use crate::render::{escape, stat};
use crate::review::groups;
use crate::review::groups::read::{ReadMarks, State};
use crate::review::model::Comments;
use crate::review::session::plural;
use crate::term::Grid;
use crate::theme::{Role, Style, Theme};

const ROOT: usize = 0;
/// Rows kept between the selection and the panel's top or bottom edge.
const SCROLLOFF: usize = 3;
/// Digits each count reserves until every file is counted, so the column
/// doesn't widen as counts stream in.
const PLACEHOLDER_DIGITS: usize = 3;
/// Larger counts are shown in thousands.
const MAX_DIGITS: usize = 5;

/// For the benchmarks: [`Tree::bench`].
pub(crate) fn bench_all_files(paths: &Arc<Paths>, files: &[Entry], open: Option<&[u8]>) -> usize {
    Tree::bench(paths, files, open)
}

/// Columns for the panel, borders included: just over a quarter of the
/// screen.
pub(super) fn width(total: usize) -> usize {
    (total * 28 / 100).clamp(24, 60)
}

struct Node {
    name: Box<[u8]>,
    parent: usize,
    kind: Kind,
}

enum Kind {
    Dir {
        children: Vec<usize>,
        open: bool,
    },
    File(usize),
    /// In the all-files mode, a file the diff doesn't list: its place in
    /// the version's list of files ([`AllFiles::paths`]).
    Path(usize),
    /// A commit of a piped log, at the top level in input order, holding
    /// its files' tree; `entry` is its own entry in the document.
    Commit {
        entry: usize,
        children: Vec<usize>,
        open: bool,
    },
    /// The review's conversation, the document's page: the first row,
    /// outside the root's children, which keep git's order.
    Page(usize),
    /// A top-level group of files of one kind, holding their tree, its row
    /// counting them; shown only while there are files outside the diff
    /// (see [`Section`]).
    Section {
        section: Section,
        children: Vec<usize>,
        open: bool,
        files: usize,
    },
}

/// The kinds of file the tree keeps apart, in the order they show: the
/// diff's files, untracked ones among them, then those opened outside it.
/// The diff's files are at the top level until a file outside it is
/// opened; then each kind has its group. The files of a commit's tree go
/// under the commit instead.
///
/// In the outline the diff's tests, docs and other files have groups too,
/// and its code has none, which the group's heading would call all that
/// changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Section {
    Changed,
    /// The outline's.
    Tests,
    /// The outline's.
    Docs,
    /// The outline's.
    Other,
    /// Files the diff doesn't list, shown whole
    /// ([`Source::Unchanged`](dffy_core::document::Source::Unchanged)).
    Unlisted,
}

impl Section {
    pub(super) fn of(entry: &Entry) -> Self {
        if entry.is_unchanged() {
            Self::Unlisted
        } else {
            Self::Changed
        }
    }

    /// The outline's section for files of `group`.
    fn outlined(group: Group) -> Self {
        match group {
            Group::Code => Self::Changed,
            Group::Tests => Self::Tests,
            Group::Docs => Self::Docs,
            Group::Other => Self::Other,
        }
    }

    /// One only the outline has: it starts folded, and its folders fold
    /// apart from those of their path elsewhere.
    fn in_outline(self) -> bool {
        matches!(self, Self::Tests | Self::Docs | Self::Other)
    }

    /// Its row's words, and its name among collapsed paths.
    fn label(self) -> &'static str {
        match self {
            Self::Changed => "Changed in this diff",
            Self::Tests => "Tests",
            Self::Docs => "Docs",
            Self::Other => "Other files",
            Self::Unlisted => "Not in this diff",
        }
    }
}

/// The status letter of `entry`'s row; a file with no changes has a dot.
pub(super) fn letter(entry: &Entry) -> (&'static str, Role) {
    if entry.is_unchanged() {
        ("·", Role::Dim)
    } else {
        stat::status_letter(entry.status())
    }
}

impl Node {
    fn children(&self) -> &[usize] {
        match &self.kind {
            Kind::Dir { children, .. }
            | Kind::Commit { children, .. }
            | Kind::Section { children, .. } => children,
            Kind::File(_) | Kind::Path(_) | Kind::Page(_) => &[],
        }
    }

    fn children_mut(&mut self) -> Option<&mut Vec<usize>> {
        match &mut self.kind {
            Kind::Dir { children, .. }
            | Kind::Commit { children, .. }
            | Kind::Section { children, .. } => Some(children),
            Kind::File(_) | Kind::Path(_) | Kind::Page(_) => None,
        }
    }

    fn is_dir(&self) -> bool {
        matches!(self.kind, Kind::Dir { .. })
    }

    /// git's order: a directory sorts as its name followed by `/`.
    fn cmp_key(&self, name: &[u8], dir: bool) -> Ordering {
        let slash = |d: bool| d.then_some(&b'/');
        self.name
            .iter()
            .chain(slash(self.is_dir()))
            .cmp(name.iter().chain(slash(dir)))
    }
}

#[derive(Debug, Clone, Copy)]
struct Row {
    /// The file, or the deepest directory of a chain.
    node: usize,
    /// The first directory of a chain; `node` otherwise.
    top: usize,
    depth: u32,
    /// Which row under the file, from 1; `None` for the file's own. Kept
    /// small: every file of the tree has a row.
    line: Option<NonZeroU32>,
}

impl Row {
    /// Its place among the rows under its file, when it's one of those.
    fn under(self) -> Option<usize> {
        self.line.map(|n| n.get() as usize - 1)
    }
}

/// What a row is of, to find it again as rows come and go: its node, and
/// which of the rows under the file it is when it's one of those.
struct Spot {
    node: usize,
    held: Option<Held>,
}

/// A [`Spot`] as a tree built anew finds it, its nodes being others.
struct Named {
    path: BString,
    dir: bool,
    held: Option<Held>,
}

/// Where a tree is: its selected row, and the first it shows.
pub(super) struct Here {
    named: Option<Named>,
    scroll: usize,
}

/// What a row under an open file of the outline is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Under {
    /// A change, at this side's lines from this one to before that.
    Change(Side, (usize, usize)),
    /// What the rest of the file's changes are under.
    More,
    /// What the file's tests are under.
    Tests,
    /// Why no changes are listed, or some may not be.
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    File(usize),
    /// A row under file `file`, open in the outline.
    Under {
        file: usize,
        at: Under,
    },
    /// A file the diff doesn't list, in the all-files mode (see
    /// [`Tree::all_path`]).
    Path(usize),
    Dir {
        open: bool,
    },
    /// A commit's row; `file` is its entry.
    Commit {
        file: usize,
        open: bool,
    },
    /// The row saying who wrote the walkthrough.
    Author,
    /// Code of a page that the change leaves alone ([`Tree::beside`]).
    Beside,
    /// A page of a walkthrough: its first change's file, and the first of
    /// its lines there.
    Page {
        open: bool,
        file: usize,
        line: Option<(Side, usize)>,
    },
}

/// Totals over every file, for the title and the counts column.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Totals {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    max_added: usize,
    max_removed: usize,
    /// Every file has counts.
    complete: bool,
}

impl Totals {
    pub(super) fn of(files: &[Entry], listing: bool) -> Self {
        let mut t = Self {
            complete: !listing,
            ..Self::default()
        };
        for e in files.iter().filter(|e| !e.is_commit()) {
            t.files += 1;
            match e.counts() {
                Some(c) => {
                    t.added += c.added;
                    t.removed += c.removed;
                    t.max_added = t.max_added.max(c.added);
                    t.max_removed = t.max_removed.max(c.removed);
                }
                None => t.complete = false,
            }
        }
        t
    }

    /// The digits each side of the counts column holds: a fixed placeholder
    /// until every file is counted, whatever has arrived, then what the
    /// largest count needs. The column changes width at most once.
    fn digits(&self) -> (usize, usize) {
        if !self.complete {
            return (PLACEHOLDER_DIGITS, PLACEHOLDER_DIGITS);
        }
        let digits = |n: usize| (n.max(1).ilog10() as usize + 1).min(MAX_DIGITS);
        (digits(self.max_added), digits(self.max_removed))
    }
}

/// Where a file row's counts go, between the name starting at column `x`
/// and the panel's edge `end`: the column they start at, and each count's
/// text, role and column. Every row puts them in the same two columns, as
/// `git --stat` does: additions right-aligned in the first, deletions in
/// the second, each as wide as the [`Totals::digits`] it reserves; a
/// number wider than that is shortened (12345 to 12k) in place. Names end
/// before the column; they never push it. A zero count is left out, its
/// cells kept and in the row's style, so a selected row shows no colored
/// gap.
fn place_counts(
    counts: Option<Counts>,
    (x, end): (usize, usize),
    totals: &Totals,
) -> (usize, Vec<(String, Role, usize)>) {
    let (a, r) = totals.digits();
    let stats_x = end.saturating_sub(a + r + 4).max(x);
    let Some(Counts { added, removed }) = counts else {
        return (stats_x, Vec::new());
    };
    let placed = [
        ('+', added, a, Role::Added, stats_x),
        ('-', removed, r, Role::Removed, stats_x + a + 2),
    ]
    .into_iter()
    .filter(|&(_, n, ..)| n > 0)
    .map(|(sign, n, digits, role, at)| {
        let text = short(sign, n, digits);
        let pad = (digits + 1).saturating_sub(text.chars().count());
        (text, role, at + pad)
    })
    .collect();
    (stats_x, placed)
}

/// The columns each of the outline's counts takes: a letter and two digits
/// after a blank, which a third takes.
const MARK_COLUMNS: usize = 4;

/// In place of the counts of a file whose outline couldn't be read.
const NO_OUTLINE: &str = "–";

/// What the title starts with where it says the way back to the overview.
const OVERVIEW: &str = " Overview";

/// The least room what a row says of its uses is cut to.
const MIN_USES: usize = 5;

/// Where an outline row's counts of new, changed and removed definitions
/// go, as [`place_counts`] places a file's lines, by the letters and the
/// roles of their rows.
fn place_marks(
    counts: Option<[usize; 3]>,
    (x, end): (usize, usize),
) -> (usize, Vec<(String, Role, usize)>) {
    const MARKS: [(char, Role); 3] = [('A', Role::Added), ('M', Role::Warn), ('D', Role::Removed)];
    let stats_x = (end.saturating_sub(MARKS.len() * MARK_COLUMNS + 1)).max(x);
    let placed = (MARKS.into_iter().zip(counts.unwrap_or_default()))
        .enumerate()
        .filter(|(_, (_, n))| *n > 0)
        .map(|(i, ((letter, role), n))| {
            let text = short(letter, n, MARK_COLUMNS - 1);
            let pad = MARK_COLUMNS.saturating_sub(text.chars().count());
            (text, role, stats_x + i * MARK_COLUMNS + pad)
        })
        .collect();
    (stats_x, placed)
}

/// The first row shown for `row` to be [`SCROLLOFF`] rows from the edges of
/// a panel of `height` rows, scrolling it only as far as that takes from
/// `scroll`.
fn scrolled(scroll: usize, row: usize, height: usize) -> usize {
    let margin = SCROLLOFF.min(height.saturating_sub(1) / 2);
    if row < scroll + margin {
        row.saturating_sub(margin)
    } else if row + margin >= scroll + height {
        row + margin + 1 - height
    } else {
        scroll
    }
}

/// How a row's parts are drawn: a selected one (`Some`, whether the tree has
/// the keys) takes the theme's selection background, its name in bold.
struct Look<'a> {
    theme: &'a Theme,
    selected: Option<bool>,
}

impl Look<'_> {
    /// The row's background on screen line `line`, up to column `end`.
    fn fill(&self, grid: &mut Grid, line: usize, end: usize) {
        if let Some(focused) = self.selected {
            grid.fill(1, line, end, self.theme.selected(Style::PLAIN, focused));
        }
    }

    fn style(&self, role: Role, dim: bool) -> Style {
        let style = self.theme.style(if dim { Role::Dim } else { role });
        (self.selected).map_or(style, |focused| self.theme.selected(style, focused))
    }

    /// The style of the row's name.
    fn named(&self, role: Role, dim: bool) -> Style {
        let mut style = self.style(role, dim);
        if self.selected.is_some() {
            style.attributes |= Attributes::BOLD;
        }
        style
    }
}

/// `shown` in columns `x..end` of screen line `line`, with `file`, where
/// it is, after its name.
fn draw_shown(
    grid: &mut Grid,
    (x, line, end): (usize, usize, usize),
    shown: &Shown,
    file: Option<&str>,
    look: &Look,
    dim: bool,
) {
    let mark = look.style(shown.letter_role, dim);
    grid.put_str(x, line, end, shown.letter, mark);
    let x = x + 2;
    let name = cut_right(&shown.name, end.saturating_sub(x + 1));
    let mut x = grid.put_str(x, line, end, &name, look.named(shown.name_role, dim)) + 1;
    if let Some(gone) = &shown.gone {
        let room = end.saturating_sub(x + 1);
        let text = cut_right(gone, room);
        x = grid.put_str(x, line, end, &text, look.style(Role::Removed, dim)) + 1;
    }
    let container = shown.container.map(|c| escape(c.as_bytes()));
    let texts = [file, container.as_deref(), shown.uses.as_deref()];
    for text in texts.into_iter().flatten() {
        // Less says nothing.
        let room = end.saturating_sub(x + 1);
        if room < MIN_USES.min(text.width()) {
            break;
        }
        let text = cut_right(text, room);
        x = grid.put_str(x, line, end, &text, look.style(Role::Dim, dim)) + 1;
    }
}

/// What the outline's marks mean, the rarest first, in columns `x..end` of
/// screen line `line`, as far as they fit.
fn draw_legend(grid: &mut Grid, (x, line, end): (usize, usize, usize), theme: &Theme) {
    let marks = [
        ("b", Role::Warn, "body"),
        ("m", Role::Warn, "changed"),
        ("M", Role::Warn, "declaration"),
        ("»", Role::Moved, "moved"),
        ("A", Role::Added, "new"),
        ("D", Role::Removed, "removed"),
    ];
    let mut at = x;
    for (letter, role, means) in marks {
        if at + letter.width() + 1 + means.width() > end {
            break;
        }
        at = grid.put_str(at, line, end, letter, theme.style(role)) + 1;
        at = grid.put_str(at, line, end, means, theme.style(Role::Dim)) + 1;
    }
}

/// `prefix`, then `n` within `digits` columns: in thousands or millions when
/// it's longer.
fn short(prefix: char, n: usize, digits: usize) -> String {
    use std::fmt::Write as _;
    // Measured until one fits, then written once: every file row draws one
    // or two of these each frame.
    let width = |n: usize| n.checked_ilog10().map_or(1, |l| l as usize + 1);
    let mut text = String::with_capacity(8);
    text.push(prefix);
    match [(1, ""), (1000, "k"), (1_000_000, "M")]
        .into_iter()
        .find(|&(unit, suffix)| width(n / unit) + suffix.len() <= digits)
    {
        Some((unit, suffix)) => {
            let _ = write!(text, "{}{suffix}", n / unit);
        }
        None => text.push('∞'),
    }
    text
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    /// Where paths are inserted: the root, or the last commit's node.
    base: usize,
    /// The node of each file, by its index in the document.
    leaves: Vec<usize>,
    /// Directories the user collapsed, by path, so a rebuilt tree keeps
    /// them collapsed.
    collapsed: HashSet<BString>,
    rows: Vec<Row>,
    /// The row showing each file, or the collapsed directory hiding it.
    file_rows: Vec<Option<usize>>,
    /// The rows no longer match the nodes.
    stale: bool,
    selected: usize,
    /// The node of the selected row, to find it again after a reflatten.
    selected_node: Option<usize>,
    /// The first row shown.
    scroll: usize,
    /// Rows the panel showed last, for paging and keeping the selection in
    /// view.
    height: usize,
    /// The panel's first row is the outline's legend, above the rows.
    legend: bool,
    /// The fuzzy filter, lowercase; empty shows every file. Files it
    /// keeps show with their folders, and moving between files keeps to
    /// them.
    filter: String,
    /// `/` was pressed in the tree and keys go to the filter.
    pub editing: bool,
    /// For each file, the matched characters of its name when the filter
    /// keeps it; `None` when it hides it. Empty without a filter.
    hits: Vec<Option<Vec<usize>>>,
    /// The only files the tree keeps, along with what the filter keeps.
    only: Option<Only>,
    /// The page's node, shown first.
    page: Option<usize>,
    /// Each [`Section`]'s node, once it has a file.
    sections: [Option<usize>; 5],
    /// By file, the outline's section it went in, of those the diff
    /// lists: by its path until its outline is read.
    placed: HashMap<usize, Section>,
    /// There are files outside the diff: the diff's go in a group too.
    grouped: bool,
    /// While the tree is the outline.
    outline: Option<Box<Outlines>>,
    /// The files opened at the diff's old side, which a tag names by the
    /// version it is.
    at_old: (HashSet<usize>, String),
    /// In the all-files mode, what it lists.
    all: Option<Box<AllFiles>>,
    /// While a lens shows some of the pages' changes, how many files those
    /// are in.
    pub lens_files: Option<usize>,
    /// What's read of the change.
    read: Arc<ReadMarks>,
    /// What was replaced since the last frame, to free after it.
    replaced: Vec<Box<dyn Send>>,
}

/// The files a tree is limited to.
struct Only {
    paths: Arc<HashSet<BString>>,
    /// The part of the change they are, named; `None` for those with
    /// comments.
    part: Option<String>,
    /// There's an overview to go back to, which the title of a part's files
    /// says the way to.
    trail: bool,
}

/// The all-files mode's source (see [`Tree::all_files`]): every file of a
/// version, the diff's among them, made into nodes a folder at a time as
/// folders open, so no frame or build walks the whole list.
struct AllFiles {
    /// The side of the diff the version is.
    side: Side,
    /// The version's files, in path order; empty while being listed.
    paths: Arc<Paths>,
    /// The version's files are being listed: the diff's alone show.
    listing: bool,
    /// The diff's files by their path in the version, sorted, with their
    /// entry and their change's rank (see [`change_rank`]) and role.
    listed: Vec<(BString, usize, u8, Role)>,
    /// Folders whose children are made.
    loaded: HashSet<usize>,
    /// Folders with changes inside, colored as the strongest of them.
    marks: HashMap<usize, (u8, Role)>,
    /// Folders opened, and folders folded that would open alone (a lone
    /// folder's), by path: the mode's fold state, kept across builds.
    opened: HashSet<BString>,
    closed: HashSet<BString>,
    /// The version's name, for the title.
    version: String,
    /// The filter's matches, the best ones by path, and how many there
    /// are in all; `None` until the first are scored.
    matched: Option<(Vec<BString>, usize)>,
    /// A worker scores the filter's matches: those shown are an older
    /// query's.
    scoring: bool,
}

/// The most files of a filter's matches the all-files tree shows.
pub(super) const FILTER_SHOWN: usize = 1000;

/// How strongly a change marks the folders above it: a conflict, then a
/// deletion, an edit, an addition, an untracked file.
fn change_rank(status: &dffy_core::git::Status) -> u8 {
    use dffy_core::git::Status;
    match status {
        Status::Unmerged => 5,
        Status::Deleted => 4,
        Status::Modified | Status::Renamed { .. } | Status::TypeChange => 3,
        Status::Added => 2,
        Status::Untracked => 1,
    }
}

/// The first of items `lo..len` `before` holds no longer for.
fn lower_bound(lo: usize, len: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (lo, len);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if before(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            nodes: vec![Node {
                name: Box::default(),
                parent: ROOT,
                kind: Kind::Dir {
                    children: Vec::new(),
                    open: true,
                },
            }],
            base: ROOT,
            leaves: Vec::new(),
            collapsed: HashSet::new(),
            rows: Vec::new(),
            file_rows: Vec::new(),
            stale: false,
            selected: 0,
            selected_node: None,
            scroll: 0,
            height: 1,
            legend: false,
            filter: String::new(),
            editing: false,
            hits: Vec::new(),
            only: None,
            page: None,
            sections: [None; 5],
            placed: HashMap::new(),
            grouped: false,
            outline: None,
            at_old: (HashSet::new(), String::new()),
            all: None,
            lens_files: None,
            read: Arc::default(),
            replaced: Vec::new(),
        }
    }
}

impl Tree {
    /// Adds file `file` (the next index) at `path`, in `section`: a file
    /// the diff lists goes under the last commit when there is one, else
    /// at the top level unless files outside the diff are listed too, or
    /// in the outline in the section of its kind.
    pub(super) fn insert(&mut self, file: usize, path: &[u8], section: Section) {
        let outlined = self.outline.is_some();
        let section = if outlined && section == Section::Changed {
            let section = self.outlined_section(file, path.as_bstr());
            self.placed.insert(file, section);
            section
        } else {
            section
        };
        let top = match section {
            Section::Changed if self.base != ROOT || !(self.grouped || outlined) => self.base,
            _ => self.section(section),
        };
        let mut dir = top;
        // Collapsed folders are kept by their path (see `Tree::path`).
        let in_section =
            matches!(self.nodes[top].kind, Kind::Section { section, .. } if !section.in_outline());
        let prefix = if top == ROOT || in_section || self.collapsed.is_empty() {
            Vec::new()
        } else {
            let mut p = self.path(top).to_vec();
            p.push(b'/');
            p
        };
        let mut parts = path.split_str("/").peekable();
        let mut end = 0;
        while let Some(name) = parts.next() {
            end += name.len();
            let last = parts.peek().is_none();
            let children = self.nodes[dir].children();
            // Paths mostly arrive in order: the place is usually the end.
            let found = match children.last() {
                Some(&c) if self.nodes[c].cmp_key(name, !last) == Ordering::Less => {
                    Err(children.len())
                }
                _ => children.binary_search_by(|&c| self.nodes[c].cmp_key(name, !last)),
            };
            let child = match found {
                Ok(i) if !last => self.nodes[dir].children()[i],
                Ok(i) | Err(i) => {
                    let id = self.nodes.len();
                    let kind = if last {
                        Kind::File(file)
                    } else {
                        Kind::Dir {
                            children: Vec::new(),
                            open: !self
                                .collapsed
                                .contains(&[&prefix[..], &path[..end]].concat()[..]),
                        }
                    };
                    self.nodes.push(Node {
                        name: name.into(),
                        parent: dir,
                        kind,
                    });
                    if let Some(children) = self.nodes[dir].children_mut() {
                        children.insert(i, id);
                    }
                    id
                }
            };
            if last {
                if self.leaves.len() <= file {
                    self.leaves.resize(file + 1, ROOT);
                }
                self.leaves[file] = child;
            }
            dir = child;
            end += 1;
        }
        if let Kind::Section { files, .. } = &mut self.nodes[top].kind {
            *files += 1;
        }
        self.stale = true;
    }

    /// The node of `section`, added among the root's children in its
    /// order the first time.
    fn section(&mut self, section: Section) -> usize {
        if let Some(node) = self.sections[section as usize] {
            return node;
        }
        let id = self.nodes.len();
        let open = match &self.outline {
            Some(outline) if section.in_outline() => outline.opened.contains(&section),
            _ => !self.collapsed.contains(section.label().as_bytes()),
        };
        self.nodes.push(Node {
            name: section.label().as_bytes().into(),
            parent: ROOT,
            kind: Kind::Section {
                section,
                children: Vec::new(),
                open,
                files: 0,
            },
        });
        let nodes = &self.nodes;
        let at = nodes[ROOT].children().iter().position(
            |&c| matches!(nodes[c].kind, Kind::Section { section: s, .. } if s > section),
        );
        if let Some(children) = self.nodes[ROOT].children_mut() {
            children.insert(at.unwrap_or(children.len()), id);
        }
        self.sections[section as usize] = Some(id);
        id
    }

    /// Tags the files opened at the diff's old side, `files`, with `name`,
    /// the version it is.
    pub(super) fn set_at_old(&mut self, files: HashSet<usize>, name: String) {
        self.at_old = (files, name);
    }

    /// Adds commit entry `file`, named `label`, after the last top-level
    /// row; files inserted from now on go under it.
    pub(super) fn insert_commit(&mut self, file: usize, label: &[u8]) {
        let id = self.nodes.len();
        self.nodes.push(Node {
            name: label.into(),
            parent: ROOT,
            kind: Kind::Commit {
                entry: file,
                children: Vec::new(),
                open: !self.collapsed.contains(label),
            },
        });
        if let Some(children) = self.nodes[ROOT].children_mut() {
            children.push(id);
        }
        if self.leaves.len() <= file {
            self.leaves.resize(file + 1, ROOT);
        }
        self.leaves[file] = id;
        self.base = id;
        self.stale = true;
    }

    /// Builds the tree anew for `files`, keeping what's collapsed and what
    /// the outline has open. The selection goes to the caller's current
    /// file, but in the outline it stays on its row: returns whether that's
    /// still there. When it isn't, the row in its place is selected.
    pub(super) fn rebuild(&mut self, files: &[Entry]) -> bool {
        let outlined = self.outline.is_some();
        let (row, scroll) = (self.selected, self.scroll);
        let selected = (self.spot(row).filter(|_| outlined)).map(|spot| self.named(spot));
        let anchor =
            (self.anchor().filter(|_| outlined)).map(|(row, spot)| (row, self.named(spot)));
        let mut outline = self.outline.take();
        let mut read = outline.as_mut().map(|o| o.take()).unwrap_or_default();
        *self = Self {
            outline,
            collapsed: std::mem::take(&mut self.collapsed),
            filter: std::mem::take(&mut self.filter),
            only: self.only.take(),
            at_old: std::mem::take(&mut self.at_old),
            editing: self.editing,
            selected: if outlined { row } else { 0 },
            scroll,
            height: self.height,
            grouped: files.last().is_some_and(Entry::is_unchanged),
            read: std::mem::take(&mut self.read),
            ..Self::default()
        };
        for (i, e) in files.iter().enumerate() {
            if e.is_page() {
                self.page = Some(self.nodes.len());
                self.nodes.push(Node {
                    name: Box::default(),
                    parent: ROOT,
                    kind: Kind::Page(i),
                });
                if self.leaves.len() <= i {
                    self.leaves.resize(i + 1, ROOT);
                }
                self.leaves[i] = self.nodes.len() - 1;
            } else if e.is_commit() {
                self.insert_commit(i, &e.change().path);
            } else {
                // Put back first: its outline says the section it goes in.
                if !read.is_empty()
                    && let Some(outline) = &mut self.outline
                    && let Some(listed) = read.remove(&e.change().path)
                {
                    outline.put(i, e, listed);
                }
                self.insert(i, &e.change().path, Section::of(e));
            }
        }
        self.stale = true;
        let Some(outline) = &mut self.outline else {
            return false;
        };
        for path in read.keys() {
            outline.gone(path.as_ref());
        }
        self.selected_node = selected.and_then(|named| Some(self.find(named)?.node));
        let kept = self.selected_node.is_some();
        self.refresh();
        let anchor = anchor.and_then(|(row, named)| Some((row, self.find(named)?)));
        self.keep_in_place(anchor, scroll);
        self.relocate_pages();
        kept || self.paged()
    }

    fn named(&self, spot: Spot) -> Named {
        Named {
            path: self.path(spot.node),
            dir: self.nodes[spot.node].is_dir(),
            held: spot.held,
        }
    }

    fn find(&self, Named { path, dir, held }: Named) -> Option<Spot> {
        // The end of its name first, to make few paths.
        let name = path.rsplit(|&b| b == b'/').next()?;
        let node = (0..self.nodes.len()).find(|&i| {
            let node = &self.nodes[i];
            node.is_dir() == dir && node.name.ends_with(name) && self.path(i) == path
        })?;
        Some(Spot { node, held })
    }

    /// Whether the tree is the outline.
    pub(super) fn outlined(&self) -> bool {
        self.outline.is_some()
    }

    /// The outline's section for the diff's file `file` at `path`: its
    /// outline's group once that's read, which reads its content, else its
    /// path's.
    fn outlined_section(&self, file: usize, path: &BStr) -> Section {
        let read = self
            .outline
            .as_ref()
            .and_then(|outline| outline.group(file));
        Section::outlined(read.unwrap_or_else(|| Group::of(path, crate::grammars())))
    }

    /// Whether the outline's file `file`, at `path`, is in another section
    /// than its outline read since says: the tree is to be built again.
    pub(super) fn misplaced(&self, file: usize, path: &BStr) -> bool {
        (self.placed.get(&file)).is_some_and(|&was| was != self.outlined_section(file, path))
    }

    /// Makes the tree the outline, every file closed, or lists only files
    /// again, letting the outlines go. [`Tree::rebuild`] then sorts the
    /// files for it. Returns the outlines, which on a large diff take longer
    /// to free than a frame has.
    pub(super) fn set_outline(&mut self, on: bool) -> Option<Box<dyn Send>> {
        // A part of the change is the outline's to be limited to.
        self.only.take_if(|only| only.part.is_some());
        let gone = std::mem::replace(&mut self.outline, on.then(Box::default));
        gone.map(|outlines| outlines as Box<dyn Send>)
    }

    /// What the outline's files say of uses, while the tree is it.
    pub(super) fn links(&self) -> Option<&Arc<Links>> {
        Some(self.outline.as_ref()?.links())
    }

    /// Has the outline read every file of the diff when `on`, whatever it
    /// is, else only code. Returns whether that changes which it reads.
    pub(super) fn read_whole(&mut self, on: bool) -> bool {
        (self.outline.as_mut())
            .is_some_and(|outline| on != std::mem::replace(&mut outline.whole, on))
    }

    /// The changes of the files the outline has read.
    pub(super) fn changes(&self) -> Vec<Changed> {
        (self.outline.as_ref()).map_or_else(Vec::new, |outline| outline.changed())
    }

    /// How many files the outline still has to read, of how many, once
    /// they're listed.
    pub(super) fn left_of(&self) -> Option<(usize, usize)> {
        self.outline.as_ref()?.left_of()
    }

    /// Selects `file`, `entry`, in the outline, opened to its changes, or
    /// the one of them called `id`, with the folders it's in open.
    pub(super) fn show_change(&mut self, file: usize, entry: &Entry, id: Option<&Id>) {
        let Some(&leaf) = self.leaves.get(file) else {
            return;
        };
        let mut above = self.nodes[leaf].parent;
        while above != ROOT {
            let path = self.path(above);
            match &mut self.nodes[above].kind {
                Kind::Section { section, open, .. } if section.in_outline() => {
                    let opened = *section;
                    *open = true;
                    if let Some(outline) = &mut self.outline {
                        outline.opened.retain(|s| *s != opened);
                        outline.opened.push(opened);
                    }
                }
                Kind::Dir { open, .. } | Kind::Section { open, .. } | Kind::Commit { open, .. } => {
                    *open = true;
                    self.collapsed.remove(&path);
                }
                Kind::File(_) | Kind::Path(_) | Kind::Page(_) => {}
            }
            above = self.nodes[above].parent;
        }
        if let Some(outline) = &mut self.outline {
            outline.open(file, entry);
            outline.held = id.map(|id| Held::Item(id.clone()));
            outline.show_held(file);
        }
        self.selected_node = Some(leaf);
        self.stale = true;
        self.refresh();
        self.select(self.selected);
    }

    /// Where the tree is, for [`Tree::go_back`] once it was made anew.
    pub(super) fn here(&mut self) -> Here {
        self.refresh();
        let named = self.spot(self.selected).map(|spot| self.named(spot));
        Here {
            named,
            scroll: self.scroll,
        }
    }

    /// Goes back to where the tree was, as far as that's still there.
    pub(super) fn go_back(&mut self, here: Here) {
        if let Some(spot) = here.named.and_then(|named| self.find(named)) {
            self.selected_node = Some(spot.node);
            self.stale = true;
            self.refresh();
            self.scroll = here.scroll;
            self.clamp_scroll();
        }
    }

    /// The files whose outlines to read now: those on the panel's screen
    /// and a screen either side, the ones on it first, then the others
    /// that are open.
    pub(super) fn outlines_wanted(&self, files: &[Entry]) -> Vec<usize> {
        let Some(outline) = &self.outline else {
            return Vec::new();
        };
        let wants = |f: &usize| files.get(*f).is_some_and(|e| outline.wants(*f, e));
        let mut wanted = self.files_near_screen();
        wanted.retain(wants);
        let near = wanted.len();
        for &file in outline.open_files().iter().filter(|f| wants(f)) {
            if !wanted[..near].contains(&file) {
                wanted.push(file);
            }
        }
        wanted[near..].sort_unstable();
        wanted
    }

    /// The files of `files`, the whole diff's, left to read for what they
    /// use, for the outline to say who uses what.
    pub(super) fn uses_unread(&mut self, files: &[Entry]) -> Vec<usize> {
        (self.outline.as_mut()).map_or_else(Vec::new, |outline| outline.unread(files))
    }

    /// Asks for what the rows about to show say of uses, if need be, for
    /// [`Tree::uses_job`] to give.
    pub(super) fn ask_uses(&mut self, files: &[Entry]) {
        if self.outline.is_none() {
            return;
        }
        let near = self.files_near_screen();
        if let Some(outline) = &mut self.outline {
            outline.ask(&near);
        }
        self.ask_sort(files);
    }

    /// The work that says what the rows do of uses, until it's done.
    pub(super) fn uses_job(&self) -> Option<UsesJob> {
        self.outline.as_ref()?.asking().cloned()
    }

    /// Takes the answer of [`Tree::uses_job`] `id`. The selection stays on
    /// its row, and the rows on screen where they are.
    pub(super) fn uses_said(&mut self, id: u64, answers: Vec<Answer>) {
        let anchor = self.anchor();
        let Some(outline) = &mut self.outline else {
            return;
        };
        let changed = outline.answered(id, answers);
        if changed.is_empty() {
            return;
        }
        let selected = self.rows.get(self.selected).map(|r| r.node);
        for file in changed {
            if self.leaves.get(file).copied() == selected {
                outline.show_held(file);
            }
        }
        self.relist(anchor);
    }

    /// What's said of the selected row's uses, where there's room for it, or
    /// of a walkthrough's row.
    pub(super) fn uses_note(&self) -> Option<String> {
        if self.paged() {
            return self.page_note();
        }
        let (outline, file, line) = self.selected_under()?;
        outline.uses(file, line)
    }

    /// Whether the change that `row` of the outline is of was read.
    fn row_read(&self, row: Row) -> bool {
        let Kind::File(file) = self.nodes[row.node].kind else {
            return false;
        };
        let entry = (self.outline.as_ref().zip(row.under()))
            .and_then(|(outline, line)| outline.change_at(file, line));
        entry.is_some_and(|entry| self.read.state(entry, None) == State::Read)
    }

    /// Whether the change that the outline's row selected is of was read.
    pub(super) fn held_read(&self, file: usize) -> bool {
        let held = self.held_change(file);
        held.is_some_and(|entry| self.read.state(&entry, None) == State::Read)
    }

    /// The change of `file` that the outline's row selected is of.
    pub(super) fn held_change(&self, file: usize) -> Option<groups::Entry> {
        let (outline, of, line) = self.selected_under()?;
        (of == file).then(|| outline.change_at(file, line).cloned())?
    }

    /// The definition selected in the outline: its file, its name and where
    /// it is.
    pub(super) fn definition(&self) -> Option<(usize, String, Side, std::ops::Range<usize>)> {
        if self.paged() {
            return self.page_definition();
        }
        let (outline, file, line) = self.selected_under()?;
        let (name, side, lines) = outline.definition(file, line)?;
        Some((file, name, side, lines))
    }

    /// The change selected in the outline, to find again once its file's
    /// outline is another.
    pub(super) fn selected_change(&self) -> Option<Held> {
        let held = if self.paged() {
            self.page_change()
        } else {
            self.outline.as_ref()?.held.clone()
        };
        held.filter(|held| matches!(held, Held::Item(_) | Held::Outside))
    }

    /// Whether the outline of `file`, `entry`, is still to be read as the
    /// file is now.
    pub(super) fn wants_outline(&self, file: usize, entry: &Entry) -> bool {
        (self.outline.as_ref()).is_some_and(|outline| outline.wants(file, entry))
    }

    /// Where the change `held` of `file` is in the outline read last.
    pub(super) fn place(&self, file: usize, held: &Held) -> Option<(Side, std::ops::Range<usize>)> {
        self.outline.as_ref()?.place(file, held)
    }

    /// The row selected under an open file: the file's, and which it is.
    fn selected_under(&self) -> Option<(&Outlines, usize, usize)> {
        let row = self.rows.get(self.selected)?;
        match self.nodes[row.node].kind {
            Kind::File(file) => Some((self.outline.as_ref()?, file, row.under()?)),
            _ => None,
        }
    }

    /// Takes the outline of `file`, `entry` at its version, or why there's
    /// none. The selection stays on its row, and the rows on screen where
    /// they are. Returns whether it's worth a frame.
    pub(super) fn outline_read(
        &mut self,
        file: usize,
        entry: &Entry,
        read: Result<Read, String>,
    ) -> bool {
        let anchor = self.anchor();
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let open = outline.read(file, entry, read);
        if !open {
            let due = outline.due();
            return due || self.files_on_screen().any(|f| f == file);
        }
        if (self.rows.get(self.selected)).is_some_and(|r| self.leaves.get(file) == Some(&r.node)) {
            outline.show_held(file);
        }
        self.relist(anchor);
        true
    }

    /// Lists the rows again with `anchor`'s where it was on screen.
    fn relist(&mut self, anchor: Option<(usize, Spot)>) {
        let scroll = self.scroll;
        self.stale = true;
        self.refresh();
        self.keep_in_place(anchor, scroll);
    }

    /// Scrolls for `anchor`'s row to be where it was on a screen that
    /// started at row `scroll`.
    fn keep_in_place(&mut self, anchor: Option<(usize, Spot)>, scroll: usize) {
        if let Some((was, spot)) = anchor
            && let Some(now) = self.row_of(&spot)
        {
            self.scroll = scroll.saturating_add_signed(now.cast_signed() - was.cast_signed());
            self.clamp_scroll();
        }
    }

    /// The row that rows coming and going don't move on screen: the one
    /// selected, or the first shown while that isn't on screen.
    fn anchor(&self) -> Option<(usize, Spot)> {
        let shown = (self.scroll..self.scroll + self.height).contains(&self.selected);
        let row = if shown { self.selected } else { self.scroll };
        Some((row, self.spot(row)?))
    }

    /// What row `row` is of.
    fn spot(&self, row: usize) -> Option<Spot> {
        let row = self.rows.get(row)?;
        let held = match (&self.outline, row.under(), &self.nodes[row.node].kind) {
            (Some(outline), Some(line), &Kind::File(file)) => outline.hold(file, line),
            _ => None,
        };
        Some(Spot {
            node: row.node,
            held,
        })
    }

    /// The row of `spot`, or of its file when it's none of the file's now.
    fn row_of(&self, spot: &Spot) -> Option<usize> {
        let row = self.rows.iter().position(|r| r.node == spot.node)?;
        let under = match (&self.outline, &spot.held, &self.nodes[spot.node].kind) {
            (Some(outline), Some(held), &Kind::File(file)) => outline.row_of(file, held),
            _ => None,
        };
        Some(under.map_or(row, |line| row + 1 + line))
    }

    /// Opens `file`, `entry`, to the definitions it changes, in the
    /// outline. False when it's open, or changes none.
    pub(super) fn open_file(&mut self, file: usize, entry: &Entry) -> bool {
        if self.paged() {
            return false;
        }
        let opened = (self.outline.as_mut()).is_some_and(|o| o.open(file, entry));
        if opened {
            self.stale = true;
            self.refresh();
        }
        opened
    }

    /// Closes the file selected, or the one whose row under it is, its own
    /// row taking the selection. False when it isn't open.
    pub(super) fn close_file(&mut self) -> bool {
        if self.paged() {
            return false;
        }
        let Some(outline) = &mut self.outline else {
            return false;
        };
        let selected = (self.rows.get(self.selected)).map(|r| &self.nodes[r.node].kind);
        let Some(&Kind::File(file)) = selected else {
            return false;
        };
        if !outline.close(file) {
            return false;
        }
        outline.held = None;
        let scroll = self.scroll;
        self.stale = true;
        self.refresh();
        self.scroll = scroll;
        self.select(self.selected);
        true
    }

    /// Closes the open "more" or tests' row selected, or the one whose
    /// fold the row selected is in, its own row taking the selection.
    /// False on any other row.
    pub(super) fn close_fold(&mut self) -> bool {
        if self.paged() {
            return false;
        }
        let Some((outline, file, line)) = self.selected_under() else {
            return false;
        };
        let fold = outline.fold_of(file, line).unwrap_or(line);
        if fold < line {
            self.select(self.selected - (line - fold));
        }
        let closed = (self.outline.as_mut()).is_some_and(|o| o.close_fold(file, fold));
        if closed {
            self.stale = true;
            self.refresh();
        }
        closed
    }

    /// Whether `file` is in a folded group of the outline's.
    pub(super) fn folds_away(&mut self, file: usize) -> bool {
        self.refresh();
        let row = self.file_rows.get(file).copied().flatten();
        row.is_some_and(|row| {
            matches!(
                self.nodes[self.rows[row].node].kind,
                Kind::Section { section, open: false, .. } if section.in_outline()
            )
        })
    }

    /// Opens or closes what's under the "more" row of `file`.
    pub(super) fn toggle_rest(&mut self, file: usize) {
        if let Some(outline) = &mut self.outline {
            outline.toggle_rest(file);
            self.stale = true;
            self.refresh();
        }
    }

    /// Opens or closes what's under the tests' row of `file`.
    pub(super) fn toggle_tests(&mut self, file: usize) {
        if let Some(outline) = &mut self.outline {
            outline.toggle_tests(file);
            self.stale = true;
            self.refresh();
        }
    }

    /// The all-files tree: every file of the version at `side` named
    /// `version`, `paths`, or with `listing` none yet, with the diff's
    /// `files` among them under their path in that version, keeping their
    /// letters and counts and colored by their change. A renamed file is
    /// at its old path in the old version. It takes the fold state,
    /// scroll, filter and selected file of `before`, the all-files tree it
    /// replaces, if any, and its filter's matches while it's of the same
    /// version.
    pub(super) fn all_files(
        paths: Arc<Paths>,
        files: &[Entry],
        (side, version, listing): (Side, String, bool),
        before: Option<Self>,
    ) -> Self {
        let mut listed: Vec<(BString, usize, u8, Role)> = (files.iter().enumerate())
            .filter(|(_, e)| !e.is_commit() && !e.is_unchanged())
            .map(|(i, e)| {
                let change = e.change();
                let path = match side {
                    Side::Old => change.old_path().to_owned(),
                    Side::New => change.path.clone(),
                };
                (path, i, change_rank(&change.status), letter(e).1)
            })
            .collect();
        listed.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut before = before.filter(|t| t.all.is_some()).unwrap_or_default();
        let selected = before.selected_path();
        let old = before.all.take();
        let same = old.as_ref().is_some_and(|a| a.side == side);
        let (opened, closed, matched) = old.map_or_else(Default::default, |a| {
            (a.opened, a.closed, a.matched.filter(|_| same))
        });
        let mut tree = Self {
            filter: before.filter,
            editing: before.editing,
            scroll: before.scroll,
            height: before.height,
            all: Some(Box::new(AllFiles {
                side,
                paths,
                listing,
                listed,
                loaded: HashSet::new(),
                marks: HashMap::new(),
                opened,
                closed,
                version,
                matched,
                scoring: false,
            })),
            ..Self::default()
        };
        // The review's conversation comes first, as in the diff's tree.
        if files.first().is_some_and(Entry::is_page) {
            tree.page = Some(tree.nodes.len());
            tree.nodes.push(Node {
                name: Box::default(),
                parent: ROOT,
                kind: Kind::Page(0),
            });
            tree.leaves = vec![tree.nodes.len() - 1];
        }
        tree.load(ROOT);
        tree.stale = true;
        if let Some((path, dir)) = selected {
            tree.refresh();
            if let Some(node) = tree.reveal(&path, dir)
                && let Some(row) = tree.rows.iter().position(|r| r.node == node)
            {
                tree.select(row);
            }
        }
        tree
    }

    /// The selected row's path, and whether it's a folder's.
    fn selected_path(&mut self) -> Option<(BString, bool)> {
        self.refresh();
        let node = self.rows.get(self.selected)?.node;
        matches!(
            self.nodes[node].kind,
            Kind::Dir { .. } | Kind::File(_) | Kind::Path(_)
        )
        .then(|| (self.path(node), self.nodes[node].is_dir()))
    }

    /// For the benchmarks: the all-files tree of `paths` with the diff's
    /// `files`, its rows flattened; then with `open` (a folder's path) set,
    /// that folder opened. Returns how many rows it has.
    fn bench(paths: &Arc<Paths>, files: &[Entry], open: Option<&[u8]>) -> usize {
        let mut tree = Self::all_files(
            Arc::clone(paths),
            files,
            (Side::New, "bench".to_owned(), false),
            None,
        );
        tree.refresh();
        if let Some(path) = open
            && let Some(node) = tree.reveal(path, true)
        {
            if let Some(row) = tree.rows.iter().position(|r| r.node == node) {
                tree.select(row);
            }
            tree.set_open(true);
        }
        tree.rows.len()
    }

    /// The path of the file the diff doesn't list at `i` in the
    /// all-files tree's version (see [`Item::Path`]).
    pub(super) fn all_path(&self, i: usize) -> Option<BString> {
        let all = self.all.as_ref()?;
        (i < all.paths.len()).then(|| all.paths.path(i).to_owned())
    }

    /// The all-files tree's version of files, for its filter to score,
    /// and the side it's at; `None` while being listed.
    pub(super) fn all_paths(&self) -> Option<(Arc<Paths>, Side)> {
        let all = self.all.as_ref().filter(|a| !a.listing)?;
        Some((Arc::clone(&all.paths), all.side))
    }

    /// Lets the all-files tree's list of files go, for a tree put aside:
    /// its folds and place stay for when it comes back, listed again.
    pub(super) fn drop_list(&mut self) {
        if let Some(all) = self.all.as_mut() {
            all.paths = Arc::new(Paths::default());
            all.listing = true;
        }
    }

    /// The diff's files the version's list doesn't have, as an untracked
    /// file or one deleted in it: the rest of what the filter scores.
    pub(super) fn all_extras(&self) -> Vec<BString> {
        let Some(all) = self.all.as_ref() else {
            return Vec::new();
        };
        let paths = &all.paths;
        (all.listed.iter())
            .filter(|(path, ..)| {
                let at = lower_bound(0, paths.len(), |i| {
                    paths.path(i).as_bytes() < path.as_slice()
                });
                at == paths.len() || paths.path(at).as_bytes() != path.as_slice()
            })
            .map(|(path, ..)| path.clone())
            .collect()
    }

    /// Makes the children of folder `dir` in the all-files tree, if not
    /// made yet, from the version's files and the diff's under its path;
    /// then those of the folders under it that are open, or the only
    /// folder in it, which shows as one row with it.
    fn load(&mut self, dir: usize) {
        let Some(all) = self.all.as_mut() else {
            return;
        };
        if !all.loaded.insert(dir) {
            return;
        }
        let paths = Arc::clone(&all.paths);
        let listed = std::mem::take(&mut all.listed);
        let mut prefix = self.path(dir).to_vec();
        if dir != ROOT {
            prefix.push(b'/');
        }
        let under = |path: &[u8]| path.starts_with(&prefix);
        let mut p = lower_bound(0, paths.len(), |i| {
            paths.path(i).as_bytes() < prefix.as_slice()
        });
        let mut l = listed.partition_point(|e| e.0.as_slice() < prefix.as_slice());
        let mut folder: Option<usize> = None;
        let mut open = Vec::new();
        loop {
            let from_paths = (p < paths.len())
                .then(|| paths.path(p).as_bytes())
                .filter(|x| under(x));
            let from_diff = listed.get(l).filter(|e| under(&e.0));
            // A file both lists is the diff's.
            let (full, change, at): (&[u8], _, _) = match (from_paths, from_diff) {
                (Some(a), Some(b)) if a == b.0.as_slice() => {
                    (p, l) = (p + 1, l + 1);
                    (b.0.as_slice(), Some(b), None)
                }
                (Some(a), b) if b.is_none_or(|b| a < b.0.as_slice()) => {
                    p += 1;
                    (a, None, Some(p - 1))
                }
                (_, Some(b)) => {
                    l += 1;
                    (b.0.as_slice(), Some(b), None)
                }
                (_, None) => break,
            };
            let rest = &full[prefix.len()..];
            if let Some(slash) = rest.find_byte(b'/') {
                let name = &rest[..slash];
                if at.is_some() {
                    // The rest of the folder's files are its own to make:
                    // past them, `0` being the byte after `/`.
                    let past = [&full[..prefix.len() + slash], b"0"].concat();
                    p = lower_bound(p, paths.len(), |i| {
                        paths.path(i).as_bytes() < past.as_slice()
                    });
                }
                let node = match folder {
                    Some(f) if &self.nodes[f].name[..] == name && self.nodes[f].is_dir() => f,
                    _ => {
                        let path: BString = full[..prefix.len() + slash].into();
                        let opened = self.all.as_ref().is_some_and(|a| a.opened.contains(&path));
                        let f = self.add(
                            dir,
                            name,
                            Kind::Dir {
                                children: Vec::new(),
                                open: opened,
                            },
                        );
                        if opened {
                            open.push(f);
                        }
                        folder = Some(f);
                        f
                    }
                };
                if let (Some(&(_, _, rank, role)), Some(all)) = (change, self.all.as_mut()) {
                    let mark = all.marks.entry(node).or_insert((rank, role));
                    *mark = if rank > mark.0 { (rank, role) } else { *mark };
                }
            } else {
                match (change, at) {
                    (Some(&(_, entry, ..)), _) => self.add(dir, rest, Kind::File(entry)),
                    (None, Some(i)) => self.add(dir, rest, Kind::Path(i)),
                    (None, None) => continue,
                };
            }
        }
        if let Some(all) = self.all.as_mut() {
            all.listed = listed;
        }
        // A lone folder shows as one row with this one, its children too,
        // unless it was folded.
        if let [only] = *self.nodes[dir].children()
            && dir != ROOT
            && self.nodes[only].is_dir()
            && !(self.all.as_ref()).is_some_and(|a| a.closed.contains(&self.path(only)))
            && let Kind::Dir { open: o, .. } = &mut self.nodes[only].kind
        {
            *o = true;
            open.push(only);
        }
        for f in open {
            self.load(f);
        }
    }

    /// Adds a child named `name` to `dir`, after its others; a file of the
    /// diff's is its entry's node.
    fn add(&mut self, dir: usize, name: &[u8], kind: Kind) -> usize {
        let id = self.nodes.len();
        if let Kind::File(entry) = kind {
            if self.leaves.len() <= entry {
                self.leaves.resize(entry + 1, ROOT);
            }
            self.leaves[entry] = id;
        }
        self.nodes.push(Node {
            name: name.into(),
            parent: dir,
            kind,
        });
        if let Some(children) = self.nodes[dir].children_mut() {
            children.push(id);
        }
        id
    }

    /// The node of `path` in the all-files tree, a folder's with `dir`,
    /// making the folders it's in; `None` when nothing is there. A file
    /// and a folder of one name are told apart.
    fn reveal(&mut self, path: &[u8], dir: bool) -> Option<usize> {
        let mut node = ROOT;
        let mut names = path.split_str("/").peekable();
        while let Some(name) = names.next() {
            self.load(node);
            let folder = dir || names.peek().is_some();
            let children = self.nodes[node].children();
            // Children are in git's order, as `cmp_key` compares them.
            let i = children
                .binary_search_by(|&c| self.nodes[c].cmp_key(name, folder))
                .ok()?;
            node = children[i];
        }
        Some(node)
    }

    /// Opens the folders down to the file at `path` in the all-files tree
    /// and selects it, as Zed reveals a file in its project panel.
    /// Returns false when the tree has no file there yet.
    pub(super) fn show_path(&mut self, path: &[u8]) -> bool {
        let Some(node) = self.reveal(path, false) else {
            return false;
        };
        let mut dir = self.nodes[node].parent;
        while dir != ROOT {
            let at = self.path(dir);
            if let Kind::Dir { open, .. } = &mut self.nodes[dir].kind {
                *open = true;
            }
            if let Some(all) = self.all.as_mut() {
                all.closed.remove(&at);
                all.opened.insert(at);
            }
            dir = self.nodes[dir].parent;
        }
        self.stale = true;
        self.refresh();
        if let Some(row) = self.rows.iter().position(|r| r.node == node) {
            self.select(row);
        }
        true
    }

    /// The all-files filter's matches, the best first by path, and how
    /// many there are in all; with `None`, a worker scores them and those
    /// shown stay meanwhile. With `jump`, for a query that changed, the
    /// first match is selected.
    pub(super) fn set_matched(&mut self, matched: Option<(Vec<BString>, usize)>, jump: bool) {
        let Some(all) = self.all.as_mut() else {
            return;
        };
        match matched {
            Some((mut shown, total)) => {
                shown.truncate(FILTER_SHOWN);
                all.matched = Some((shown, total));
                all.scoring = false;
            }
            None => all.scoring = true,
        }
        self.stale = true;
        self.refresh();
        if jump
            && let Some(row) = (self.rows.iter())
                .position(|r| matches!(self.nodes[r.node].kind, Kind::File(_) | Kind::Path(_)))
        {
            self.select(row);
        }
    }

    /// Which nodes the all-files filter keeps: its matches, made with the
    /// folders they're in, and those folders.
    fn all_matches(&mut self) -> Vec<bool> {
        let matched = (self.all.as_ref())
            .and_then(|a| a.matched.as_ref())
            .map(|m| m.0.clone())
            .unwrap_or_default();
        let nodes: Vec<usize> = (matched.iter())
            .filter_map(|path| self.reveal(path, false))
            .collect();
        let mut keep = vec![false; self.nodes.len()];
        for mut node in nodes {
            while !keep[node] {
                keep[node] = true;
                if node == ROOT {
                    break;
                }
                node = self.nodes[node].parent;
            }
        }
        keep
    }

    /// Flattens the visible rows if the tree changed since.
    fn refresh(&mut self) {
        if !self.stale {
            return;
        }
        self.stale = false;
        self.rows.clear();
        self.file_rows.clear();
        self.file_rows.resize(self.leaves.len(), None);
        // A filter typed is for paths, which the page hasn't.
        if let Some(node) = self.page.filter(|_| self.filter.is_empty())
            && let Kind::Page(entry) = self.nodes[node].kind
        {
            self.file_rows[entry] = Some(0);
            self.rows.push(Row {
                node,
                top: node,
                depth: 0,
                line: None,
            });
        }
        let keep = self.filtered().then(|| self.matches());
        // The all-files filter's matches may have made files.
        self.file_rows.resize(self.leaves.len(), None);
        self.flatten(ROOT, 0, keep.as_deref());
        if let Some(node) = self.selected_node {
            self.selected = self.rows.iter().position(|r| r.node == node).unwrap_or(0);
        }
        if let Some(outline) = &mut self.outline {
            // Found by its file, then among the rows under it.
            let under = (self.rows.get(self.selected))
                .filter(|r| Some(r.node) == self.selected_node)
                .zip(outline.held.as_ref())
                .and_then(|(r, held)| match self.nodes[r.node].kind {
                    Kind::File(file) => outline.row_of(file, held),
                    _ => None,
                });
            match under {
                Some(line) => self.selected += 1 + line,
                None => outline.held = None,
            }
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        self.selected_node = self.rows.get(self.selected).map(|r| r.node);
        self.clamp_scroll();
    }

    /// Which nodes the filter keeps: the files it matches, by their path
    /// below any commit, and the folders and commits above them. Notes
    /// each file's matched characters within its name.
    fn matches(&mut self) -> Vec<bool> {
        if self.all.is_some() {
            return self.all_matches();
        }
        let mut keep = vec![false; self.nodes.len()];
        self.hits.clear();
        self.hits.resize(self.leaves.len(), None);
        for (file, &leaf) in self.leaves.iter().enumerate() {
            if !matches!(self.nodes[leaf].kind, Kind::File(_)) {
                continue;
            }
            let raw = self.file_path(leaf);
            if (self.only.as_ref()).is_some_and(|only| !only.paths.contains(&raw)) {
                continue;
            }
            let path = escape(&raw);
            let Some((_, at)) = crate::fuzzy::score(&self.filter, &path) else {
                continue;
            };
            let name_start = path.len() - escape(&self.nodes[leaf].name).len();
            self.hits[file] = Some(
                at.iter()
                    .filter_map(|&i| i.checked_sub(name_start))
                    .collect(),
            );
            let mut node = leaf;
            while !keep[node] {
                keep[node] = true;
                if node == ROOT {
                    break;
                }
                node = self.nodes[node].parent;
            }
        }
        keep
    }

    /// A file node's path, from below its commit or section.
    fn file_path(&self, mut node: usize) -> BString {
        let mut parts = Vec::new();
        while node != ROOT
            && !matches!(
                self.nodes[node].kind,
                Kind::Commit { .. } | Kind::Section { .. }
            )
        {
            parts.push(&self.nodes[node].name[..]);
            node = self.nodes[node].parent;
        }
        parts.reverse();
        parts.join(&b'/').into()
    }

    pub(super) fn filter(&self) -> &str {
        &self.filter
    }

    fn filtered(&self) -> bool {
        // The all-files tree keeps to some files in no way of its own.
        !self.filter.is_empty() || (self.only.is_some() && self.all.is_none())
    }

    /// Whether the tree is limited to the files with comments.
    pub(super) fn commented(&self) -> bool {
        self.only.as_ref().is_some_and(|only| only.part.is_none())
    }

    /// Whether the tree is limited to some files.
    pub(super) fn limited(&self) -> bool {
        self.only.is_some()
    }

    /// Keeps only the files at `paths`, those with comments, as well as
    /// the filter keeps them; every file again with `None`. Selects the
    /// first file kept when the selection's is hidden.
    pub(super) fn set_commented(&mut self, paths: Option<HashSet<BString>>) {
        self.only = paths.map(|paths| Only {
            paths: Arc::new(paths),
            part: None,
            trail: false,
        });
        self.set_filter(&self.filter.clone());
    }

    /// [`Tree::set_commented`] of the files at `paths`, the part of the
    /// change called `name`.
    pub(super) fn set_part(&mut self, name: String, paths: Arc<HashSet<BString>>) {
        self.only = Some(Only {
            paths,
            part: Some(name),
            trail: false,
        });
        self.set_filter(&self.filter.clone());
    }

    /// Whether there's an overview to go back to: limited to a part of the
    /// change, the title then says the way there.
    pub(super) fn set_trail(&mut self, trail: bool) {
        if let Some(only) = &mut self.only {
            only.trail = trail;
        }
    }

    /// The part of the change that the title has under the overview.
    fn trail(&self) -> Option<&str> {
        let only = self.only.as_ref().filter(|only| only.trail)?;
        only.part.as_deref().filter(|_| self.all.is_none())
    }

    /// Whether column `x` of the title is the overview's name there.
    pub(super) fn on_trail(&self, x: usize) -> bool {
        self.trail().is_some() && (2..1 + OVERVIEW.len()).contains(&x)
    }

    /// Sets the filter. When it hides the selection, the first file it
    /// keeps is selected.
    pub(super) fn set_filter(&mut self, filter: &str) {
        self.filter = filter.to_lowercase();
        if !self.filtered() {
            self.hits.clear();
        }
        self.stale = true;
        let before = self.selected_node;
        self.refresh();
        if self.selected_node != before
            && let Some(row) = self
                .rows
                .iter()
                .position(|r| matches!(self.nodes[r.node].kind, Kind::File(_)))
        {
            self.select(row);
        }
        self.relist_pages();
    }

    /// Whether `file` is one the filter keeps (every file without one).
    pub(super) fn in_scope(&mut self, file: usize) -> bool {
        // The all-files filter is for finding a file there, not a scope.
        if !self.filtered() || self.all.is_some() {
            return true;
        }
        self.refresh();
        self.hits.get(file).is_some_and(Option::is_some)
    }

    fn flatten(&mut self, dir: usize, depth: u32, keep: Option<&[bool]>) {
        for i in 0..self.nodes[dir].children().len() {
            let child = self.nodes[dir].children()[i];
            if keep.is_some_and(|k| !k[child]) {
                continue;
            }
            let own = Row {
                node: child,
                top: child,
                depth,
                line: None,
            };
            match self.nodes[child].kind {
                Kind::File(file) => {
                    self.file_rows[file] = Some(self.rows.len());
                    self.rows.push(own);
                    if let Some(outline) = &self.outline {
                        let lines = (1..).map(NonZeroU32::new).zip(outline.lines(file));
                        self.rows.extend(lines.map(|(line, at)| Row {
                            depth: depth + 1 + at.depth(),
                            line,
                            ..own
                        }));
                    }
                }
                Kind::Path(_) => self.rows.push(own),
                Kind::Commit { entry, open, .. } => {
                    let row = self.rows.len();
                    self.file_rows[entry] = Some(row);
                    self.rows.push(own);
                    // A filter shows what it keeps, folded or not.
                    if open || keep.is_some() {
                        self.flatten(child, depth + 1, keep);
                    } else {
                        self.hide(child, row);
                    }
                }
                // The outline's code, under no heading.
                Kind::Section {
                    section: Section::Changed,
                    ..
                } if self.outline.is_some() => self.flatten(child, depth, keep),
                Kind::Section { open, .. } => {
                    let row = self.rows.len();
                    self.rows.push(own);
                    // A heading over its files rather than a folder: they
                    // keep the tree's width.
                    if open || keep.is_some() {
                        self.flatten(child, depth, keep);
                    } else {
                        self.hide(child, row);
                    }
                }
                Kind::Dir { .. } => {
                    let mut bottom = child;
                    while let [only] = *self.nodes[bottom].children()
                        && self.nodes[only].is_dir()
                        && keep.is_none_or(|k| k[only])
                    {
                        bottom = only;
                    }
                    let row = self.rows.len();
                    self.rows.push(Row {
                        node: bottom,
                        ..own
                    });
                    let open = matches!(self.nodes[bottom].kind, Kind::Dir { open: true, .. });
                    if open || keep.is_some() {
                        self.flatten(bottom, depth + 1, keep);
                    } else {
                        self.hide(bottom, row);
                    }
                }
                Kind::Page(_) => {}
            }
        }
    }

    /// Points the files under a collapsed `dir` at its row.
    fn hide(&mut self, dir: usize, row: usize) {
        let mut stack = vec![dir];
        while let Some(node) = stack.pop() {
            match &self.nodes[node].kind {
                Kind::File(file) => self.file_rows[*file] = Some(row),
                Kind::Dir { children, .. }
                | Kind::Commit { children, .. }
                | Kind::Section { children, .. } => {
                    stack.extend(children);
                }
                Kind::Path(_) | Kind::Page(_) => {}
            }
        }
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(self.height));
    }

    /// Selects `row`, scrolling only as far as keeps it `SCROLLOFF` rows
    /// from the edges.
    fn select(&mut self, row: usize) {
        let Some(r) = self.rows.get(row) else {
            return;
        };
        self.selected = row;
        self.selected_node = Some(r.node);
        if let Some(outline) = &mut self.outline {
            outline.held = match (r.under(), &self.nodes[r.node].kind) {
                (Some(line), &Kind::File(file)) => outline.hold(file, line),
                _ => None,
            };
        }
        self.scroll = scrolled(self.scroll, row, self.height);
        self.clamp_scroll();
    }

    /// Moves the selection to the row of `file` if it isn't there already,
    /// or on a row under it. While the tree has the `keys`, not to a folded
    /// group of the outline's, which may be far below.
    pub(super) fn follow(&mut self, file: usize, keys: bool) {
        if self.follow_pages(file, keys) {
            return;
        }
        self.refresh();
        if let Some(Some(row)) = self.file_rows.get(file).copied()
            && self.rows[row].node != self.rows[self.selected].node
            && !(keys && self.folds_away(file))
        {
            self.select(row);
        }
    }

    /// The files of rows `from..to`, as far as there are rows.
    fn files_in(&self, from: usize, to: usize) -> impl Iterator<Item = usize> + '_ {
        let paged = self.page_rows_files(from..to);
        // The pages' rows, which show instead.
        let to = if paged.is_some() { 0 } else { to };
        let to = to.min(self.rows.len());
        self.rows[from.min(to)..to]
            .iter()
            .filter(|r| r.line.is_none())
            .filter_map(|r| match self.nodes[r.node].kind {
                Kind::File(file) => Some(file),
                Kind::Dir { .. }
                | Kind::Path(_)
                | Kind::Commit { .. }
                | Kind::Page(_)
                | Kind::Section { .. } => None,
            })
            .chain(paged.into_iter().flatten())
    }

    /// The first row the panel showed last.
    pub(super) fn scroll(&self) -> usize {
        self.pages_scroll().unwrap_or(self.scroll)
    }

    /// The files on the rows the panel showed last.
    pub(super) fn files_on_screen(&self) -> impl Iterator<Item = usize> + '_ {
        self.files_in(self.scroll(), self.scroll() + self.height)
    }

    /// [`Tree::files_on_screen`], then the files of a panel's height of
    /// rows below them and above them, where a scroll goes next.
    pub(super) fn files_near_screen(&self) -> Vec<usize> {
        let (top, height) = (self.scroll(), self.height);
        self.files_on_screen()
            .chain(self.files_in(top + height, top + 2 * height))
            .chain(self.files_in(top.saturating_sub(height), top))
            .collect()
    }

    pub(super) fn item(&self) -> Option<Item> {
        if self.paged() {
            return self.page_item();
        }
        let row = self.rows.get(self.selected)?;
        Some(match self.nodes[row.node].kind {
            Kind::File(file) | Kind::Page(file) => match row.under() {
                Some(line) => Item::Under {
                    file,
                    at: self.outline.as_ref()?.under(file, line)?,
                },
                None => Item::File(file),
            },
            Kind::Path(i) => Item::Path(i),
            Kind::Dir { open, .. } | Kind::Section { open, .. } => Item::Dir { open },
            Kind::Commit { entry, open, .. } => Item::Commit { file: entry, open },
        })
    }

    /// Moves the selection by `delta` rows and returns what it lands on.
    pub(super) fn step(&mut self, delta: isize) -> Option<Item> {
        if self.step_pages(delta) {
            return self.item();
        }
        self.refresh();
        let last = self.rows.len().checked_sub(1)?;
        let row = self.selected.saturating_add_signed(delta).min(last);
        self.select(row);
        self.item()
    }

    /// Moves by a panel's height.
    pub(super) fn page(&mut self, down: bool) -> Option<Item> {
        let delta = isize::try_from(self.height).unwrap_or(isize::MAX);
        self.step(if down { delta } else { -delta })
    }

    pub(super) fn set_open(&mut self, open: bool) {
        if self.fold_page(open) {
            return;
        }
        self.refresh();
        let Some(row) = self.rows.get(self.selected).copied() else {
            return;
        };
        let path = self.path(row.node);
        let in_outline = match &self.nodes[row.node].kind {
            Kind::Section { section, .. } if section.in_outline() => Some(*section),
            _ => None,
        };
        if let Kind::Dir { open: o, .. }
        | Kind::Commit { open: o, .. }
        | Kind::Section { open: o, .. } = &mut self.nodes[row.node].kind
        {
            *o = open;
            if let Some(all) = self.all.as_mut() {
                // Folders start folded here: the opened ones are kept.
                if open {
                    all.closed.remove(&path);
                    all.opened.insert(path);
                    self.load(row.node);
                } else {
                    all.opened.remove(&path);
                    all.closed.insert(path);
                }
            } else if let (Some(outline), Some(section)) = (&mut self.outline, in_outline) {
                outline.opened.retain(|s| *s != section);
                outline.opened.extend(open.then_some(section));
            } else if open {
                self.collapsed.remove(&path);
            } else {
                self.collapsed.insert(path);
            }
            self.stale = true;
            self.refresh();
        }
    }

    /// Selects the directory holding the selected row.
    pub(super) fn select_parent(&mut self) {
        if self.page_parent() {
            return;
        }
        self.refresh();
        let Some(row) = self.rows.get(self.selected) else {
            return;
        };
        let parent = self.nodes[row.top].parent;
        if let Some(r) = self.rows[..self.selected]
            .iter()
            .rposition(|r| r.node == parent)
        {
            self.select(r);
        }
    }

    /// A node's path, its name among collapsed ones: from below its
    /// section, so a folder folds the same with or without the section's
    /// heading, but with it for one of the outline's, where the path may be
    /// another section's too; a section's own is its heading.
    fn path(&self, mut node: usize) -> BString {
        let mut parts = Vec::new();
        let start = node;
        while node != ROOT {
            let heading = matches!(self.nodes[node].kind, Kind::Section { section, .. } if !section.in_outline());
            if node == start || !heading {
                parts.push(&self.nodes[node].name[..]);
            }
            node = self.nodes[node].parent;
        }
        parts.reverse();
        parts.join(&b'/').into()
    }

    /// The panel's height, borders included, for scrolling before it's
    /// first drawn.
    pub(super) fn set_height(&mut self, height: usize) {
        self.height = height.saturating_sub(2).max(1);
    }

    /// Scrolls the panel without moving the selection.
    pub(super) fn scroll_by(&mut self, delta: isize) {
        if self.scroll_pages(delta) {
            return;
        }
        self.scroll = self.scroll.saturating_add_signed(delta);
        self.clamp_scroll();
    }

    /// The row at panel line `y` (0 is the first row below the border).
    pub(super) fn click(&mut self, y: usize) -> Option<Item> {
        if let Some(there) = self.click_pages(y) {
            return self.item().filter(|_| there);
        }
        self.refresh();
        let y = y.checked_sub(usize::from(self.legend))?;
        let row = self.scroll + y;
        if row >= self.rows.len() || y >= self.height {
            return None;
        }
        self.select(row);
        self.item()
    }

    /// Draws the panel into columns `0..width` of rows `top..top + height`.
    /// With `joined`, its right edge is the divider of a frame going on
    /// to the right, and its corners there are `┬` and `┴`.
    #[expect(
        clippy::too_many_arguments,
        reason = "one call site, each a distinct input"
    )]
    pub(super) fn draw(
        &mut self,
        grid: &mut Grid,
        (top, height, width): (usize, usize, usize),
        files: &[Entry],
        totals: &Totals,
        comments: Option<&Comments>,
        listing: bool,
        focused: bool,
        joined: bool,
        theme: &Theme,
    ) {
        if height < 3 || width < 4 {
            return;
        }
        // Where it leaves the rows enough.
        self.legend = self.outline.is_some() && !self.paged() && height >= 12;
        self.height = height - 2 - usize::from(self.legend);
        self.refresh();
        self.clamp_scroll();
        self.draw_frame(
            grid,
            (top, height, width),
            totals,
            listing,
            focused,
            joined,
            theme,
        );
        if self.paged() {
            self.draw_pages(grid, (top + 1, width - 1), files, (theme, focused));
            return;
        }
        let top = top + usize::from(self.legend);
        if self.legend {
            draw_legend(grid, (2, top, width - 1), theme);
        }
        for (y, row) in self
            .rows
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.height)
        {
            let line = top + 1 + y - self.scroll;
            let selected = (y == self.selected).then_some(focused);
            self.draw_row(
                grid,
                line,
                *row,
                selected,
                (files, totals, comments),
                width - 1,
                theme,
            );
        }
    }

    /// The border, with the title and totals in its top edge.
    #[expect(
        clippy::too_many_arguments,
        reason = "one call site, each a distinct input"
    )]
    fn draw_frame(
        &self,
        grid: &mut Grid,
        place: (usize, usize, usize),
        totals: &Totals,
        listing: bool,
        focused: bool,
        joined: bool,
        theme: &Theme,
    ) {
        let growing = if listing { "+" } else { "" };
        let paged = self.paged();
        let name = match &self.outline {
            Some(_) if paged => " Walkthrough",
            Some(_) => " Outline",
            None => " Files",
        };
        let parts = if let Some(all) = &self.all {
            let mut parts = vec![
                (" All files".to_owned(), Role::Plain),
                (format!(" · {}", all.version), Role::Dim),
            ];
            if all.listing {
                parts.push((" · listing…".to_owned(), Role::Dim));
            }
            if !self.filter.is_empty() {
                let count = match &all.matched {
                    _ if all.scoring => " · scoring…".to_owned(),
                    Some((shown, total)) if shown.len() < *total => {
                        format!(" · {}/{}", shown.len(), total)
                    }
                    Some((_, total)) => format!(" · {total}"),
                    None => " · scoring…".to_owned(),
                };
                parts.push((count, Role::Dim));
                parts.push((format!(" · {}", self.filter), Role::Hint));
            }
            parts
        } else if self.filtered() {
            let kept = self.hits.iter().filter(|h| h.is_some()).count();
            let mut parts = vec![
                (name.to_owned(), Role::Plain),
                (format!(" · {kept}/{}{growing}", totals.files), Role::Dim),
            ];
            match &self.only {
                _ if let Some(part) = self.trail() => {
                    parts[0] = (OVERVIEW.to_owned(), Role::Hint);
                    let room = place.2.saturating_sub(OVERVIEW.width() + 6);
                    parts.insert(1, (format!(" › {}", fit_left(part, room)), Role::Plain));
                }
                Some(Only { part: None, .. }) => {
                    parts.push((" · with comments".to_owned(), Role::Hint));
                }
                // Before the count, which goes first where there's no room.
                Some(Only {
                    part: Some(part), ..
                }) => {
                    let room = place.2.saturating_sub(name.width() + 6);
                    parts.insert(1, (format!(" · {}", fit_left(part, room)), Role::Hint));
                }
                None => {}
            }
            if !self.filter.is_empty() {
                parts.push((format!(" · {}", self.filter), Role::Hint));
            }
            parts
        } else if let Some(shown) = self.lens_files.filter(|_| paged) {
            // More of them may have some of it once they're read.
            let left = (self.outline.as_ref()).and_then(|o| o.left());
            let more = if left.is_some() { "+" } else { "" };
            let of = plural(totals.files, "file");
            vec![
                (name.to_owned(), Role::Plain),
                (format!(" · {shown}{more} of {of}"), Role::Dim),
            ]
        } else if paged && let Some(left) = self.outline.as_ref().and_then(|o| o.left()) {
            // The changes of those aren't among the rows yet.
            vec![
                (name.to_owned(), Role::Plain),
                (format!(" · reading {}", plural(left, "file")), Role::Dim),
            ]
        } else if let Some(read) = self.outline.as_ref().and_then(|o| o.progress()) {
            vec![
                (name.to_owned(), Role::Plain),
                (" · reading uses".to_owned(), Role::Dim),
                (format!(" {read}%"), Role::Dim),
            ]
        } else {
            vec![
                (name.to_owned(), Role::Plain),
                (format!(" · {}{growing}", totals.files), Role::Dim),
                (format!(" +{}", totals.added), Role::Added),
                (format!(" -{}", totals.removed), Role::Removed),
            ]
        };
        let typing = self
            .editing
            .then_some((self.filter.as_str(), "type to filter · esc clear "));
        frame(grid, place, &parts, typing, (focused, joined), theme);
    }

    /// `row` at screen line `line`, its counts in the column `totals`
    /// sizes, ending at column `end`; a file with comments has their count
    /// just left of that column. A selected row (`Some`, whether the tree
    /// has the keys) takes the theme's selection background, its name in
    /// bold; letters and counts keep their colors.
    #[expect(
        clippy::too_many_arguments,
        reason = "one call site, each a distinct input"
    )]
    fn draw_row(
        &self,
        grid: &mut Grid,
        line: usize,
        row: Row,
        selected: Option<bool>,
        (files, totals, comments): (&[Entry], &Totals, Option<&Comments>),
        end: usize,
        theme: &Theme,
    ) {
        let inner = end - 1;
        let look = Look { theme, selected };
        look.fill(grid, line, end);
        let style = |role, dim| look.style(role, dim);
        let named = |role, dim| look.named(role, dim);
        let indent = (row.depth as usize * 2).min(inner / 2);
        let x = 2 + indent;
        match self.nodes[row.node].kind {
            Kind::File(file) if row.line.is_some() => {
                let shown = (self.outline.as_ref().zip(row.under()))
                    .and_then(|(outline, at)| outline.shown(file, at));
                if let Some(shown) = shown {
                    let dim = files[file].viewed() || self.row_read(row);
                    draw_shown(grid, (x, line, end), &shown, None, &look, dim);
                }
            }
            Kind::Page(_) => {
                let x = grid.put_str(x, line, end, "≡ ", style(Role::Dim, false));
                let count = comments.map_or(0, Comments::conversation_len).to_string();
                let at = end.saturating_sub(count.width() + 1);
                grid.put_str(x, line, at, "Conversation", named(Role::Plain, false));
                if at > x {
                    grid.put_str(at, line, end, &count, style(Role::Hint, false));
                }
            }
            Kind::Dir { open, .. } | Kind::Section { open, .. } | Kind::Commit { open, .. } => {
                let glyph = if open { "▼ " } else { "▶ " };
                let x = grid.put_str(x, line, end, glyph, style(Role::Dim, false));
                if let Kind::Commit { .. } = self.nodes[row.node].kind {
                    let label = escape(&self.nodes[row.node].name);
                    let (id, subject) = label.split_once(' ').unwrap_or((&label, ""));
                    let x = grid.put_str(x, line, end, id, style(Role::CommitHeader, false));
                    let subject = fit_right(subject, end.saturating_sub(x + 2));
                    grid.put_str(x + 1, line, end, &subject, named(Role::Plain, false));
                } else {
                    let (label, role) = self.group_label(row, end.saturating_sub(x + 1));
                    grid.put_str(x, line, end, &label, named(role, false));
                }
            }
            Kind::File(file) => {
                let entry = &files[file];
                let dim = entry.viewed();
                let (letter, role) = letter(entry);
                let x = grid.put_str(x, line, end, letter, style(role, dim)) + 1;
                let name = escape(&self.nodes[row.node].name);
                let (mut stats_x, counts) = match &self.outline {
                    Some(outline) => self.outline_counts(outline, row, entry, (x, end), totals),
                    None => place_counts(entry.counts(), (x, end), totals),
                };
                if let Some((n, look)) = comments.and_then(|c| c.tally(&entry.change().path)) {
                    let tag = n.to_string();
                    let at = stats_x.saturating_sub(tag.width() + 1);
                    if at > x {
                        grid.put_str(at, line, stats_x, &tag, style(look_role(look), false));
                        stats_x = at;
                    }
                }
                let (at_old, old) = &self.at_old;
                if at_old.contains(&file) {
                    let at = stats_x.saturating_sub(old.width() + 1);
                    if at > x {
                        grid.put_str(at, line, stats_x, old, style(Role::Dim, false));
                        stats_x = at;
                    }
                }
                let room = stats_x.saturating_sub(x + 1);
                let shown = fit_left(&name, room);
                // The filter's matches, when the name shows whole.
                let hits = self
                    .hits
                    .get(file)
                    .and_then(Option::as_ref)
                    .filter(|_| shown == name);
                // The all-files tree tells changed files apart by color.
                let name_role = self.all.as_ref().map_or(Role::Plain, |_| role);
                fuzzy::put_marked(
                    grid,
                    (x, line, stats_x),
                    &shown,
                    hits.map_or(&[][..], Vec::as_slice),
                    (named(name_role, dim), named(Role::Hint, dim)),
                );
                for (text, role, at) in counts {
                    grid.put_str(at, line, end, &text, style(role, dim));
                }
            }
            Kind::Path(_) => {
                let name = escape(&self.nodes[row.node].name);
                let x = x + 2;
                let shown = fit_left(&name, end.saturating_sub(x + 1));
                grid.put_str(x, line, end, &shown, named(Role::Plain, false));
            }
        }
    }

    /// What a file's row counts in the outline, placed as
    /// [`place_counts`] does: its changed definitions, those that moved
    /// when it has no others, or its lines where it has none listed. A row that may come to show either keeps room
    /// for both, and shows nothing until it's known which.
    fn outline_counts(
        &self,
        outline: &Outlines,
        row: Row,
        entry: &Entry,
        (x, end): (usize, usize),
        totals: &Totals,
    ) -> (usize, Vec<(String, Role, usize)>) {
        let (lines_x, lines) = place_counts(entry.counts(), (x, end), totals);
        let (Kind::File(file), None | Some(Section::Changed | Section::Tests)) =
            (&self.nodes[row.node].kind, self.section_of(row.node))
        else {
            return (lines_x, lines);
        };
        let marks = outline.counts(*file);
        let (marks_x, placed) = place_marks(marks, (x, end));
        let last = |text: String, role| {
            let at = end.saturating_sub(1 + text.width()).max(x);
            vec![(text, role, at)]
        };
        let counts = if marks.is_some() {
            placed
        } else if outline.reading(*file, entry) {
            Vec::new()
        } else if outline.unknown(*file) {
            last(NO_OUTLINE.to_owned(), Role::Dim)
        } else if outline.moved(*file) > 0 {
            last(short('»', outline.moved(*file), MAX_DIGITS), Role::Moved)
        } else {
            lines
        };
        (lines_x.min(marks_x), counts)
    }

    /// The section `node` is in.
    fn section_of(&self, mut node: usize) -> Option<Section> {
        while node != ROOT {
            if let Kind::Section { section, .. } = self.nodes[node].kind {
                return Some(section);
            }
            node = self.nodes[node].parent;
        }
        None
    }

    /// A folder's or a section's row label within `room` columns: a
    /// folder's path, cut from the left, or a section's heading and count.
    fn group_label(&self, row: Row, room: usize) -> (String, Role) {
        if let Kind::Section { section, files, .. } = self.nodes[row.node].kind {
            // Short of room the words are cut, never the count.
            let count = format!(" ({files})");
            let words = fit_right(section.label(), room.saturating_sub(count.len()));
            return (words + &count, Role::Dim);
        }
        let mut label = escape(&self.path_between(row.top, row.node));
        label.push('/');
        // In the all-files tree, the strongest change inside colors it.
        let mark = (self.all.as_ref())
            .and_then(|a| a.marks.get(&row.node).or_else(|| a.marks.get(&row.top)));
        (
            fit_left(&label, room),
            mark.map_or(Role::Plain, |&(_, role)| role),
        )
    }

    /// The names from directory `top` down to `bottom`, joined by `/`.
    fn path_between(&self, top: usize, bottom: usize) -> BString {
        let mut parts = Vec::new();
        let mut node = bottom;
        loop {
            parts.push(&self.nodes[node].name[..]);
            if node == top {
                break;
            }
            node = self.nodes[node].parent;
        }
        parts.reverse();
        parts.join(&b'/').into()
    }
}

/// Draws the left panel's border into columns `0..width` of rows
/// `top..top + height`: `parts` of its title in the top edge, whole ones
/// only, the last dropped first, since a number cut short would read as a
/// smaller one; `typing`, what's typed and a hint shown while it's empty,
/// in the bottom edge. With `joined`, its right edge is the divider of a
/// frame going on to the right, and its corners there are `┬` and `┴`.
pub(super) fn frame(
    grid: &mut Grid,
    (top, height, width): (usize, usize, usize),
    parts: &[(String, Role)],
    typing: Option<(&str, &str)>,
    (focused, joined): (bool, bool),
    theme: &Theme,
) {
    let border = theme.style(if focused { Role::Hint } else { Role::Dim });
    let bottom = top + height - 1;
    for y in top + 1..bottom {
        grid.put_str(0, y, width, "│", border);
        grid.put_str(width - 1, y, width, "│", border);
    }
    let (top_right, bottom_right) = if joined {
        ("┬", "┴")
    } else {
        ("┐", "┘")
    };
    for (y, left, right) in [(top, "┌", top_right), (bottom, "└", bottom_right)] {
        grid.put_str(0, y, width, left, border);
        for x in 1..width - 1 {
            grid.put_str(x, y, width, "─", border);
        }
        grid.put_str(width - 1, y, width, right, border);
    }
    let end = width - 1;
    let room = end.saturating_sub(2);
    let mut shown = parts.len();
    while shown > 1 && parts[..shown].iter().map(|(t, _)| t.width()).sum::<usize>() > room {
        shown -= 1;
    }
    let mut x = 1;
    for (text, role) in &parts[..shown] {
        x = grid.put_str(x, top, end, text, theme.style(*role));
    }
    grid.put_str(x, top, end, " ", theme.style(Role::Plain));
    if let Some((typed, hint)) = typing {
        // Right of the `«` the viewer puts in the corner.
        let text = format!(" /{typed}▏ ");
        let x = grid.put_str(2, bottom, end, &text, theme.style(Role::Hint));
        if typed.is_empty() {
            grid.put_str(x, bottom, end, hint, theme.style(Role::Dim));
        }
    }
}

/// Lets `gone` go on a thread of its own: freeing it would wait on the
/// allocator.
pub(super) fn drop_later(gone: impl Send + 'static) {
    let free = std::thread::Builder::new().name("dffy-free".into());
    drop(free.spawn(move || drop(gone)));
}

impl Tree {
    /// Frees what was replaced since the last frame, as [`drop_later`] does.
    /// Call it once the frame is made: freeing while it's made slows the
    /// frame's own allocations, which glibc's allocator then spends merging
    /// what the other thread freed.
    pub(super) fn free_replaced(&mut self) {
        if !self.replaced.is_empty() {
            drop_later(std::mem::take(&mut self.replaced));
        }
    }
}

/// `text` within `max` columns, cut on the right.
pub(super) fn fit_right(text: &str, max: usize) -> String {
    cut_right(text, max).into_owned()
}

/// [`fit_right`] for text that a frame draws and mostly fits as it is.
fn cut_right(text: &str, max: usize) -> Cow<'_, str> {
    if text.width() <= max {
        return Cow::Borrowed(text);
    }
    let mut used = 1;
    let mut out: String = text
        .clusters()
        .take_while(|(.., w)| {
            used += w;
            used <= max
        })
        .map(|(_, piece, _)| piece)
        .collect();
    if max > 0 {
        out.push('…');
    }
    Cow::Owned(out)
}

/// `path` within `max` columns, cut from the left so the file name stays.
pub(super) fn fit_left(path: &str, max: usize) -> String {
    if path.width() <= max {
        return path.to_owned();
    }
    let clusters: Vec<_> = path.clusters().collect();
    let mut start = path.len();
    let mut used = 1;
    for &(i, _, w) in clusters.iter().rev() {
        if used + w > max {
            break;
        }
        used += w;
        start = i;
    }
    format!("…{}", &path[start..])
}

#[cfg(test)]
mod tests {
    use dffy_core::document::{Document, Source};
    use dffy_core::git::{FileChange, Mode, Side, Status};
    use dffy_core::outline::{Mentions, Outline};

    use super::*;
    use crate::tui::piped::Body;

    fn change(path: &str, status: Status) -> FileChange {
        let side = Some(Side::Worktree {
            mode: Mode::File,
            id: None,
        });
        let (old, new) = match status {
            Status::Added | Status::Untracked => (None, side),
            Status::Deleted => (side, None),
            _ => (side, side),
        };
        FileChange {
            path: path.into(),
            status,
            old,
            new,
            staging: None,
        }
    }

    /// A path, its status and its counts when known.
    type Listed<'a> = (&'a str, Status, Option<(usize, usize)>);

    fn files(list: &[Listed]) -> Document<Body> {
        let mut doc = Document::default();
        for (i, (path, status, counts)) in list.iter().enumerate() {
            doc.push(change(path, status.clone()), Source::Repo);
            if let Some((added, removed)) = *counts {
                doc.set_counts(i, Counts { added, removed });
            }
        }
        doc
    }

    fn draw(tree: &mut Tree, files: &[Entry], height: usize) -> String {
        let mut grid = Grid::new(34, height);
        let totals = Totals::of(files, false);
        tree.draw(
            &mut grid,
            (0, height, 34),
            files,
            &totals,
            None,
            false,
            true,
            false,
            &Theme::default_theme(),
        );
        (0..height)
            .map(|y| grid.row_text(y).trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn sample(counted: bool) -> Document<Body> {
        let n = |a, r| counted.then_some((a, r));
        files(&[
            ("README.md", Status::Modified, n(3, 1)),
            ("crates/dffy/src/tui/app.rs", Status::Modified, n(120, 45)),
            ("crates/dffy/src/tui/tree.rs", Status::Added, n(480, 0)),
            ("crates/dffy/src/tui/sidebar.rs", Status::Deleted, n(0, 119)),
            ("docs/guide.md", Status::Untracked, n(12, 0)),
        ])
    }

    fn tree_of(files: &[Entry]) -> Tree {
        let mut tree = Tree::default();
        for (i, e) in files.iter().enumerate() {
            tree.insert(i, &e.change().path, Section::of(e));
        }
        tree
    }

    #[test]
    fn single_child_folders_compact_and_directories_collapse() {
        let files_doc = sample(true);
        let files = files_doc.files();
        let mut tree = tree_of(files);
        insta::assert_snapshot!(draw(&mut tree, files, 10), @r"
        ┌ Files · 5 +615 -165 ───────────┐
        │ M README.md            +3   -1 │
        │ ▼ crates/dffy/src/tui/         │
        │   M app.rs           +120  -45 │
        │   D sidebar.rs            -119 │
        │   A tree.rs          +480      │
        │ ▼ docs/                        │
        │   ? guide.md          +12      │
        │                                │
        └────────────────────────────────┘
        ");
        // Down to the chain's row, then collapse it.
        tree.step(1);
        tree.set_open(false);
        insta::assert_snapshot!(draw(&mut tree, files, 10), @r"
        ┌ Files · 5 +615 -165 ───────────┐
        │ M README.md            +3   -1 │
        │ ▶ crates/dffy/src/tui/         │
        │ ▼ docs/                        │
        │   ? guide.md          +12      │
        │                                │
        │                                │
        │                                │
        │                                │
        └────────────────────────────────┘
        ");
        tree.set_open(true);
        assert_eq!(tree.step(1), Some(Item::File(1)));
        tree.select_parent();
        assert_eq!(tree.item(), Some(Item::Dir { open: true }));
        assert_eq!(tree.selected, 1);
    }

    #[test]
    fn a_large_count_arriving_mid_pass_moves_nothing() {
        let mut files = sample(false);
        let mut tree = tree_of(files.files());
        let before = draw(&mut tree, files.files(), 10);
        // app.rs, counted while the others aren't yet: shown in thousands
        // within the placeholder.
        files.set_counts(
            1,
            Counts {
                added: 12345,
                removed: 0,
            },
        );
        let after = draw(&mut tree, files.files(), 10);
        for (a, b) in before.lines().zip(after.lines()).skip(1) {
            if b.contains("app.rs") {
                assert_eq!(b, "│   M app.rs           +12k      │");
                assert_eq!(a, "│   M app.rs                     │");
            } else {
                assert_eq!(a, b);
            }
        }
    }

    /// A folded folder stays folded once a file opened outside the diff
    /// puts the diff's files under a heading, and once it's gone again.
    #[test]
    fn a_folded_folder_stays_folded_with_or_without_the_heading() {
        let mut doc = sample(true);
        let mut tree = tree_of(doc.files());
        // The chain's row, folded.
        tree.step(1);
        tree.set_open(false);
        let side = Side::Worktree {
            mode: Mode::File,
            id: None,
        };
        let opened = doc.show_unchanged(FileChange::unchanged("notes.txt".into(), side));
        tree.rebuild(doc.files());
        let shown = draw(&mut tree, doc.files(), 12);
        assert!(shown.contains("Changed in this diff (5)"), "{shown}");
        assert!(shown.contains("▶ crates/dffy/src/tui/"), "{shown}");
        assert!(doc.close_unchanged(opened));
        tree.rebuild(doc.files());
        let shown = draw(&mut tree, doc.files(), 12);
        assert!(!shown.contains("Changed in this diff"), "{shown}");
        assert!(shown.contains("▶ crates/dffy/src/tui/"), "{shown}");
    }

    fn modified(paths: &[&str]) -> Document<Body> {
        let list: Vec<Listed> = (paths.iter())
            .map(|p| (*p, Status::Modified, Some((3, 1))))
            .collect();
        files(&list)
    }

    /// The outline of `files`, none read.
    fn outline_tree(files: &[Entry]) -> Tree {
        let mut tree = tree_of(files);
        tree.set_outline(true);
        tree.rebuild(files);
        tree.refresh();
        tree
    }

    /// The outline of a Rust file that went from `old` to `new`.
    fn outline(old: &str, new: &str) -> Outline {
        use dffy_core::diff::{Options, Text, hunks};
        let text = |s: &str| Text::new(s.as_bytes().to_vec());
        let (old, new) = (text(old), text(new));
        let diff = dffy_core::git::FileDiff {
            change: change("src/lib.rs", Status::Modified),
            hunks: hunks(&old, &new, &Options::default()),
            old,
            new,
            binary: false,
            too_large: false,
            note: None,
        };
        Outline::of(&diff, crate::grammars()).expect("the query compiles")
    }

    /// [`outline`]'s sides for one of every mark, and a line outside.
    const BEFORE: &str = "use std::fs;

struct Store;

impl Store {
    fn get(&self) -> u8 {
        0
    }

    fn put(&self) -> u8 {
        0
    }
}

fn early(x: u8) -> u8 {
    x
}

fn gone() {}
";
    const AFTER: &str = "use std::io;

struct Store;

impl Store {
    fn get(&self) -> u16 {
        0
    }

    fn put(&self) -> u8 {
        1
    }
}

fn early(x: u8) -> u8 {
    x + 1
}

fn fresh() {}
";

    fn read(tree: &mut Tree, files: &[Entry], file: usize, old: &str, new: &str) {
        take(tree, files, file, outline(old, new));
    }

    fn take(tree: &mut Tree, files: &[Entry], file: usize, outline: Outline) {
        let read = Read {
            outline,
            mentions: Mentions::default(),
            entries: Vec::new(),
            facts: None,
        };
        tree.outline_read(file, &files[file], Ok(read));
    }

    /// Selects `file`'s row and opens it.
    fn open(tree: &mut Tree, files: &[Entry], file: usize) -> bool {
        let row = tree.file_rows[file].expect("a row");
        tree.select(row);
        tree.open_file(file, &files[file])
    }

    /// The code's files come first, in folders, then the others in folded
    /// groups that count them, by their paths alone. A group's folders fold
    /// apart from the code's of the same path.
    #[test]
    fn the_outline_puts_tests_docs_and_other_files_in_folded_groups() {
        let doc = modified(&[
            "Cargo.toml",
            "README.md",
            "core/src/lib.rs",
            "core/tests/api.rs",
            "core/tests/cli.rs",
        ]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        insta::assert_snapshot!(draw(&mut tree, files, 8), @r"
        ┌ Outline · 5 +15 -5 ────────────┐
        │ ▼ core/src/                    │
        │   M lib.rs                     │
        │ ▶ Tests (2)                    │
        │ ▶ Docs (1)                     │
        │ ▶ Other files (1)              │
        │                                │
        └────────────────────────────────┘
        ");
        tree.step(2);
        tree.set_open(true);
        tree.step(1);
        tree.set_open(false);
        tree.rebuild(files);
        assert_eq!(
            rows(&mut tree, files, 10),
            [
                "▼ core/src/",
                "M lib.rs",
                "▼ Tests (2)",
                "▶ core/tests/",
                "▶ Docs (1)",
                "▶ Other files (1)",
            ]
        );
        tree.set_outline(false);
        tree.rebuild(files);
        assert_eq!(
            rows(&mut tree, files, 10)[2..5],
            ["▼ core/", "▼ src/", "M lib.rs             +3 -1"],
            "the files again"
        );
    }

    /// Under a commit, its code is in its tree, the groups after it, and
    /// files opened outside the diff stay last, with no heading over the
    /// code that would call it all that changed.
    #[test]
    fn the_outlines_groups_come_after_a_commits_code_and_before_files_outside() {
        let mut doc: Document<Body> = Document::default();
        let commit = dffy_core::patch::Commit {
            id: None,
            subject: String::new(),
            lines: Vec::new(),
        };
        doc.push(
            change("0123abc Subject", Status::Modified),
            Source::Commit(Arc::new(commit)),
        );
        for path in ["a.rs", "tests/a.rs"] {
            doc.push(change(path, Status::Modified), Source::Repo);
        }
        let side = Side::Worktree {
            mode: Mode::File,
            id: None,
        };
        doc.show_unchanged(FileChange::unchanged("notes.txt".into(), side));
        let mut tree = outline_tree(doc.files());
        assert_eq!(
            rows(&mut tree, doc.files(), 10),
            [
                "▼ 0123abc Subject",
                "M a.rs",
                "▶ Tests (1)",
                "▼ Not in this diff (1)",
                "· notes.txt",
            ]
        );
        assert!(!open(&mut tree, doc.files(), 3), "nothing of it changed");
        let mut doc = modified(&["a.rs", "tests/a.rs"]);
        doc.show_unchanged(FileChange::unchanged("notes.txt".into(), side));
        assert_eq!(
            rows(&mut outline_tree(doc.files()), doc.files(), 10),
            [
                "M a.rs",
                "▶ Tests (1)",
                "▼ Not in this diff (1)",
                "· notes.txt",
            ]
        );
    }

    /// An open file lists its changed declarations and removals, a member
    /// under its type, and the rest under one row that opens them, each
    /// with a letter for how it changed.
    #[test]
    fn an_open_file_lists_its_changes_and_the_rest_under_one_row() {
        let doc = modified(&["src/lib.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        read(&mut tree, files, 0, BEFORE, AFTER);
        assert!(open(&mut tree, files, 0));
        insta::assert_snapshot!(draw(&mut tree, files, 8), @r"
        ┌ Outline · 1 +3 -1 ─────────────┐
        │ ▼ src/                         │
        │   M lib.rs          A1  M3  D1 │
        │     · Store                    │
        │       M get                    │
        │     D gone                     │
        │     ▶ 4 more                   │
        └────────────────────────────────┘
        ");
        tree.step(4);
        assert_eq!(
            tree.item(),
            Some(Item::Under {
                file: 0,
                at: Under::More
            })
        );
        tree.toggle_rest(0);
        insta::assert_snapshot!(draw(&mut tree, files, 13), @r"
        ┌ Outline · 1 +3 -1 ─────────────┐
        │ b body m changed M declaration │
        │ ▼ src/                         │
        │   M lib.rs          A1  M3  D1 │
        │     · Store                    │
        │       M get                    │
        │     D gone                     │
        │     ▼ 4 more                   │
        │     b put Store                │
        │     b early                    │
        │     A fresh                    │
        │     · other lines              │
        └────────────────────────────────┘
        ");
        assert!(!tree.open_file(0, &files[0]), "open already");
        assert!(tree.close_file());
        assert_eq!(tree.item(), Some(Item::File(0)));
        assert_eq!(rows(&mut tree, files, 8).len(), 2);
    }

    /// A file whose changes are all in bodies or new lists them directly,
    /// and one that changes no definition doesn't open.
    #[test]
    fn a_file_with_nothing_to_show_first_lists_the_rest() {
        let doc = modified(&["a.rs", "b.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        read(&mut tree, files, 0, "", "fn fresh() {}\n");
        read(&mut tree, files, 1, "// one\n", "// two\n");
        assert!(open(&mut tree, files, 0));
        assert_eq!(
            rows(&mut tree, files, 8),
            [
                "M a.rs              A1",
                "A fresh",
                "M b.rs                   +3 -1"
            ]
        );
        assert!(!open(&mut tree, files, 1));
    }

    /// A file with no outline opens to why, and one still being read to
    /// that until it comes.
    #[test]
    fn a_file_with_no_outline_opens_to_why() {
        let mut list = vec![("a.rs", Status::Modified, None)];
        list.push(("c.rs", Status::Modified, None));
        let doc = files(&list);
        let files = doc.files();
        let mut tree = outline_tree(files);
        assert!(open(&mut tree, files, 0));
        assert!(open(&mut tree, files, 1));
        let binary = Outline::unread(Group::Code, dffy_core::outline::Unlisted::Binary);
        take(&mut tree, files, 1, binary);
        assert_eq!(
            rows(&mut tree, files, 10),
            ["M a.rs", "reading…", "M c.rs", "binary, no outline",]
        );
        tree.step(-10);
        tree.step(1);
        read(&mut tree, files, 0, "", "fn fresh() {}\n");
        assert_eq!(tree.item(), Some(Item::File(0)), "the note went");
        tree.outline_read(0, &files[0], Err("gone\x1b".to_owned()));
        let shown = rows(&mut tree, files, 10);
        assert!(shown.contains(&"gone^[".to_owned()), "{shown:?}");
        // Code being written, after a function that is.
        read(&mut tree, files, 0, "", "fn fresh() {}\nfn half( {\n");
        assert_eq!(
            rows(&mut tree, files, 10)[1..4],
            ["A fresh", "· other lines", "some code doesn't parse"]
        );
        // Fixed, or broken on both sides, as by macros.
        for new in ["fn fresh() {}\n", "fn fresh() {}\nfn other( {\n"] {
            read(&mut tree, files, 0, "fn half( {\n", new);
            let shown = rows(&mut tree, files, 10);
            let said = shown.iter().any(|row| row.contains("doesn't parse"));
            assert!(!said, "{shown:?}");
        }
    }

    /// Reading a file's outline never moves a name: its column is kept
    /// whether or not it's read.
    #[test]
    fn outlines_arriving_never_move_names() {
        let doc = modified(&["src/a_module_with_a_rather_long_name.rs", "src/b.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        let before = draw(&mut tree, files, 6);
        read(&mut tree, files, 0, BEFORE, AFTER);
        let after = draw(&mut tree, files, 6);
        assert_ne!(before, after);
        for (a, b) in before.lines().zip(after.lines()) {
            let cut = |s: &str| s.chars().take(21).collect::<String>();
            assert_eq!(cut(a), cut(b));
        }
        insta::assert_snapshot!(after, @r"
        ┌ Outline · 2 +6 -2 ─────────────┐
        │ ▼ src/                         │
        │   M …long_name.rs   A1  M3  D1 │
        │   M b.rs                       │
        │                                │
        └────────────────────────────────┘
        ");
    }

    /// The cursor stays on its change as the file's outline comes anew,
    /// rows above it come, and the list is built again; with the change
    /// gone it's on the file.
    #[test]
    fn the_cursor_stays_on_its_change() {
        let doc = modified(&["src/a.rs", "src/b.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        read(&mut tree, files, 1, BEFORE, AFTER);
        open(&mut tree, files, 1);
        tree.step(3);
        let gone = tree.item();
        let on = |tree: &mut Tree| {
            tree.refresh();
            let Some(Item::Under { file, at }) = tree.item() else {
                panic!("{:?}", tree.item());
            };
            let row = tree.rows[tree.selected].under().expect("under a file");
            let outline = tree.outline.as_ref().expect("on");
            (file, at, outline.shown(file, row).expect("shown").name)
        };
        let (file, at, name) = on(&mut tree);
        assert_eq!((file, name.as_str()), (1, "gone"), "{gone:?}");
        // The file above opens: rows come above it.
        tree.outline.as_mut().expect("on").open(0, &files[0]);
        read(&mut tree, files, 0, BEFORE, AFTER);
        assert_eq!(on(&mut tree), (1, at, "gone".to_owned()));
        // Read again with a change before it.
        read(
            &mut tree,
            files,
            1,
            BEFORE,
            &format!("fn first() {{}}\n{AFTER}"),
        );
        assert_eq!(on(&mut tree).2, "gone");
        // The list again, at other places.
        let again = modified(&["src/0.rs", "src/a.rs", "src/b.rs"]);
        let before = tree.rows.len();
        tree.rebuild(again.files());
        tree.follow(2, true);
        assert_eq!((on(&mut tree).0, on(&mut tree).2), (2, "gone".to_owned()));
        assert_eq!(tree.rows.len(), before + 1, "each file open as it was");
        read(&mut tree, again.files(), 2, "", "fn other() {}\n");
        assert_eq!(tree.item(), Some(Item::File(2)));
    }

    /// A change moved under the closed "more" row keeps the cursor, the
    /// row opening.
    #[test]
    fn a_change_gone_under_more_is_shown_there() {
        let doc = modified(&["src/a.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        read(
            &mut tree,
            files,
            0,
            "fn a() {}\nfn b() {}\n",
            "fn a(x: u8) {}\nfn b(x: u8) {}\n",
        );
        open(&mut tree, files, 0);
        // On `b`.
        tree.step(2);
        read(
            &mut tree,
            files,
            0,
            "fn a() {}\nfn b() {}\n",
            "fn a(x: u8) {}\nfn b() { a(1) }\n",
        );
        assert_eq!(
            rows(&mut tree, files, 8),
            [
                "▼ src/",
                "M a.rs                M2",
                "M a",
                "▼ 1 more",
                "b b"
            ]
        );
        assert_eq!(tree.selected, 4);
    }

    /// Rows coming above the cursor leave it where it is on screen.
    #[test]
    fn rows_coming_above_the_cursor_dont_move_it_on_screen() {
        let doc = modified(&["a.rs", "b.rs", "c.rs", "d.rs", "e.rs", "f.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        draw(&mut tree, files, 6);
        open(&mut tree, files, 0);
        tree.select(tree.file_rows[4].expect("e.rs"));
        let line = |tree: &Tree| tree.selected - tree.scroll;
        let before = line(&tree);
        read(&mut tree, files, 0, BEFORE, AFTER);
        assert_eq!(tree.item(), Some(Item::File(4)));
        assert_eq!(line(&tree), before);
    }

    /// Rows coming above a screen scrolled away from the cursor leave what's
    /// on it where it is.
    #[test]
    fn rows_coming_above_a_scrolled_screen_dont_move_it() {
        let names: Vec<String> = (0..20).map(|i| format!("f{i:02}.rs")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let doc = modified(&refs);
        let files = doc.files();
        let mut tree = outline_tree(files);
        draw(&mut tree, files, 6);
        open(&mut tree, files, 0);
        tree.scroll_by(10);
        let before = rows(&mut tree, files, 6);
        assert!(!before.contains(&"M f00.rs".to_owned()), "{before:?}");
        read(&mut tree, files, 0, BEFORE, AFTER);
        assert_eq!(rows(&mut tree, files, 6), before);
    }

    /// A list that loses the file the cursor is in leaves the screen where
    /// it is.
    #[test]
    fn a_file_gone_from_the_list_leaves_the_screen_where_it_is() {
        let names: Vec<String> = (0..40).map(|i| format!("f{i:02}.rs")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let doc = modified(&refs);
        let mut tree = outline_tree(doc.files());
        draw(&mut tree, doc.files(), 12);
        read(&mut tree, doc.files(), 20, BEFORE, AFTER);
        open(&mut tree, doc.files(), 20);
        tree.step(2);
        let top = tree.scroll;
        assert!(top > 10, "{top}");
        let left = modified(&[&refs[..20], &refs[21..]].concat());
        tree.rebuild(left.files());
        assert_eq!(tree.scroll, top);
        // The file shown in its place.
        tree.follow(20, true);
        assert_eq!(tree.item(), Some(Item::File(20)));
        assert_eq!(tree.scroll, top);
    }

    /// A list read again keeps the cursor on its row, and a file of a
    /// folded group shown leaves it there while the tree has the keys.
    #[test]
    fn a_list_read_again_keeps_the_row_selected() {
        let doc = modified(&["Cargo.toml", "src/a.rs", "src/b.rs"]);
        let mut tree = outline_tree(doc.files());
        assert_eq!(tree.item(), Some(Item::Dir { open: true }));
        let again = modified(&["Cargo.toml", "a.rs", "src/a.rs", "src/b.rs"]);
        assert!(tree.rebuild(again.files()));
        assert_eq!(
            rows(&mut tree, again.files(), 8)[tree.selected],
            "▼ src/",
            "after the new file"
        );
        tree.follow(0, true);
        assert_eq!(tree.item(), Some(Item::Dir { open: true }));
        tree.follow(0, false);
        assert_eq!(tree.item(), Some(Item::Dir { open: false }));
    }

    /// A closed file whose outline couldn't be read is marked, where one
    /// that changes no definition, or whose language has none, has its
    /// lines.
    #[test]
    fn a_closed_file_with_no_outline_is_marked() {
        use dffy_core::outline::Unlisted;
        let doc = modified(&["a.rs", "b.rs", "c.rs", "d.rs", "e.rs", "f.rs"]);
        let files = doc.files();
        let mut tree = outline_tree(files);
        tree.outline_read(0, &files[0], Err("gone".to_owned()));
        for (file, why) in [
            (1, Unlisted::TooLarge),
            (2, Unlisted::TimedOut),
            (3, Unlisted::NoLanguage),
        ] {
            take(&mut tree, files, file, Outline::unread(Group::Code, why));
        }
        read(&mut tree, files, 4, "// one\n", "// two\n");
        insta::assert_snapshot!(draw(&mut tree, files, 8), @r"
        ┌ Outline · 6 +18 -6 ────────────┐
        │ M a.rs                       – │
        │ M b.rs                       – │
        │ M c.rs                       – │
        │ M d.rs                   +3 -1 │
        │ M e.rs                   +3 -1 │
        │ M f.rs                         │
        └────────────────────────────────┘
        ");
    }

    /// A file that comes to have conflicts shows the outline it had until
    /// it's read again, and then why it has none.
    #[test]
    fn a_conflicted_file_keeps_its_outline_until_its_read_again() {
        use dffy_core::outline::Unlisted;
        let doc = modified(&["a.rs"]);
        let mut tree = outline_tree(doc.files());
        read(&mut tree, doc.files(), 0, "", "fn fresh() {}\n");
        open(&mut tree, doc.files(), 0);
        let doc = files(&[("a.rs", Status::Unmerged, None)]);
        tree.rebuild(doc.files());
        assert_eq!(rows(&mut tree, doc.files(), 8)[1], "A fresh");
        assert_eq!(tree.outlines_wanted(doc.files()), [0]);
        let none = Outline::unread(Group::Code, Unlisted::Conflicted);
        take(&mut tree, doc.files(), 0, none);
        assert_eq!(
            rows(&mut tree, doc.files(), 8)[1],
            "conflicted, no outline yet"
        );
    }

    /// Outlines are read for the files on screen and a screen either side,
    /// and the open ones, once per version.
    #[test]
    fn outlines_are_read_near_the_screen_and_where_open() {
        let names: Vec<String> = (0..60).map(|i| format!("f{i:02}.rs")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut doc = modified(&refs);
        let mut tree = outline_tree(doc.files());
        draw(&mut tree, doc.files(), 12);
        open(&mut tree, doc.files(), 0);
        read(&mut tree, doc.files(), 1, "", "fn a() {}\n");
        tree.scroll_by(30);
        draw(&mut tree, doc.files(), 12);
        let top = tree.files_on_screen().next().expect("a file");
        let wanted = tree.outlines_wanted(doc.files());
        // Nine rows to a screen, under the legend.
        assert_eq!(wanted.len(), 28, "{wanted:?}");
        assert_eq!((wanted[0], wanted[27]), (top, 0));
        read(&mut tree, doc.files(), top, "", "fn a() {}\n");
        assert!(!tree.outlines_wanted(doc.files()).contains(&top));
        doc.reread(top);
        assert!(tree.outlines_wanted(doc.files()).contains(&top));
        tree.set_outline(false);
        assert_eq!(tree.outlines_wanted(doc.files()), [] as [usize; 0]);
    }

    fn version(paths: &[&str]) -> Arc<Paths> {
        let mut list = Paths::default();
        for path in paths {
            list.push(path.as_bytes());
        }
        Arc::new(list)
    }

    fn all_tree(paths: &[&str], files: &[Entry], old: bool) -> Tree {
        let side = if old {
            dffy_core::document::Side::Old
        } else {
            dffy_core::document::Side::New
        };
        Tree::all_files(version(paths), files, (side, "v".to_owned(), false), None)
    }

    /// The tree's rows as drawn, the border's left and right edges cut, and
    /// the outline's legend under them left out.
    fn rows(tree: &mut Tree, files: &[Entry], height: usize) -> Vec<String> {
        (draw(tree, files, height).lines())
            .skip(1)
            .map(|l| {
                l.trim_start_matches('│')
                    .trim_end_matches('│')
                    .trim()
                    .to_owned()
            })
            .filter(|l| !l.is_empty() && !l.starts_with('└') && !l.starts_with("b body"))
            .collect()
    }

    /// A renamed file is at its new path in the new version and at its old
    /// one in the old version, once each.
    #[test]
    fn all_files_put_a_renamed_file_at_its_path_in_each_version() {
        let mut renamed = change("b.txt", Status::Modified);
        renamed.status = Status::Renamed {
            from: "a.txt".into(),
            similarity: 90,
        };
        let mut doc = Document::<Body>::default();
        doc.push(renamed, Source::Repo);
        let files = doc.files();
        let new = rows(
            &mut all_tree(&["b.txt", "keep.txt"], files, false),
            files,
            8,
        );
        assert_eq!(new, ["R b.txt", "keep.txt"]);
        let old = rows(&mut all_tree(&["a.txt", "keep.txt"], files, true), files, 8);
        assert_eq!(old, ["R a.txt", "keep.txt"]);
    }

    /// A file deleted in the diff, gone from the version's list, still
    /// shows; so does an untracked one, in a folder only it makes.
    #[test]
    fn all_files_show_the_diffs_files_the_version_lacks() {
        let files_doc = files(&[
            ("gone.txt", Status::Deleted, None),
            ("new/x.rs", Status::Untracked, None),
        ]);
        let files = files_doc.files();
        let mut tree = all_tree(&["keep.txt"], files, false);
        assert_eq!(
            rows(&mut tree, files, 8),
            ["D gone.txt", "keep.txt", "▶ new/"]
        );
        assert!(tree.show_path(b"new/x.rs"));
        assert_eq!(
            rows(&mut tree, files, 8),
            ["D gone.txt", "keep.txt", "▼ new/", "? x.rs"]
        );
    }

    /// A file deleted where a folder of the same name now is: both show,
    /// each found by what it is.
    #[test]
    fn all_files_tell_a_file_from_a_folder_of_its_name() {
        let files_doc = files(&[
            ("foo", Status::Deleted, None),
            ("foo/bar", Status::Added, None),
        ]);
        let files = files_doc.files();
        let mut tree = all_tree(&["foo/bar"], files, false);
        assert_eq!(rows(&mut tree, files, 8), ["D foo", "▶ foo/"]);
        assert!(tree.show_path(b"foo/bar"));
        assert_eq!(rows(&mut tree, files, 8), ["D foo", "▼ foo/", "A bar"]);
    }

    /// The filter shows its best 1,000 matches and counts them all.
    #[test]
    fn all_files_show_a_thousand_matches_and_count_the_rest() {
        let names: Vec<String> = (0..1001).map(|i| format!("f{i:04}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let doc = Document::<Body>::default();
        let mut tree = all_tree(&refs, doc.files(), false);
        tree.set_filter("f");
        let matched = names.iter().map(|n| BString::from(n.as_str())).collect();
        tree.set_matched(Some((matched, 1001)), true);
        tree.refresh();
        assert_eq!(tree.rows.len(), 1000);
        let shown = draw(&mut tree, doc.files(), 6);
        assert!(shown.contains("1000/1001"), "{shown}");
    }

    /// A lone folder opens with its parent as one row; folded, it stays
    /// folded once the tree is built again.
    #[test]
    fn all_files_keep_a_folded_chain_folded_across_a_build() {
        let doc = Document::<Body>::default();
        let files = doc.files();
        let mut tree = all_tree(&["a/b/c.txt", "z.txt"], files, false);
        assert_eq!(rows(&mut tree, files, 8), ["▶ a/", "z.txt"]);
        tree.set_open(true);
        assert_eq!(rows(&mut tree, files, 8), ["▼ a/b/", "c.txt", "z.txt"]);
        tree.set_open(false);
        let before = Some(tree);
        let mut tree = Tree::all_files(
            version(&["a/b/c.txt", "z.txt"]),
            files,
            (dffy_core::document::Side::New, "v".to_owned(), false),
            before,
        );
        assert_eq!(rows(&mut tree, files, 8), ["▶ a/b/", "z.txt"]);
    }

    #[test]
    fn counts_arriving_never_move_names() {
        let unknown_doc = sample(false);
        let unknown = unknown_doc.files();
        let known_doc = sample(true);
        let known = known_doc.files();
        let mut tree = tree_of(known);
        let (before, after) = (draw(&mut tree, unknown, 10), draw(&mut tree, known, 10));
        for (a, b) in before.lines().zip(after.lines()).skip(1) {
            // Everything left of the counts column is the same.
            let cut = |s: &str| s.chars().take(20).collect::<String>();
            assert_eq!(cut(a), cut(b));
        }
        insta::assert_snapshot!(before, @r"
        ┌ Files · 5 +0 -0 ───────────────┐
        │ M README.md                    │
        │ ▼ crates/dffy/src/tui/         │
        │   M app.rs                     │
        │   D sidebar.rs                 │
        │   A tree.rs                    │
        │ ▼ docs/                        │
        │   ? guide.md                   │
        │                                │
        └────────────────────────────────┘
        ");
    }

    #[test]
    fn a_selected_row_leaves_a_zero_count_blank_in_the_row_style() {
        let files_doc = sample(true);
        let files = files_doc.files();
        let mut tree = tree_of(files);
        // tree.rs: +480, no deletions.
        tree.step(4);
        let mut grid = Grid::new(34, 10);
        let theme = Theme::default_theme();
        let totals = Totals::of(files, false);
        tree.draw(
            &mut grid,
            (0, 10, 34),
            files,
            &totals,
            None,
            false,
            true,
            false,
            &theme,
        );
        let row = grid.row_text(5);
        assert_eq!(row.trim_end(), "│   A tree.rs          +480      │");
        let selected = theme.selected(Style::PLAIN, true);
        for x in 27..33 {
            assert_eq!(grid.row(5)[x].style(), selected, "column {x} of {row:?}");
        }
    }

    /// The selected row's cells as runs of one style: the text, then its
    /// foreground, background and attributes.
    fn style_runs(grid: &Grid, y: usize) -> String {
        let color = |c: Option<crate::theme::Color>| match c {
            None => "-".to_owned(),
            Some(crate::theme::Color::Ansi(n)) => format!("ansi{n}"),
            Some(crate::theme::Color::Rgb(r, g, b)) => format!("#{r:02x}{g:02x}{b:02x}"),
        };
        let mut runs: Vec<(String, Style)> = Vec::new();
        for cell in grid.row(y) {
            match runs.last_mut() {
                Some((text, style)) if *style == cell.style() => text.push_str(cell.text()),
                _ => runs.push((cell.text().to_owned(), cell.style())),
            }
        }
        runs.iter()
            .map(|(text, s)| {
                format!(
                    "{text:?} fg {} bg {} attributes {}",
                    color(s.fg),
                    color(s.bg),
                    s.attributes.0
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Focused or not, the selected row is one background across, the
    /// name bold, and the letter and counts in their own colors, never
    /// blocks of color.
    #[test]
    fn the_selected_row_lifts_its_background_and_keeps_letter_and_count_colors() {
        let files_doc = sample(true);
        let files = files_doc.files();
        let mut tree = tree_of(files);
        tree.step(4);
        let source = crate::theme::dump("dracula").expect("built-in");
        let theme = Theme::parse("dracula", &source, &mut Vec::new());
        let totals = Totals::of(files, false);
        let rows: Vec<String> = [true, false]
            .into_iter()
            .map(|focused| {
                let mut grid = Grid::new(34, 10);
                tree.draw(
                    &mut grid,
                    (0, 10, 34),
                    files,
                    &totals,
                    None,
                    false,
                    focused,
                    false,
                    &theme,
                );
                style_runs(&grid, 5)
            })
            .collect();
        insta::assert_snapshot!(rows.join("\n\n"), @r#"
        "│" fg #8be9fd bg - attributes 0
        "   " fg - bg #363843 attributes 0
        "A" fg #50fa7b bg #363843 attributes 0
        " " fg - bg #363843 attributes 0
        "tree.rs" fg - bg #363843 attributes 1
        "          " fg - bg #363843 attributes 0
        "+480" fg #50fa7b bg #363843 attributes 0
        "      " fg - bg #363843 attributes 0
        "│" fg #8be9fd bg - attributes 0

        "│" fg #6272a4 bg - attributes 0
        "   " fg - bg #2f313d attributes 0
        "A" fg #50fa7b bg #2f313d attributes 0
        " " fg - bg #2f313d attributes 0
        "tree.rs" fg - bg #2f313d attributes 1
        "          " fg - bg #2f313d attributes 0
        "+480" fg #50fa7b bg #2f313d attributes 0
        "      " fg - bg #2f313d attributes 0
        "│" fg #6272a4 bg - attributes 0
        "#);
    }

    #[test]
    fn the_filter_keeps_matching_files_and_their_folders() {
        let files_doc = sample(true);
        let files = files_doc.files();
        let mut tree = tree_of(files);
        tree.set_filter("TREE");
        insta::assert_snapshot!(draw(&mut tree, files, 6), @r"
        ┌ Files · 1/5 · tree ────────────┐
        │ ▼ crates/dffy/src/tui/         │
        │   A tree.rs          +480      │
        │                                │
        │                                │
        └────────────────────────────────┘
        ");
    }

    #[test]
    fn a_title_too_long_drops_whole_totals_deletions_first() {
        let files_doc = files(&[("a.rs", Status::Modified, Some((1_234_567, 7_654_321)))]);
        let files = files_doc.files();
        let mut tree = tree_of(files);
        let titles: Vec<String> = [34, 24, 20, 12]
            .into_iter()
            .map(|width| {
                let mut grid = Grid::new(width, 4);
                let totals = Totals::of(files, false);
                let theme = Theme::default_theme();
                tree.draw(
                    &mut grid,
                    (0, 4, width),
                    files,
                    &totals,
                    None,
                    false,
                    true,
                    false,
                    &theme,
                );
                grid.row_text(0)
            })
            .collect();
        insta::assert_snapshot!(titles.join("\n"), @r"
        ┌ Files · 1 +1234567 -7654321 ───┐
        ┌ Files · 1 +1234567 ──┐
        ┌ Files · 1 ───────┐
        ┌ Files ───┐
        ");
    }

    #[test]
    fn long_paths_keep_their_file_name() {
        assert_eq!(fit_left("src/lib.rs", 20), "src/lib.rs");
        assert_eq!(
            fit_left("drivers/net/wireless/rtw89/table.c", 15),
            "…/rtw89/table.c"
        );
    }
}
