use std::ops::Range;

use super::*;
use crate::config::Indicators;
use crate::tui::overview::page::tests::model;
use crate::tui::overview::proof::Excerpt;
use crate::tui::overview::{Paragraph, Purpose};
use crate::tui::tree::Progress;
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

const TWO: &str = "fn one() {
    0;
}

fn two() {
    2;
}

const THREE: u8 = 2;
";

/// What changes of the file at `path`, all of its lines in one hunk.
fn diff(path: &BString) -> FileDiff {
    let (old, new) = match path.to_string().as_str() {
        "orders/cancel.go" => (CANCEL.to_owned(), CANCELS.to_owned()),
        "migrations/0042_parcels.sql" => (String::new(), MIGRATION.to_owned()),
        "two.rs" => (TWO.replace('2', "1"), TWO.to_owned()),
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
        others: false,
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
        group: Group::Decides,
        folded: false,
        leads: "If it goes in as is: ",
        id: stake.to_lowercase(),
        stake: stake.to_owned(),
        says: says.to_owned(),
        yours: Vec::new(),
        lasts: false,
        wrong: Some(wrong.to_owned()),
        asks: None,
        made: None,
        unsettled: false,
        short: String::new(),
        after: Vec::new(),
        doubt: None,
        reads: Vec::new(),
        keys: keys.map(own).to_vec(),
        places: vec![Place {
            path: path.into(),
            side: Side::New,
            lines: Some(lines),
            note: None,
            was: None,
            gone: None,
        }],
        merged: Vec::new(),
        parts: Vec::new(),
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
    out[0].lasts = true;
    out[0].places[0].note =
        Some("Every parcel of the customer is deleted, not only this order's.".to_owned());
    out
}

fn note(words: &str, role: Role) -> (String, Role) {
    (words.to_owned(), role)
}

/// What a key does to the change itself.
fn step(key: &str, says: &str) -> Step {
    Step {
        key: key.to_owned(),
        says: says.to_owned(),
        down: false,
    }
}

fn said(decisions: Vec<Decision>) -> Said {
    let left = decisions.iter().filter(|of| of.made.is_none()).count();
    Said {
        headline: Headline {
            word: "HOLD".to_owned(),
            loud: Some(Role::Warn),
            key: None,
            says: format!("{} before this can go in", plural(left, "decision")),
            all: Some(Chip {
                key: "f".to_owned(),
                does: "has claude fix them all".to_owned(),
                short: "fixes all".to_owned(),
                works: true,
            }),
            notes: vec![
                note("CI ✓ passed", Role::Ok),
                note("claude read all of it", Role::Dim),
            ],
        },
        sentence: Some("Sends the shop's parcels with another company: customers pick a delivery day, and get a message when the parcel is near.".to_owned()),
        read: true,
        decisions,
        next: vec![
            Step {
                key: "j".to_owned(),
                says: match left {
                    1 => "the one thing to decide".to_owned(),
                    left => format!("the {left} things to decide, one key on each"),
                },
                down: true,
            },
            step("f", "have claude fix them all"),
        ],
        deeper: Some("l".to_owned()),
        into_part: Some("l".to_owned()),
        marks: Some("v".to_owned()),
        whole: Some("m".to_owned()),
        moves: (Some("n".to_owned()), Some("N".to_owned())),
        scrolls: Some("J and K".to_owned()),
        back: Some("esc".to_owned()),
        ..Said::default()
    }
}

/// A walkthrough of that change, every file read.
fn walk() -> Walk {
    let part = |title: &str, line: &str, text: &str, changes: &str| walk::Part {
        named: title.to_owned(),
        title: title.to_owned(),
        line: line.to_owned(),
        text: Paragraph::markdown(text),
        notes: vec![changes.to_owned()],
        ..walk::Part::default()
    };
    let mut pages = vec![
        part(
            "Picking a delivery day",
            "customers choose when it comes",
            "At checkout there's now a list of days the parcel company can come. The cheapest one is picked until the customer picks another.",
            "8 changes in 3 files",
        ),
        part(
            "Handing a parcel over",
            "each order is sent to the new company",
            "Once an order is packed, the shop tells the new company to fetch it. If they can't be reached it's tried again every five minutes for a day, and after that someone in the shop is told.",
            "14 changes in 6 files",
        ),
        part(
            "Cancelling an order",
            "takes its parcel back",
            "Cancelling an order tells the company not to fetch it. It isn't finished: every parcel of the customer goes, not only that order's.",
            "2 changes in 1 file",
        ),
        part(
            "Orders made before",
            "moved over when it starts",
            "Orders that are already packed get a parcel of the new company, in one go as the shop starts.",
            "1 change in 1 file",
        ),
        part(
            "Everything else it touches",
            "renames and moved files",
            "Nothing here changes what the shop does.",
            "41 changes in 41 files",
        ),
    ];
    pages[1]
        .notes
        .push("3 changed since claude wrote this".to_owned());
    pages[1].boxes = vec![
        ("Packed".to_owned(), 0),
        ("New company".to_owned(), 3),
        ("Told again".to_owned(), 5),
    ];
    pages[1].arrows = vec![(0, 1), (1, 2), (2, 1)];
    Walk {
        what: "The shop sends its parcels with another company. Customers pick the day theirs comes, and get a message when it's near.".to_owned(),
        by: "by claude".to_owned(),
        agent: "by claude".to_owned(),
        progress: None,
        older: Some(
            ["some changed since claude wrote this", "some changed since"].map(str::to_owned),
        ),
        pages,
        left: Some(walk::Left {
            files: [("checkout/price.ts", 312), ("orders/store.go", 40), ("orders/cancel_test.go", 260)]
                .map(|(path, lines)| (path.to_owned(), lines))
                .into(),
            kinds: "2 code files · 1 of tests".to_owned(),
            ..walk::Left::default()
        }),
    }
}

/// The page opens on what the change is and its parts, the first in full
/// beside them or behind a key, its diagram drawn. What none covers opens
/// too, and is counted once every file is read. The decisions are after.
#[test]
fn the_page_opens_on_the_parts() {
    let with = |walk: Walk, said: Said| Said {
        walk: Some(Arc::new(walk)),
        sentence: None,
        ..said
    };
    for size in [NARROW, WIDE] {
        let snap = |of: &str, page: &mut Page| {
            let name = format!("{of}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, shown(page, size).join("\n"));
        };
        let mut parts = page(with(walk(), not_read()));
        snap("parts", &mut parts);
        assert!(matches!(parts.goes(), Some(Goes::Page(Some(0), None))));
        parts.step(1);
        if size == NARROW {
            assert!(parts.deeper(), "what it says");
        }
        snap("part", &mut parts);
        assert!(parts.deeper(), "its diagram");
        parts.go(Way::Right);
        assert!(matches!(parts.goes(), Some(Goes::Page(Some(1), Some(_)))));
        assert!(parts.shallower(), "out of it");
        assert_eq!(parts.part_named(1), Some("Handing a parcel over"));
        parts.shallower();
        parts.step(4);
        if size == NARROW {
            assert!(parts.deeper(), "what it's of");
        }
        snap("not_covered", &mut parts);
        assert!(matches!(parts.goes(), Some(Goes::Page(None, None))));
        let mut hold = page(with(walk(), said(decisions())));
        snap("parts_hold", &mut hold);
        // The key down the list is said to go to the decisions only from
        // what's right above them.
        let down = "the 4 things to decide";
        assert!(!has(&mut hold, size, down));
        hold.step(5);
        assert_eq!(has(&mut hold, size, down), size == WIDE);
    }
    let reading = Said {
        reading_files: "still reading 212 of 388 files".to_owned(),
        ..with(
            Walk {
                left: None,
                ..walk()
            },
            not_read(),
        )
    };
    assert!(has(
        &mut page(reading),
        WIDE,
        "NOT COVERED  still reading 212 of 388 files"
    ));
}

/// Where the review stands is listed under the decisions, before the facts,
/// each row leading to what it counts, and stays there as the facts fold.
#[test]
fn where_a_review_stands_is_under_the_decisions() {
    let place = |lines: Range<usize>| Place {
        path: "orders/cancel.go".into(),
        side: Side::New,
        lines: Some(lines),
        note: None,
        was: None,
        gone: None,
    };
    let row = |what, says: &str, places: Vec<Place>| Counted {
        what,
        says: says.to_owned(),
        role: Role::Plain,
        about: vec!["Why all of them?".to_owned(); places.len()],
        threads: (0..places.len()).map(|n| format!("{what} {n}")).collect(),
        leads: places.is_empty().then_some(Leads::Since),
        places,
    };
    let stand = |heading: &str, note: &str, rows| Stand {
        heading: heading.to_owned(),
        note: note.to_owned(),
        rows,
    };
    let stands = vec![
        stand(
            "SINCE YOUR LAST REVIEW",
            "",
            vec![row("since", "3 commits · 84 lines to read", Vec::new())],
        ),
        stand(
            "YOUR 2 COMMENTS",
            "open comments: 5 → 2",
            vec![row(
                "replied",
                "2 replied, code unchanged",
                vec![place(11..14), place(4..5)],
            )],
        ),
    ];
    for size in [NARROW, WIDE, SHORT] {
        let mut page = page(Said {
            stands: stands.clone(),
            ..said(decisions())
        });
        while !matches!(page.goes(), Some(Goes::Since)) {
            page.step(1);
        }
        page.step(1);
        let name = format!("stands_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, shown(&mut page, size).join("\n"));
        let thread = |page: &Page| match page.goes() {
            Some(Goes::Thread(root)) => root,
            goes => panic!("{goes:?}"),
        };
        assert_eq!(thread(&page), "replied 0");
    }
}

/// A part with something to decide says how much after its title, or a mark
/// and the number where that has no room, until it's decided; its pane lists
/// its decisions, which the keys and a click go to, and from one of those
/// its part is marked.
#[test]
fn the_parts_say_what_they_have_to_decide() {
    let page_of = |named: &str| LensOf::Page(named.to_owned());
    let mut all = decisions();
    all[0].parts = vec![page_of("Cancelling an order")];
    all[1].parts = vec![page_of("Picking a delivery day")];
    all[2].parts = vec![page_of("Orders made before")];
    all[3].parts = vec![page_of("Picking a delivery day"), LensOf::Rest];
    let mut walk = walk();
    walk.pages[3].read = true;
    let with = |decisions: &[Decision]| Said {
        walk: Some(Arc::new(walk.clone())),
        sentence: None,
        ..said(decisions.to_vec())
    };
    for size in [NARROW, WIDE] {
        let snap = |of: &str, page: &mut Page| {
            let name = format!("parts_decide{of}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, shown(page, size).join("\n"));
        };
        let mut page = page(with(&all));
        snap("", &mut page);
        if size == NARROW {
            assert!(page.deeper(), "what it says");
            snap("_pane", &mut page);
        }
        assert!(page.deeper(), "to its decisions");
        page.go(Way::Down);
        assert!(matches!(page.goes(), Some(Goes::Decision(id)) if id == "cost"));
        let (x, y) = find(&mut page, size, "• Existing users: Everyone");
        assert!(!page.click(x, y));
        assert_eq!(page.decision().map(|of| &*of.id), Some("existing users"));
        snap("_selected", &mut page);
        let mut decided = all.clone();
        for of in &mut decided {
            of.made = Some(("✓", Role::Ok, "accepted".to_owned()));
        }
        page.say(with(&decided));
        assert!(!has(&mut page, size, "to decide"));
    }
    let mut long = walk.clone();
    long.pages[0].title = "Picking a delivery day for it".to_owned();
    let mut page = page(Said {
        walk: Some(Arc::new(long)),
        ..with(&all)
    });
    let alone = "▸ 1 Picking a delivery day for it  2 issues  ";
    assert!(has(&mut page, (100, 48), alone));
}

/// Once some is read, the list says how much is left, what was read is
/// checked off and dimmed where it is, and what's other code since says so
/// in place of its line. With nothing left it says so beside what's open of
/// the change still, and what to do next is beside the list.
#[test]
fn the_parts_say_what_was_read() {
    let mut part_way = walk();
    let progress = |left, rest| Some(Progress { left, of: 5, rest });
    part_way.progress = progress(3, true);
    (part_way.pages[0].read, part_way.pages[3].read) = (true, true);
    part_way.pages[1].changed = Some("1 changed since you read it".to_owned());
    let mut all = walk();
    all.progress = progress(0, true);
    all.pages.iter_mut().for_each(|part| part.read = true);
    let mut but_the_rest = page(Said {
        walk: Some(Arc::new(all.clone())),
        ..not_read()
    });
    let says = "IN 5 PARTS  all 5 read · not covered left";
    assert!(has(&mut but_the_rest, WIDE, says));
    all.progress = progress(0, false);
    if let Some(left) = &mut all.left {
        left.read = true;
    }
    let next = step(ENTER, "have claude list what there's to decide");
    for size in [NARROW, WIDE] {
        let snap = |of: &str, page: &mut Page| {
            let name = format!("{of}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, shown(page, size).join("\n"));
        };
        let with = |walk: &Walk, next: Vec<Step>| {
            page(Said {
                walk: Some(Arc::new(walk.clone())),
                next,
                ..not_read()
            })
        };
        let mut page = with(&part_way, Vec::new());
        snap("parts_part_way", &mut page);
        assert!(matches!(page.goes(), Some(Goes::Page(Some(1), None))));
        snap("parts_all_read", &mut with(&all, vec![next.clone()]));
    }
    // It can't be taken for whether the change can go in.
    for (word, still) in [
        ("NOT REVIEWED YET", "not reviewed yet"),
        ("HOLD", "on hold"),
        ("FAILING", "a check fails"),
        ("YOUR CALL", "your call"),
    ] {
        let mut said = Said {
            walk: Some(Arc::new(all.clone())),
            ..not_read()
        };
        word.clone_into(&mut said.headline.word);
        assert!(
            has(&mut page(said), WIDE, &format!("all read · {still}")),
            "{word}"
        );
    }
}

/// The shop's walkthrough, in a change nobody read.
fn with_walk() -> Said {
    Said {
        walk: Some(Arc::new(walk())),
        ..not_read()
    }
}

/// The shop's walkthrough with no diagram in its second part and the first one
/// saying `text`, in a change nobody read.
fn parts_saying(text: &str) -> Page {
    let mut walk = walk();
    walk.pages[0].text = Paragraph::markdown(text);
    page(Said {
        walk: Some(Arc::new(walk)),
        ..not_read()
    })
}

/// What a part says keeps its paragraphs, its lists and its bold words.
#[test]
fn a_part_is_its_markdown() {
    let mut page = parts_saying("It's **one** thing.\n\n- a `key`\n- two");
    let rows = shown(&mut page, WIDE);
    let at = rows.iter().position(|row| row.contains("It's one thing."));
    let at = at.unwrap_or_else(|| panic!("{rows:#?}"));
    let beside = |row: usize| rows[row].split('│').nth(1).unwrap_or_default().trim();
    assert_eq!([1, 2, 3].map(|n| beside(at + n)), ["", "• a key", "• two"]);
    let mut grid = Grid::new(WIDE.0, WIDE.1);
    page.draw(&mut grid, (0, 0), WIDE, &Theme::default_theme());
    let column = rows[at].chars().position(|c| c == '│').expect("a pane") + 4;
    let bold = |x: usize| {
        let style = grid.row(at)[x].style();
        style.attributes.contains(Attributes::BOLD)
    };
    assert!(!bold(column) && bold(column + 5) && !bold(column + 9));
}

/// However little room a part's pane has, its keys are in it: its words are
/// cut, and the key that shows all of them says so, as does that there's a
/// diagram.
#[test]
fn a_parts_keys_always_show() {
    let words = "All of it is said here, and it takes a while. ".repeat(12);
    for size in [(46, 38), (76, 26), (98, 28), (98, 24), NARROW] {
        let mut page = parts_saying(&words);
        let rows = shown(&mut page, size).join("\n");
        assert!(rows.contains(" enter  reads it"), "{size:?}:\n{rows}");
        assert!(rows.contains(" v  marks it read"), "{size:?}:\n{rows}");
        page.step(1);
        let mut rows = shown(&mut page, size).join("\n");
        if rows.contains("─────") {
            assert!(rows.contains("It has a diagram"), "{size:?}:\n{rows}");
            assert!(rows.contains(" l  shows all of it"), "{size:?}:\n{rows}");
        }
        assert!(page.deeper(), "{size:?}: over the list");
        rows = shown(&mut page, size).join("\n");
        assert!(!rows.contains("IN 5 PARTS"), "{size:?}:\n{rows}");
        assert!(rows.contains("is told."), "{size:?}:\n{rows}");
        assert!(page.shallower(), "back to the list");
        assert!(has(&mut page, size, "IN 5 PARTS"));
    }
}

/// What a part's keys say they do, a click on them does, as on a
/// decision's.
#[test]
fn a_parts_keys_take_clicks() {
    for size in [NARROW, WIDE] {
        let mut page = page(Said {
            walk: Some(Arc::new(walk())),
            ..not_read()
        });
        page.step(1);
        for (text, key) in [(" enter  reads it", "enter"), (" v  marks it", "v")] {
            let (x, y) = find(&mut page, size, text);
            assert_eq!(page.key_at(x + 1, y).as_deref(), Some(key));
            assert_eq!(page.key_at(x + text.len() - 2, y).as_deref(), Some(key));
        }
    }
}

/// With something inside a part's pane selected, the keys are said of that,
/// the part's own row isn't marked as selected too, and what goes back goes one
/// step out each time: from a decision of it to the part that led there.
#[test]
fn what_is_inside_a_part_is_selected_alone() {
    let mut all = decisions();
    all[1].parts = vec![LensOf::Page("Picking a delivery day".to_owned())];
    let mut page = page(Said {
        walk: Some(Arc::new(walk())),
        sentence: None,
        ..said(all)
    });
    assert_eq!(page.esc_goes(), "back");
    let lit = |page: &mut Page| {
        let rows = shown(page, WIDE);
        rows.iter().filter(|row| row.contains('▸')).count()
    };
    page.select_part(&LensOf::Page("Picking a delivery day".to_owned()));
    assert_eq!((lit(&mut page), page.esc_goes()), (1, "map"));
    assert!(page.deeper(), "into its decisions");
    assert!(has(&mut page, WIDE, "▹ 1 Picking a delivery day"));
    assert!(has(
        &mut page,
        WIDE,
        " enter  goes to it    esc  back to the part"
    ));
    assert!(!has(&mut page, WIDE, "reads it"));
    assert_eq!(page.esc_goes(), "part");
    page.select_decision("existing users");
    assert_eq!(page.esc_goes(), "part");
    assert!(page.shallower(), "back to the part");
    assert!(page.on_part() && page.decision().is_none());
    assert!(!page.shallower(), "from the part");
}

/// Where a list has no room for what a fold opens, that shows with the fold,
/// and a row over it says what it's of and how many rows are above.
#[test]
fn what_a_fold_opens_shows() {
    for size in [NARROW, (46, 24)] {
        let mut page = page(Said {
            walk: Some(Arc::new(walk())),
            ..not_read()
        });
        shown(&mut page, size);
        page.step(isize::MAX);
        assert!(has(&mut page, size, "▸ what dffy is sure of"));
        assert!(page.deeper(), "it opens");
        let rows = shown(&mut page, size).join("\n");
        for text in ["▾ what dffy is sure of", "SURE", "NOT KNOWN", "rows above"] {
            assert!(rows.contains(text), "{text}, {size:?}:\n{rows}");
        }
    }
}

/// A list that's cut says how many more rows there are at its end, and at its
/// start how many are above, with the selected ones between.
#[test]
fn a_window_has_what_is_wanted() {
    let of = |from, wanted, all, height| {
        let Window { rows, above } = Window::of(from, wanted, (all, height));
        (rows, above)
    };
    assert_eq!(of(0, 0..0, 10, 10), (0..10, false));
    assert_eq!(of(0, 0..2, 20, 10), (0..9, false));
    assert_eq!(of(0, 8..9, 20, 10), (0..9, false));
    assert_eq!(of(0, 19..20, 20, 10), (11..20, true));
    assert_eq!(of(0, 12..20, 20, 10), (11..20, true));
    // What's opened may take more than there's room for.
    assert_eq!(of(0, 5..20, 20, 10), (5..13, true));
    // What shows already moves nothing, and what doesn't comes with some
    // rows beyond it.
    for wanted in [5..7, 8..10, 11..13] {
        assert_eq!(of(5, wanted, 40, 10), (5..13, true));
    }
    assert_eq!(of(5, 13..15, 40, 10), (9..17, true));
    assert_eq!(of(9, 7..9, 40, 10), (5..13, true));
    assert_eq!(of(5, 0..0, 40, 10), (0..9, false));
    assert_eq!(of(30, 15..17, 20, 10), (11..20, true));
}

/// Nothing of the page is drawn past its last row, with a box open over a
/// decision that has several places.
#[test]
fn nothing_is_drawn_past_the_page() {
    let mut many = decisions().remove(1);
    many.places.extend([60..62, 100..102].map(|lines| Place {
        lines: Some(lines),
        ..many.places[0].clone()
    }));
    for height in [9, 12, 16, 22] {
        let mut page = page(said(vec![many.clone()]));
        page.step(1);
        shown(&mut page, (78, height));
        page.deeper();
        page.write(Made::Fix, ("", None), "enter makes it a fix".to_owned());
        let mut grid = Grid::new(78, height + 4);
        page.draw(&mut grid, (0, 0), (78, height), &Theme::default_theme());
        for y in height..height + 4 {
            assert_eq!(grid.row_text(y).trim(), "", "{height}: row {y}");
        }
    }
}

/// A fact's places are said to be more where there's no room for all, and the
/// keys for the next of a decision's go through them too, the last back to the
/// first.
#[test]
fn a_facts_places_say_how_many_more() {
    let mut model = model();
    let sure = &mut model.told.as_mut().expect("told").sure;
    sure.facts = vec![Plain {
        kind: Kind::TableChanged,
        places: (0..40)
            .map(|n| Seen {
                path: format!("a{n}.sql").into(),
                side: Side::New,
                lines: 0..1,
                text: "ALTER TABLE a".into(),
                about: None,
            })
            .collect(),
    }];
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    page.step(1);
    while !page.on_places() {
        page.step(1);
    }
    let rows = shown(&mut page, WIDE).join("\n");
    let listed = rows.matches(".sql:1").count() - 1;
    assert!(rows.contains(&format!("↓ {} more", 40 - listed)), "{rows}");
    assert_eq!(page.step_place(-1), Some(true));
    assert!(has(&mut page, WIDE, "▸ a39.sql:1"));
    assert_eq!(page.step_place(1), Some(true));
    assert!(has(&mut page, WIDE, "▸ a0.sql:1"));
}

/// `enter` on a fact with several places goes into them, and then opens one.
#[test]
fn a_fact_with_several_places_says_what_enter_does() {
    let at = |n: usize| Seen {
        path: format!("a{n}.sql").into(),
        side: Side::New,
        lines: 0..1,
        text: "ALTER TABLE a".into(),
        about: None,
    };
    for places in [1, 3] {
        let mut model = model();
        let sure = &mut model.told.as_mut().expect("told").sure;
        sure.facts = vec![Plain {
            kind: Kind::TableChanged,
            places: (0..places).map(at).collect(),
        }];
        let mut page = page(not_read());
        page.set_model(model, true);
        page.say(not_read());
        page.step(1);
        while !page.on_places() {
            page.step(1);
        }
        shown(&mut page, WIDE);
        assert_eq!(page.has_deeper(), (false, places > 1));
        if page.deeper() {
            assert_eq!(page.has_deeper(), (false, false), "in them");
            assert!(page.goes().is_some());
        }
    }
}

/// What's dim is too faint on the selected row of some themes: it's plain on
/// the part selected, and dim on the others.
#[test]
fn nothing_of_the_selected_part_is_dim() {
    let theme = Theme::default_theme();
    let mut page = page(with_walk());
    let mut grid = Grid::new(WIDE.0, WIDE.1);
    page.draw(&mut grid, (0, 0), WIDE, &theme);
    let dim = theme.style(Role::Dim);
    let is_dim = |title: &str| {
        let y = (0..WIDE.1).find(|y| grid.row_text(*y).contains(title));
        let y = y.unwrap_or_else(|| panic!("{title}"));
        let cells = grid.row(y + 1).iter().take_while(|cell| cell.text() != "│");
        let mut inked = cells.filter(|cell| !cell.text().trim().is_empty());
        inked.any(|cell| {
            let style = cell.style();
            style.fg == dim.fg && style.attributes.contains(dim.attributes)
        })
    };
    assert!(!is_dim("▸ 1 Picking a delivery day"));
    assert!(is_dim("  2 Handing a parcel over"));
}

/// A place is said to be in the definition its lines are in, not in the one
/// above, which git says of a change at the start of another; and in none
/// outside of any.
#[test]
fn a_place_is_in_its_own_definition() {
    for (lines, says) in [(5..6, "two.rs:6  fn two"), (8..9, "two.rs:9")] {
        let of = decision("API", "It changes", "W.", ("two.rs", lines));
        let mut page = page(said(vec![of]));
        page.step(1);
        let rows = shown(&mut page, WIDE);
        assert!(rows.iter().any(|row| row.ends_with(says)), "{rows:#?}");
    }
}

/// What a review says of itself, cut after its first paragraph, says that
/// there's more.
#[test]
fn a_description_thats_cut_says_so() {
    for (body, more) in [
        ("The first words.\n\nThe rest.", true),
        ("The first words.", false),
    ] {
        let mut page = page(not_read());
        page.set_purpose(Purpose::review("feat: parcels", body));
        page.say(not_read());
        assert!(has(&mut page, WIDE, "The first words."));
        assert_eq!(has(&mut page, WIDE, "The first words. …"), more);
    }
}

/// What none of the parts covers is said without its last kinds where they
/// don't fit, never cut in a number.
#[test]
fn no_number_is_cut() {
    let kinds = "12 code files · 25 of tests · 11 others";
    for (width, shown) in [
        (39, kinds),
        (38, "12 code files · 25 of tests · …"),
        (30, "12 code files · …"),
    ] {
        assert_eq!(walk::kinds_in(kinds, width), shown);
    }
}

/// A declaration that's gone isn't one that changed.
#[test]
fn removed_declarations_are_counted_apart() {
    let mut model = model();
    let at = |side: Side, n: usize| Seen {
        path: "a.rs".into(),
        side,
        lines: n..n + 1,
        text: "fn a()".into(),
        about: None,
    };
    let sure = &mut model.told.as_mut().expect("told").sure;
    (sure.facts, sure.look) = (
        Vec::new(),
        vec![Plain {
            kind: Kind::DeclarationChanged,
            places: vec![at(Side::New, 1), at(Side::Old, 2), at(Side::Old, 4)],
        }],
    );
    let mut page = page(not_read());
    page.set_model(model, true);
    page.say(not_read());
    assert!(has(&mut page, WIDE, "1 declaration changed, 2 removed"));
}

/// A page that isn't high has what's selected under the list while that leaves
/// it room, and cuts no decision's words for rows that stand empty.
#[test]
fn room_goes_to_what_is_cut() {
    let mut walk = walk();
    walk.pages.truncate(2);
    let mut page = page(Said {
        walk: Some(Arc::new(walk)),
        ..not_read()
    });
    let size = (96, 28);
    let rows = shown(&mut page, size).join("\n");
    for text in ["IN 2 PARTS", "At checkout there's now a list of days"] {
        assert!(rows.contains(text), "{text}:\n{rows}");
    }
    // The blank rows between a part's paragraphs go before its words do.
    let mut page = parts_saying("One.\n\nTwo.\n\nThree.\n\nFour.");
    let rows = shown(&mut page, (98, 28)).join("\n");
    assert!(rows.contains("Four."), "{rows}");
    let mut long = decisions();
    long[3].says = "word ".repeat(40);
    long.truncate(4);
    let mut hold = self::page(said(long));
    let rows = shown(&mut hold, (98, 34)).join("\n");
    assert_eq!(rows.matches("word").count(), 40, "{rows}");
}

/// The first part is in full by itself: `esc` leaves the page at once, and
/// from one the user went to it selects the change first.
#[test]
fn the_first_part_shows_by_itself() {
    let mut page = page(Said {
        walk: Some(Arc::new(walk())),
        ..not_read()
    });
    shown(&mut page, WIDE);
    assert!(page.on_part() && !page.esc_shows_map());
    assert!(!page.select_change());
    page.step(1);
    shown(&mut page, WIDE);
    assert!(page.esc_shows_map() && page.select_change());
    assert!(page.on_change());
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
        chip("f", "fix it", "fix"),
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
        [" a  accept   f  fix it   c  comment   A  ask your agent"]
    );
    assert_eq!(
        drawn(50),
        [" a  accept   f  fix   c  comment   A  ask"],
        "where the pane wrapped them"
    );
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
        (
            "your question to the author".to_owned(),
            vec![Paragraph::plain(asked)],
        ),
        (
            "your question to claude".to_owned(),
            vec![Paragraph::plain("Is there a migration?")],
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
    let pane = words(&all[1], &all[1].keys, (60, 40, 0));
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
    let short = text(&words(&all[1], &all[1].keys, (60, 6, 0)));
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
        next: vec![step(ENTER, "approve the review")],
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
        next: vec![step(ENTER, "approve the review")],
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
            ..Headline::default()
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
            ..Headline::default()
        },
        asks: Asks {
            does: Some((
                "R".to_owned(),
                "has claude explain it and list what to decide".to_owned(),
            )),
            ..Asks::default()
        },
        name: "Uncommitted changes".to_owned(),
        checks: vec![ran("CI", "✓ passed", Role::Ok)],
        deeper: Some("l".to_owned()),
        into_part: Some("l".to_owned()),
        marks: Some("v".to_owned()),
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
            ..Headline::default()
        },
        asks: Asks {
            going: Some(walk::Going {
                words: "claude is still reading · 2 decisions so far, then the parts · 3m 12s of about 5m".to_owned(),
                short: "2 decisions, then parts · 3m 12s of a few minutes".to_owned(),
                stops: Some(("x".to_owned(), "stops it".to_owned())),
            }),
            ..Asks::default()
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
    assert_eq!(ci(&mut page, (60, 40)), [false], "under it");
    assert_eq!(ci(&mut page, (60, 30)), [true], "among the facts");
}

/// What has no room beside the headline is on the row under it on a high
/// page: the key that has all fixed, and that a fix waits. What's cut says
/// so.
#[test]
fn a_narrow_headline_goes_on_under_it() {
    let mut of = said(decisions());
    let waits = ("1 fix to send · S sends now".to_owned(), Role::Hint);
    of.headline.notes.insert(0, waits);
    let mut page = page(of);
    let rows = shown(&mut page, (46, 38));
    for says in [" f  fixes all", "1 fix to send"] {
        assert!(rows[2].contains(says), "{rows:#?}");
    }
    let rows = shown(&mut page, (36, 38));
    let cut = rows[1].contains("HOLD") && rows[1].ends_with('…');
    assert!(cut, "{rows:#?}");
}

/// How much there is to decide is in words on all of a list's parts, or on
/// none.
#[test]
fn what_there_is_to_decide_is_said_one_way() {
    let mut all = decisions();
    all[0].parts = vec![LensOf::Page("Cancelling an order".to_owned())];
    all[1].parts = vec![LensOf::Page("Everything else it touches".to_owned())];
    all[2].parts = vec![LensOf::Rest];
    let of = Said {
        walk: Some(Arc::new(walk())),
        sentence: None,
        ..said(all)
    };
    let mut page = page(of);
    let mut seen = [false; 2];
    for width in (34..200).step_by(3) {
        let rows = shown(&mut page, (width, 44)).join("\n");
        let said = ["1 to decide", "1 issue"].map(|sign| rows.contains(sign));
        assert!(said[0] != said[1], "{width}:\n{rows}");
        seen = [seen[0] || said[0], seen[1] || said[1]];
    }
    assert_eq!(seen, [true; 2]);
}

/// Every row of a list that has no room for all of them comes on screen by
/// the keys down it, those that nothing can be selected of too.
#[test]
fn the_end_of_the_list_can_be_reached() {
    for size in [(46, 38), (76, 20), (76, 14)] {
        let mut page = page(with_walk());
        shown(&mut page, size);
        page.step(isize::MAX);
        assert!(page.deeper(), "opens the facts");
        shown(&mut page, size);
        for _ in 0..12 {
            page.step(1);
        }
        let rows = shown(&mut page, size).join("\n");
        assert!(rows.contains("is what you asked for"), "{size:?}:\n{rows}");
    }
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

/// Under what a decision says are the facts on it, and then what happens if it
/// goes in. What the code
/// does is with the place it's of, under its path, and shows with no other.
/// Without any there's no row for one.
#[test]
fn a_decisions_facts_are_apart_from_its_code() {
    let place = |lines: Range<usize>, note: Option<&str>| Place {
        path: "checkout/address.ts".into(),
        side: Side::New,
        lines: Some(lines),
        note: note.map(str::to_owned),
        was: None,
        gone: None,
    };
    let none = Decision {
        places: vec![place(20..22, None)],
        ..decisions().remove(1)
    };
    let several = Decision {
        places: vec![
            place(20..22, Some("The form asks for the address again.")),
            place(60..62, None),
            place(100..102, Some("What was typed before is thrown away.")),
        ],
        reads: vec![note("found in one of two readings", Role::Warn)],
        ..none.clone()
    };
    let changed = Decision {
        doubt: Some("Its code changed since claude read it.".to_owned()),
        reads: vec![note("found in both readings", Role::Dim)],
        ..several.clone()
    };
    let every = Decision {
        lasts: true,
        leads: "If it goes in as is, with no way back: ",
        merged: vec!["Data: Saved addresses are lost".to_owned()],
        asks: Some("c asks: Can the saved addresses be moved over?".to_owned()),
        ..changed.clone()
    };
    for (name, of) in [
        ("no_facts", none),
        ("several_places", several.clone()),
        ("changed_since", changed),
        ("every_fact", every),
    ] {
        for size in [NARROW, WIDE] {
            let mut page = page(said(vec![of.clone(), decisions().remove(2)]));
            page.step(1);
            if size == NARROW {
                let listed = shown(&mut page, size).join("\n");
                assert_eq!(listed.contains("! Existing users"), of.lasts, "{listed}");
                assert!(page.deeper(), "the pane over the list");
            }
            let rows = shown(&mut page, size);
            let at = |text: &str| rows.iter().position(|row| row.contains(text));
            assert!(at("found in") < at("If it goes in as is"), "{rows:#?}");
            insta::assert_snapshot!(format!("{name}_{}x{}", size.0, size.1), rows.join("\n"));
        }
    }
    let mut page = page(said(vec![several]));
    page.step(1);
    let (first, last) = ("The form asks", "What was typed before");
    let path = find(&mut page, WIDE, "▾ checkout/address.ts:21");
    assert_eq!(find(&mut page, WIDE, first), (path.0 + 2, path.1 + 1));
    page.step_proof(1);
    for note in [first, last] {
        assert!(!has(&mut page, WIDE, note), "that place has none");
    }
    page.step_proof(1);
    assert!(has(&mut page, WIDE, last) && !has(&mut page, WIDE, first));
    // It stays under the path as the code under it scrolls.
    page.scroll_proof(3);
    assert!(has(&mut page, NARROW, last) || has(&mut page, WIDE, last));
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
    many.places[0].note = Some("The key file is among those to open.".to_owned());
    many.lasts = true;
    many.reads = vec![note("found in one of two readings", Role::Warn)];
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
            ("the agent is told to open it", Some("Security: A file")),
            ("found in one of", Some("the agent is told to open it")),
            (
                "If it goes in as is: the key goes",
                Some("found in one of two readings"),
            ),
            ("c asks: Is the key file", Some("If it goes in as is")),
            ("▾ checkout/address.ts:21", Some(" a  accept")),
            (
                "The key file is among those",
                Some("▾ checkout/address.ts:21"),
            ),
            ("▸ checkout/address.ts:61", Some("The key file is among")),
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
        assert!(keys < at("▾ checkout").unwrap_or(0));
        insta::assert_snapshot!(format!("places_{}x{}", size.0, size.1), rows.join("\n"));
        assert_eq!(page.step_proof(1), Some(false));
        let rows = shown(&mut page, size);
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        for text in [
            "WHERE IT SHOWS   2 of 3 · n next · N previous",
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

    // What goes wrong and what's asked, long, give way to the keys, and to
    // the box under them.
    let mut long = many;
    long.wrong = Some("It opens what it was told to leave out. ".repeat(12));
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
    of.reads = vec![note("one read raised it", Role::Warn)];
    of.asks = Some("c asks: Is the key file meant to be opened?".to_owned());
    let text = |fits| -> Vec<String> {
        let rows = words(&of, &of.keys, (60, fits, 0)).into_iter();
        rows.map(|row| row.iter().map(|(_, piece)| piece.text.as_str()).collect())
            .collect()
    };
    let parts = ["one read", "If it goes in", "c asks", " a  accept"];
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
    key.places[0].note = Some("The key file is among those to open.".to_owned());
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
            "The key file is among those to open.",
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

/// What was done of a decision is after what it's about, which keeps all
/// the room there is but for that, and goes where there's less.
#[test]
fn whats_done_of_a_decision_is_at_its_end() {
    let mut all = decisions();
    all[1].made = Some(("●", Role::Hint, "sent to claude · 00:43".to_owned()));
    "sent 00:43".clone_into(&mut all[1].short);
    let mut page = page(said(all.clone()));
    for (size, listed) in [
        (
            HIGH_ONE,
            &["● Everyone with a saved address has to enter it again · sent 00:43"][..],
        ),
        (
            LARGE,
            &[
                "● Everyone with a saved address has to enter it",
                "again · sent 00:43",
            ],
        ),
        (
            WIDE,
            &[
                "● Everyone with a saved",
                "address has to enter it",
                "again",
            ],
        ),
    ] {
        let rows = shown(&mut page, size);
        let at = rows.iter().position(|row| row.contains(listed[0]));
        let at = at.unwrap_or_else(|| panic!("{rows:#?}"));
        for (row, says) in rows[at..].iter().zip(listed) {
            assert!(row.contains(says), "{says}: {rows:#?}");
        }
    }
    // Short of rows it's cut for what was done.
    all[1].says = "word ".repeat(60);
    let mut page = self::page(said(all));
    assert!(has(&mut page, NARROW, "… · sent 00:43"));
    page.step(2);
    assert!(has(&mut page, LARGE, "sent to claude · 00:43"), "in full");
}

/// One whose fix settled nothing stands out as an open one does, and isn't
/// dimmed as what's settled is: it's the next to settle.
#[test]
fn one_left_unsettled_stands_out() {
    let mut all = decisions();
    for of in &mut all {
        of.made = Some(("✓", Role::Ok, "accepted".to_owned()));
    }
    all[2].made = Some(("?", Role::Warn, "not so".to_owned()));
    all[2].unsettled = true;
    let shape = Shape::of(all.iter(), 80);
    let roles = |of: &Decision| -> Vec<Role> {
        let first = shape.entry(of, false).remove(0);
        first.iter().map(|(_, piece)| piece.role).collect()
    };
    assert_eq!(roles(&all[1]), [Role::Dim, Role::Ok, Role::Dim]);
    assert_eq!(roles(&all[2]), [Role::Plain, Role::Warn, Role::Plain]);
    let mut page = page(said(all));
    page.step(1);
    page.next_open();
    assert_eq!(page.decision().map(|of| &*of.stake), Some("Database"));
}

/// What's between backticks is drawn as code wherever a decision says it,
/// cut or not, and a backtick that nothing closes as it is.
#[test]
fn code_in_what_a_decision_says_is_drawn_as_code() {
    let mut all = decisions();
    "With lines selected, `staging` offers `f`, but it's one ` short".clone_into(&mut all[0].says);
    all[0].wrong = Some("people press `f` and go to the next file.".to_owned());
    all[0].merged = vec!["Keys: what `f` does".to_owned()];
    "`enter` sends it at once".clone_into(&mut all[1].says);
    all[1].made = Some(("●", Role::Hint, "to be fixed".to_owned()));
    let mut page = page(said(all.clone()));
    page.step(1);
    let rows = shown(&mut page, LARGE);
    let ticks = rows.iter().map(|row| row.matches('`').count());
    assert_eq!(
        ticks.sum::<usize>(),
        2,
        "in the list and the pane: {rows:#?}"
    );
    for text in [
        "With lines selected, staging offers f, but it's one ` short",
        "people press f and go",
        "Keys: what f does",
        "● enter sends it at once",
    ] {
        assert!(
            rows.iter().any(|row| row.contains(text)),
            "{text}: {rows:#?}"
        );
    }
    let said = words(&all[0], &all[0].keys, (60, 40, 0));
    let code = said.iter().flatten().filter(|(_, piece)| piece.code);
    let code: Vec<&str> = code.map(|(_, piece)| piece.text.as_str()).collect();
    assert_eq!(code, ["staging", "f", "f", "f"]);
    let cut = coded(&["cut `mid".to_owned()], "cut `mid word`", &bold(""));
    assert!(cut[0][1].code && cut[0][1].text == "mid", "{cut:?}");
}

/// One that shows what was raised again in other words says so after its
/// reads.
#[test]
fn a_decision_says_what_it_was_raised_as_too() {
    let mut all = decisions();
    all[0].reads = vec![note("raised by both reads", Role::Dim)];
    all[0].merged =
        vec!["Privacy: Prompts you give your coding agent are saved on disk".to_owned()];
    let mut page = page(said(all));
    page.step(1);
    let rows = shown(&mut page, WIDE);
    let at = |text: &str| rows.iter().position(|row| row.contains(text));
    let raised = at("also raised as:");
    assert!(
        raised.is_some() && at("raised by both reads") < raised,
        "{rows:#?}"
    );
    assert!(raised < at("Privacy: Prompts you give"), "{rows:#?}");
    insta::assert_snapshot!("also_raised_116x48", rows.join("\n"));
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

/// Where the map would say nothing of the change the pane claims nothing:
/// why is for the key that shows the map to say.
#[test]
fn without_a_map_nothing_is_said_of_one() {
    let mut page = page(not_read());
    page.set_model(crate::tui::overview::page::tests::without_map(), true);
    page.say(not_read());
    let rows = shown(&mut page, LARGE).join("\n");
    assert!(
        !rows.contains("no map") && !rows.contains("Every part"),
        "{rows}"
    );
    let why = page.no_map().expect("none");
    assert!(why.contains("none uses another it didn't"), "{why}");
}

/// A change with no code dffy knows of isn't said to have none where some
/// of its files are in languages dffy doesn't read: the key for the map
/// names them, at most three, and so does `y`.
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
        let why = page.no_map().expect("none");
        assert_eq!(why, format!("No map: {said}."));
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

/// A change in `n` parts, each importing the next two, and whose first `n`
/// imports `n - 1` imports more.
fn many_parts(n: usize, more: usize) -> crate::tui::overview::Model {
    use crate::tui::overview::Part;
    use dffy_core::overview::{Arrow, Link, State};
    const NAMES: [(&str, &str); 8] = [
        ("dffy/src/secrets", "crates/dffy/src/secrets"),
        ("plugins/agent", "plugins/agent"),
        ("dffy/src/review", "crates/dffy/src/review"),
        ("src/tui/overview", "crates/dffy/src/tui/overview"),
        ("dffy/src/copy", "crates/dffy/src/copy"),
        ("crates/dffy-core", "crates/dffy-core"),
        ("crates/dffy-graph", "crates/dffy-graph"),
        ("dffy/src/keys", "crates/dffy/src/keys"),
    ];
    let mut model = model();
    model.parts = (0..n)
        .map(|i| {
            let (name, folder) = NAMES[i % NAMES.len()];
            let (name, folder) = match i / NAMES.len() {
                0 => (name.to_owned(), folder.to_owned()),
                round => (format!("{name}{round}"), format!("{folder}{round}")),
            };
            Part {
                path: folder.clone().into(),
                name,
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

/// The map of eight parts with nine arrows is drawn beside the list: each
/// box is a line, its part's name and lines, and what else there is of the
/// part is under the map once it's selected.
#[test]
fn a_map_of_many_parts_is_drawn_beside_the_list() {
    let model = many_parts(8, 2);
    let paths = model.parts.iter().map(|part| format!("{}/a.rs", part.path));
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
    assert!(text.contains("~ dffy/src/secrets +630 -398"), "{text}");
    assert!(!text.contains("not read"), "{text}");
    insta::assert_snapshot!("many_map_196x58", text);
    assert!(has(&mut page, WIDE, "~ dffy/src/secrets +630 -398"));
    assert!(page.deeper(), "into the map");
    let rows = shown(&mut page, LARGE).join("\n");
    assert!(rows.contains("1 edit · 1 file not read"), "{rows}");
}

/// A map with no room to be drawn beside the list lists its parts there and
/// says so, with the key that draws it across the page: there its boxes are
/// selected as in the pane, until `esc`. Where even that has no room, it
/// lists them, and says that too.
#[test]
fn a_crowded_map_is_drawn_across_the_page() {
    let mut page = page(said(decisions()));
    page.set_model(many_parts(11, 4), true);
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
    let (x, y) = find(&mut page, LARGE, "~ plugins/agent +");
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
