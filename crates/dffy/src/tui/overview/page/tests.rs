use super::*;
use crate::review::groups::decisions::Facts;
use crate::review::groups::summary::Words;
use crate::tui::overview::{Broken, Check, Marked, Part, Place as Look, Text, Told, compared};
use dffy_core::document::Side;
use dffy_core::highlight::DefinitionKind;
use dffy_core::overview::{Arrow, At, Because, Lines, Link, Size, State};

fn part(name: &str, state: State, added: usize, removed: usize) -> Part {
    Part {
        path: name.into(),
        name: name.to_owned(),
        words: None,
        state,
        added,
        removed,
        paths: Arc::new(HashSet::from([format!("{name}/a.rs").into()])),
        elsewhere: false,
    }
}

fn arrow(from: usize, to: usize, link: Link) -> Arrow {
    Arrow {
        from,
        to,
        link,
        files: 1,
    }
}

fn definition(name: &str) -> Id {
    Id {
        container: None,
        kind: DefinitionKind::Function,
        name: name.into(),
        nth: 0,
    }
}

fn broken(name: &str, at: &str, old: &str, new: &str) -> Broken {
    let text = match new {
        "" => Text::Removed(Marked {
            text: old.to_owned(),
            ..Marked::default()
        }),
        new => Text::Changed(compared(old.to_owned(), new.to_owned())),
    };
    Broken {
        path: "src/a.rs".into(),
        id: definition(name),
        place: Place {
            side: Side::New,
            lines: 0..1,
        },
        name: name.to_owned(),
        at: at.to_owned(),
        text,
    }
}

fn look(name: &str, means: &str, why: &str) -> Look {
    let at = if name == "core/outline" {
        At::Part(name.into())
    } else {
        At::Definition {
            path: "src/a.rs".into(),
            id: definition(name),
            place: Place {
                side: Side::New,
                lines: 0..1,
            },
        }
    };
    Look {
        spot: overview::Spot {
            at,
            reasons: vec![Because::Edited],
            digest: Some(1),
        },
        name: name.to_owned(),
        means: means.to_owned(),
        why: why.to_owned(),
    }
}

fn lines(files: usize, added: usize, removed: usize) -> Lines {
    Lines {
        files,
        added,
        removed,
    }
}

/// How much of what could break other files use, in [`model`].
const USED: usize = 3;

/// A change with something in every section.
pub(super) fn model() -> Model {
    let breaks: Vec<Broken> = vec![
        broken(
            "Tree::follow",
            "used in 3 files",
            "(&mut self, file: usize)",
            "(&mut self, file: usize, keys: bool)",
        ),
        broken(
            "write",
            "used in 2 files",
            "(plan: &Plan, compared: &Compared, detail: Detail, ctx: &Ctx, out: &mut Output) -> io::Result<()>",
            "(plan: &Plan, compared: &Compared, detail: Detail, outline: bool, ctx: &Ctx, out: &mut Output) -> io::Result<()>",
        ),
        Broken {
            text: Text::Several("3 fields changed: tree, width, height".to_owned()),
            ..broken("Layout", "used in another file", "", "")
        },
        broken("Handoff::session", "tui/app.rs", "pub session: bool", ""),
    ];
    let places = vec![
        look(
            "App::input",
            "a click that opens something now also selects it",
            "same signature, used by 21 functions · no test reaches it · tui/app.rs",
        ),
        look(
            "Tree::follow",
            "callers must now say whether the tree has the keys",
            "3 other files use it · tui/tree.rs",
        ),
        look(
            "core/outline",
            "new, +2,378 lines",
            "new, and 2 other parts use it",
        ),
        look(
            "Config::keep_prompts",
            "what's asked of an agent is kept unless it's turned off",
            "used by 4 functions · no test reaches it · src/config.rs",
        ),
        look(
            "MAX_BYTES",
            "is 256 << 10 now, not 128 << 10",
            "used by 5 functions · groups/request.rs",
        ),
        look(
            "Session::run",
            "checks and prompts are read as the page opens",
            "same signature, used by 2 functions · no test reaches it · tui/mod.rs",
        ),
        look(
            "state::write",
            "it keeps another key",
            "same signature, used by 6 functions · src/state.rs",
        ),
        look(
            "plugin::stop_all",
            "it waits for what it stops",
            "used by 3 functions · plugin/mod.rs",
        ),
    ];
    Model {
        reads: None,
        settled: None,
        sure: Facts {
            touches: Vec::new(),
            size: Size {
                code: lines(73, 16_545, 2_277),
                new: lines(23, 12_408, 0),
                tests: lines(36, 8_844, 19),
                docs: lines(30, 800, 40),
                other: lines(5, 28, 3),
            },
        },
        parts: vec![
            part("tui/tree", State::Changed, 3_154, 68),
            part("dffy-core", State::Changed, 2_760, 114),
            part("core/outline", State::New, 2_378, 0),
            part("plugins", State::Changed, 59, 1_869),
        ],
        told: Some(Told {
            edits: vec![27, 35, 0, 117],
            linked: true,
            unread: 0,
            arrows: vec![
                arrow(0, 2, Link::New),
                arrow(1, 2, Link::New),
                arrow(0, 1, Link::Kept),
                arrow(3, 1, Link::New),
            ],
            breakable: 96,
            used: USED,
            own: 0,
            breaks,
            declarations: [99, 5],
            places: Some(places),
            ..Told::default()
        }),
        ..Model::default()
    }
}

/// `model` with more that could break than any screen shows.
fn crowded(mut model: Model) -> Model {
    let more = (1..=60).map(|i| {
        let name = format!("helper_{i}");
        broken(
            &name,
            "src/json.rs",
            "(at: usize)",
            "(at: usize, of: usize)",
        )
    });
    model.told.as_mut().expect("told").breaks.extend(more);
    model
}

/// [`model`] of a change that adds no part and no arrow.
pub(super) fn without_map() -> Model {
    let mut model = model();
    for part in &mut model.parts {
        part.state = State::Changed;
    }
    let told = model.told.as_mut().expect("told");
    for arrow in &mut told.arrows {
        arrow.link = Link::Kept;
    }
    model
}

/// [`model`] with `n` places to look at.
fn with_places(n: usize) -> Model {
    let mut model = model();
    let told = model.told.as_mut().expect("told");
    told.places.as_mut().expect("there").truncate(n);
    model
}

fn page(model: Model) -> Page {
    let mut page = Page::default();
    page.set_model(model, true);
    page.set_purpose(Purpose::Nothing);
    page
}

fn check(name: &str, (sign, role): (&'static str, Role), says: &str) -> Check {
    Check {
        name: name.to_owned(),
        command: format!("task {name}"),
        sign,
        role,
        says: says.to_owned(),
    }
}

/// What checks say, one of which failed.
fn checks() -> Checks {
    Checks {
        listed: vec![
            check("lint", ("✓", Role::Ok), "passed"),
            check("test", ("✗", Role::Error), "failed: 3 tests failed"),
        ],
        note: "r runs them".to_owned(),
        asking: None,
    }
}

const SUMMARY: &str = "dffy can now show a whole change on one page before you read any of its code: how large it is, what could break, and a map of the parts it touches. The page opens over the diff, and each thing on it leads into an outline of the change by function and type. Both are read from the files in the background, so a large change opens as fast as a small one.";

/// [`model`] with an agent's words for the parts.
fn named() -> Model {
    let mut model = crowded(model());
    let words = [
        (
            "Change outline",
            "Lists each file's changed functions and types, with what uses them.",
        ),
        (
            "Shared engine",
            "Works out the parts of a change and which import which, off the thread that draws, so a page of any size opens at once.",
        ),
        (
            "Outline model",
            "Tells what a change does to each definition of a file.",
        ),
        (
            "Diagram plugin",
            "Hands its layout to a library that dffy shares.",
        ),
    ];
    for (part, (name, does)) in model.parts.iter_mut().zip(words) {
        part.words = Some(Words {
            name: name.to_owned(),
            does: does.to_owned(),
        });
    }
    model
}

/// A page with all there can be on one.
fn full() -> Page {
    let mut page = summed();
    page.set_asked(Some(Asked::For {
        lines: vec![
            "Make the overview the page I decide on: can I accept this, and what do I look at myself?".to_owned(),
            "Checks are my own commands, and nothing may run them without my key.".to_owned(),
            "Say when the verdict is of older code.".to_owned(),
        ],
        more: 4,
        first: false,
    }));
    page.set_checks(Some(checks()));
    page
}

/// A page with an agent's summary.
fn summed() -> Page {
    let mut page = page(named());
    let notes = [
        ("claude, read-only sandbox", Role::Dim),
        ("2h ago", Role::Dim),
        ("3 files changed since", Role::Warn),
        ("` asks again", Role::Dim),
    ];
    page.set_summed(Summed {
        text: Some(SUMMARY.to_owned()),
        notes: (notes.into_iter())
            .map(|(words, role)| (words.to_owned(), role))
            .collect(),
    });
    page
}

/// The page on a screen of so many columns and rows.
fn shown(page: &mut Page, (width, height): (usize, usize)) -> Vec<String> {
    let mut grid = Grid::new(width, height);
    page.draw(&mut grid, (0, 0), (width, height), &Theme::default_theme());
    (0..height)
        .map(|y| grid.row_text(y).trim_end().to_owned())
        .collect()
}

/// The first columns of the row the selected entry starts on.
fn selected(page: &mut Page, size: (usize, usize)) -> String {
    let rows = shown(page, size);
    if let Some(row) = rows.iter().find(|row| row.contains('❯')) {
        let from = row.find('❯').expect("there");
        return row[from..]
            .trim_start_matches(['❯', ' '])
            .chars()
            .take(16)
            .collect();
    }
    let edge = rows.iter().position(|row| row.contains('┏')).expect("one");
    let at = rows[edge].chars().position(|c| c == '┏').expect("there");
    let inside = rows[edge + 1].chars().skip(at + 1);
    let name: String = inside.take_while(|c| *c != '┃').collect();
    name.trim().to_owned()
}

/// What the page has of terminals of 120x50, 80x24 and 215x95.
const SIZES: [(usize, usize); 3] = [(116, 48), (78, 22), (211, 93)];

#[test]
fn the_page_at_three_sizes() {
    for (width, height) in SIZES {
        let mut page = page(crowded(model()));
        page.set_checks(Some(checks()));
        let rows = shown(&mut page, (width, height));
        insta::assert_snapshot!(format!("page_{width}x{height}"), rows.join("\n"));
    }
}

/// All that one decides by is on the first screen of a terminal of 120x50,
/// with eight places to the last of them, and on one of 80x24 the first.
#[test]
fn what_one_decides_by_is_on_the_first_screen() {
    let rows = shown(&mut full(), (116, 48)).join("\n");
    for text in [
        "dffy can now show",
        "YOU ASKED",
        "3 tests failed",
        "LOOK AT  8 of 8 left",
        "App::input",
        "plugin::stop_all",
        "used by 3 functions · plugin/mod.rs",
    ] {
        assert!(rows.contains(text), "{text}:\n{rows}");
    }
    let rows = shown(&mut full(), (78, 22)).join("\n");
    for text in [
        "dffy can now show",
        "LOOK AT  8 of 8 left",
        "App::input",
        "Tree::follow",
    ] {
        assert!(rows.contains(text), "{text}:\n{rows}");
    }
}

/// The page with a box selected.
#[test]
fn a_selected_part_says_what_it_imports() {
    let mut page = summed();
    shown(&mut page, SIZES[2]);
    for _ in 0..200 {
        if page.spot() == Some(&Spot::Part("dffy-core".into())) {
            break;
        }
        page.step(1);
    }
    let rows = shown(&mut page, SIZES[2]);
    let says = "imports Outline model · imported by Change outline, Diagram plugin (new)";
    assert!(rows.iter().any(|row| row.contains(says)), "{rows:#?}");
}

/// An agent's summary is whole where there's room.
#[test]
fn a_summary_is_whole_where_it_fits() {
    let words = |page: &mut Page, size| {
        let rows = shown(page, size);
        let from = rows.iter().position(|row| row.starts_with("dffy can now"));
        let rows = rows.iter().skip(from.expect("there"));
        // The map may be beside it.
        let words = rows.map(|row| row.split("   ").next().unwrap_or_default());
        let words = words.take_while(|row| !row.is_empty() && !row.starts_with("claude,"));
        words.collect::<Vec<_>>().join(" ")
    };
    for size in SIZES {
        assert_eq!(words(&mut summed(), size), SUMMARY, "{size:?}");
    }
    let mut page = summed();
    let long = [SUMMARY; 3].join(" ");
    page.summed.text = Some(long.clone());
    assert_eq!(words(&mut page, (116, 48)), long);
}

/// What an agent says the change is takes the place of what its authors
/// do.
#[test]
fn a_summary_is_in_place_of_what_the_authors_say() {
    let mut page = summed();
    page.set_purpose(Purpose::Said {
        title: "feat: an overview".to_owned(),
        body: Vec::new(),
    });
    let rows = shown(&mut page, SIZES[0]).join("\n");
    assert!(!rows.contains("feat: an overview"), "{rows}");
    assert!(
        rows.contains("  what its authors say · enter opens it"),
        "{rows}"
    );
    let (_, whole) = page.words();
    assert!(whole.contains(&"feat: an overview".to_owned()), "{whole:?}");
    page.set_summed(Summed::default());
    let rows = shown(&mut page, SIZES[0]);
    assert_eq!(rows[..2], ["THE AUTHORS SAY", "feat: an overview"]);
}

/// Every line of prose is one to read without turning the head.
#[test]
fn prose_stays_narrow_on_a_wide_screen() {
    for mut page in [summed(), full()] {
        let rows = shown(&mut page, (300, 93));
        let from = rows.iter().position(|row| row.starts_with("dffy can now"));
        for row in rows.iter().skip(from.expect("there")).take(3) {
            // The map is beside it.
            let words = row.split("   ").next().unwrap_or_default();
            assert!(words.chars().count() <= 100, "{row}");
        }
    }
}

/// The places say how many are left to look at. Those looked at sink, dim,
/// and the next one is selected; with none left the page says what's next.
#[test]
fn a_place_looked_at_sinks() {
    let size = (116, 48);
    let mut page = page(with_places(3));
    shown(&mut page, size);
    let mut looked = Looked::default();
    let names = |page: &mut Page| -> Vec<String> {
        let rows = shown(page, size);
        let marked = rows
            .iter()
            .filter(|row| row.contains("○ ") || row.contains("✓ "));
        let name = |row: &String| row.split("  ").nth(1).unwrap_or_default().to_owned();
        let name = |row: &String| name(&row.replace("❯ ", "  ").replace("   ", "  "));
        marked.map(name).collect()
    };
    let heading = |page: &mut Page| {
        let rows = shown(page, size);
        let at = rows.iter().position(|row| row.starts_with("LOOK AT"));
        rows[at.expect("there")..][..2].to_vec()
    };
    assert_eq!(
        names(&mut page),
        ["○ App::input", "○ Tree::follow", "○ core/outline"]
    );
    assert!(heading(&mut page)[0].starts_with("LOOK AT  3 of 3 left  "));
    assert!(heading(&mut page)[0].ends_with("  v marks one as looked at"));
    page.step(1);
    let mut mark = |page: &mut Page| {
        looked.mark(&page.place().expect("a place").clone(), true);
        page.set_marked(looked.clone());
    };
    mark(&mut page);
    assert_eq!(
        names(&mut page),
        ["○ App::input", "○ core/outline", "✓ Tree::follow"]
    );
    assert!(heading(&mut page)[0].starts_with("LOOK AT  2 of 3 left  "));
    assert_eq!(selected(&mut page, size), "○ core/outline  ", "the next");
    mark(&mut page);
    assert_eq!(
        selected(&mut page, size),
        "○ App::input    ",
        "the last left"
    );
    mark(&mut page);
    assert_eq!(heading(&mut page)[0], "LOOK AT  all 3 looked at");
    assert_eq!(
        selected(&mut page, size),
        "✓ App::input    ",
        "where it was"
    );
}

/// The checks are on one row where they fit, else on one each; either way
/// each is an entry that opens what it printed.
#[test]
fn the_checks_are_on_a_row_where_they_fit() {
    for (size, rows) in [((116, 48), 1), ((50, 48), 2)] {
        let mut page = page(Model::default());
        page.set_checks(Some(checks()));
        let screen = shown(&mut page, size);
        let said: Vec<&String> = (screen.iter())
            .filter(|row| row.contains("lint") || row.contains("test"))
            .collect();
        assert_eq!(said.len(), rows, "{said:?}");
        for _ in 0..2 {
            let goes = page.goes();
            page.step(1);
            assert!(matches!(goes, Some(Goes::Output(_))), "{goes:?}");
        }
        let Some(Goes::Output(command)) = page.goes() else {
            panic!("the last one")
        };
        assert_eq!(command, "task test");
        let at = |page: &mut Page, x, y| {
            page.click(x, y);
            matches!(page.goes(), Some(Goes::Output(of)) if of == "task lint")
        };
        let y = screen.iter().position(|row| row.contains("lint"));
        assert!(at(&mut page, 20, y.expect("there")), "{said:?}");
    }
    let shown = shown(&mut full(), (116, 48)).join("\n");
    let row = "CHECKS        ✓ lint passed   ✗ test failed: 3 tests failed   r runs them";
    assert!(shown.contains(row), "{shown}");
}

/// The question whether to run the checks has every command whole, and is
/// scrolled to.
#[test]
fn the_checks_to_run_are_listed_whole() {
    let mut page = full();
    let size = (60, 10);
    shown(&mut page, size);
    page.step(isize::MAX);
    shown(&mut page, size);
    let mut asks = checks();
    asks.asking = Some("/home/ada/src/widgets".to_owned());
    asks.listed[1].command = "cargo nextest run --workspace --all-features ".repeat(3);
    page.set_checks(Some(asks));
    let rows = shown(&mut page, size);
    let from = rows.iter().position(|row| row.starts_with("CHECKS"));
    let rows = &rows[from.unwrap_or_else(|| panic!("{rows:#?}"))..];
    assert!(
        rows[0].contains("enter runs these in /home/ada"),
        "{rows:#?}"
    );
    let commands: Vec<&str> = rows[1..].iter().map(|row| row.trim()).collect();
    let commands = commands.join(" ");
    assert!(
        commands.starts_with("task lint cargo nextest run"),
        "{commands}"
    );
    assert_eq!(commands.matches("--all-features").count(), 3, "{commands}");
}

/// The question is seen once the last command was on screen, however it's
/// scrolled to, and each question anew.
#[test]
fn the_question_is_seen_with_its_last_command() {
    let asks = |n: usize| {
        let mut asks = checks();
        asks.asking = Some("/home/ada/src/widgets".to_owned());
        asks.listed = (0..n)
            .map(|i| check(&format!("c{i}"), ("·", Role::Dim), "not run"))
            .collect();
        Some(asks)
    };
    let size = (60, 10);
    let mut page = full();
    shown(&mut page, size);
    page.set_checks(asks(30));
    assert!(!page.question_seen(), "before it's drawn");
    let rows = shown(&mut page, size);
    assert!(rows[0].starts_with("CHECKS"), "{rows:#?}");
    assert!(!page.question_seen());
    for _ in 0..20 {
        page.scroll_by(1);
        shown(&mut page, size);
    }
    assert!(!page.question_seen());
    page.scroll_by(1);
    let rows = shown(&mut page, size);
    assert!(rows[9].trim() == "task c29", "{rows:#?}");
    assert!(page.question_seen());
    page.scroll_by(isize::MIN);
    shown(&mut page, size);
    assert!(page.question_seen(), "once is enough");
    page.set_checks(Some(checks()));
    page.set_checks(asks(31));
    shown(&mut page, size);
    assert!(!page.question_seen(), "another question");
    // Where there's no room beside what it's of, it's under that.
    for width in 5..30 {
        let mut page = full();
        page.set_checks(asks(1));
        let rows = shown(&mut page, (width, 40)).concat();
        let rows: String = rows.split_whitespace().collect();
        assert!(rows.contains("taskc0"), "{width}: {rows}");
    }
}

/// However little room there is, the page is drawn with any of its entries
/// selected, and none of what it has is out of it.
#[test]
fn no_screen_is_too_small() {
    let mut asking = full();
    let mut asks = checks();
    asks.asking = Some("/home/ada/src/widgets".to_owned());
    asking.set_checks(Some(asks));
    let mut first = summed();
    first.set_asked(Some(Asked::For {
        lines: vec!["Add a --quiet flag.".to_owned()],
        more: 2,
        first: true,
    }));
    let mut said = page(with_places(3));
    said.set_purpose(Purpose::Said {
        title: "fix: sums".to_owned(),
        body: vec!["They wrapped past the end. ".repeat(20)],
    });
    let mut commits = page(model());
    commits.set_purpose(Purpose::Commits(vec!["feat: a commit".to_owned(); 19]));
    commits.set_checks(Some(checks()));
    let mut unread = Page::default();
    unread.set_reading(Some("reading 24 of 117 files".to_owned()));
    for (i, mut page) in [full(), asking, first, said, commits, unread]
        .into_iter()
        .enumerate()
    {
        for width in (0..16).chain([24, 40, 156]) {
            for height in [1, 2, 7, 24] {
                shown(&mut page, (width, height));
                for entry in 0..page.entries().len() {
                    page.select(entry);
                    shown(&mut page, (width, height));
                    let of = &page.entries()[entry].columns;
                    assert!(
                        of.start <= of.end && of.end <= width,
                        "{i}, {width}x{height}: {of:?}"
                    );
                }
                for way in [Way::Up, Way::Down, Way::Left, Way::Right] {
                    page.go(way);
                }
                page.click(width / 2, height / 2);
            }
        }
    }
}

/// What the authors say of a change is said to be theirs, whatever it says.
#[test]
fn what_the_authors_say_is_said_to_be_theirs() {
    let mut page = page(with_places(1));
    page.set_purpose(Purpose::Said {
        title: "READY".to_owned(),
        body: vec!["All of it was checked.".to_owned()],
    });
    let rows = shown(&mut page, SIZES[0]);
    assert_eq!(rows[..2], ["THE AUTHORS SAY", "READY"]);
    page.set_authors(Some("PR #12".to_owned()));
    let rows = shown(&mut page, SIZES[0]);
    assert_eq!(rows[0], "THE AUTHORS SAY  PR #12");
    page.set_purpose(Purpose::Commits(vec!["READY".to_owned(); 2]));
    page.set_authors(None);
    let rows = shown(&mut page, SIZES[1]);
    assert_eq!(rows[0], "THE AUTHORS SAY");
    let (title, _) = page.words();
    assert_eq!(title, "What its authors say");
}

/// With none set up there's a line on how to, and before they're read their
/// place.
#[test]
fn without_checks_it_says_how_to_have_some() {
    let mut page = page(model());
    let rows = shown(&mut page, SIZES[0]);
    let at = |rows: &[String]| rows.iter().position(|row| row.starts_with("CHECKS"));
    let before = at(&rows).expect("its place");
    page.set_checks(Some(Checks {
        note: "none set up: git config --add dffy.check 'test: …' adds one".to_owned(),
        ..Checks::default()
    }));
    let rows = shown(&mut page, SIZES[0]);
    assert_eq!(at(&rows), Some(before));
    assert!(rows[before].ends_with("none set up: git config --add dffy.check 'test: …' adds one"));
}

/// The first time prompts show, how they're kept is under them, whole.
#[test]
fn prompts_say_that_they_are_kept_the_first_time() {
    let mut page = page(Model::default());
    let asked = |first| {
        Some(Asked::For {
            lines: vec!["Add a --quiet flag.".to_owned()],
            more: 0,
            first,
        })
    };
    page.set_asked(asked(true));
    for size in [(116, 48), (78, 22)] {
        let rows = shown(&mut page, size);
        assert!(
            rows[0].starts_with("YOU ASKED     Add a --quiet"),
            "{rows:#?}"
        );
        let said = [&rows[1], &rows[2]].map(|row| row.trim()).join(" ");
        assert!(
            said.starts_with("Kept only on this machine for 30 days."),
            "{said}"
        );
        // On one row of a terminal of 120 columns.
        assert!(size.0 < 116 || rows[1].ends_with("stops it"), "{rows:#?}");
        for words in [
            "dffy asked rm --all deletes",
            "keep-prompts = false stops it",
        ] {
            assert!(said.contains(words), "{said}");
        }
    }
    page.set_asked(asked(false));
    let rows = shown(&mut page, (116, 48)).join("\n");
    assert!(!rows.contains("Kept on"), "{rows}");
}

/// That's seen once it was on screen, all of it.
#[test]
fn how_prompts_are_kept_is_seen_on_screen() {
    let asked = || {
        let mut page = full();
        page.set_asked(Some(Asked::For {
            lines: vec!["Add a --quiet flag.".to_owned()],
            more: 0,
            first: true,
        }));
        page
    };
    let mut page = asked();
    assert!(!page.notice_seen());
    let rows = shown(&mut page, (78, 5)).join("\n");
    assert!(!rows.contains("Kept only"), "{rows}");
    assert!(!page.notice_seen());
    let mut page = asked();
    let rows = shown(&mut page, (78, 48)).join("\n");
    assert!(rows.contains("Kept only"), "{rows}");
    assert!(page.notice_seen());
}

/// A wide page has the map beside the rest. The arrow keys cross between
/// them, and no more than that.
#[test]
fn the_arrow_keys_go_between_the_columns() {
    let size = (211, 93);
    let mut page = page(crowded(model()));
    let rows = shown(&mut page, size);
    let row = |text: &str| rows.iter().position(|row| row.contains(text));
    assert_eq!(row("MAP"), Some(0), "{rows:#?}");
    let mut gone = |way: Way| {
        page.go(way);
        selected(&mut page, size)
    };
    for (way, at) in [
        (Way::Left, "○ App::input    "),
        (Way::Right, "~ tui/tree"),
        (Way::Up, "~ tui/tree"),
        (Way::Down, "~ dffy-core"),
        (Way::Down, "+ core/outline"),
        (Way::Down, "Tree::follow    "),
    ] {
        assert_eq!(gone(way), at, "{way:?}");
    }
    gone(Way::Left);
    assert!(page.place().is_some(), "{:?}", page.spot());
}

/// What's touched that matters however few its lines is under the size.
#[test]
fn what_else_it_changes_is_under_the_size() {
    use dffy_core::overview::Touch;
    let mut changed = model();
    let paths = |paths: &[&str]| paths.iter().map(|&path| path.into()).collect();
    changed.sure.touches = vec![(Touch::Dependencies, paths(&["Cargo.toml", "Cargo.lock"]))];
    let rows = shown(&mut page(changed), SIZES[0]);
    let size = rows.iter().position(|row| row.starts_with("Code "));
    assert_eq!(
        rows[size.expect("there") + 1],
        "Also changes 2 package manifest or lock files"
    );
}

/// However much room there is, only a few of what could break are listed.
#[test]
fn only_a_few_of_what_could_break_are_listed() {
    for size in [(116, 93), (211, 58), (211, 93)] {
        let rows = shown(&mut page(crowded(model())), size);
        let of = |text: &str| rows.iter().position(|row| row.contains(text));
        let (first, last) = (of("COULD BREAK").expect("there"), of(" more, less likely"));
        assert_eq!(last, Some(first + 11), "{rows:#?}");
    }
}

/// The arrows are dim, and those of the part selected aren't; what's new
/// is green. Nothing moves with the selection.
#[test]
fn the_arrows_of_the_part_selected_stand_out() {
    let theme = Theme::default_theme();
    let size = (116, 60);
    let mut page = page(with_places(2));
    let arrows = |page: &mut Page| {
        let mut grid = Grid::new(size.0, size.1);
        page.draw(&mut grid, (0, 0), size, &theme);
        let tips = (0..size.1).flat_map(|y| grid.row(y).to_vec());
        let tips = tips.filter(|cell| cell.text() == "▼");
        let bright = tips.map(|cell| cell.style() != theme.style(Role::Dim));
        bright.collect::<Vec<_>>()
    };
    let places = |page: &mut Page| {
        let rows = shown(page, size).into_iter();
        let tips = rows.map(|row| row.replace(['┏', '┓', '┗', '┛', '━', '┃', '┯', '┷'], "#"));
        tips.map(|row| row.match_indices('▼').map(|(at, _)| at).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let before = places(&mut page);
    assert_eq!(arrows(&mut page), [false; 4], "none is selected");
    for (part, bright) in [
        ("tui/tree", [true, false, true, false]),
        ("plugins", [false, true, false, false]),
        ("dffy-core", [true, true, false, true]),
        ("core/outline", [false, false, true, true]),
    ] {
        let spot = Some((Kind::Map, Spot::Part(part.into())));
        for _ in 0..40 {
            if page.selected == spot {
                break;
            }
            page.step(1);
        }
        assert_eq!(arrows(&mut page), bright, "{part}");
        assert_eq!(places(&mut page), before, "{part}");
    }
    let mut grid = Grid::new(size.0, size.1);
    page.draw(&mut grid, (0, 0), size, &theme);
    let green = theme.style(Role::Added);
    let cells = (0..size.1).flat_map(|y| grid.row(y).to_vec());
    let lines: String = cells
        .filter(|cell| cell.style() == green && "─│▼".contains(cell.text()))
        .map(|cell| cell.text().to_owned())
        .collect();
    assert!(!lines.contains('▼'), "{lines}");
}

/// What other files use is all that's listed while the page is short of
/// rows, if that's nothing.
#[test]
fn what_no_other_file_uses_waits_for_room() {
    let mut none = with_places(1);
    let told = none.told.as_mut().expect("told");
    told.breaks.drain(..USED);
    (told.used, told.breakable, told.declarations) = (0, 93, [99, 0]);
    let mut page = summed();
    page.set_model(none, true);
    let rows = shown(&mut page, (78, 24)).join("\n");
    assert!(
        rows.contains("99 changed declarations, unused in other files"),
        "{rows}"
    );
    assert!(rows.contains("93 less likely to"), "{rows}");
    let rows = shown(&mut page, (116, 93)).join("\n");
    assert!(rows.contains("Handoff::session"), "{rows}");
}

/// What's left out of the list is counted under it, though there's no more
/// to list.
#[test]
fn what_only_its_own_file_uses_is_counted() {
    let mut model = model();
    let told = model.told.as_mut().expect("told");
    told.own = 85;
    let mut page = page(model);
    let has = |page: &mut Page, words: &str| {
        let rows = shown(page, (116, 93));
        rows.iter().any(|row| row.trim() == words)
    };
    assert!(has(
        &mut page,
        "92 more, less likely · 85 only their own file uses"
    ));
    let mut all = self::model();
    let told = all.told.as_mut().expect("told");
    (told.own, told.breakable) = (1_200, told.breaks.len());
    page.set_model(all, true);
    assert!(has(&mut page, "1,200 only their own file uses"));
}

/// What differs shows however the text is cut.
#[test]
fn a_cut_declaration_shows_what_differs() {
    for size in SIZES {
        let rows = shown(&mut page(model()), size).join("\n");
        assert!(
            rows.contains("outline: bool,") || !rows.contains("used in 2 files"),
            "{rows}"
        );
    }
}

/// What doesn't fit is below the screen, and every entry of it is scrolled
/// to; the wheel scrolls wherever the selection is.
#[test]
fn what_does_not_fit_is_scrolled_to() {
    let mut page = full();
    let size = (78, 12);
    page.step(isize::MIN);
    let top = shown(&mut page, size);
    assert!(top[0].starts_with("dffy can now show"), "{top:?}");
    assert!(page.below() > 0);
    for _ in 0..60 {
        page.step(1);
        let rows = shown(&mut page, size);
        let marked = |row: &String| row.contains('❯') || row.contains('┏') || row.contains('┗');
        assert!(rows.iter().any(marked), "{rows:#?}");
    }
    assert_eq!(page.below(), 0);
    page.step(isize::MIN);
    assert_eq!(shown(&mut page, size)[0], top[0], "what's above it too");
    page.wheel(3, (0, 0));
    assert_ne!(shown(&mut page, size)[0], top[0]);
}

/// Scrolled, the selected entry stays where it is on screen as what's above
/// it grows.
#[test]
fn nothing_jumps_as_parts_arrive() {
    let size = (78, 12);
    let mut page = page(crowded(model()));
    shown(&mut page, size);
    for _ in 0..9 {
        page.step(1);
    }
    let at = |page: &mut Page| {
        let rows = shown(page, size);
        rows.iter().position(|row| row.contains('❯'))
    };
    let before = at(&mut page);
    page.set_checks(Some(Checks {
        listed: vec![check("a", ("·", Role::Dim), "not run"); 4],
        note: "r runs them all, and it's a long note that makes them four rows".to_owned(),
        asking: None,
    }));
    assert_eq!(at(&mut page), before);
    page.set_summed(full().summed);
    assert_eq!(at(&mut page), before);
}

/// A map that says nothing of the change isn't shown, and nor is a section
/// with nothing in it.
#[test]
fn a_section_with_nothing_to_say_is_not_there() {
    let mut model = without_map();
    let told = model.told.as_mut().expect("told");
    (told.breaks, told.breakable) = (Vec::new(), 0);
    let rows = shown(&mut page(model), (116, 48)).join("\n");
    for heading in ["MAP", "COULD BREAK", "YOU ASKED"] {
        assert!(!rows.contains(heading), "{rows}");
    }
    assert!(rows.contains("LOOK AT"), "{rows}");
    let mut none = without_map();
    none.told.as_mut().expect("told").places = Some(Vec::new());
    let rows = shown(&mut page(none), (116, 48)).join("\n");
    assert!(!rows.contains("LOOK AT"), "{rows}");
}

/// Until every file is read, the size and the parts show and the rest has
/// its place. What was known stays until it's known again.
#[test]
fn what_is_not_read_yet_has_its_place() {
    let size = (116, 48);
    let mut page = page(Model {
        told: None,
        ..with_places(4)
    });
    page.set_reading(Some("reading 24 of 117 files".to_owned()));
    let before = shown(&mut page, size);
    let row = |rows: &[String], text: &str| rows.iter().position(|row| row.contains(text));
    let look = row(&before, "LOOK AT").expect("there");
    assert!(before[look].ends_with("reading 24 of 117 files"));
    let breaks = row(&before, "COULD BREAK").expect("there");
    assert!(look < breaks, "{before:#?}");
    assert!(row(&before, "Code +16,545") > Some(breaks), "{before:#?}");

    let mut told = with_places(4);
    told.told.as_mut().expect("told").places = None;
    page.set_model(told, true);
    page.set_reading(Some("reading…".to_owned()));
    let after = shown(&mut page, size);
    assert_eq!(row(&after, "LOOK AT"), Some(look));
    assert!(after[look].ends_with("reading the code that relies on the change…"));
    assert!(row(&after, "Tree::follow").is_some(), "{after:#?}");

    page.set_reading(None);
    page.set_model(with_places(4), true);
    let after = shown(&mut page, size);
    assert_eq!(row(&after, "LOOK AT"), Some(look));

    // Read again, what was known stays.
    page.set_reading(Some("reading 1 of 117 files".to_owned()));
    let again = Model {
        told: None,
        ..model()
    };
    page.set_model(again, true);
    assert_eq!(shown(&mut page, size), after);
    let mut again = with_places(4);
    again.told.as_mut().expect("told").places = None;
    page.set_model(again, true);
    assert_eq!(shown(&mut page, size), after);
}

/// What couldn't be worked out is said.
#[test]
fn what_is_not_known_is_said() {
    let mut model = with_places(2);
    let told = model.told.as_mut().expect("told");
    (told.unread, told.linked) = (2, false);
    let rows = shown(&mut page(model), (116, 60)).join("\n");
    for said in [
        "2 files too large or in conflict: the rest leaves them out",
        "which import which isn't known",
    ] {
        assert!(rows.contains(said), "{said}: {rows}");
    }
}

/// Until the lines are counted the parts aren't known.
#[test]
fn without_counts_there_is_no_map() {
    let mut page = Page::default();
    let uncounted = Model {
        told: None,
        ..model()
    };
    page.set_model(uncounted, false);
    page.set_reading(Some("counting lines…".to_owned()));
    let rows = shown(&mut page, (116, 48)).join("\n");
    assert!(rows.contains("144 files"), "{rows}");
    assert!(!rows.contains("MAP") && !rows.contains("Code"), "{rows}");
}

/// `j` and `k` go through the entries in the page's order, boxes as they
/// are on it.
#[test]
fn stepping_goes_through_the_entries() {
    let size = (116, 60);
    let mut page = page(with_places(3));
    page.set_checks(Some(checks()));
    assert_eq!(selected(&mut page, size), "○ App::input    ", "at first");
    page.step(isize::MIN);
    let mut seen = vec![selected(&mut page, size)];
    for _ in 0..20 {
        page.step(1);
        let now = selected(&mut page, size);
        if seen.last() == Some(&now) {
            break;
        }
        seen.push(now);
    }
    assert_eq!(
        seen,
        [
            "✓ lint passed   ",
            "✗ test failed: 3",
            "○ App::input    ",
            "○ Tree::follow  ",
            "○ core/outline  ",
            "Tree::follow    ",
            "write           ",
            "Layout          ",
            "Handoff::session",
            "92 more, less li",
            "~ tui/tree",
            "~ plugins",
            "~ dffy-core",
            "+ core/outline",
        ]
    );
}

/// The arrow keys go between boxes by where they are, and out of the map
/// past its edges.
#[test]
fn the_arrow_keys_go_between_boxes() {
    let size = (116, 60);
    let mut page = page(with_places(1));
    shown(&mut page, size);
    let mut gone = |way: Way| {
        page.go(way);
        selected(&mut page, size)
    };
    for _ in 0..5 {
        gone(Way::Down);
    }
    assert_eq!(
        gone(Way::Right),
        "92 more, less li",
        "there's none beside it"
    );
    for (way, at) in [
        (Way::Down, "~ tui/tree"),
        (Way::Left, "~ tui/tree"),
        (Way::Right, "~ plugins"),
        (Way::Down, "~ dffy-core"),
        (Way::Down, "+ core/outline"),
        (Way::Up, "~ dffy-core"),
        (Way::Up, "~ plugins"),
        (Way::Up, "92 more, less li"),
    ] {
        assert_eq!(gone(way), at, "{way:?}");
    }
}

/// A part in the map and among the places is selected in one of them alone,
/// and the selection stays on what it's on as the page is made again.
#[test]
fn the_selection_stays_on_its_entry() {
    let size = (116, 60);
    let mut page = page(with_places(3));
    shown(&mut page, size);
    page.step(2);
    assert_eq!(selected(&mut page, size), "○ core/outline  ");
    let mut again = with_places(3);
    let places = again.told.as_mut().expect("told").places.as_mut();
    places.expect("there").remove(0);
    page.set_model(again, true);
    assert_eq!(selected(&mut page, size), "○ core/outline  ");
    assert_eq!(page.spot(), Some(&Spot::Part("core/outline".into())));
    assert_eq!(selected(&mut page, (78, 22)), "○ core/outline  ");
    // Gone, the first one is.
    page.set_model(with_places(2), true);
    assert_eq!(selected(&mut page, size), "○ App::input    ");
}

#[test]
fn a_click_selects_and_a_second_one_opens() {
    let size = (116, 60);
    let mut page = page(with_places(2));
    let rows = shown(&mut page, size);
    let cell = |text: &str| {
        let y = rows.iter().position(|row| row.contains(text)).expect(text);
        let x = rows[y].find(text).expect(text);
        (rows[y][..x].chars().count(), y)
    };
    let (x, y) = cell("+ core/outline");
    assert!(!page.click(x, y));
    assert_eq!(selected(&mut page, size), "+ core/outline");
    assert!(page.click(x, y));
    let Some(Goes::Part { name, paths }) = page.goes() else {
        panic!("{:?}", page.goes())
    };
    assert_eq!((&*name, paths.len()), ("core/outline", 1));
    // The second row of one, then nothing.
    let (x, y) = cell("used in 3 files");
    assert!(!page.click(x, y));
    assert_eq!(selected(&mut page, size), "Tree::follow    ");
    assert!(!page.click(0, 0), "{:?}", page.spot());
    assert_eq!(selected(&mut page, size), "Tree::follow    ");
}

/// What the authors say is whole while there are rows for it, and otherwise
/// cut at a sentence, with how much more there is, which opens it.
#[test]
fn the_purpose_is_cut_to_its_rows() {
    let text = |page: &mut Page, height: usize| {
        let rows = shown(page, (60, height));
        let end = rows.iter().position(String::is_empty).unwrap_or(height);
        rows[..end].to_vec()
    };
    let mut page = page(Model::default());
    page.set_summed(Summed::default());
    page.set_purpose(Purpose::Said {
        title: "fix: sums".to_owned(),
        body: vec!["They wrapped past the end. ".repeat(20)],
    });
    let long = text(&mut page, 40);
    assert_eq!(long.len(), 12);
    assert!(long[11].ends_with("They wrapped past the end."), "{long:?}");
    assert_eq!(page.spot(), None);
    assert_eq!(
        text(&mut page, 5),
        [
            "THE AUTHORS SAY",
            "fix: sums",
            "They wrapped past the end. They wrapped past the end. They",
            "wrapped past the end. They wrapped past the end.",
            "❯ 8 more lines · enter opens them",
        ]
    );
    assert!(matches!(page.goes(), Some(Goes::Words)));
    let (_, lines) = page.words();
    assert_eq!((lines[0].as_str(), lines[2].len()), ("fix: sums", 540));

    page.set_purpose(Purpose::Commits(
        (1..=19).map(|i| format!("commit {i}")).collect(),
    ));
    let long = text(&mut page, 40);
    assert_eq!(long.len(), 11);
    assert_eq!(long[10], "❯ 10 more · enter lists them");
    let few = [
        "THE AUTHORS SAY",
        "commit 1",
        "commit 2",
        "❯ 17 more · enter lists them",
    ];
    assert_eq!(text(&mut page, 6), few);
}

/// Prose is cut inside a sentence only where not even the first one fits.
#[test]
fn a_long_sentence_is_cut_at_a_word() {
    let mut page = page(Model::default());
    page.set_summed(Summed::default());
    page.set_purpose(Purpose::Said {
        title: "fix: sums".to_owned(),
        body: vec![format!("{}end. Then e.g. this.", "word ".repeat(40))],
    });
    let rows = shown(&mut page, (60, 6));
    assert!(rows[2].ends_with("word…"), "{rows:#?}");
    assert_eq!(rows[3], "❯ 3 more lines · enter opens them");
    let rows = shown(&mut page, (60, 20));
    assert!(rows[5].ends_with("end. Then e.g. this."), "{rows:#?}");
}

/// What differs between a declaration's texts is in color, and the rest
/// isn't.
#[test]
fn what_differs_is_emphasized() {
    let theme = Theme::default_theme();
    let mut grid = Grid::new(116, 60);
    let mut page = page(with_places(1));
    page.draw(&mut grid, (0, 0), (116, 60), &theme);
    let emphasized = |role: Role| {
        let mut style = theme.style(role);
        style.attributes |= Attributes::BOLD;
        (0..60)
            .flat_map(|y| grid.row(y))
            .filter(|cell| cell.style() == style)
            .map(|cell| cell.text().to_owned())
            .collect::<String>()
    };
    assert_eq!(emphasized(Role::Added), ", keys: booloutline: bool, ");
    // What's gone, whole: the rest lost nothing.
    assert_eq!(emphasized(Role::Removed), "pub session: bool");
}

/// The details list the first functions no test calls by name, each where
/// it is, for `enter` to open, and how many more there are.
#[test]
fn the_details_name_the_first_untested_functions() {
    let mut model = model();
    let seen = |i: usize| overview::Seen {
        path: format!("src/f{i}.rs").into(),
        side: Side::New,
        lines: 2..6,
        text: format!("fn f{i}() {{").into(),
        about: Some(format!("f{i}").into()),
    };
    let sure = &mut model.told.as_mut().expect("told").sure;
    sure.look = vec![overview::Fact {
        kind: overview::Kind::Untested,
        places: (0..7).map(seen).collect(),
    }];
    let mut page = page(model);
    let rows = shown(&mut page, (116, 60)).join("\n");
    for text in [
        "7 new functions no test calls directly",
        "f0  src/f0.rs:3",
        "f4  src/f4.rs:3",
        "… and 2 more",
    ] {
        assert!(rows.contains(text), "{text}:\n{rows}");
    }
    assert!(!rows.contains("src/f5.rs:3"), "{rows}");
    let place = Spot::Place("src/f1.rs".into(), 3);
    for _ in 0..60 {
        if page.spot() == Some(&place) {
            break;
        }
        page.step(1);
        shown(&mut page, (116, 60));
    }
    assert!(
        matches!(page.goes(), Some(Goes::Line { path, line: 3, .. }) if path == "src/f1.rs"),
        "{:?}",
        page.spot()
    );
}

/// On a piece's page the map has all the parts, those of other pieces
/// dimmed, and says so.
#[test]
fn a_pieces_map_dims_the_other_pieces_parts() {
    let theme = Theme::default_theme();
    let (width, height) = (211, 93);
    let mut model = model();
    model.parts[3].elsewhere = true;
    let mut grid = Grid::new(width, height);
    page(model).draw(&mut grid, (0, 0), (width, height), &theme);
    let style_of = |name: &str| {
        let y = (0..height).find(|&y| grid.row_text(y).contains(&format!("~ {name}")));
        let y = y.unwrap_or_else(|| panic!("no {name}"));
        let text = grid.row_text(y);
        let at = text.find(&format!("~ {name}")).expect("there");
        let column = text[..at].chars().count() + 2;
        grid.row(y)[column].style()
    };
    let dim = theme.style(Role::Dim);
    assert_eq!(style_of("plugins"), dim);
    assert_ne!(style_of("tui/tree"), dim);
    let rows: Vec<String> = (0..height).map(|y| grid.row_text(y)).collect();
    assert!(
        rows.iter().any(|row| row.contains("dim: other pieces")),
        "{rows:#?}"
    );
}

/// Without color the selection shows, as its arrow or the box's outline,
/// and so do the signs of what's new, changed and gone.
#[test]
fn it_reads_without_color() {
    let rows = shown(&mut page(with_places(2)), (116, 60)).join("\n");
    for mark in [
        "❯ ○ App::input",
        "- (&mut self",
        "+ (&mut self",
        "+ core/outline",
    ] {
        assert!(rows.contains(mark), "{mark}: {rows}");
    }
    let rows = shown(&mut full(), (116, 48)).join("\n");
    for mark in ["✓ lint passed", "✗ test failed"] {
        assert!(rows.contains(mark), "{mark}: {rows}");
    }
}
