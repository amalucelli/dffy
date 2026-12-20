//! What was read of a change, marked by pages, changes, files and places.

use super::overview::{FILES, Fixture, git};
use super::support::*;
use crate::review::groups::walkthrough::tests::keep;

/// Two pages that share a change, one of which names lines of another, and
/// leave the README on none.
const PAGES: &str = r#"{"what":"The demo starts on its own.","pages":[
  {"title":"Starting up","line":"it runs by itself","text":"It was two steps.","changes":[
    {"path":"src/fresh/"},{"path":"src/main.rs"},{"path":"src/flags.rs","id":"function:flags"}]},
  {"title":"Flags are numbers","line":"to count them","text":"Each takes a number.","changes":[
    {"path":"src/flags.rs"},{"path":"tests/api.rs"}]}]}"#;

/// 120 functions, `f0` on, a line each, but for `edits`: which one, and what's
/// in its place.
fn functions(edits: &[(usize, &str)]) -> String {
    let line = |i: usize| match edits.iter().find(|(at, _)| *at == i) {
        Some((_, edit)) => (*edit).to_owned(),
        None => format!("fn f{i}() {{}}"),
    };
    let lines: Vec<String> = (0..120).map(line).collect();
    lines.join("\n") + "\n"
}

impl Fixture {
    /// A viewer of what's uncommitted, with [`PAGES`] kept of it.
    fn to_read(size: (usize, usize)) -> Self {
        let f = Self::new();
        keep(&f.repo, &[], PAGES);
        Self::open(f.dir, &[], size)
    }

    /// Whether `text` is drawn dimmed.
    fn dims(&mut self, text: &str) -> bool {
        let shown = self.screen();
        let at = shown.lines().enumerate().find_map(|(y, row)| {
            let before = &row[..row.find(text)?];
            Some((before.chars().count(), y))
        });
        let (x, y) = at.unwrap_or_else(|| panic!("{text}:\n{shown}"));
        let cell = &self.app.screen.shown_grid().row(y)[x];
        let dim = self.app.theme.style(Role::Dim);
        let attributes = cell.style().attributes;
        attributes.contains(dim.attributes)
    }

    fn never_says(&mut self, texts: &[&str]) {
        let shown = self.screen();
        for text in texts {
            assert!(!shown.contains(text), "{text}:\n{shown}");
        }
    }

    /// `n`, a while after the last one.
    fn next(&mut self) {
        if let Some(ending) = &mut self.app.armed.ending {
            ending.again.age(Duration::from_secs(2));
        }
        self.keys("n");
    }

    /// `n` until the page ends.
    fn read_on(&mut self) {
        for _ in 0..30 {
            if self.status().contains("that's all of it") {
                return;
            }
            self.next();
        }
        panic!("no end:\n{}", self.screen());
    }

    /// The rows of the panel, the first one aside.
    fn pages_listed(&mut self) -> Vec<String> {
        let rows = self.screen();
        (rows.lines().skip(2))
            .map(|row| row.chars().skip(1).take(30).collect::<String>())
            .map(|row| row.trim_end().to_owned())
            .take_while(|row| !row.is_empty() && !row.contains('─'))
            .collect()
    }
}

/// `n` alone reads the whole walkthrough: at the end of a page it says so and
/// what it does next, which marks the page and opens the next one that isn't
/// read, what none covers last. Then the overview shows what's next, and
/// that all of it was read isn't said as if it could go in.
#[test]
fn n_reads_the_whole_walkthrough() {
    let mut f = Fixture::to_read((160, 40));
    f.keys(":");
    f.never_says(&[" left", "✓"]);
    f.press(Key::Enter);
    for (title, says) in [
        (
            "Starting up",
            "n again marks it read and opens 2 Flags are numbers",
        ),
        (
            "Flags are numbers",
            "n again marks it read and opens Not covered",
        ),
        (
            "Not covered",
            "n again marks it read and goes to the overview",
        ),
    ] {
        f.shows(&[&format!("in {title}")]);
        f.read_on();
        let status = f.status();
        assert!(
            status.contains(&format!("that's all of it · {says}")),
            "{status}"
        );
        assert_eq!(f.app.pane, Pane::Diff);
        f.next();
        if title == "Starting up" {
            f.shows(&["▶ ✓ Starting up", "▼ 2 Flags are numbers"]);
        }
    }
    assert!(f.app.overview_shown(), "{}", f.screen());
    f.shows(&[
        "IN 2 PARTS  all read · not reviewed yet",
        "✓ Starting up",
        "▸ ✓ NOT COVERED",
        " enter  reads them",
    ]);
    // It does that, and sends nothing to an agent.
    f.press(Key::Enter);
    f.shows(&["1 change in Not covered"]);
}

/// That there's a walkthrough is said as dffy opens while it's still to read,
/// and not once it was.
#[test]
fn a_walkthrough_that_was_read_isnt_news() {
    let news = "claude wrote a walkthrough of this change";
    let mut f = Fixture::to_read((160, 40));
    f.shows(&[news]);
    f.keys(":vv");
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    f.never_says(&[news]);
    f.keys(":gjv");
    // They share a change.
    f.shows(&["IN 2 PARTS  2 left"]);
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    f.shows(&[news]);
}

/// `n` on a part on the overview goes on to the next, and `N` back.
#[test]
fn n_on_a_part_goes_to_the_next() {
    let mut f = Fixture::to_read((160, 40));
    f.keys(":");
    f.shows(&["▸ 1 Starting up"]);
    f.keys("n");
    f.shows(&["▸ 2 Flags are numbers"]);
    f.keys("nn");
    f.shows(&[
        "▸ NOT COVERED",
        "that's the last part",
        "enter opens it in the diff",
    ]);
    f.keys("NNN");
    f.shows(&["▸ 1 Starting up", "that's the first part"]);
}

/// Held down, `n` stops at the end of a page. Another key there forgets what
/// the next one would do, and nothing is marked by being shown.
#[test]
fn held_down_n_stops_at_the_end_of_a_page() {
    let mut f = Fixture::to_read((160, 40));
    f.keys(":");
    f.press(Key::Enter);
    f.read_on();
    f.keys("nnnnnnnn");
    f.shows(&["in Starting up", "that's all of it · n again marks it read"]);
    // The first that it repeats comes later than the rest.
    let age = |f: &mut Fixture, by: u64| {
        let ending = f.app.armed.ending.as_mut().expect("at the end");
        ending.again.age(Duration::from_millis(by));
    };
    age(&mut f, 400);
    f.keys("n");
    f.shows(&["in Starting up"]);
    f.keys("n");
    f.app.event(Event::Tick);
    f.settle();
    f.shows(&["in Starting up"]);

    f.keys("k");
    assert!(!f.status().contains("that's all"), "{}", f.status());
    f.read_on();
    f.keys("j");
    f.next();
    f.shows(&["in Starting up", "that's all of it"]);
    f.press(Key::Esc);
    f.never_says(&[" left", "✓"]);

    // One that's pressed soon after is known for that a moment later.
    f.press(Key::Enter);
    f.read_on();
    age(&mut f, 400);
    f.keys("n");
    age(&mut f, 300);
    f.app.event(Event::Tick);
    f.settle();
    f.shows(&["in Flags are numbers"]);
}

/// What came to a page since its end was said isn't marked by the `n` after:
/// that goes to it, or says the end again.
#[test]
fn what_comes_after_a_pages_end_was_said_isnt_marked() {
    for held in [false, true] {
        let mut f = Fixture::to_read((160, 40));
        f.keys(":");
        f.press(Key::Enter);
        f.read_on();
        if held {
            let ending = f.app.armed.ending.as_mut().expect("at the end");
            ending.again.age(Duration::from_millis(400));
            f.keys("n");
        }
        f.edit("src/main.rs", "fn main() { 1; }\nfn late() { 2; }\n");
        if held {
            let ending = f.app.armed.ending.as_mut().expect("at the end");
            ending.again.age(Duration::from_millis(300));
            f.app.event(Event::Tick);
            f.settle();
        } else {
            f.next();
        }
        f.shows(&["in Starting up"]);
        assert!(!f.app.overview_shown(), "{}", f.screen());
        f.never_says(&["✓ Starting up", "▼ 2 Flags are numbers"]);
        f.read_on();
        f.next();
        f.shows(&["✓ Starting up", "in Flags are numbers"]);
    }
}

/// In a part whose order isn't its files', what was on screen isn't gone back
/// to: each `n` shows something new, its count going up, until all of it was
/// seen. `N` goes back through where `n` was, up to what the part says, and
/// `n` on again the same way.
#[test]
fn n_goes_to_what_was_not_seen_and_back_through_where_it_was() {
    let long = format!("fn f110() {{ 110;{}\n}}", "\n    x();".repeat(16));
    let edits = [
        (2, "fn f2() { 2; }"),
        (6, "fn f6() { 6; }"),
        (60, "fn f60() { 60; }"),
        (110, long.as_str()),
    ];
    let size = (120, 24);
    let f = Fixture::with(&[("a.rs", &functions(&[]), &functions(&edits))], &[], size);
    let change = |i: usize| format!(r#"{{"path":"a.rs","id":"function:f{i}"}}"#);
    let changes = [6, 110, 2, 60].map(change).join(",");
    let page = format!(r#"{{"title":"One","line":"L.","text":"Why.","changes":[{changes}]}}"#);
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::open(f.dir, &[], size);
    f.keys(":");
    f.press(Key::Enter);
    f.shows(&["4 changes in One", "Why.", "{ 2; }", "{ 6; }"]);
    f.next();
    f.shows(&["2/4 in One", "{ 110;"]);
    f.next();
    f.shows(&["4/4 in One", "{ 60; }"]);
    f.next();
    f.shows(&["that's all of it", "{ 60; }"]);
    f.keys("N");
    f.shows(&["2/4 in One", "{ 110;"]);
    f.keys("N");
    f.shows(&["4 changes in One", "Why."]);
    f.next();
    f.shows(&["2/4 in One", "{ 110;"]);
    // From the first change, gone to in the panel, back is up to there too.
    f.press(Key::Tab);
    f.keys("gjlj");
    f.press(Key::Enter);
    f.shows(&["1/4 in One"]);
    f.never_says(&["Why."]);
    f.keys("N");
    f.shows(&["4 changes in One", "Why."]);
    f.keys("N");
    f.shows(&["that's the first change"]);
}

/// `esc` from a part that `n` went on to goes back to the overview with that
/// part selected, not the one it opened.
#[test]
fn esc_goes_back_to_the_part_that_is_open() {
    let mut f = Fixture::to_read((120, 50));
    f.keys(":j");
    f.press(Key::Enter);
    f.read_on();
    f.next();
    f.shows(&["in Not covered"]);
    f.press(Key::Esc);
    f.shows(&["▸ NOT COVERED"]);
}

/// Lines alike on two parts are told apart: one that was never opened isn't
/// said to have changed since it was read, nor is it read in part.
#[test]
fn lines_alike_on_two_parts_are_told_apart() {
    let new = "fn one() {\n    a(\n    );\n    a(\n    );\n    a(\n    );\n}\n";
    let f = Fixture::with(&[("a.rs", "fn one() {\n}\n", new)], &[], (160, 40));
    let page = |title: &str, start: u8, end: u8| {
        let change = format!(r#"{{"path":"a.rs","start":{start},"end":{end}}}"#);
        format!(r#"{{"title":"{title}","line":"L.","text":"T.","changes":[{change}]}}"#)
    };
    let pages = [
        page("First", 2, 3),
        page("Second", 4, 5),
        page("Third", 6, 7),
    ];
    let given = format!(r#"{{"what":"W.","pages":[{}]}}"#, pages.join(","));
    keep(&f.repo, &[], &given);
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    f.keys(":jv");
    f.shows(&["2 left", "1 First", "✓ Second", "3 Third"]);
    f.never_says(&["changed since", "partly"]);
    // Code that comes between leaves what was read as it was.
    f.edit(
        "a.rs",
        &new.replace("    a(\n    );\n}", "    b();\n    a(\n    );\n}"),
    );
    f.shows(&["✓ Second"]);
    f.never_says(&["changed since you read it"]);
}

/// A file marked in the tree is marked as it shows, not as it came to be on
/// disk with no word of that.
#[test]
fn a_file_is_marked_as_it_shows() {
    let mut f = Fixture::new();
    f.keys("ff");
    let file = f.app.doc.document.pos.file;
    let path = (f.app.doc.document.files()[file].change().path).to_string();
    std::fs::write(f.dir.path().join(&path), "fn unseen() {}\n").expect("write");
    f.press(Key::Tab);
    f.keys("v");
    let marked = |f: &Fixture| {
        let mut files = f.app.doc.document.files().iter();
        files.any(document::Entry::viewed)
    };
    assert!(marked(&f), "{}", f.screen());
    f.edit(&path, "fn unseen() { 1; }\n");
    f.edit(&path, "fn unseen() {}\n");
    assert!(!marked(&f), "{}", f.screen());
}

/// A mark that's kept after another diff shows says nothing of that one, nor
/// do the marks there were.
#[test]
fn marks_are_the_shown_changes_own() {
    let f = Fixture::of(&["HEAD~6..HEAD"], (120, 50));
    keep(&f.repo, &["HEAD~6..HEAD"], PAGES);
    let mut f = Fixture::open(f.dir, &["HEAD~6..HEAD"], (120, 50));
    f.keys(":v");
    f.shows(&["IN 2 PARTS  1 left"]);
    press(&mut f.app, Key::Char('v'));
    // It takes longer than reading what's kept of the next.
    let keeping = f.app.take_errands();
    let other = Revisions {
        revs: vec!["HEAD~6..HEAD~1".to_owned()],
        ..Revisions::default()
    };
    keep(&f.repo, &["HEAD~6..HEAD~1"], PAGES);
    (f.app).set_selected(other.clone(), Config::default().default_diff);
    f.set.set_revisions(other);
    let update = f.set_rescanned();
    f.app.set_snapshots(update.snapshots);
    f.app.event(Event::Refreshed(update));
    f.app.event(Event::Retargeted {
        asked: 1,
        listed: true,
    });
    f.settle();
    f.shows(&["Starting up"]);
    f.never_says(&["✓", " left"]);
    for errand in keeping {
        let done = f.errand(errand).expect("kept");
        f.app.event(done);
        f.settle();
    }
    f.never_says(&["✓", " left"]);
}

/// Marks made faster than they're kept are kept one at a time, in order: an
/// earlier one that's kept late says nothing over the last, which is what's
/// left on screen and for the next viewer.
#[test]
fn the_last_mark_is_the_one_that_stays() {
    let mut f = Fixture::to_read((120, 40));
    f.keys("::gjlj");
    let marked = |f: &mut Fixture| f.screen().contains("✓ ? mod.rs src/fresh");
    for _ in 0..4 {
        press(&mut f.app, Key::Char('v'));
    }
    for _ in 0..4 {
        assert!(!marked(&mut f), "{}", f.screen());
        let mut marks = f.app.take_errands();
        marks.retain(|errand| matches!(errand, Errand::Mark(_)));
        assert_eq!(marks.len(), 1, "one at a time");
        let kept = f.errand(marks.remove(0)).expect("kept");
        f.app.event(kept);
    }
    f.settle();
    assert!(!marked(&mut f), "{}", f.screen());
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys("::gjlj");
    assert!(!marked(&mut f), "{}", f.screen());
    f.keys("v");
    assert!(marked(&mut f), "{}", f.screen());
}

/// `v` on a part of the overview marks it and goes on to the next that isn't
/// read, and again takes the mark back. The count starts with the first mark.
#[test]
fn v_marks_a_part_on_the_overview() {
    for size in [(120, 50), (78, 24)] {
        let mut f = Fixture::to_read(size);
        f.keys(":v");
        f.shows(&["IN 2 PARTS  1 left", "✓ Starting up", "▸ 2 Flags"]);
        f.keys("v");
        f.shows(&["all 2 read · not covered left", "▸ NOT COVERED"]);
        // One change is on both.
        f.keys("kkv");
        f.shows(&["IN 2 PARTS  2 left", "▸ 1 Starting up", "2 Flags"]);
    }
}

/// Imports that no part names are said where everything else is covered, and
/// open as what isn't covered does. They're nothing to read: the parts are all
/// read without them.
#[test]
fn imports_no_part_names_are_said_and_open() {
    let new = "import { a } from './a';\nfunction f() {\n  2;\n}\n";
    let f = Fixture::with(
        &[("src/a.ts", "function f() {\n  1;\n}\n", new)],
        &[],
        (120, 40),
    );
    let page = r#"{"title":"F","line":"L.","text":"T.","changes":[{"path":"src/a.ts","id":"function:f"}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":v");
    f.shows(&[
        "IN 1 PART  all read",
        "COVERED  everything but imports in 1 file",
    ]);
    assert!(!f.screen().contains("NOT COVERED"), "{}", f.screen());
    f.keys("gjj");
    f.shows(&["▸ COVERED", "There's nothing in it to read.", "src/a.ts"]);
    f.press(Key::Enter);
    f.shows(&["Not covered · only imports", "import { a }"]);
    assert!(!f.screen().contains("  2;"), "{}", f.screen());
}

/// The panel says what's read as the overview does: `v` marks the page or the
/// change selected. What's read on one page is on the other, and a file in
/// the tree is viewed once all that changes in it was read.
#[test]
fn v_marks_the_row_of_the_panel() {
    let mut f = Fixture::to_read((120, 40));
    let viewed = |f: &Fixture, path: &str| {
        let mut files = f.app.doc.document.files().iter();
        files.any(|entry| entry.change().path == path && entry.viewed())
    };
    f.keys("::gjljv");
    f.shows(&["claude · 2 left"]);
    assert!(f.dims("mod.rs src/fresh") && !f.dims("more.rs src/fresh"));
    assert!(viewed(&f, "src/fresh/mod.rs"));
    f.keys("v");
    assert!(!f.dims("mod.rs src/fresh") && !viewed(&f, "src/fresh/mod.rs"));
    f.never_says(&[" left"]);
    f.keys("kv");
    f.shows(&["claude · 1 left", "▼ ✓ Starting up"]);
    assert!(f.dims("more.rs src/fresh") && f.dims("Starting up"));
    // On to the next that isn't read, some of which is.
    assert_eq!(
        f.app.tree.lens_here().map(|(of, _)| of.title()).as_deref(),
        Some("Flags are numbers")
    );
    assert!(!viewed(&f, "src/flags.rs"));
    f.keys("ljv");
    assert!(viewed(&f, "src/flags.rs"), "{}", f.screen());
    f.shows(&["claude · 1 left"]);
    f.keys("jv");
    f.shows(&["claude · not covered left", "▼ ✓ Flags are numbers"]);

    // The outline by files has the same marks, a change's alone too.
    f.keys("`");
    f.shows(&["┌ Outline"]);
    f.keys("g");
    while f
        .app
        .tree
        .item()
        .is_none_or(|item| !matches!(item, Item::File(1)))
    {
        f.keys("j");
    }
    f.keys("l");
    assert!(f.dims("flags ←") && f.dims("alpha   "), "{}", f.screen());
    f.keys("jv");
    assert!(!viewed(&f, "src/flags.rs"), "{}", f.screen());
    let dims = [f.dims("flags ←"), f.dims("alpha   ")];
    assert_eq!(dims, [false, true], "{}", f.screen());
    f.keys("`");
    f.shows(&["claude · 2 left"]);
}

/// A right click on a row of the panel opens that row's menu and moves
/// nothing: what's open stays open and selected, and the bar says nothing of
/// the other. A mark from the menu is that row's.
#[test]
fn a_right_click_in_the_panel_moves_nothing() {
    let mut f = Fixture::to_read((120, 40));
    f.keys(":j");
    f.press(Key::Enter);
    let words = ["Each takes a number.", "2 changes in Flags are numbers"];
    f.shows(&words);
    let (x, y) = cell_of(&mut f.app, "1 Starting up");
    f.app.event(Event::Input(Input::RightClick { x, y }));
    f.settle();
    assert_eq!(menu_rows(&f.app), ["Open enter", "Mark read v"]);
    f.shows(&["Each takes a number."]);
    press(&mut f.app, Key::Esc);
    f.settle();
    f.shows(&words);
    f.never_says(&["it runs by itself", "It was two steps."]);

    f.app.event(Event::Input(Input::RightClick { x, y }));
    choose(&mut f.app, "Mark read");
    f.settle();
    f.shows(&words);
    f.shows(&["✓ Starting up"]);
    f.app.event(Event::Input(Input::RightClick { x, y }));
    assert_eq!(menu_rows(&f.app)[1], "Take the mark back v");
    choose(&mut f.app, "Open");
    f.settle();
    f.shows(&["It was two steps.", "4 changes in Starting up"]);
}

/// What's chosen from the menu is done to the row it was opened on, wherever
/// the list has that by then, and to none once it's gone.
#[test]
fn a_menus_choice_is_of_the_row_it_opened_on() {
    let page = |title: &str, path: &str| {
        format!(r#"{{"title":"{title}","line":"L.","text":"T.","changes":[{{"path":"{path}"}}]}}"#)
    };
    let of = |pages: &[String]| format!(r#"{{"what":"W.","pages":[{}]}}"#, pages.join(","));
    let starting = page("Starting up", "src/fresh/");
    for (there, marked) in [(true, "▶ ✓ Starting up"), (false, "▶ 1 Tests")] {
        let mut f = Fixture::to_read((120, 40));
        f.keys(":j");
        f.press(Key::Enter);
        let (x, y) = cell_of(&mut f.app, "1 Starting up");
        f.app.event(Event::Input(Input::RightClick { x, y }));
        f.settle();
        let tests = page("Tests", "tests/api.rs");
        let rest = if there {
            vec![starting.clone()]
        } else {
            Vec::new()
        };
        keep(&f.repo, &[], &of(&[vec![tests], rest].concat()));
        f.walkthrough_written();
        choose(&mut f.app, "Mark read");
        f.settle();
        f.shows(&[marked]);
        f.never_says(&["✓ Tests"]);
        assert_eq!(f.status().contains("isn't in the list"), !there);
    }
}

/// With all files listed as dffy starts, what was read is still read where the
/// parts are.
#[test]
fn marks_are_there_with_all_files_listed() {
    let mut f = Fixture::to_read((120, 50));
    f.keys(":v");
    let mut f = Fixture::start(f.dir, App::start_all_files);
    f.keys(":");
    f.shows(&["✓ Starting up", "1 left"]);
    f.keys(":");
    f.shows(&["✓ Starting up"]);
}

/// What's said of a mark goes once that's taken back.
#[test]
fn every_part_is_read_is_said_while_it_is_so() {
    let mut f = Fixture::to_read((120, 40));
    f.keys(":vvv");
    f.keys(":gjvv");
    f.shows(&["every part is read"]);
    f.keys("v");
    f.never_says(&["every part is read"]);
}

/// The panel counts the parts alone, and what none covers apart. Each change
/// read has the mark that a part has, and its part says how many are left.
#[test]
fn the_panel_counts_what_is_left() {
    let mut f = Fixture::to_read((120, 40));
    f.keys("::gjljv");
    f.shows(&[
        "✓ ? mod.rs src/fresh",
        "1 Starting up · 3 left",
        "claude · 2 left",
    ]);
    f.keys("kv");
    f.shows(&["✓ Starting up", "claude · 1 left"]);
    f.keys("v");
    f.shows(&["claude · not covered left"]);
    f.keys("v");
    f.shows(&["claude · all read"]);
}

/// A file marked in the tree, with no outline read, is marked still as dffy
/// starts again, and so are its changes on every page. After an edit it isn't.
#[test]
fn a_file_marked_in_the_tree_is_read_everywhere() {
    let mut f = Fixture::to_read((120, 40));
    f.press(Key::Tab);
    f.keys("/api");
    f.press(Key::Enter);
    f.keys("v");
    let viewed = |f: &Fixture| -> Vec<String> {
        let files = f.app.doc.document.files().iter();
        let viewed = files.filter(|entry| entry.viewed());
        viewed
            .map(|entry| entry.change().path.to_string())
            .collect()
    };
    assert_eq!(viewed(&f), ["tests/api.rs"]);
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    assert_eq!(viewed(&f), ["tests/api.rs"]);
    assert!(f.app.tree.changes().is_empty(), "no outline");
    f.keys("::gjjl");
    let api = |f: &mut Fixture| {
        let rows = f.pages_listed();
        rows.iter().any(|row| row.contains("api.rs tests"))
    };
    assert!(api(&mut f), "{}", f.screen());
    f.shows(&["claude · 2 left"]);
    f.keys(":");
    f.edit("tests/api.rs", "fn api() { 2; }\n");
    assert_eq!(viewed(&f), [""; 0]);
}

/// After an edit a page that was read isn't any more, says how much of it
/// changed and opens on that. What's new goes to what none covers, which
/// then isn't read either. All of that is so as dffy starts again.
#[test]
fn an_edit_brings_its_page_back() {
    let mut f = Fixture::to_read((120, 50));
    f.keys(":vvv");
    f.shows(&["all read"]);
    let flags = FILES[1].2.replace("gamma(x: u8)", "gamma(x: u16)");
    f.edit("src/flags.rs", &flags);
    let changed = [
        "IN 2 PARTS  1 left",
        "✓ Starting up",
        "2 Flags are numbers",
        "1 changed since you read it",
    ];
    f.shows(&changed);
    let mut f = Fixture::open(f.dir, &[], (120, 50));
    f.keys(":");
    f.shows(&changed);
    f.shows(&["▸ 2 Flags are numbers"]);

    std::fs::write(f.dir.path().join("src/new.rs"), "fn new() {}\n").expect("write");
    let update = f.set_rescanned();
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.shows(&["IN 2 PARTS  1 left", "  NOT COVERED  1 code file"]);
}

/// A page with all of a file isn't read once there's something new in that,
/// and the file's row says why.
#[test]
fn what_is_new_in_a_file_that_was_read_is_said() {
    let mut f = Fixture::to_read((120, 50));
    f.keys(":vvv");
    f.shows(&["all read"]);
    f.edit("tests/api.rs", &format!("{}\nfn more() {{}}\n", FILES[5].2));
    f.shows(&["1 left", "2 Flags are numbers"]);
    f.keys("jj");
    f.press(Key::Enter);
    f.shows(&["api.rs partly read"]);
}

/// Where the first of a page's changes is as it was read, the page opens on
/// the one that isn't, from the overview and from the panel.
#[test]
fn a_changed_page_opens_on_what_changed() {
    let page = r#"{"title":"Flags","line":"L.","text":"T.","changes":[
        {"path":"src/flags.rs","id":"function:flags"},
        {"path":"src/flags.rs","id":"function:gamma"}]}"#;
    for keys in [":", "::gj"] {
        let f = Fixture::new();
        keep(
            &f.repo,
            &[],
            &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
        );
        let mut f = Fixture::open(f.dir, &[], (120, 50));
        f.keys(":v");
        let flags = FILES[1].2.replace("gamma(x: u8)", "gamma(x: u16)");
        f.edit("src/flags.rs", &flags);
        f.keys("q");
        f.keys(keys);
        f.press(Key::Enter);
        f.shows(&["2/2 in Flags"]);
    }
}

/// Of a page that names all of a file, what changed since it was read is said
/// once, in its row, and the page opens there, not on the file's first change.
#[test]
fn a_changed_file_opens_where_it_changed() {
    let (first, last) = ((3, "fn f3() { 3; }"), (110, "fn f110() { 1; }"));
    let new = functions(&[first, last]);
    let f = Fixture::with(&[("a.rs", &functions(&[]), &new)], &[], (120, 40));
    let page = r#"{"title":"All","line":"L.","text":"T.","changes":[{"path":"a.rs"}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    for keys in [":", "::gj"] {
        let mut f = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, 40));
        f.edit("a.rs", &new);
        f.keys(":");
        if !f.screen().contains("✓ All") {
            f.keys("v");
        }
        f.edit("a.rs", &functions(&[first, (110, "fn f110() { 1; 2; }")]));
        let shown = f.screen();
        assert_eq!(shown.matches("since").count(), 1, "{shown}");
        f.keys("q");
        f.app.resize(120, 18);
        f.keys(keys);
        f.press(Key::Enter);
        f.shows(&["❯+│ fn f110() { 1; 2; }"]);
    }
}

/// What was read of what's uncommitted is read after a commit too, in the
/// diff of the branch, and after another.
#[test]
fn marks_stay_after_a_commit() {
    let mut f = Fixture::to_read((120, 50));
    f.keys(":v");
    f.shows(&["1 left"]);
    git(f.dir.path(), &["add", "-A"]);
    git(f.dir.path(), &["commit", "-q", "-m", "one"]);
    let mut range = Fixture::open(std::rc::Rc::clone(&f.dir), &["HEAD~1.."], (120, 50));
    range.keys(":");
    range.shows(&["1 left", "✓ Starting up"]);
    std::fs::write(f.dir.path().join("src/more.rs"), "fn more() {}\n").expect("write");
    git(f.dir.path(), &["add", "-A"]);
    git(f.dir.path(), &["commit", "-q", "-m", "two"]);
    let mut range = Fixture::open(f.dir, &["HEAD~2.."], (120, 50));
    range.keys(":");
    range.shows(&["1 left", "✓ Starting up"]);
}

/// The list of a large change's pieces says of each how much of it was read.
#[test]
fn a_piece_says_how_much_of_it_was_read() {
    let mut f = super::summary::large([17_000, 16_000]);
    f.keys(":");
    f.never_says(&["you read"]);
    f.keys("q");
    f.press(Key::Tab);
    f.keys("/web");
    f.press(Key::Enter);
    f.keys("v:");
    f.shows(&["you read 1 of 1 file"]);
}

/// Another viewer of the change shows a mark as it's made, and neither loses
/// the other's.
#[test]
fn two_viewers_mark_the_same_change() {
    let mut f = Fixture::to_read((120, 50));
    let mut other = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, 50));
    f.keys(":");
    other.keys(":jv");
    f.keys("v");
    for f in [&mut f, &mut other] {
        f.app.event(Event::WalkthroughFile);
        f.settle();
        f.shows(&["all 2 read", "✓ Starting up", "✓ Flags are numbers"]);
    }
}

/// What none covers can't be marked until every file is read, nor is any
/// count said.
#[test]
fn not_covered_waits_for_every_file() {
    let mut f = Fixture::to_read((120, 50));
    assert_eq!(press(&mut f.app, Key::Char(':')), None);
    f.app.draw();
    assert_eq!(press(&mut f.app, Key::Char('v')), None);
    let status = f.status();
    assert!(status.contains("still reading"), "{status}");
    f.settle();
    f.never_says(&[" left"]);
}
