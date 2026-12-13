use std::ops::Range;

use super::*;
use crate::config::Indicators;
use crate::tui::overview::page::tests::model;
use crate::tui::overview::proof::Excerpt;
use dffy_core::bstr::BString;
use dffy_core::diff::{Options, Text, hunks};
use dffy_core::document::Side;
use dffy_core::git::{FileChange, FileDiff, Mode, Side as GitSide, Status};
use dffy_core::overview::{Fact as Plain, Kind, Seen, Touch};

/// What the page has of terminals of 80x24, 100x60, 120x50 and 200x60.
const NARROW: (usize, usize) = (78, 22);
const HIGH_ONE: (usize, usize) = (96, 58);
const WIDE: (usize, usize) = (116, 48);
const LARGE: (usize, usize) = (196, 58);

const CANCEL: &str = "package orders

import \"context\"

// Cancel stops an order that hasn't shipped.
func (s *Store) Cancel(ctx context.Context, id string) error {
	order, err := s.Find(ctx, id)
	if err != nil {
		return err
	}
	if order.Shipped {
		return ErrShipped
	}
	return s.db.Update(ctx, order.ID, Cancelled)
}
";

const CANCELS: &str = "package orders

import \"context\"

// Cancel stops an order that hasn't shipped.
func (s *Store) Cancel(ctx context.Context, id string) error {
	order, err := s.Find(ctx, id)
	if err != nil {
		return err
	}
	if order.Shipped {
		return ErrShipped
	}
	if err := s.parcels.DeleteAll(ctx, order.Customer); err != nil {
		return err
	}
	return s.db.Update(ctx, order.ID, Cancelled)
}
";

const MIGRATION: &str = "ALTER TABLE orders ADD COLUMN parcel_id text NOT NULL DEFAULT '';
UPDATE orders SET parcel_id = legacy_parcel(id);
CREATE INDEX orders_parcel ON orders (parcel_id);
";

/// What changes of the file at `path`, all of its lines in one hunk.
fn diff(path: &BString) -> FileDiff {
    let (old, new) = match path.to_string().as_str() {
        "orders/cancel.go" => (CANCEL.to_owned(), CANCELS.to_owned()),
        "migrations/0042_parcels.sql" => (String::new(), MIGRATION.to_owned()),
        _ => {
            let lines = (1..=120).map(|n| format!("line {n}\n"));
            (String::new(), lines.collect())
        }
    };
    let side = |text: &str| {
        (!text.is_empty()).then_some(GitSide::Worktree {
            mode: Mode::File,
            id: None,
        })
    };
    let (old_side, new_side) = (side(&old), side(&new));
    let (old, new) = (Text::new(old.into()), Text::new(new.into()));
    let options = Options {
        context: usize::MAX / 4,
        ..Options::default()
    };
    FileDiff {
        change: FileChange {
            path: path.clone(),
            status: match old_side {
                None => Status::Added,
                Some(_) => Status::Modified,
            },
            old: old_side,
            new: new_side,
            staging: None,
        },
        hunks: hunks(&old, &new, &options),
        old,
        new,
        binary: false,
        too_large: false,
        note: None,
    }
}

fn layout() -> Layout {
    Layout {
        split: true,
        width: None,
        wrap: false,
        words: false,
        tab_width: 4,
        indicators: Indicators::Classic,
        one_sided: None,
        unmerged: false,
        digits: 0,
        inline_signs: false,
        scroll: 0,
        line_numbers: true,
        hunk_headers: true,
        modified_lines: false,
        read_alone: false,
    }
}

fn decision(stake: &str, says: &str, wrong: &str, (path, lines): (&str, Range<usize>)) -> Decision {
    let keys = [("a", "accept"), ("f", "fix it"), ("c", "ask the author")];
    let own = |(key, does): (&str, &str)| (key.to_owned(), does.to_owned());
    Decision {
        id: stake.to_lowercase(),
        stake: stake.to_owned(),
        says: says.to_owned(),
        note: None,
        wrong: Some(wrong.to_owned()),
        asks: None,
        made: None,
        after: Vec::new(),
        doubt: None,
        reads: Vec::new(),
        keys: keys.map(own).to_vec(),
        places: vec![Place {
            path: path.into(),
            side: Side::New,
            lines: Some(lines),
        }],
    }
}

/// What an agent raised of a change that has a shop send its parcels with
/// another company.
fn decisions() -> Vec<Decision> {
    let mut out = vec![
        decision(
            "Customer data",
            "Cancelling one order deletes all of that customer's parcels",
            "customers lose the tracking of orders they didn't cancel.",
            ("orders/cancel.go", 11..17),
        ),
        decision(
            "Existing users",
            "Everyone with a saved address has to enter it again",
            "people give up at checkout on the first day.",
            ("checkout/address.ts", 20..70),
        ),
        decision(
            "Database",
            "Nobody can order while the migration runs",
            "the shop is down for as long as it takes to rewrite every order.",
            ("migrations/0042_parcels.sql", 0..2),
        ),
        decision(
            "Cost",
            "Every look at the basket asks the parcel company for a price, which costs a cent each time",
            "a busy day costs more than it sells.",
            ("checkout/price.ts", 8..10),
        ),
    ];
    out[0].note = Some(
        "It deletes by customer, and only the order that's cancelled should lose its parcel."
            .to_owned(),
    );
    out
}

fn note(words: &str, role: Role) -> (String, Role) {
    (words.to_owned(), role)
}

fn said(decisions: Vec<Decision>) -> Said {
    let left = decisions.iter().filter(|of| of.made.is_none()).count();
    Said {
        headline: Headline {
            word: "HOLD".to_owned(),
            loud: Some(Role::Warn),
            key: None,
            says: format!("{left} decisions before this can go in"),
            notes: vec![
                note("CI ✓ passed", Role::Ok),
                note("claude read all of it", Role::Dim),
            ],
        },
        sentence: Some("Sends the shop's parcels with another company: customers pick a delivery day, and get a message when the parcel is near.".to_owned()),
        read: true,
        decisions,
        next: vec![Step {
            key: "j".to_owned(),
            says: format!("the {left} things to decide, one key on each"),
        }],
        deeper: Some("l".to_owned()),
        ..Said::default()
    }
}

/// Nothing left to decide.
fn none_left() -> Said {
    let mut all = decisions();
    for of in &mut all {
        of.made = Some(("✓", Role::Ok, "accepted".to_owned()));
    }
    Said {
        headline: Headline {
            word: "YOUR CALL".to_owned(),
            loud: Some(Role::Hint),
            says: "Nothing left to decide: approve the review".to_owned(),
            ..Headline::default()
        },
        why: Some("dffy can't say that it's ready: nothing was checked.".to_owned()),
        next: vec![Step {
            key: "enter".to_owned(),
            says: "approve the review".to_owned(),
        }],
        done: true,
        ..said(all)
    }
}

/// Before an agent read it.
fn not_read() -> Said {
    let ran = |what, says: &str, role| Ran {
        what,
        says: says.to_owned(),
        role,
        command: None,
    };
    Said {
        headline: Headline {
            word: "NOT READ YET".to_owned(),
            loud: Some(Role::Warn),
            key: Some("`".to_owned()),
            says: "has claude read it".to_owned(),
            notes: Vec::new(),
        },
        name: "Uncommitted changes".to_owned(),
        checks: vec![
            ran("CI", "✓ passed", Role::Ok),
            ran("Checks", "not run · r runs them", Role::Plain),
        ],
        deeper: Some("l".to_owned()),
        ..Said::default()
    }
}

/// While one does.
fn reading() -> Said {
    Said {
        headline: Headline {
            word: "READING".to_owned(),
            loud: Some(Role::Hint),
            key: None,
            says: "claude is reading the change · 3m 12s".to_owned(),
            notes: vec![
                note("nothing heard for 2m", Role::Warn),
                note("esc stops it", Role::Hint),
            ],
        },
        ..not_read()
    }
}

fn page(said: Said) -> Page {
    let mut page = Page::default();
    let mut model = model();
    let paths = |paths: &[&str]| paths.iter().map(|&path| path.into()).collect();
    model.sure.touches = vec![(
        Touch::Dependencies,
        paths(&["go.mod", "go.sum", "web/package.json"]),
    )];
    // What the migration's statements say.
    model.told.as_mut().expect("told").sure.facts = vec![Plain {
        kind: Kind::TableChanged,
        places: vec![Seen {
            path: "migrations/0042_parcels.sql".into(),
            side: Side::New,
            lines: 0..3,
            text: "ALTER TABLE orders ADD COLUMN parcel_id text NOT NULL DEFAULT '';".into(),
            about: None,
        }],
    }];
    page.set_model(model, true);
    page.set_purpose(Purpose::Nothing);
    page.set_layout(layout());
    page.say(said);
    page.turn(true);
    page
}

fn shown(page: &mut Page, size: (usize, usize)) -> Vec<String> {
    // What the workers would read.
    while let Some((id, places)) = page.unproved() {
        let proof = Proof::new(Excerpt::of(diff(&places[0].path), &places));
        page.prove(id, places, proof);
    }
    let mut grid = Grid::new(size.0, size.1);
    page.draw(&mut grid, (0, 0), size, &Theme::default_theme());
    (0..size.1)
        .map(|y| grid.row_text(y).trim_end().to_owned())
        .collect()
}

fn has(page: &mut Page, size: (usize, usize), text: &str) -> bool {
    shown(page, size).iter().any(|row| row.contains(text))
}

/// The row that has `text`, and the column it starts at.
fn find(page: &mut Page, size: (usize, usize), text: &str) -> (usize, usize) {
    let rows = shown(page, size);
    let at = (rows.iter().enumerate()).find_map(|(y, row)| Some((row.find(text)?, y)));
    let (x, y) = at.unwrap_or_else(|| panic!("{text}: {rows:#?}"));
    (rows[y][..x].chars().count(), y)
}

#[test]
fn the_page_at_its_sizes() {
    for size in [NARROW, HIGH_ONE, WIDE, LARGE] {
        let snap = |of: &str, page: &mut Page| {
            let name = format!("{of}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, shown(page, size).join("\n"));
        };
        snap("not_read", &mut page(not_read()));
        snap("reading", &mut page(reading()));
        let mut hold = page(said(decisions()));
        snap("hold", &mut hold);
        hold.step(1);
        snap("proof", &mut hold);
        if hold.deeper() {
            snap("proof_over", &mut hold);
        }
        snap("none_left", &mut page(none_left()));
    }
}

/// The first columns of the rows the selection marks.
fn marked(page: &mut Page, size: (usize, usize)) -> Vec<String> {
    let rows = shown(page, size).into_iter();
    rows.filter(|row| row.starts_with('▸')).collect()
}

/// A page with no room for both has the proof over the list, with what's
/// decided over the proof, and goes back.
#[test]
fn a_small_page_has_the_proof_over_the_list() {
    let mut page = page(said(decisions()));
    page.step(1);
    assert!(has(&mut page, NARROW, "Existing users"));
    assert!(has(&mut page, NARROW, " l  its code"));
    assert!(!has(&mut page, NARROW, "DeleteAll"));
    assert!(page.deeper());
    // All that changes, under where it is.
    for text in ["orders/cancel.go:14", "▌    14 +│", "▌    16 +│"] {
        assert!(has(&mut page, NARROW, text), "{text}");
    }
    assert!(has(
        &mut page,
        NARROW,
        "Customer data: Cancelling one order"
    ));
    assert!(!has(&mut page, NARROW, "Existing users"));
    // On to the next one, as in the list.
    page.step(1);
    assert!(has(&mut page, NARROW, "checkout/address.ts:21"));
    assert!(page.shallower());
    assert!(marked(&mut page, NARROW)[0].contains("Existing users"));
    assert!(!page.shallower());
}

/// What's at stake is never cut, however long.
#[test]
fn what_is_at_stake_shows_whole() {
    let mut all = decisions();
    all[1].stake = "Everyone who ever ordered".to_owned();
    for made in [None, Some(("✓", Role::Ok, "accepted".to_owned()))] {
        all[1].made = made;
        let mut page = page(said(all.clone()));
        for size in [NARROW, HIGH_ONE, WIDE, LARGE] {
            assert!(
                has(&mut page, size, "Everyone who ever ordered"),
                "{size:?}"
            );
        }
    }
}

/// Only what changes of a decision's lines is marked.
#[test]
fn the_lines_that_change_are_marked() {
    let mut page = page(said(decisions()));
    page.step(1);
    let rows = shown(&mut page, LARGE);
    let marks: Vec<&String> = rows.iter().filter(|row| row.contains('▌')).collect();
    assert_eq!(marks.len(), 3, "{rows:#?}");
    assert!(marks[0].contains("DeleteAll"), "{rows:#?}");
}

/// The wheel scrolls the proof it's over, and goes down the list elsewhere.
#[test]
fn the_wheel_scrolls_the_proof() {
    for size in [HIGH_ONE, WIDE] {
        let mut page = page(said(decisions()));
        page.step(2);
        let (x, y) = find(&mut page, size, "line 21");
        page.wheel(3, (x, y));
        assert!(!has(&mut page, size, "line 21"), "{size:?}");
        let (x, y) = find(&mut page, size, "Nobody can order");
        page.wheel(3, (x, y));
        assert!(marked(&mut page, size)[0].contains("Database"), "{size:?}");
    }
}

/// A click selects: the change, a decision, a part of the map.
#[test]
fn a_click_selects() {
    for size in [HIGH_ONE, LARGE] {
        let mut page = page(said(decisions()));
        let click = |page: &mut Page, text: &str| {
            let (x, y) = find(page, size, text);
            page.click(x, y)
        };
        assert!(!click(&mut page, "Nobody can order"));
        assert!(click(&mut page, "Nobody can order"));
        assert!(!click(&mut page, "Sends the shop's"));
        assert!(click(&mut page, "Sends the shop's"));
        assert!(!click(&mut page, "core/outline"), "{size:?}");
        assert!(matches!(page.goes(), Some(Goes::Part { name, .. }) if name == "core/outline"));
    }
}

/// Deciding moves nothing under the list.
#[test]
fn deciding_moves_nothing_under_the_list() {
    let mut page = page(said(decisions()));
    let line = find(&mut page, HIGH_ONE, "────");
    let mut all = decisions();
    all.rotate_left(1);
    all[3].made = Some(("✓", Role::Ok, "accepted".to_owned()));
    page.say(said(all));
    assert_eq!(find(&mut page, HIGH_ONE, "────"), line);
}

/// What an agent's run says is as high as what's there without one.
#[test]
fn a_run_moves_nothing() {
    for size in [NARROW, HIGH_ONE, WIDE, LARGE] {
        let mut page = page(not_read());
        let before = find(&mut page, size, "Dependencies");
        page.say(reading());
        assert_eq!(find(&mut page, size, "Dependencies"), before);
    }
}

/// The places of a fact are gone through, each with its code.
#[test]
fn a_fact_has_its_places() {
    let mut page = page(not_read());
    page.step(1);
    assert!(has(&mut page, WIDE, "CREATE INDEX orders_parcel"));
    assert!(
        matches!(page.goes(), Some(Goes::Line { path, line: 1, .. }) if path == "migrations/0042_parcels.sql")
    );
    assert!(!page.deeper(), "it's one place, which shows");
    page.step(1);
    assert!(has(&mut page, WIDE, "▸ go.mod"));
    assert!(page.deeper());
    page.step(5);
    assert!(matches!(page.goes(), Some(Goes::File(path)) if path == "web/package.json"));
    assert!(page.shallower());
    page.step(-1);
    assert!(has(&mut page, WIDE, "CREATE INDEX orders_parcel"));
}

/// What's plain from the change is a line by what it's of. Once an agent
/// read it that's in the details, but what's bad news.
#[test]
fn bad_news_stays() {
    let plain = |kind, n| Plain {
        kind,
        places: (0..n)
            .map(|line| Seen {
                path: "tests/cancel.go".into(),
                side: Side::New,
                lines: line..line + 1,
                text: "".into(),
                about: None,
            })
            .collect(),
    };
    let mut model = model();
    model.told.as_mut().expect("told").sure.facts = vec![
        plain(Kind::TestRemoved, 2),
        plain(Kind::AnswerChanged, 1),
        plain(Kind::TestAdded, 90),
        plain(Kind::Silenced, 3),
    ];
    model.told.as_mut().expect("told").sure.look = vec![plain(Kind::TestReplaced, 4)];
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    let tests = "2 tests removed, 1 now expects another answer, 90 added";
    for text in [tests, "3 warnings silenced", "4 tests replaced"] {
        assert!(has(&mut page, LARGE, text), "{text}");
    }
    page.step(1);
    assert!(has(&mut page, LARGE, "▸ tests/cancel.go:1"));
    page.say(said(decisions()));
    page.step(-1);
    page.say(said(decisions()));
    assert!(has(&mut page, LARGE, "2 tests removed"));
    assert!(!has(&mut page, LARGE, "another answer"));
    page.turn(false);
    assert!(has(&mut page, LARGE, tests));
    assert!(has(&mut page, LARGE, "4 tests replaced"));
    // Until it isn't so any more, whatever else is still to be found.
    page.turn(true);
    let mut now = model_without_places();
    now.told.as_mut().expect("told").sure.facts = vec![plain(Kind::TestAdded, 1)];
    page.set_model(now, true);
    assert!(!has(&mut page, LARGE, "2 tests removed"));
}

/// What the code can do now is a list of its own, what nothing else in the
/// repository does first. Once an agent read the change it's in the details,
/// but for a key that's written out.
#[test]
fn new_powers_have_a_list_of_their_own() {
    let does = |kind, abouts: &[&str]| Plain {
        kind,
        places: (abouts.iter().enumerate())
            .map(|(line, about)| Seen {
                path: "src/send.rs".into(),
                side: Side::New,
                lines: line..line + 1,
                text: "let key = \"sk-l…\";".into(),
                about: (!about.is_empty()).then(|| (*about).into()),
            })
            .collect(),
    };
    let mut model = model();
    let sure = &mut model.told.as_mut().expect("told").sure;
    sure.facts = vec![
        does(Kind::TestAdded, &[""]),
        does(Kind::Secret, &[""]),
        does(Kind::HostFirst, &["api.example.com"]),
        does(Kind::Host, &["a.io", "b.io", "c.io", "d.io"]),
        does(Kind::SettingFirst, &["TOKEN", "REGION"]),
        does(Kind::FileWritten, &["", ""]),
        does(Kind::FileDeleted, &[""]),
        does(Kind::SafetyOffFirst, &["unsafe"]),
        does(Kind::SafetyOff, &["strictSSL", "unsafe.Pointer"]),
    ];
    sure.look = vec![does(Kind::ProgramFirst, &["ssh"])];
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    let in_order = [
        "SURE",
        "1 test added",
        "NEW POWERS",
        "talks to api.example.com, a first here",
        "reads the settings TOKEN, REGION, all firsts here",
        "has unsafe code, a first here",
        "a key or password is written out",
        "talks to a.io, b.io and 2 more",
        "writes files in 2 places, deletes files",
        "turns off a safety check: strictSSL",
        "WORTH A LOOK",
        "runs ssh, a first here",
        "NOT KNOWN",
    ];
    let rows = |page: &mut Page| in_order.map(|text| find(page, LARGE, text).1);
    assert!(
        rows(&mut page).is_sorted(),
        "{:#?}",
        shown(&mut page, LARGE)
    );
    let unsafes = shown(&mut page, LARGE);
    let unsafes = unsafes.iter().filter(|row| row.contains("unsafe"));
    assert_eq!(unsafes.count(), 2, "{:#?}", shown(&mut page, LARGE));
    page.say(said(decisions()));
    assert!(has(&mut page, LARGE, "a key or password is written out"));
    assert!(!has(&mut page, LARGE, "talks to"));
    page.turn(false);
    assert!(has(&mut page, LARGE, "NEW POWERS"));
    assert!(has(&mut page, LARGE, "talks to api.example.com, a first"));
}

/// What's known of the change before the code it leaves alone is read.
fn model_without_places() -> crate::tui::overview::Model {
    let mut model = model();
    model.told.as_mut().expect("told").places = None;
    model
}

/// Where the map would say nothing of the change, its pane says why in
/// place of standing empty.
#[test]
fn a_map_with_nothing_to_say_says_so() {
    let mut page = page(not_read());
    page.set_model(crate::tui::overview::page::tests::without_map(), true);
    page.say(not_read());
    let rows = shown(&mut page, LARGE).join("\n");
    assert!(
        rows.contains("No map: no part of the change is new or gone"),
        "{rows}"
    );
}

/// A change with no code dffy knows of isn't said to have none where some
/// of its files are in languages dffy doesn't read: the pane names them, at
/// most three, and so does `y`.
#[test]
fn a_map_of_files_dffy_doesnt_read_names_them() {
    let cases: [(&[&str], &str); 3] = [
        (&[], "the change has no code"),
        (
            &[".vue", ".svelte"],
            "dffy doesn't read .vue or .svelte yet",
        ),
        (
            &[".a", ".b", ".c", ".d", ".e"],
            "dffy doesn't read .a, .b, .c and 2 more yet",
        ),
    ];
    for (unknown, said) in cases {
        let mut model = model();
        model.parts.clear();
        model.unknown = unknown.iter().map(|of| (*of).to_owned()).collect();
        let mut page = page(not_read());
        page.set_model(model, true);
        page.say(not_read());
        let rows = shown(&mut page, LARGE).join("\n");
        assert!(rows.contains(&format!("No map: {said}.")), "{rows}");
        assert_eq!(
            page.map_markdown().err(),
            Some(format!("{said}, so no map"))
        );
    }
}

/// A file that couldn't be read is what isn't known.
#[test]
fn a_file_that_isnt_read_isnt_known() {
    for unread in [vec![], vec![0]] {
        let mut model = model();
        let sure = &mut model.told.as_mut().expect("told").sure;
        sure.unread = unread.clone();
        let mut page = page(not_read());
        page.set_model(model, true);
        page.say(not_read());
        let files = "what's in 1 file dffy couldn't read";
        assert_eq!(has(&mut page, LARGE, files), !unread.is_empty());
    }
}

/// The map says how far the agents that read the change are with each part,
/// and at the end which parts they didn't read all of.
#[test]
fn the_map_says_what_was_read() {
    let unread = Arc::new(["tui/tree/a.rs", "gone.rs"].map(str::to_owned).to_vec());
    let under = |page: &mut Page, text: &str| {
        let (_, y) = find(page, LARGE, text);
        let (_, part) = find(page, LARGE, "~ tui/tree");
        assert_eq!(y, part + 2, "{text}");
    };
    let mut page = page(Said {
        reading: true,
        ..reading()
    });
    under(&mut page, "1 file left");
    page.say(Said {
        reading: true,
        unread: Some(Arc::clone(&unread)),
        ..reading()
    });
    under(&mut page, "1 file left");
    assert!(has(&mut page, LARGE, "  done  "));
    page.say(Said {
        unread: Some(unread),
        ..said(decisions())
    });
    under(&mut page, "1 file not read");
    assert!(!has(&mut page, LARGE, "  done  "));
    page.say(Said {
        unread: Some(Arc::default()),
        ..said(decisions())
    });
    assert!(!has(&mut page, LARGE, "not read"));
}

/// What pins a contract is a row of its own, under what's proven or what's
/// worth a look. What no test names is worth a look.
#[test]
fn a_contract_has_a_row_of_its_own() {
    let at = |kind, paths: &[&str]| Plain {
        kind,
        places: (paths.iter())
            .map(|path| Seen {
                path: (*path).into(),
                side: Side::New,
                lines: 2..3,
                text: "".into(),
                about: None,
            })
            .collect(),
    };
    let mut model = model();
    let sure = &mut model.told.as_mut().expect("told").sure;
    sure.facts = vec![at(Kind::ContractDescribed, &["api/store.proto"])];
    sure.look = vec![
        at(
            Kind::ContractPinned,
            &["crates/dffy/tests/fixtures/agent-protocol/messages.json"],
        ),
        at(Kind::ContractExported, &["src/lib.rs"]),
        at(Kind::Untested, &["src/a.rs", "src/b.rs"]),
    ];
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    let in_order = [
        "SURE",
        "Contract  1 file  api/store.proto",
        "WORTH A LOOK",
        "2 new functions no test calls directly",
        "Contract  2 files  …/agent-protocol/messages.json, src/lib.rs",
        "NOT KNOWN",
    ];
    let rows = |page: &mut Page| in_order.map(|text| find(page, LARGE, text).1);
    assert!(
        rows(&mut page).is_sorted(),
        "{:#?}",
        shown(&mut page, LARGE)
    );
}
