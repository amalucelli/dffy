//! Drawing a frame of the viewer: the chrome, the status bar's words, and
//! the overlays over the diff, from the state the rest of `app` keeps.

use std::fmt::Write as _;

use dffy_core::document::{Side, Source, State};
use dffy_core::git::{Side as GitSide, Status};
use dffy_core::view::Attributes;

use super::overview::Overview;
use super::{App, OnSave, Pane, Watch};
use crate::columns::Columns as _;
use crate::config::StatusBar;
use crate::keys::Action as Act;
use crate::render::escape;
use crate::review::model::{self, Comments};
use crate::review::session;
use crate::theme::{Role, Style, Theme};
use crate::tui::chrome::{self, Chrome, Cut, Heading, Switcher, Title};
use crate::tui::picker::{self, Picker};
use crate::tui::piped;
use crate::tui::tree::{Item, Totals};
use crate::tui::view::{self, Doc};
use crate::{print, term};

impl App {
    /// What an empty diff pane says: as printed for an empty diff, and
    /// whether it's watching for changes.
    fn empty_note(&self) -> String {
        if self.enumerating {
            return "listing changes…".to_owned();
        }
        let text = match &self.selected {
            Some((revisions, default)) => print::empty_text(revisions, *default, self.others),
            None => "no changes".to_owned(),
        };
        if self.watch == Watch::Off {
            text
        } else {
            format!("{text} — watching")
        }
    }

    /// Where the view is, for the title: the scope line, the definitions
    /// around the top line (`impl Error › fn fatal`), where the file's
    /// language has them; otherwise the hunk's heading, `@@ fn name()`,
    /// or with hunk headers off the heading alone. With neither, the
    /// hunk's numbers.
    fn context(&mut self) -> Option<(chrome::Spans, Cut)> {
        let scope = self.doc.scope();
        if let Some(scope) = scope.as_ref().filter(|s| !s.is_empty()) {
            return Some((vec![(scope.join(" › "), Role::Dim)], Cut::Left));
        }
        let context = self.doc.context()?;
        // At the top level the scope line is empty: the heading git
        // would find above is another definition's.
        let heading = if scope.is_some() {
            String::new()
        } else {
            context.heading
        };
        // A file read alone shows whole: a hunk's numbers say nothing there.
        let numbered = self.hunk_headers && self.doc.document.reading().is_none();
        let spans = match context.numbers {
            Some(numbers) if numbered && heading.is_empty() => {
                vec![(numbers, Role::HunkHeader)]
            }
            Some(_) if numbered => {
                vec![("@@ ".to_owned(), Role::HunkHeader), (heading, Role::Dim)]
            }
            _ if heading.is_empty() => return None,
            _ => vec![(heading, Role::Dim)],
        };
        Some((spans, Cut::Right))
    }

    /// The chrome around the overview's page.
    fn overview_chrome(&mut self) -> Chrome {
        let narrow = !self.side_tree();
        let note = note(self);
        let output = (self.overview.as_mut()).and_then(|o| Some(o.output()?.title.clone()));
        let watching = match self.watch {
            Watch::Off => None,
            Watch::Starting | Watch::Watching => Some("watch".to_owned()),
            Watch::Polling => Some("watch:polling".to_owned()),
        };
        Chrome {
            framed: self.framed(),
            status_top: self.status_bar == StatusBar::Top,
            tree: None,
            overlay: false,
            tree_editing: false,
            heading: Some(Heading::File(match output {
                Some(title) => Title {
                    head: vec![("Overview · ".to_owned(), Role::Dim)],
                    flex: (title, Role::FileHeader, Cut::Right),
                    name: (String::new(), Role::Plain),
                    tail: Vec::new(),
                },
                None => Title {
                    head: Vec::new(),
                    flex: (String::new(), Role::Plain, Cut::Right),
                    name: ("Overview".to_owned(), Role::FileHeader),
                    tail: Vec::new(),
                },
            })),
            context: None,
            status: chrome::Status {
                chip: chip(self),
                note: note.is_some(),
                asks: self.confirm.is_some(),
                review: review_status(self, note.as_deref()),
                middle: note.or(watching),
                hints: overview_hints(self, narrow),
                ..chrome::Status::default()
            },
        }
    }

    fn chrome(&mut self) -> Chrome {
        let narrow = !self.side_tree();
        let note = note(self);
        let lens = self.lens_status();
        let doc = &self.doc;
        let extra = doc
            .document
            .files()
            .get(doc.document.pos.file)
            .and_then(|e| match &e.state() {
                State::Loaded(l) if l.diff().note.is_some() => l.diff().note.clone(),
                State::Loaded(l) if doc.document.structural => {
                    l.structural_note().map(str::to_owned)
                }
                _ => None,
            })
            .or_else(|| self.render_note());
        let status = chrome::Status {
            chip: chip(self),
            position: position(self).filter(|_| !narrow),
            hunk: doc
                .document
                .hunk_position()
                .map(|(i, n)| format!("{i}/{n} hunk")),
            middle: (note.clone()).or_else(|| lens.is_none().then(|| modes(self))),
            note: note.is_some(),
            asks: self.confirm.is_some(),
            review: review_status(self, note.as_deref()),
            search: [
                self.search_status(),
                (!self.tree.filter().is_empty() || self.tree.limited())
                    .then(|| "filter".to_owned()),
                // While the conflict's keys come first.
                self.has_conflicts().then(|| "conflicts".to_owned()),
                self.skim_status(),
            ]
            .into_iter()
            .flatten()
            .reduce(|a, b| format!("{a} {b}")),
            extra,
            lens,
            // A question says what its keys are.
            hints: if self.confirm.is_some() {
                [None, None, None]
            } else {
                hints(self, narrow)
            },
            keeps_hint: self.confirm.is_none()
                && (way_back(self).is_some()
                    || ends_lens(self)
                    || (self.message.is_none() && opens_row(self).is_some())),
        };
        // The picker covers the tree, which isn't drawn under it.
        let tree = self.picker.is_none();
        Chrome {
            framed: self.framed(),
            status_top: self.status_bar == StatusBar::Top,
            tree: self.side_width().filter(|_| tree),
            overlay: self.tree_shown && narrow && tree,
            tree_editing: self.tree.editing || self.panel.as_ref().is_some_and(|p| p.editing),
            heading: heading(self),
            context: self.context(),
            status,
        }
    }

    /// The bytes for the terminal when something changed since the last
    /// frame.
    #[expect(
        clippy::too_many_lines,
        reason = "the frame's layers in the order they're drawn"
    )]
    pub(crate) fn draw(&mut self) -> Option<&[u8]> {
        if !self.dirty {
            self.tree.free_replaced();
            return None;
        }
        self.dirty = false;
        self.frame += 1;
        self.update_render();
        let (width, height) = (self.screen.width(), self.screen.height());
        let x = self.content_x();
        self.sync_overview();
        let page = self.overview_shown();
        let page_at = self.page_at();
        let tree_columns = self.tree_columns().filter(|_| !page);
        let framed = self.framed();
        let search_line = (self.search.as_ref())
            .filter(|s| s.editing && !page)
            .map(|s| {
                let file = self.doc.document.pos.file;
                let here = match &self.doc.document.search {
                    Some(m) if m.file == file => m.matches.len().to_string(),
                    _ if s.needle.text.is_empty() => "0".to_owned(),
                    _ => "…".to_owned(),
                };
                (
                    format!("/{}", s.needle.text),
                    format!("  {here} in this file · enter goes · esc cancels"),
                )
            });
        let mut chrome = if page {
            self.overview_chrome()
        } else {
            self.chrome()
        };
        let empty = (self.doc.document.files().is_empty() && !page).then(|| self.empty_note());
        let overlays = self.picker.is_some()
            || self.help.is_some()
            || self.commands.is_some()
            || self.reviews.is_some()
            || self.listeners.picking.is_some()
            || self.checks.picker.is_some()
            || self.posting.is_some()
            || self.menu.is_some()
            || self.navigation.names().is_some();
        self.sync_threads();
        self.sync_page();
        self.doc.now = model::text::now();
        let sending = (self.posting.as_ref())
            .map(|d| (self.sending(d.with_local()), self.reviewing.checked()));
        let (tree_top, tree_rows) = self.tree_rows();
        let picker_top = self.picker_top();
        let names = (self.picker.is_some()).then(|| {
            [Side::Old, Side::New].map(|side| (self.version_name(side), self.version_meaning(side)))
        });
        let (grid, last) = self.screen.frame();
        chrome.outline(grid, &self.theme);
        let last = std::mem::take(&mut self.kept).then_some(last);
        let mut scrolled = None;
        if let Some(overview) = self.overview.as_mut().filter(|_| page) {
            let size = (
                width.saturating_sub(2 * page_at.0),
                height.saturating_sub(2),
            );
            if let Some(output) = overview.output() {
                output.draw(grid, page_at, size, &self.theme);
            } else {
                overview.page().draw(grid, page_at, size, &self.theme);
                // How much is below the screen is known by now.
                if let (Some(note), Some(Heading::File(title))) =
                    (overview.note(), &mut chrome.heading)
                {
                    title.tail = vec![(format!(" · {note}"), Role::Dim)];
                }
            }
        } else {
            let place = (x, width, 1);
            (self.visible, scrolled) = (self.doc).draw(grid, last, place, &self.theme, self.frame);
            if self.lens.is_some() {
                self.doc.see_places();
            }
        }
        // The picker covers the tree, and refreshing it costs a pass over
        // every file while the picker reads a long input.
        if let Some(columns) = tree_columns.filter(|_| self.picker.is_none()) {
            if chrome.overlay {
                // Blank out the diff under it.
                for y in tree_top..tree_top + tree_rows {
                    grid.fill(0, y, columns, Style::PLAIN);
                }
            }
            let place = (tree_top, tree_rows, columns);
            let (focused, joined) = (self.pane == Pane::Tree, framed && !chrome.overlay);
            if let (Some(panel), Some(comments)) = (&mut self.panel, &self.comments) {
                // As the tree follows the file, `m` or a tap in the diff
                // moves the selection.
                if let Some(thread) = self.doc.focused() {
                    panel.select(&thread.root);
                }
                let comments = (comments, self.enumerating);
                let look = (&self.theme, &self.keys);
                panel.draw(grid, place, comments, (focused, joined), look);
            } else {
                let files = self.doc.document.files();
                // The all-files tree doesn't follow: it revealed the file
                // once. A lens's row is followed already.
                let follows = self.all_files.is_none() && self.lens.is_none();
                if self.pane == Pane::Diff && !files.is_empty() && follows {
                    self.tree.follow(self.doc.document.pos.file, false);
                }
                self.tree.set_trail(self.overview.is_some());
                let key = (self.doc.document.counts_version(), self.enumerating);
                let totals = match self.totals {
                    Some((version, listing, totals)) if (version, listing) == key => totals,
                    _ => {
                        let totals = Totals::of(files, self.enumerating);
                        self.totals = Some((key.0, key.1, totals));
                        totals
                    }
                };
                self.tree.draw(
                    grid,
                    place,
                    files,
                    &totals,
                    self.comments.as_ref(),
                    self.enumerating,
                    focused,
                    joined,
                    &self.theme,
                );
                self.tree.ask_uses(files);
            }
        }
        if self.lens.is_some() || page && self.walk.is_some() {
            self.tree.ask_sort(self.doc.document.files());
        }
        // After the tree, so an empty one over the diff says why.
        if let Some(text) = empty {
            let left = x + width.saturating_sub(x + text.width()) / 2;
            grid.put_str(left, height / 2, width, &text, self.theme.style(Role::Dim));
        }
        self.switcher = chrome.text(grid, &self.theme);
        self.tree_button = (!overlays && !page)
            .then(|| {
                tree_button(
                    grid,
                    tree_columns,
                    (framed, tree_top + tree_rows),
                    &self.theme,
                )
            })
            .flatten();
        if let Some(line) = &search_line {
            draw_search_line(grid, line, framed, &self.theme);
        }
        if let (Some(picker), Some(names)) = (&mut self.picker, &names) {
            let progress = if !self.enumerating {
                picker::Progress::Done
            } else if self.doc.document.files().len() >= piped::MAX_ENTRIES {
                picker::Progress::Capped
            } else {
                picker::Progress::Reading
            };
            draw_picker(
                grid,
                picker,
                &self.doc,
                (progress, names),
                picker_top,
                &self.theme,
            );
        }
        if let Some(commands) = &mut self.commands {
            commands.draw(grid, &self.theme, &self.keys);
        }
        if let Some(help) = &mut self.help {
            help.draw(grid, &self.theme, &self.keys);
        }
        if let Some(picker) = &mut self.reviews {
            picker.draw(grid, &self.theme);
        }
        if let (Some(dialog), Some(mode), Some(sending)) =
            (&mut self.posting, &self.reviewing.mode, sending)
        {
            dialog.draw(grid, (&self.theme, &self.keys), mode, sending);
        }
        if let Some(menu) = &self.menu {
            menu.draw(grid, &self.theme);
        }
        if let Some(names) = self.navigation.names() {
            names.draw(grid, &self.theme);
        }
        if let Some(picker) = &mut self.listeners.picking {
            picker.draw(grid, &self.theme);
        }
        if let Some(picker) = &mut self.checks.picker {
            picker.draw(grid, &self.theme);
        }
        self.kept = !overlays && !chrome.overlay && !page;
        if let Some(overview) = self.overview.as_mut().filter(|_| !overlays)
            && overview.tells()
        {
            self.errands.push(super::Errand::Told);
        }
        // The terminal scrolls whole rows, so the cell diff sends the tree's
        // columns again on every row it scrolled: worth it while they're
        // fewer than the diff's cells that moved. Tree cells count a third
        // more, the ratio at which a full tree beside short code lines
        // never costs more than the plain diff; a mostly blank tree would
        // gain on larger scrolls too, which counting the cells that differ
        // would catch.
        let frame = self.screen.flush(scrolled.filter(|(rows, by)| {
            3 * (width - x) * (rows.len() - by.unsigned_abs()) > 4 * x * rows.len()
        }));
        self.tree.free_replaced();
        Some(frame)
    }
}

/// `«` on the tree's bottom border (whose row `tree_end` is after), to
/// hide it, or with no tree, `»` at the bottom left, on the frame's border
/// or the bottom row, to show it: for a mouse or a tap. Returns where it
/// went.
fn tree_button(
    grid: &mut term::Grid,
    tree_columns: Option<usize>,
    (framed, tree_end): (bool, usize),
    theme: &Theme,
) -> Option<(usize, usize)> {
    let (width, height) = (grid.width(), grid.height());
    if height < 3 {
        return None;
    }
    let (glyph, at) = match tree_columns {
        Some(columns) if columns >= 4 => ("«", (1, tree_end.checked_sub(1)?)),
        Some(_) => return None,
        None => ("»", (usize::from(framed), height - 1)),
    };
    grid.put_str(at.0, at.1, width, glyph, theme.style(Role::Hint));
    Some(at)
}

/// The search being typed, on the bottom row, inside the frame's corners:
/// `/pattern▏` and a note.
fn draw_search_line(
    grid: &mut term::Grid,
    (typed, note): &(String, String),
    framed: bool,
    theme: &Theme,
) {
    let (width, height) = (grid.width(), grid.height());
    if height < 2 {
        return;
    }
    let (y, inset) = (height - 1, usize::from(framed));
    let end = width.saturating_sub(inset);
    grid.fill(inset, y, end, Style::PLAIN);
    let after = grid.put_str(inset + inset, y, end, typed, theme.style(Role::Hint));
    let after = grid.put_str(after, y, end, "▏", theme.style(Role::Hint));
    grid.put_str(after, y, end, note, theme.style(Role::Dim));
}

/// The picker over every row from `top` but the status row; `names` are
/// the diff's versions' names and meanings (see [`App::version_meaning`]).
fn draw_picker(
    grid: &mut term::Grid,
    picker: &mut Picker,
    doc: &Doc,
    (progress, names): (picker::Progress, &[(String, Option<&str>); 2]),
    top: usize,
    theme: &Theme,
) {
    let (width, height) = (grid.width(), grid.height());
    let rows_shown = height.saturating_sub(1);
    picker.catch_up(doc.document.files());
    let rows = picker.rows(
        doc.document.files(),
        doc.document.commits(),
        (width, rows_shown),
        progress,
        names,
    );
    for y in top..top + rows_shown {
        grid.fill(0, y, width, Style::PLAIN);
    }
    for (i, (row, selected)) in rows.iter().enumerate() {
        if let Some(cells) = row.rows().next() {
            view::paint(grid, 0, top + i, width, cells, theme, Attributes::NONE);
        }
        if *selected {
            grid.map_styles(0, top + i, width, |s| theme.selected(s, true));
        }
    }
}

/// The view modes for the status bar: `split syntax wrap watch`.
fn modes(app: &App) -> String {
    let doc = &app.doc;
    let mut modes = String::new();
    // File view has one column whatever the layout.
    match doc.document.reading() {
        Some(side) => {
            let _ = write!(modes, "reading {}", app.version_name(side));
        }
        None if doc.layout.split => modes.push_str("split"),
        None => modes.push_str("unified"),
    }
    if doc.document.structural {
        modes.push_str(" syntax");
    }
    // Only on files it applies to: elsewhere it would be noise.
    let renders = doc
        .document
        .files()
        .get(doc.document.pos.file)
        .is_some_and(|e| {
            matches!(e.source(), Source::Repo) && app.renderers.for_path(&e.change().path).is_some()
        });
    if doc.document.rendered() && renders {
        modes.push_str(" rendered");
    }
    if doc.document.reading().is_none()
        && (doc.document.files().get(doc.document.pos.file))
            .is_some_and(|e| doc.document.is_full(e))
    {
        modes.push_str(" full");
    }
    if app.wrap {
        modes.push_str(" wrap");
    }
    modes.push_str(match app.watch {
        Watch::Off => "",
        Watch::Starting | Watch::Watching => " watch",
        Watch::Polling => " watch:polling",
    });
    if !app.mouse {
        let leader = || {
            let (chord, _) = app
                .keys
                .leader_entries()
                .iter()
                .find(|(_, a)| *a == Act::ToggleMouse)?;
            Some(format!("{} {}", app.key_name(Act::Leader)?, chord.name()))
        };
        let key = app
            .keys
            .chords(false, Act::ToggleMouse)
            .next()
            .map(crate::keys::Chord::name)
            .or_else(leader)
            .map(|k| format!(" ({k})"))
            .unwrap_or_default();
        let _ = write!(modes, " mouse off{key}");
    }
    modes
}

/// What's compared, for the status bar's chip; under the commits of a
/// piped log or several, which commit of how many.
fn chip(app: &App) -> String {
    let doc = &app.doc;
    let growing = if app.enumerating { "+" } else { "" };
    match doc.document.commit_of(doc.document.pos.file) {
        Some(c) if doc.document.commits().len() > 1 || app.piped => {
            format!("commit {}/{}{growing}", c + 1, doc.document.commits().len())
        }
        _ => (app.checkpoint_chip()).unwrap_or_else(|| app.description.clone()),
    }
}

/// Which file of how many, or under a commit, which of its files (on the
/// commit itself, how many it has). A `+` marks counts still growing.
fn position(app: &App) -> Option<String> {
    let doc = &app.doc;
    if doc.document.files().is_empty() {
        return None;
    }
    let growing = if app.enumerating { "+" } else { "" };
    let file = doc.document.pos.file;
    let Some(c) = doc.document.commit_of(file) else {
        let total = doc.document.files().len();
        return Some(format!("{}/{total}{growing}", (file + 1).min(total)));
    };
    let entry = doc.document.commits()[c];
    let files = doc.document.commit_files(entry).len();
    let last = if c + 1 == doc.document.commits().len() {
        growing
    } else {
        ""
    };
    Some(if file == entry {
        let s = if files == 1 { "" } else { "s" };
        format!("{files}{last} file{s}")
    } else {
        format!("{}/{files}{last}", file - entry)
    })
}

/// The narrow switcher's position: the file of how many, of a lens's while
/// it's one of those, under commits the file within its commit, and on a
/// commit the commit of how many.
fn switcher_position(app: &App) -> String {
    if let Some(position) = app.lens_position() {
        return position;
    }
    let doc = &app.doc;
    let growing = if app.enumerating { "+" } else { "" };
    let file = doc.document.pos.file;
    match doc.document.commit_of(file) {
        Some(c) if doc.document.commits()[c] == file => {
            format!("{}/{}{growing}", c + 1, doc.document.commits().len())
        }
        Some(_) => position(app).unwrap_or_default(),
        None => {
            let total = doc.document.files().len();
            format!("{}/{total}{growing}", (file + 1).min(total))
        }
    }
}

/// The state a file opened outside the diff shows in the title.
const NOT_IN_DIFF: &str = "not in this diff";

/// The file shown, for the title: on wide screens its state, staging,
/// path and counts (a commit's id and subject), on narrow ones the file
/// switcher.
fn heading(app: &App) -> Option<Heading> {
    let doc = &app.doc;
    let entry = doc.document.files().get(doc.document.pos.file)?;
    let commit = entry.is_commit();
    let counts = entry.counts().filter(|_| !commit && !entry.is_unchanged());
    // With some folded, the lines that show of those there are.
    let folds = app.lens.is_some() || app.skims.is_on();
    let shown = (folds.then(|| doc.document.shown_counts(doc.document.pos.file)))
        .flatten()
        .filter(|shown| Some(*shown) != counts);
    let [counts, shown] = [counts, shown].map(|n| n.map(|n| (n.added, n.removed)));
    let staging = entry
        .change()
        .staging
        .filter(|_| {
            !commit && !matches!(entry.change().status, Status::Untracked | Status::Unmerged)
        })
        .map(crate::render::stat::staging_word);
    let path = if entry.is_page() {
        "Conversation".to_owned()
    } else {
        escape(&entry.change().path)
    };
    let (dir, name) = match path.rfind('/') {
        Some(i) => (path[..=i].to_owned(), path[i + 1..].to_owned()),
        None => (String::new(), path.clone()),
    };
    if !app.side_tree() {
        return Some(Heading::Switcher(Switcher {
            position: switcher_position(app),
            name: if commit { path } else { name },
            counts,
            shown,
            staging,
        }));
    }
    let dim = |text: &str| (text.to_owned(), Role::Dim);
    if entry.is_page() {
        return Some(Heading::File(Title {
            head: Vec::new(),
            flex: (path, Role::Plain, Cut::Right),
            name: (String::new(), Role::Plain),
            tail: Vec::new(),
        }));
    }
    if let Source::Commit(c) = &entry.source() {
        let (head, subject) = match &c.id {
            Some(id) => (
                vec![
                    ("commit ".to_owned(), Role::Plain),
                    (id[..id.len().min(7)].to_owned(), Role::CommitHeader),
                    dim(" · "),
                ],
                c.subject.clone(),
            ),
            None => (Vec::new(), path),
        };
        return Some(Heading::File(Title {
            head,
            flex: (subject, Role::Plain, Cut::Right),
            name: (String::new(), Role::Plain),
            tail: Vec::new(),
        }));
    }
    if doc.document.reading().is_some() {
        return Some(Heading::File(file_title(app, entry, dir, name)));
    }
    let mut head = vec![if app.opened_at_old(doc.document.pos.file) {
        let old = app.version_name(Side::Old);
        (format!("{NOT_IN_DIFF} · {old}"), Role::Dim)
    } else if entry.is_unchanged() {
        (NOT_IN_DIFF.to_owned(), Role::Dim)
    } else {
        (entry.status().word().to_owned(), Role::Plain)
    }];
    if let Some(staging) = staging {
        head.push((format!(" · {staging}"), Role::Plain));
    }
    head.push(dim(" · "));
    let flex = match &entry.change().status {
        Status::Renamed { from, .. } => format!("{} → {dir}", escape(from)),
        _ => dir,
    };
    let tail = counts.map_or_else(Vec::new, |counts| {
        (std::iter::once(dim(" · ")))
            .chain(shown.map(chrome::counted).into_iter().flatten())
            .chain(shown.map(|_| dim(" of ")))
            .chain(chrome::counted(counts))
            .collect()
    });
    Some(Heading::File(Title {
        head,
        flex: (flex, Role::Dim, Cut::Left),
        name: (name, Role::FileHeader),
        tail,
    }))
}

/// The title of a file in file view, read as a file rather than a diff:
/// `file view · src/lib.rs · working tree · 3 changes`, the version shown and its
/// changes; for a file the diff doesn't list, `not in this diff`; for one
/// the version read hasn't, the other version, and `not in HEAD` (added) or
/// `deleted in working tree`.
fn file_title(app: &App, entry: &view::Entry, dir: String, name: String) -> Title {
    let doc = &app.doc;
    let file = doc.document.pos.file;
    let dim = |text: &str| (text.to_owned(), Role::Dim);
    let reading = doc.document.reading().unwrap_or(Side::New);
    let shown = doc.document.reading_of(file);
    let (version, tail) = if entry.is_unchanged() {
        let side = if app.opened_at_old(file) {
            Side::Old
        } else {
            Side::New
        };
        // One opened for its comments is the working tree's file.
        let version = match entry.change().new {
            Some(GitSide::Worktree { .. }) if side == Side::New => "working tree".to_owned(),
            _ => app.version_name(side),
        };
        (version, "not in this diff".to_owned())
    } else {
        let side = shown.unwrap_or(reading);
        let tail = match shown {
            Some(Side::New) if reading == Side::Old => {
                format!("not in {}", app.version_name(reading))
            }
            Some(Side::Old) if reading == Side::New => {
                format!("deleted in {}", app.version_name(reading))
            }
            _ => match doc.document.file(file).map_or(0, |f| f.changes(side)) {
                0 => "no changes".to_owned(),
                1 => "1 change".to_owned(),
                n => format!("{n} changes"),
            },
        };
        (app.version_name(side), tail)
    };
    Title {
        head: vec![("file view".to_owned(), Role::Plain), dim(" · ")],
        flex: (dir, Role::Dim, Cut::Left),
        name: (name, Role::FileHeader),
        tail: vec![dim(" · "), (version, Role::Plain), dim(" · "), dim(&tail)],
    }
}

/// A note for the status bar, in place of the mode words: the question
/// waiting for `y`, the message, why an agent couldn't read the change, or
/// the keys of the text box or of the thread focused or selected in the
/// comments panel, or what its ask is doing, or while lines are selected,
/// how many, or what's known of the uses of the definition selected in the
/// outline, or while asks run away from their threads, the key that stops
/// them all.
pub(super) fn note(app: &mut App) -> Option<String> {
    // Looked for only while the focused thread has an ask, not every frame.
    let asked = (app.doc.focused()).is_some_and(|t| app.asking.asking(&t.root));
    let focus_shown = asked && app.doc.focused_shown();
    let app = &*app;
    let asking = app.confirm.as_ref().map(|(prompt, ..)| prompt.clone());
    asking
        .or_else(|| app.run_waits())
        .or_else(|| app.page_ends())
        .or_else(|| app.unfolded_says())
        .or_else(|| app.message.as_ref().map(|(text, _)| text.clone()))
        .or_else(|| app.failed_unseen())
        // The rest is of what the page is over.
        .or_else(|| app.overview_shown().then(String::new))
        .or_else(|| {
            if app.doc.writing().is_some() {
                // A question's keys only, short enough to fit beside the
                // tree on a 100-column screen.
                let asks = match app.asks_whom() {
                    Some(agent) => format!("enter asks {agent}"),
                    None => "enter asks".to_owned(),
                };
                return Some(match (app.on_save, &app.composing) {
                    (OnSave::Ask, Some(super::Compose::Reply(_))) => {
                        format!("{asks} · empty asks now · esc keeps it")
                    }
                    (OnSave::Ask, _) => format!("{asks} · esc keeps it"),
                    _ => "enter saves · alt+enter new line · esc keeps it".to_owned(),
                });
            }
            let panel = app.panel.as_ref().filter(|_| app.pane == Pane::Tree);
            let thread = match panel {
                Some(panel) => panel.thread().filter(|_| !panel.editing)?,
                None => app.doc.focused().filter(|_| app.doc.selection.is_none())?,
            };
            // What its ask is doing, in place of its keys. A focused thread
            // off screen loses the focus at the next key, which then stops
            // something else.
            if let Some(asking) = app.asking.status_of(&thread.root) {
                let stops = app.stops_it().filter(|_| panel.is_some() || focus_shown);
                return Some(match stops {
                    Some(stops) => format!("{asking} · {stops}"),
                    None => asking,
                });
            }
            let drafts = thread.comments.iter().any(|n| !n.posted());
            let open = !matches!(thread.at, model::At::Conversation { .. });
            let resolve = if thread.resolved { "reopen" } else { "resolve" };
            let reverts = thread.reverts();
            let apply = if reverts { "revert" } else { "apply" };
            let fix = if app.listeners.any { "send" } else { "fix" };
            // Most used first, as a narrow status bar cuts the end.
            let thread_keys = [
                (Act::Reply, "reply", open),
                (Act::AskAgent, "ask", open),
                (
                    Act::ApplySuggestion,
                    apply,
                    open && thread.suggestion().is_some(),
                ),
                (Act::Resolve, resolve, open),
                (Act::FixWithAgent, fix, open),
                (Act::EditDraft, "edit", drafts),
                (Act::DeleteDraft, "delete", drafts),
                (Act::OpenOnHost, "open", thread.url.is_some()),
                (Act::Adopt, "make it yours", thread.unposted()),
            ];
            let mut keys: Vec<String> = (thread_keys.into_iter())
                .filter(|&(.., shown)| shown)
                .filter_map(|(action, words, _)| {
                    Some(format!("{} {words}", app.thread_key_name(action)?))
                })
                .collect();
            let move_here = app
                .key_for(false, Act::MoveThread)
                .map(|key| format!("{key} move here"));
            keys.extend(move_here.filter(|_| thread.branch.is_some()));
            Some(keys.join(" · "))
        })
        .or_else(|| {
            let selection = app.doc.selection.as_ref()?;
            let lines = selection.len();
            let s = if lines == 1 { "" } else { "s" };
            let side = match selection.side {
                Side::Old => "old",
                Side::New => "new",
            };
            let copy = app.keys.chords(false, Act::Copy).next()?.name();
            Some(format!("{lines} {side} line{s} · {copy} copies"))
        })
        .or_else(|| {
            let uses = app.uses_note().filter(|_| app.pane == Pane::Tree)?;
            // First, as a narrow status bar cuts the end.
            Some(match app.at_work().zip(app.stops_it()) {
                Some((doing, stops)) => format!("{doing} · {stops} · {uses}"),
                None => uses,
            })
        })
        .or_else(|| stops(app))
        .filter(|note| !note.is_empty())
}

/// That the key that stops an agent stops the asks running, away from their
/// threads: every one, not only the one the status bar names. Else what a
/// run does, and its key.
fn stops(app: &App) -> Option<String> {
    let diff = app.pane == Pane::Diff && app.search.is_none() && app.doc.focused().is_none();
    if diff && app.asking.busy() && !app.grouping.busy() {
        let key = app.key_for(false, Act::StopAgent)?;
        return Some(format!("{key} stops all asks"));
    }
    // The status first: this runs every frame, and the key's name allocates.
    let doing = app.run_status().or_else(|| app.explaining_status())?;
    let stops = app.stops_it()?;
    let tree = app.pane == Pane::Tree && app.panel.is_none();
    (diff || tree).then(|| {
        // A narrow status bar cuts the end.
        if app.side_tree() {
            format!("{doing} · {stops}")
        } else {
            format!("{stops} · {doing}")
        }
    })
}

/// What the status bar says of an agent that reads the change or a session
/// asked to explain it, unless the `note` does: how far it is, and the key
/// that stops it. A question or a text box takes the keys for its own.
fn run_status(app: &App, note: Option<&str>) -> Option<String> {
    let note = note.unwrap_or_default();
    let doing = app
        .run_status()
        .or_else(|| app.explaining_status())
        .filter(|words| !note.contains(words.as_str()))?;
    let taken = app.confirm.is_some() || app.doc.writing().is_some();
    let stops = app
        .stops_it()
        .filter(|stops| !taken && !note.contains(stops.as_str()));
    Some(match stops {
        Some(stops) => format!("{doing} · {stops}"),
        None => doing,
    })
}

/// The review's part of the status bar: `PR #7 · 18 threads · 2 drafts`, and
/// with fixes waiting, `2 drafts post with your review · 1 fix to send on
/// the overview`, the fixes only away from it, as its headline has them;
/// the review in review mode and the counts when the comments file has
/// threads, an agent reading the change and an ask running before the
/// counts, as `asking claude… thinking…`, unless the `note` says so.
fn review_status(app: &App, note: Option<&str>) -> Option<String> {
    let (threads, drafts) = app.comments.as_ref().map_or((0, 0), Comments::counts);
    let counts = (threads > 0).then(|| {
        let mut text = session::plural(threads, "thread");
        let fixes = app.fixes_waiting();
        // Told apart from the fixes, which go to the user's agent instead.
        let posts = match (fixes.is_some() && app.reviewing.on_review(), drafts) {
            (false, _) => "",
            (true, 1) => " posts with your review",
            (true, _) => " post with your review",
        };
        if drafts > 0 {
            let _ = write!(text, " · {}{posts}", session::plural(drafts, "draft"));
        }
        // Beside the overview's headline they're said there.
        if let Some(fixes) = fixes.filter(|_| !app.overview_shown()) {
            let _ = write!(text, " · {fixes}");
        }
        text
    });
    let running = [
        run_status(app, note),
        app.asking.status_besides(noted_ask(app)),
        counts,
    ];
    let counts = running.into_iter().flatten().reduce(|mut all, words| {
        let _ = write!(all, " · {words}");
        all
    });
    let review = app.reviewing.status(app.comments.as_ref());
    match (review.map(|words| app.say(&words)), counts) {
        (Some(review), Some(counts)) => Some(format!("{review} · {counts}")),
        (review, counts) => review.or(counts),
    }
}

/// The first comment of the thread whose ask [`note`] shows, so the counts
/// don't show it again: the comments panel's thread, else the focused one,
/// when nothing else has the note.
fn noted_ask(app: &App) -> Option<&str> {
    if app.confirm.is_some() || app.message.is_some() || app.doc.writing().is_some() {
        return None;
    }
    let thread = match app.panel.as_ref().filter(|_| app.pane == Pane::Tree) {
        Some(panel) => panel.thread().filter(|_| !panel.editing)?,
        None => app.doc.focused().filter(|_| app.doc.selection.is_none())?,
    };
    app.asking
        .asking(&thread.root)
        .then_some(thread.root.as_str())
}

/// The status bar's key hints for the focused pane, longest first:
/// `/ search · tab tree · space commands` with the diff focused (`tab
/// comments` while the left panel shows them), `/ filter · tab diff ·
/// space commands` with the tree; then without the pane switch;
/// then the menu alone. Each key is the first one that runs its action
/// where the focus is, and a part whose action has none is left out. On a
/// narrow screen `space` shows as `␣`. While there's an overview to go back
/// to, the way there comes first in each ([`way_back`]). In a lens, only
/// how to leave it, once `esc` does, and what reads on until that was used.
fn hints(app: &App, narrow: bool) -> [Option<String>; 3] {
    if app.is_beside() && app.pane == Pane::Diff && nothing_nearer(app) {
        let esc = if app.beside_page() {
            "esc overview"
        } else {
            "esc part"
        };
        let esc = Some(esc.to_owned());
        return [esc.clone(), esc.clone(), esc];
    }
    let code = app.esc_leads_back() && nothing_nearer(app);
    if ends_lens(app) || code {
        let leads = code || app.lens_leads_back();
        let esc = if leads {
            "esc overview"
        } else {
            "esc shows all"
        };
        let next = app.key_for(false, Act::NextChange);
        let reads = match next.filter(|_| app.lens.is_some() && !app.read_on) {
            Some(key) => format!("{key} reads on · {esc}"),
            None => esc.to_owned(),
        };
        let back = way_back(app).filter(|_| !leads);
        let long = back.map_or_else(|| reads.clone(), |back| format!("{reads} · {back}"));
        return [Some(long), Some(reads), Some(esc.to_owned())];
    }
    let tree = app.pane == Pane::Tree;
    let key = |action| {
        app.keys
            .chords(tree, action)
            .chain(app.keys.chords(false, action))
            .find(|c| app.keys.action(tree, c.key, c.mods) == Some(action))
            .map(crate::keys::Chord::name)
    };
    let (find, other) = if tree && app.panel.is_some() {
        let parts = [
            key(Act::FilterTree).map(|k| format!("{k} search")),
            key(Act::CommentedFiles).map(|k| format!("{k} filter")),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        ((!parts.is_empty()).then(|| parts.join(" · ")), "diff")
    } else if tree {
        (key(Act::FilterTree).map(|k| format!("{k} filter")), "diff")
    } else if app.panel.is_some() {
        (key(Act::Search).map(|k| format!("{k} search")), "comments")
    } else {
        (key(Act::Search).map(|k| format!("{k} search")), "tree")
    };
    let switch = key(Act::SwitchPane).map(|k| format!("{k} {other}"));
    let menu = key(Act::Leader).map(|k| commands_hint(k, narrow));
    let join = |parts: &[&Option<String>]| {
        let parts: Vec<&str> = parts.iter().filter_map(|p| p.as_deref()).collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    };
    let back = way_back(app);
    if let Some(enter) = key(Act::Open).zip(opens_row(app)) {
        let enter = Some(format!("{} {}", enter.0, enter.1));
        // A lens ends in the diff, which `esc` goes to first.
        let esc = app.lens.is_some().then(|| "esc diff".to_owned());
        let switch = esc.or(switch);
        let short = join(&[&enter, &switch]);
        return [
            join(&[&enter, &back, &find, &switch, &menu]),
            join(&[&enter, &switch, &menu]),
            if narrow { enter } else { short },
        ];
    }
    if back.is_some() {
        return [
            join(&[&back, &find, &switch, &menu]),
            join(&[&back, &menu]),
            back,
        ];
    }
    [join(&[&find, &switch, &menu]), join(&[&find, &menu]), menu]
}

/// What `enter` does on the row of the pages selected, while the panel has
/// the keys.
fn opens_row(app: &App) -> Option<&'static str> {
    let on = app.pane == Pane::Tree && app.panel.is_none() && app.tree.paged();
    Some(match app.tree.item().filter(|_| on)? {
        Item::Page { open, .. } | Item::Dir { open } if open && app.on_lens() => "folds it",
        Item::Page { .. } | Item::Dir { .. } => "opens it",
        Item::Author => "shows the overview",
        _ => "reads it",
    })
}

/// Whether the next `esc` ends the lens: nothing nearer is left to back out
/// of.
fn ends_lens(app: &App) -> bool {
    app.lens.is_some() && app.pane == Pane::Diff && nothing_nearer(app)
}

/// Whether `esc` has nothing in the diff, or over it, to back out of first.
fn nothing_nearer(app: &App) -> bool {
    let tree = app.tree.filter().is_empty() && !app.tree.limited() && app.panel.is_none();
    (app.pane == Pane::Diff || tree)
        && app.search.is_none()
        && app.doc.selection.is_none()
        && app.doc.comment_selection.is_none()
        && app.doc.focused().is_none()
        && app.doc.def_peek().is_none()
        && app.doc.writing().is_none()
        && app.confirm.is_none()
}

/// The hint of the key that goes back, and where to, while there's an
/// overview to go back to: `backspace overview`.
fn way_back(app: &App) -> Option<String> {
    let to = app.goes_back_to()?;
    let key = app.key_for(app.pane == Pane::Tree, Act::JumpBack)?;
    Some(format!("{key} {to}"))
}

/// The hint of the key `k` that opens the command panel.
fn commands_hint(k: String, narrow: bool) -> String {
    let k = if narrow && k == "space" {
        "␣".to_owned()
    } else {
        k
    };
    format!("{k} commands")
}

/// [`hints`] for the overview's page: what opens the entry selected, turns
/// to the details, or the decisions, and goes on to the outline, and back.
fn overview_hints(app: &App, narrow: bool) -> [Option<String>; 3] {
    // A question says what its keys are, and so does a decision's box.
    if app.confirm.is_some() || app.writes_decision() {
        return [None, None, None];
    }
    if app.overview.as_ref().is_some_and(|o| o.shows_output()) {
        let back = Some("esc back".to_owned());
        let scroll = app.key_for(false, Act::ScrollDown);
        let both = scroll.map(|key| format!("{key} scrolls · esc back"));
        return [both, back.clone(), back];
    }
    let own = |action| (app.keys.overview_chords(action).next()).map(crate::keys::Chord::name);
    let overview: Option<&Overview> = app.overview.as_deref();
    let explains = overview.is_some_and(Overview::explains);
    let going = app.grouping.busy() || app.awaits_walkthrough();
    let checks = overview.is_some_and(Overview::checks);
    let waits = explains && going || checks && app.is_checking();
    let opens = own(Act::Open).filter(|_| !waits).map(|k| {
        if checks {
            return format!("{k} picks what to check");
        }
        if explains {
            return format!("{k} has it explained");
        }
        format!("{k} opens{}", overview.map_or("", Overview::opens))
    });
    let decisions = overview.is_some_and(Overview::shows_decisions);
    let opens = opens.filter(|_| !decisions || overview.is_some_and(Overview::opens_something));
    let other = own(Act::ShowDetails).map(|k| {
        let other = if decisions { "details" } else { "decisions" };
        format!("{k} {other}")
    });
    let on = (app.key_for(true, Act::CycleOverview)).map(|k| format!("{k} outline"));
    let stops = app.is_reading() || app.explaining_shown() || app.is_checking();
    let stops = stops.then(|| app.stops_it());
    let stops = stops.flatten();
    let back = overview.map(Overview::esc_goes);
    let menu = (app.key_for(true, Act::Leader)).map(|k| commands_hint(k, narrow));
    let join = |parts: &[&Option<String>]| {
        let parts: Vec<&str> = parts.iter().filter_map(|p| p.as_deref()).collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    };
    [
        join(&[&opens, &other, &on, &stops, &back, &menu]),
        join(&[&opens, &stops, &back]),
        join(&[&stops, &back]),
    ]
}
