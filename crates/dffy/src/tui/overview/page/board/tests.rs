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
/// A 120x24 terminal's, too short for the facts under four decisions.
const SHORT: (usize, usize) = (116, 22);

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
    let keys = [
        ("a", "accept", "accept"),
        ("f", "fix it", "fix"),
        ("c", "ask the author", "author"),
    ];
    let own = |(key, does, short): (&str, &str, &str)| Chip {
        key: key.to_owned(),
        does: does.to_owned(),
        short: short.to_owned(),
        works: true,
    };
    Decision {
        id: stake.to_lowercase(),
        stake: stake.to_owned(),
        says: says.to_owned(),
        yours: Vec::new(),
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
        merged: Vec::new(),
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
            says: format!("{} before this can go in", plural(left, "decision")),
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
            says: match left {
                1 => "the one thing to decide".to_owned(),
                left => format!("the {left} things to decide, one key on each"),
            },
        }],
        deeper: Some("l".to_owned()),
        whole: Some("m".to_owned()),
        moves: (Some("n".to_owned()), Some("N".to_owned())),
        scrolls: Some("J and K".to_owned()),
        back: Some("esc".to_owned()),
        ..Said::default()
    }
}

/// A decision's keys keep to one row: what each does in full where all
/// fit, else all of them in short, and on more rows only where even that
/// doesn't fit.
#[test]
fn a_decisions_keys_keep_to_one_row() {
    let chip = |key: &str, does: &str, short: &str| Chip {
        key: key.to_owned(),
        does: does.to_owned(),
        short: short.to_owned(),
        works: true,
    };
    let chips = [
        chip("a", "accept", "accept"),
        chip("f", "say what to change", "change"),
        chip("c", "comment", "comment"),
        chip("A", "ask your agent", "ask"),
    ];
    let of = &decisions()[0];
    let drawn = |width: usize| {
        let rows = keys(of, &chips, width);
        let mut grid = Grid::new(width, rows.len());
        for (y, row) in rows.iter().enumerate() {
            put(&mut grid, (0, y, width), row, &Theme::default_theme());
        }
        let rows = (0..rows.len()).map(|y| grid.row_text(y).trim_end().to_owned());
        rows.collect::<Vec<_>>()
    };
    assert_eq!(
        drawn(80),
        [" a  accept   f  say what to change   c  comment   A  ask your agent"]
    );
    let short = drawn(62);
    assert_eq!(
        short,
        [" a  accept   f  change   c  comment   A  ask"],
        "where the pane wrapped them"
    );
    insta::assert_snapshot!("keys_62", short.join("\n"));
    assert!(drawn(30).len() > 1, "{:?}", drawn(30));
}

/// The pane of a decision asked of its author says what you asked, in
/// full, under what it says, with what you asked your agent, and where it
/// stands in dimmed words on a row of its own, apart from its keys: nothing
/// that isn't a key is drawn as one, and a key that can't act there says
/// why in words. Where there's no room for all of what you wrote, it's cut
/// before the keys are.
#[test]
fn the_pane_shows_your_draft_and_where_it_stands() {
    let chip = |key: &str, does: &str, works: bool| Chip {
        key: key.to_owned(),
        does: does.to_owned(),
        short: does.to_owned(),
        works,
    };
    let mut all = decisions();
    let asked = "Can the saved addresses be moved over before this goes in, so that nobody who ordered before has to type theirs again at checkout?";
    all[1].made = Some(("●", Role::Hint, "asked the author".to_owned()));
    all[1].after = vec!["draft, not posted yet".to_owned()];
    all[1].yours = vec![
        ("your question to the author".to_owned(), asked.to_owned()),
        (
            "your question to claude".to_owned(),
            "Is there a migration?".to_owned(),
        ),
    ];
    all[1].keys = vec![
        chip("c", "edit your question", true),
        chip("u", "undo", true),
        chip("f", "needs PR #8's head checked out", false),
    ];
    let mut shows = page(said(all.clone()));
    shows.step(2);
    let rows = shown(&mut shows, WIDE);
    insta::assert_snapshot!("asked_116x48", rows.join("\n"));
    let pane = words(&all[1], &all[1].keys, (60, 40));
    let caps = |text: &str| {
        let row = (pane.iter()).find(|row| row.iter().any(|(_, piece)| piece.text.contains(text)));
        let row = row.unwrap_or_else(|| panic!("{text}: {pane:?}"));
        (row.iter().filter(|(_, piece)| piece.role == CAP))
            .map(|(_, piece)| piece.text.trim().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(caps("asked the author"), [""; 0], "the state isn't a key");
    assert_eq!(caps("edit your question"), ["c", "u"]);
    assert!(
        rows.iter()
            .any(|row| row.contains("f needs PR #8's head checked out"))
    );
    let last = |row: &Row| {
        row.iter()
            .any(|(_, piece)| piece.text.contains("at checkout?"))
    };
    assert!(pane.iter().any(last), "in full: {pane:#?}");
    let text = |rows: &[Row]| -> Vec<String> {
        let row = |row: &Row| row.iter().map(|(_, piece)| piece.text.as_str()).collect();
        rows.iter().map(row).collect()
    };
    let short = text(&words(&all[1], &all[1].keys, (60, 6)));
    assert!(short.iter().any(|row| row.contains(" c ")), "{short:#?}");
    assert!(short.iter().any(|row| row.ends_with('…')), "{short:#?}");
    assert!(
        !short.iter().any(|row| row.contains("at checkout?")),
        "{short:#?}"
    );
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

/// Read, and nothing raised.
fn nothing_raised() -> Said {
    Said {
        headline: Headline {
            word: "YOUR CALL".to_owned(),
            loud: Some(Role::Hint),
            says: "Nothing left to decide: approve the review".to_owned(),
            ..Headline::default()
        },
        raised_none: vec![
            (
                "claude read it twice · nothing raised".to_owned(),
                Role::Plain,
            ),
            (
                "146 files in the prompt · 31 more opened".to_owned(),
                Role::Dim,
            ),
        ],
        checks: not_read().checks,
        works: None,
        why: Some("dffy can't say that it's ready: nothing was checked.".to_owned()),
        next: vec![Step {
            key: "enter".to_owned(),
            says: "approve the review".to_owned(),
        }],
        done: true,
        ..said(Vec::new())
    }
}

/// Of code the review has newer commits than.
fn out_of_date() -> Said {
    Said {
        headline: Headline {
            word: "OUT OF DATE".to_owned(),
            loud: Some(Role::Warn),
            says: "PR #7 has 3 new commits · p updates".to_owned(),
            notes: vec![note("CI ✓ passed", Role::Ok)],
            key: None,
        },
        ..none_left()
    }
}

/// Before an agent read it.
fn not_read() -> Said {
    let ran = |what, says: &str, role| Ran {
        what,
        says: says.to_owned(),
        role,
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
        checks: vec![ran("CI", "✓ passed", Role::Ok)],
        deeper: Some("l".to_owned()),
        whole: Some("m".to_owned()),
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
                note("x stops it", Role::Hint),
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
        snap("nothing_raised", &mut page(nothing_raised()));
        snap("out_of_date", &mut page(out_of_date()));
    }
}

/// Under the decisions is what dffy is sure of, as before an agent read the
/// change, which the keys go into from the last decision. Where the list has
/// no room for all of it, it's a line that opens and closes.
#[test]
fn what_dffy_is_sure_of_is_under_the_decisions() {
    let mut large = page(said(decisions()));
    large.step(5);
    insta::assert_snapshot!("sure_fact_196x58", shown(&mut large, LARGE).join("\n"));
    // The first of them, under the last decision.
    assert!(
        matches!(large.goes(), Some(Goes::Line { path, .. }) if path == "migrations/0042_parcels.sql")
    );
    let mut short = page(said(decisions()));
    insta::assert_snapshot!("sure_folded_116x22", shown(&mut short, SHORT).join("\n"));
    short.step(5);
    assert!(!has(&mut short, SHORT, "Size"));
    assert!(short.deeper(), "it opens");
    assert!(has(&mut short, SHORT, "▾ what dffy is sure of"));
    short.step(1);
    assert!(has(&mut short, SHORT, "CREATE INDEX orders_parcel"));
    assert!(short.close_fold());
    assert!(has(&mut short, SHORT, "▸ what dffy is sure of"));
}

/// A frame like the last makes none of the facts' rows again, whatever is
/// selected; what's said that's other does.
#[test]
fn the_facts_rows_are_made_once() {
    let mut page = page(said(decisions()));
    shown(&mut page, LARGE);
    let made = page.board.made_facts;
    for step in [0, 1, 4] {
        page.step(step);
        shown(&mut page, LARGE);
        assert_eq!(page.board.made_facts, made, "after {step}");
    }
    page.say(none_left());
    shown(&mut page, LARGE);
    assert!(page.board.made_facts > made);
}

/// What the review's CI says is in the headline where that has room for
/// it, and else among the facts.
#[test]
fn the_ci_is_said_once() {
    let mut page = page(Said {
        headline: out_of_date().headline,
        ..not_read()
    });
    let ci = |page: &mut Page, size| {
        let rows = shown(page, size);
        let rows = rows.iter().filter(|row| row.contains("✓ passed"));
        rows.map(|row| row.contains("  CI  ")).collect::<Vec<_>>()
    };
    assert_eq!(ci(&mut page, WIDE), [false], "in the headline");
    assert_eq!(ci(&mut page, (60, 40)), [true], "among the facts");
}

/// A read that raised nothing says so where the decisions would be, with
/// what dffy is sure of under it, as before any agent read the change.
#[test]
fn a_read_that_raised_nothing_says_so() {
    for size in [NARROW, WIDE] {
        let mut page = page(nothing_raised());
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        let read = at("claude read it twice · nothing raised");
        assert!(read.is_some(), "{rows:#?}");
        for text in [
            "146 files in the prompt · 31 more opened",
            "SURE",
            "1 table changed",
            "NOT KNOWN",
        ] {
            assert!(read < at(text), "{text} after the read: {rows:#?}");
        }
        page.step(1);
        assert!(
            matches!(page.goes(), Some(Goes::Line { path, .. }) if path == "migrations/0042_parcels.sql")
        );
    }
}

/// A decision's pane opens with all it says, whatever the page's height,
/// its keys after that, and its code in the rest: the first place open and
/// the others a line each, which `n` opens one after the other.
#[test]
fn a_decision_says_all_of_itself_before_its_code() {
    let mut many = decision(
        "Security",
        "A file with a password written in its code is left out of the message, then the agent is told to open it",
        "the key goes to the model provider.",
        ("checkout/address.ts", 20..22),
    );
    many.places.extend([60..62, 100..102].map(|lines| Place {
        lines: Some(lines),
        ..many.places[0].clone()
    }));
    many.note = Some("Key file listed to open; only the prompt is checked".to_owned());
    many.reads = vec![note("raised by one read · can't be undone", Role::Warn)];
    many.asks = Some("c asks: Is the key file meant to be opened?".to_owned());
    for size in [NARROW, WIDE] {
        let mut page = page(said(vec![many.clone()]));
        page.step(1);
        if size == NARROW {
            assert!(page.deeper(), "the pane over the list");
        }
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        let keys = at(" a  accept").unwrap_or_else(|| panic!("the keys: {rows:#?}"));
        for (text, after) in [
            ("Security: A file with a password", None),
            ("raised by one read · can't be undone", Some("Security")),
            ("Key file listed to open", Some("raised by one read")),
            ("If it goes in as is: the key goes", Some("Key file listed")),
            ("c asks: Is the key file", Some("If it goes in as is")),
            ("▾ checkout/address.ts:21", Some(" a  accept")),
            ("▸ checkout/address.ts:61", Some("▾ checkout")),
            (
                "▸ checkout/address.ts:101",
                Some("▸ checkout/address.ts:61"),
            ),
        ] {
            let here = at(text).unwrap_or_else(|| panic!("{text}: {rows:#?}"));
            if let Some(after) = after {
                assert!(at(after) < Some(here), "{text} after {after}: {rows:#?}");
            }
        }
        // Whole, however long.
        assert!(
            at("then the agent is told to open it").is_some(),
            "{rows:#?}"
        );
        assert!(keys < at("▾ checkout").unwrap_or(0));
        insta::assert_snapshot!(format!("places_{}x{}", size.0, size.1), rows.join("\n"));
        assert_eq!(page.step_proof(1), Some(false));
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        // Where there's room for it with the code.
        assert_eq!(
            at("place 2 of 3 · n next · N previous").is_some(),
            size == WIDE
        );
        for text in [
            "▸ checkout/address.ts:21",
            "▾ checkout/address.ts:61",
            "line 61",
            "▸ checkout/address.ts:101",
        ] {
            assert!(at(text).is_some(), "{text}: {rows:#?}");
        }
        assert!(at("line 21").is_none(), "{rows:#?}");
        // Where they're listed, whichever is open.
        let order = [":21", ":61", ":101"].map(|place| at(&format!("checkout/address.ts{place}")));
        assert!(order[0] < order[1] && order[1] < order[2], "{rows:#?}");
        assert_eq!(page.step_proof(-1), Some(false));
        assert_eq!(page.step_proof(-1), Some(true), "round to the last");
        assert!(has(&mut page, size, "▾ checkout/address.ts:101"));
        assert_eq!(page.step_proof(1), Some(true), "round to the first");
    }
    let mut one = page(said(decisions()));
    one.step(1);
    assert_eq!(one.step_proof(1), None, "one place");

    // What it means and what's asked, long, give way to the keys, and to
    // the box under them.
    let mut long = many;
    long.note = Some("It opens what it was told to leave out. ".repeat(12));
    long.asks = Some(format!(
        "c asks: {}",
        "Is that meant to be opened? ".repeat(20)
    ));
    let mut page = page(said(vec![long]));
    page.step(1);
    page.deeper();
    let rows = shown(&mut page, NARROW);
    let at = |rows: &[String], text: &str| rows.iter().position(|row| row.contains(text));
    for text in [" a  accept", "If it goes in as is", "c asks:"] {
        assert!(at(&rows, text).is_some(), "{text}: {rows:#?}");
    }
    insta::assert_snapshot!("long_78x22", rows.join("\n"));
    let does = "enter makes it a fix for your agent · S sends it · esc cancels";
    page.write(Made::Fix, ("", None), does.to_owned());
    let rows = shown(&mut page, NARROW);
    for text in [
        " a  accept",
        "what should change?",
        "enter makes it a fix for your agent",
    ] {
        assert!(at(&rows, text).is_some(), "{text}: {rows:#?}");
    }
    assert!(at(&rows, " a  accept") < at(&rows, "what should change?"));
    insta::assert_snapshot!("long_writing_78x22", rows.join("\n"));
}

/// What a decision says has a blank row between each two of its parts,
/// which go before any words do where there's no room: the one before the
/// question first, then the one before what goes wrong, the one under what
/// it says, and the one before the keys last.
#[test]
fn blank_rows_go_before_words() {
    let mut of = decision(
        "Security",
        "A file with a password written in its code is left out",
        "the key goes to the model provider.",
        ("checkout/address.ts", 20..22),
    );
    of.note = Some("Key file listed to open; only the prompt is checked".to_owned());
    of.reads = vec![note("raised by one read", Role::Warn)];
    of.asks = Some("c asks: Is the key file meant to be opened?".to_owned());
    let text = |fits| -> Vec<String> {
        let rows = words(&of, &of.keys, (60, fits)).into_iter();
        rows.map(|row| row.iter().map(|(_, piece)| piece.text.as_str()).collect())
            .collect()
    };
    let parts = ["raised by", "If it goes in", "c asks", " a  accept"];
    let blank_before = |rows: &[String]| {
        parts.map(|part| {
            let at = rows.iter().position(|row| row.starts_with(part));
            let at = at.unwrap_or_else(|| panic!("{part}: {rows:#?}"));
            rows[at - 1].is_empty()
        })
    };
    let all = text(100);
    let said = all.iter().filter(|row| !row.is_empty()).count();
    assert_eq!(blank_before(&all), [true; 4], "{all:#?}");
    for (fits, kept) in [
        (said + 3, [true, true, false, true]),
        (said + 2, [true, false, false, true]),
        (said + 1, [false, false, false, true]),
        (said, [false; 4]),
    ] {
        let rows = text(fits);
        assert_eq!(rows.len(), fits, "{rows:#?}");
        assert_eq!(blank_before(&rows), kept, "{rows:#?}");
    }
    let rows = text(said - 2);
    assert!(rows.iter().all(|row| !row.is_empty()), "{rows:#?}");
    assert!(rows[rows.len() - 1].starts_with(" a  accept"), "{rows:#?}");
}

/// What no longer applies is a fold at the foot of the list, closed, that
/// says how many there are; `l` opens it to rows like the decisions', and
/// `h` closes it again from any of them. One selected shows all it said and
/// its places, with no keys and no code, and `enter` opens its first place.
#[test]
fn what_no_longer_applies_is_a_fold_at_the_foot() {
    let mut all = decisions();
    let cost = all.pop().expect("four");
    let mut key = decision(
        "Security",
        "A file with a password written in its code is left out of the message, then the agent is told to open it",
        "the key goes to the model provider.",
        ("checkout/address.ts", 20..22),
    );
    key.note = Some("Key file listed to open; only the prompt is checked".to_owned());
    key.places.push(Place {
        lines: Some(60..62),
        ..key.places[0].clone()
    });
    let gone = [key, cost].map(|of| Decision {
        keys: Vec::new(),
        ..of
    });
    let said = Said {
        gone: gone.to_vec(),
        ..said(all)
    };
    for size in [NARROW, WIDE] {
        let snap = |of: &str, rows: &[String]| {
            let name = format!("gone_{of}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, rows.join("\n"));
        };
        let mut page = page(said.clone());
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        let heading = at("▸ 2 no longer apply: their code changed");
        assert!(heading.is_some() && at("Database") < heading, "{rows:#?}");
        assert!(at("Cost").is_none(), "closed: {rows:#?}");
        snap("closed", &rows);
        page.step(4);
        // Selected, its sign shows alone, with no mark of the selection.
        assert!(page.on_gone() && marked(&mut page, size).is_empty());
        assert!(has(&mut page, size, "  ▸ 2 no longer apply"));
        assert!(page.goes().is_none());
        assert!(page.deeper(), "opens it");
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        let heading = at("▾ 2 no longer apply: their code changed");
        assert!(heading.is_some() && heading < at("Cost"), "{rows:#?}");
        snap("open", &rows);
        page.step(1);
        assert!(page.decision().is_none());
        if size == NARROW {
            assert!(page.deeper(), "over the list");
        }
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        for text in [
            "Security: A file with a password",
            "then the agent is told to open it",
            "Key file listed to open; only the prompt is checked",
            "It no longer applies: its code changed since it was raised.",
            "▸ checkout/address.ts:21",
            "▸ checkout/address.ts:61",
        ] {
            assert!(at(text).is_some(), "{text}: {rows:#?}");
        }
        for text in [" a  accept", "reading its code", "▾ checkout"] {
            assert!(at(text).is_none(), "{text}: {rows:#?}");
        }
        snap("pane", &rows);
        assert!(
            matches!(page.goes(), Some(Goes::Line { path, line: 21, .. }) if path == "checkout/address.ts")
        );
        if size == NARROW {
            page.go(Way::Left);
        }
        page.go(Way::Left);
        assert!(has(&mut page, size, "▸ 2 no longer apply"));
        assert!(!has(&mut page, size, "Cost"));
        assert!(page.on_gone() && marked(&mut page, size).is_empty());
        assert!(page.deeper(), "opens it");
        assert!(has(&mut page, size, "  ▾ 2 no longer apply"));
        assert_eq!(marked(&mut page, size), Vec::<String>::new());
        assert!(page.deeper(), "and closes it");
        assert!(!has(&mut page, size, "Cost"));
    }
}

/// One that shows what was raised again in other words says so after its
/// reads; the line under what the change is that says how many were is
/// selected first, and lists each with the one it shows as, which `enter`
/// or a click selects.
#[test]
fn what_was_merged_is_listed_with_what_it_went_into() {
    let mut all = decisions();
    all[0].reads = vec![note("raised by both reads", Role::Dim)];
    all[0].merged =
        vec!["Privacy: Prompts you give your coding agent are saved on disk".to_owned()];
    all[3].merged = vec!["Performance gate: The speed check passes a higher count".to_owned()];
    let said = Said {
        failed: vec![note("2 decisions merged into others", Role::Warn)],
        ..said(all)
    };
    let mut page = page(said);
    page.step(1);
    let rows = shown(&mut page, WIDE);
    assert!(marked(&mut page, WIDE)[0].contains("2 decisions merged into others"));
    insta::assert_snapshot!("merged_116x48", rows.join("\n"));
    assert!(page.deeper(), "into the list");
    page.step(1);
    assert!(page.deeper(), "selects the one it went into");
    assert_eq!(page.decision().map(|of| of.stake.as_str()), Some("Cost"));
    page.step(isize::MIN);
    page.step(2);
    let rows = shown(&mut page, WIDE);
    let at = |text: &str| rows.iter().position(|row| row.contains(text));
    let raised = at("also raised as:");
    assert!(
        raised.is_some() && at("raised by both reads") < raised,
        "{rows:#?}"
    );
    assert!(raised < at("Privacy: Prompts you give"), "{rows:#?}");
    insta::assert_snapshot!("also_raised_116x48", rows.join("\n"));
    page.step(-1);
    let (x, y) = find(&mut page, WIDE, "→ Cost: Every look");
    assert!(!page.click(x, y));
    assert_eq!(page.decision().map(|of| of.stake.as_str()), Some("Cost"));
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
        // Again where it was, as the pane now says it too.
        let (x, y) = find(&mut page, size, "Nobody can order");
        assert!(!page.click(x, y));
        assert!(page.click(x, y), "{size:?}");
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
/// read it that's under the decisions, said once, and what's bad news of it
/// is said by the line it's folded into where there's no room.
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
    let rows = shown(&mut page, LARGE);
    let removed = rows.iter().filter(|row| row.contains("2 tests removed"));
    assert_eq!(removed.count(), 1, "{rows:#?}");
    assert!(has(&mut page, LARGE, tests));
    // The fact selected stays so, in the fold opened.
    assert!(has(&mut page, SHORT, "▾ what dffy is sure of"));
    assert!(page.close_fold());
    let rows = shown(&mut page, SHORT);
    let folded = rows
        .iter()
        .position(|row| row.contains("▸ what dffy is sure of: 4 facts"));
    let under = folded.and_then(|at| rows.get(at + 1));
    assert!(
        under.is_some_and(|row| row.starts_with("    2 tests removed  ")),
        "{rows:#?}"
    );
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
/// repository does first, under the decisions too, and in the details.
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
    assert!(has(&mut page, LARGE, "talks to api.example.com, a first"));
    page.turn(false);
    assert!(has(&mut page, LARGE, "NEW POWERS"));
    assert!(has(&mut page, LARGE, "talks to api.example.com, a first"));
}

/// Beside the list, where the legend has no room for all of it, what a
/// dotted arrow is goes first, and what an arrow is stays.
#[test]
fn a_narrow_legend_keeps_what_an_arrow_is() {
    let mut removed = model();
    let told = removed.told.as_mut().expect("told");
    told.arrows.push(dffy_core::overview::Arrow {
        from: 3,
        to: 0,
        link: dffy_core::overview::Link::Removed,
        files: 1,
    });
    let mut page = page(said(decisions()));
    page.set_model(removed, true);
    page.say(said(decisions()));
    let rows = shown(&mut page, WIDE).join("\n");
    assert!(rows.contains("A ──▶ B: A imports B    + new"), "{rows}");
    assert!(!rows.contains("import removed"), "{rows}");
}

/// What could break is listed once in the details, apart from what's worth
/// a look, which keeps the rest. The list of the decisions has it all.
#[test]
fn what_could_break_is_not_worth_a_look_twice() {
    let at = |kind| Plain {
        kind,
        places: vec![Seen {
            path: "src/a.rs".into(),
            side: Side::New,
            lines: 2..3,
            text: "".into(),
            about: None,
        }],
    };
    let mut model = model();
    let sure = &mut model.told.as_mut().expect("told").sure;
    sure.look = vec![
        at(Kind::ErrorDropped),
        at(Kind::ChangedSilently),
        at(Kind::DeclarationChanged),
    ];
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    let rows = [
        "1 error thrown away",
        "1 function others use now differs",
        "1 declaration changed",
    ];
    for text in rows {
        assert!(has(&mut page, LARGE, text), "{text}");
    }
    page.turn(false);
    assert!(has(&mut page, LARGE, rows[0]));
    for text in &rows[1..] {
        assert!(!has(&mut page, LARGE, text), "{text}");
    }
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

/// Under the map, for the part selected, is how far the agents that read
/// the change are with it, and at the end whether they didn't read all of
/// it.
#[test]
fn the_map_says_what_was_read() {
    let unread = Arc::new(["tui/tree/a.rs", "gone.rs"].map(str::to_owned).to_vec());
    let mut page = page(Said {
        reading: true,
        ..reading()
    });
    assert!(
        !has(&mut page, LARGE, "1 file left"),
        "only of a part selected"
    );
    assert!(page.deeper(), "into the map");
    let tree = "27 edits · 1 file left";
    assert!(has(&mut page, LARGE, tree));
    page.say(Said {
        reading: true,
        unread: Some(Arc::clone(&unread)),
        ..reading()
    });
    assert!(has(&mut page, LARGE, tree));
    page.go(Way::Right);
    assert!(has(&mut page, LARGE, "117 edits · done"));
    page.go(Way::Left);
    page.say(Said {
        unread: Some(unread),
        ..said(decisions())
    });
    assert!(has(&mut page, LARGE, "27 edits · 1 file not read"));
    page.go(Way::Right);
    assert!(!has(&mut page, LARGE, "done"));
    page.go(Way::Left);
    page.say(Said {
        unread: Some(Arc::default()),
        ..said(decisions())
    });
    assert!(!has(&mut page, LARGE, "not read"));
}

/// A change in `n` parts that an agent named, each importing the next two,
/// and whose first `n` imports `n - 1` imports more: parts of a change an
/// agent read.
fn named_parts(n: usize, more: usize) -> crate::tui::overview::Model {
    use crate::review::groups::summary::Words;
    use crate::tui::overview::Part;
    use dffy_core::overview::{Arrow, Link, State};
    const NAMES: [(&str, &str); 8] = [
        ("Secrets and frontends", "crates/dffy/src/secrets"),
        ("Agent plugin", "plugins/agent"),
        ("Review layer", "crates/dffy/src/review"),
        ("Overview page", "crates/dffy/src/tui/overview"),
        ("Change copy", "crates/dffy/src/copy"),
        ("Core model", "crates/dffy-core"),
        ("Graph drawing", "crates/dffy-graph"),
        ("Viewer keys", "crates/dffy/src/keys"),
    ];
    let mut model = model();
    model.parts = (0..n)
        .map(|i| {
            let (name, folder) = NAMES[i % NAMES.len()];
            let (name, folder) = match i / NAMES.len() {
                0 => (name.to_owned(), folder.to_owned()),
                round => (format!("{name} {round}"), format!("{folder}{round}")),
            };
            Part {
                path: folder.clone().into(),
                name: folder.clone(),
                words: Some(Words {
                    name,
                    does: format!("Does what its folder, {folder}, is for."),
                }),
                state: if i == 4 { State::New } else { State::Changed },
                added: 630 - 37 * (i % NAMES.len()),
                removed: if i == 4 {
                    0
                } else {
                    398 - 41 * (i % NAMES.len())
                },
                paths: Arc::new([format!("{folder}/a.rs").into()].into()),
                elsewhere: false,
            }
        })
        .collect();
    let arrow = |from, to, link| Arrow {
        from,
        to,
        link,
        files: 1,
    };
    let told = model.told.as_mut().expect("told");
    told.edits = (0..n).map(|i| i % 5 + 1).collect();
    told.arrows = (0..n.saturating_sub(1))
        .flat_map(|i| [(i, i + 1), (i, i + 2)])
        .filter(|&(_, to)| to < n)
        .take(n.saturating_sub(1) + more)
        .map(|(from, to)| {
            let link = if to == 4 { Link::New } else { Link::Kept };
            arrow(from, to, link)
        })
        .collect();
    model
}

/// The map of eight parts an agent named, with nine arrows, is drawn beside
/// the list: each box is a line, its part's name and lines, and what else
/// there is of the part is under the map once it's selected.
#[test]
fn a_map_of_named_parts_is_drawn_beside_the_list() {
    let model = named_parts(8, 2);
    let paths = model.parts.iter().map(|part| format!("{}/a.rs", part.name));
    let said = Said {
        unread: Some(Arc::new(paths.collect())),
        ..said(decisions())
    };
    let mut page = page(said.clone());
    page.set_model(model, true);
    page.say(said);
    let arrows = page.model.told.as_ref().map_or(0, |told| told.arrows.len());
    assert_eq!((page.model.parts.len(), arrows), (8, 9));
    let rows = shown(&mut page, LARGE);
    let text = rows.join("\n");
    assert!(text.contains("~ Secrets and frontends +630 -398"), "{text}");
    assert!(!text.contains("crates/dffy/src/secrets"), "{text}");
    assert!(!text.contains("not read"), "{text}");
    insta::assert_snapshot!("named_map_196x58", text);
    assert!(has(&mut page, WIDE, "~ Secrets and frontends +630 -398"));
    assert!(page.deeper(), "into the map");
    let rows = shown(&mut page, LARGE).join("\n");
    for under in [
        "crates/dffy/src/secrets · 1 edit · 1 file not read",
        "Does what its folder",
    ] {
        assert!(rows.contains(under), "{under}: {rows}");
    }
}

/// A map with no room to be drawn beside the list lists its parts there and
/// says so, with the key that draws it across the page: there its boxes are
/// selected as in the pane, until `esc`. Where even that has no room, it
/// lists them, and says that too.
#[test]
fn a_crowded_map_is_drawn_across_the_page() {
    let mut page = page(said(decisions()));
    page.set_model(named_parts(11, 4), true);
    page.say(said(decisions()));
    let text = shown(&mut page, LARGE).join("\n");
    let hint = "too many parts to draw here · m opens the map";
    assert!(text.contains(hint), "{text}");
    insta::assert_snapshot!("crowded_map_196x58", text);
    assert!(page.show_map());
    let text = shown(&mut page, LARGE).join("\n");
    assert!(!text.contains("HOLD"), "over the page: {text}");
    assert!(text.contains('┏'), "a box is selected: {text}");
    insta::assert_snapshot!("whole_map_196x58", text);
    let first = page.goes();
    page.go(Way::Down);
    let next = page.goes();
    assert!(matches!(&next, Some(Goes::Part { .. })), "{next:?}");
    assert_ne!(format!("{first:?}"), format!("{next:?}"));
    // A click selects a box, as in the pane.
    let (x, y) = find(&mut page, LARGE, "~ Agent plugin +");
    page.click(x, y);
    assert!(matches!(page.goes(), Some(Goes::Part { name, .. }) if name == "plugins/agent"));
    assert!(page.shallower());
    assert!(!page.shows_map());
    assert!(has(&mut page, LARGE, "HOLD"));
    assert!(page.show_map());
    let text = shown(&mut page, NARROW).join("\n");
    let crowded = "too many parts to draw, even across the page";
    assert!(text.contains(crowded), "{text}");
    assert!(!text.contains(hint), "{text}");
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
