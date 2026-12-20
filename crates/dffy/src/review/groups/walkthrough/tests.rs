use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use dffy_core::diff::{Options, Text, hunks};
use dffy_core::document::Lines;
use dffy_core::git::{ChangeSet, FileChange, FileDiff, Status};
use dffy_core::outline::{Group as Kind, Outline};
use proptest::prelude::*;

use super::super::entries;
use super::super::owners::lines_of;
use super::super::sorted::{Changed, OnPage, Part, Sorted, Unsaid, left_words};
use super::files::Files;
use super::*;
use crate::plugin::json;

const OLD: &str = "\
use a;

fn find() {
    1;
    2;
    3;
}

fn other() {
    1;
}
";
const NEW: &str = "\
use b;

fn find() {
    10;
    20;
    30;
}

fn other() {
    10;
}
";

fn diff(path: &str, old: &str, new: &str) -> FileDiff {
    let [old, new] = [old, new].map(|text| Text::new(text.as_bytes().to_vec()));
    FileDiff {
        change: FileChange {
            path: path.into(),
            status: Status::Modified,
            old: None,
            new: None,
            staging: None,
        },
        hunks: hunks(&old, &new, &Options::default()),
        old,
        new,
        binary: false,
        too_large: false,
        note: None,
    }
}

fn changed(diff: &FileDiff) -> Changed {
    let outline = Outline::of(diff, crate::grammars()).expect("outlines");
    Changed {
        file: 0,
        entries: entries(diff, &outline).into(),
        outline: Some(Arc::new(outline)),
    }
}

/// A walkthrough with these pages, each the JSON of its changes, written on
/// `diffs`. What `diffs` don't have of them is left out.
fn written(pages: &[&str], diffs: &[FileDiff]) -> Walkthrough {
    let pages: Vec<String> = (pages.iter().enumerate())
        .map(|(i, changes)| {
            format!(r#"{{"title":"Page {i}","line":"L.","text":"T.","changes":[{changes}]}}"#)
        })
        .collect();
    let given = format!(r#"{{"what":"W.","pages":[{}]}}"#, pages.join(","));
    let value = json::parse(given.as_bytes()).expect("JSON");
    let (mut out, problems) = given::parse(&value);
    assert_eq!(problems.len(), 0, "{problems:?}");
    let files = files(diffs);
    for page in &mut out.pages {
        files.settle(Arc::make_mut(page));
    }
    out
}

fn files(diffs: &[FileDiff]) -> Files<'_> {
    let by_path = |diff| (FileDiff::clone(diff).change.path, Cow::Borrowed(diff));
    Files {
        changed: diffs.iter().map(changed).collect(),
        diffs: diffs.iter().map(by_path).collect(),
        renamed: HashMap::new(),
        unlisted: Box::new(|path| {
            (path == "beside.rs").then(|| Text::new(b"fn near() {}\nfn far() {}\n".to_vec()))
        }),
    }
}

/// `diffs`' changes on the pages of `walkthrough`.
fn sorted(walkthrough: &Walkthrough, diffs: &[FileDiff]) -> Sorted {
    files(diffs).sorted(walkthrough)
}

/// Keeps `given` for the diff of `revs`, as claude's. A page that names what
/// isn't in the diff is kept as it is, as one of a diff before would be.
pub(crate) fn keep(repo: &Repo, revs: &[&str], given: &str) {
    let value = json::parse(given.as_bytes()).expect("JSON");
    let mut walkthrough = given::read(&value).expect("a walkthrough");
    (walkthrough.agent, walkthrough.at) = ("claude".to_owned(), "2026-11-17T10:00:00Z".to_owned());
    let revisions = Revisions {
        revs: revs.iter().map(|&rev| rev.to_owned()).collect(),
        ..Revisions::default()
    };
    let spec = repo.resolve_revisions(&revisions).expect("resolves");
    let mut diffs = Vec::new();
    ChangeSet::new(repo.clone(), spec, revisions.clone(), &[], false)
        .enumerate(|change| {
            diffs.push(repo.file_diff(change, &Options::default()).expect("reads"));
            std::ops::ControlFlow::Continue(())
        })
        .expect("lists");
    let files = Files {
        unlisted: Box::new(command::unlisted(repo, spec.snapshots(false))),
        ..files(&diffs)
    };
    for page in &mut walkthrough.pages {
        let mut found = Page::clone(page);
        if files.settle(&mut found).is_empty() {
            *page = Arc::new(found);
        }
    }
    let of = Of::new(repo, (&revisions, false), None);
    of.keep(&walkthrough).expect("kept");
}

/// Each page's changes in `diffs`, then those on none, under what they are if
/// there's nothing in them to read, each its id with its new lines when it's
/// some of them, and `!` when it's other code since.
fn shape(walkthrough: &Walkthrough, diffs: &[FileDiff]) -> Vec<(String, Vec<String>)> {
    let sorted = sorted(walkthrough, diffs);
    let said = |part: &Part| {
        let lines = part.lines.as_ref().map_or(String::new(), |lines| {
            let on = |line: &usize| lines.contains(Side::New, *line);
            let on: Vec<String> = (0..40)
                .filter(on)
                .map(|line| (line + 1).to_string())
                .collect();
            format!(" {}", on.join(","))
        });
        let changed = if part.changed { "!" } else { "" };
        format!("{}{lines}{changed}", part.change().id)
    };
    let mut out: Vec<(String, Vec<String>)> = (sorted.pages().iter())
        .map(|on| (on.page.title.clone(), on.parts.iter().map(said).collect()))
        .collect();
    let rest = sorted.rest().iter().map(said);
    let unsaid = sorted.unsaid().filter(|unsaid| unsaid.alone);
    let name = unsaid.map_or_else(|| "rest".to_owned(), Unsaid::words);
    out.push((name, rest.collect()));
    out
}

fn expect(of: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    let owned = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
    of.iter()
        .map(|(page, ids)| ((*page).to_owned(), owned(ids)))
        .collect()
}

/// A page holds what it names in its own order: a definition, some lines of
/// one, a file. A change may be on two. What none names is left down to
/// its lines.
#[test]
fn what_no_page_names_is_left_down_to_its_lines() {
    let diffs = [diff("a.rs", OLD, NEW), diff("b.txt", "a\n", "b\n")];
    let of = written(
        &[
            r#"{"path":"b.txt"},{"path":"a.rs","start":4,"end":5}"#,
            r#"{"path":"a.rs","id":"function:other"},{"path":"b.txt"}"#,
        ],
        &diffs,
    );
    assert_eq!(
        shape(&of, &diffs),
        expect(&[
            ("Page 0", &["file", "function:find 4,5"]),
            ("Page 1", &["function:other", "file"]),
            ("rest", &["function:find 6"]),
        ])
    );
}

/// A file whose diff the writer wasn't given, as it may hold secrets, is as it
/// was written on until it changes, named by itself or with its folder.
#[test]
fn a_file_without_its_diff_is_as_it_was() {
    let diffs = [diff("src/a.rs", OLD, NEW)];
    let given = r#"{"path":"src/a.rs"}"#;
    let mut of = written(&[given, r#"{"path":"src/"}"#], &diffs);
    let withheld = Files {
        diffs: HashMap::new(),
        ..files(&diffs)
    };
    for page in &mut of.pages {
        assert_eq!(withheld.settle(Arc::make_mut(page)), [""; 0]);
    }
    let whole = expect(&[("Page 0", &["file"]), ("Page 1", &["file"]), ("rest", &[])]);
    assert_eq!(shape(&of, &diffs), whole);
    let edited = [diff("src/a.rs", OLD, &NEW.replace("30", "31"))];
    let changed = expect(&[
        ("Page 0", &["file!"]),
        ("Page 1", &["file!"]),
        ("rest", &[]),
    ]);
    assert_eq!(shape(&of, &edited), changed);
}

/// A page that names all of a file and something in it has that apart, and
/// by the file's name the rest. Another page has the file whole.
#[test]
fn a_file_named_beside_its_parts_is_the_rest_of_it() {
    let diffs = [diff("a.rs", OLD, NEW)];
    let of = written(
        &[
            r#"{"path":"a.rs"},{"path":"a.rs","id":"function:find"},{"path":"a.rs","start":10,"end":10}"#,
            r#"{"path":"a.rs"}"#,
            r#"{"path":"a.rs"},{"path":"a.rs","id":"function:find"},{"path":"a.rs","id":"function:other"},{"path":"a.rs","id":"outside"}"#,
        ],
        &diffs,
    );
    assert_eq!(
        shape(&of, &diffs),
        expect(&[
            ("Page 0", &["file 1", "function:find", "function:other"]),
            ("Page 1", &["file"]),
            ("Page 2", &["function:find", "function:other", "outside"]),
            ("rest", &[]),
        ])
    );
    let names: Vec<usize> = (sorted(&of, &diffs).pages().iter())
        .map(|on| on.names)
        .collect();
    assert_eq!(names, [3, 1, 4], "each names something there is");
}

/// A folder names every file that changes in it, at any depth, but for what
/// its page names besides. A file that changes there later is on the page.
#[test]
fn a_folder_names_what_changes_in_it() {
    let diffs = [
        diff("web/a.rs", OLD, NEW),
        diff("web/deep/b.txt", "a\n", "b\n"),
        diff("webs/c.txt", "a\n", "b\n"),
    ];
    let of = written(
        &[r#"{"path":"web/a.rs","id":"function:find"},{"path":"web/"}"#],
        &diffs,
    );
    assert_eq!(
        shape(&of, &diffs),
        expect(&[
            ("Page 0", &["function:find", "file 1,10", "file"]),
            ("rest", &["file"]),
        ])
    );
    let later = [
        diff("web/a.rs", OLD, NEW),
        diff("web/deep/b.txt", "a\n", "c\n"),
        diff("web/new.txt", "", "new\n"),
    ];
    assert_eq!(
        shape(&of, &later)[0].1,
        ["function:find", "file 1,10", "file!", "file!"]
    );
}

/// Code that the change leaves alone is beside a page's changes, at its line
/// now, and covers none of it.
#[test]
fn unchanged_code_is_beside_a_pages_changes() {
    let diffs = [diff("a.rs", OLD, NEW)];
    let beside = r#"{"path":"a.rs","id":"function:other"},{"path":"a.rs","start":3,"end":3,"unchanged":true},{"path":"beside.rs","start":2,"end":2,"unchanged":true}"#;
    let of = written(&[beside], &diffs);
    let edited = format!("// Above.\n// It.\n{NEW}");
    let now = [diff("a.rs", OLD, &edited)];
    let sorted = sorted(&of, &now);
    let [OnPage { beside, names, .. }] = sorted.pages() else {
        panic!("{sorted:?}");
    };
    assert_eq!(*names, 1, "of what changes");
    let at: Vec<_> = (beside.iter())
        .map(|of| (of.path.to_string(), of.line, of.lines))
        .collect();
    assert_eq!(
        at,
        [("a.rs".to_owned(), 4, 1), ("beside.rs".to_owned(), 1, 1)]
    );
    assert_eq!(shape(&of, &diffs)[1].1, ["function:find"]);
}

/// A page taken over from an earlier run is of the code it was written of,
/// where that is now, and not of what's at its old lines.
#[test]
fn a_page_settled_again_stays_on_its_code() {
    let given =
        r#"{"path":"a.rs","start":5,"end":5},{"path":"a.rs","start":3,"end":3,"unchanged":true}"#;
    let mut of = written(&[given], &[diff("a.rs", OLD, NEW)]);
    let above = "// 1.\n// 2.\n// 3.\n// 4.\n// 5.\n// 6.\n";
    let now = [diff(
        "a.rs",
        &format!("{above}{OLD}"),
        &format!("{above}{NEW}"),
    )];
    assert_eq!(files(&now).settle(Arc::make_mut(&mut of.pages[0])).len(), 0);
    let words: Vec<String> = of.pages[0].changes.iter().map(Name::words).collect();
    assert_eq!(
        words,
        ["lines 11-11 of a.rs", "unchanged lines 9-9 of a.rs"]
    );
    assert_eq!(shape(&of, &now)[0].1, ["function:find 11"]);
}

/// What no page names is said by what kind of file it's in, the code first.
#[test]
fn what_is_left_is_said_by_kind() {
    use Kind::{Code, Docs, Other, Tests};
    for (kinds, words) in [
        (
            &[Other, Tests, Code, Tests, Docs, Other][..],
            "1 code file · 2 of tests · 1 of docs · 2 others",
        ),
        (&[Code, Code, Other], "2 code files · 1 other"),
        (&[Tests, Other, Docs], "only tests, docs and other files"),
        (&[Tests, Tests], "only tests"),
        (&[], ""),
    ] {
        assert_eq!(left_words(kinds.iter().copied()), words);
    }
}

/// Imports that no page names are no rest, as nobody would write a page of
/// them, but they're said: not all is covered. Beside code, one that was
/// removed for good and one for what it runs, they're code like any other.
#[test]
fn imports_are_said_apart_from_the_rest() {
    let name = r#"{"path":"a.ts","id":"function:f"}"#;
    let rest = |imports: [&str; 2]| {
        let [old, new] = imports.map(|of| format!("{of}\nfunction f() {{\n  MARK;\n}}\n"));
        let diffs = [diff(
            "a.ts",
            &old.replace("MARK", "1"),
            &new.replace("MARK", "2"),
        )];
        let shape = shape(&written(&[name], &diffs), &diffs);
        (shape[1].0.clone(), shape[1].1.len())
    };
    let [a, ab] = ["import { a } from './a';", "import { a, b } from './a';"];
    let imports = ("imports in 1 file".to_owned(), 1);
    let code = ("rest".to_owned(), 1);
    assert_eq!(rest(["", a]), imports);
    assert_eq!(rest([a, ab]), imports, "edited");
    assert_eq!(rest([a, ""]), code, "gone");
    assert_eq!(rest(["", "import './setup';"]), code, "for what it runs");
    assert_eq!(
        rest(["", &format!("{a} a();")]),
        code,
        "with more on its line"
    );
    assert_eq!(rest(["", &format!("{a}\nconst C = 1;")]), code);

    let diffs = [
        diff("a.ts", "", &format!("{a}\nfunction f() {{\n  1;\n}}\n")),
        diff("b.ts", "", "const C = 1;\n"),
    ];
    let sorted = sorted(&written(&[name], &diffs), &diffs);
    let unsaid = sorted.unsaid().expect("imports");
    assert_eq!(
        (unsaid.words(), unsaid.alone),
        ("imports in 1 file".to_owned(), false)
    );
    assert_eq!(sorted.left().len(), 1, "the code alone");
}

/// A file's imports are looked for once, however many of its definitions no
/// page names.
#[test]
fn a_files_imports_are_found_once() {
    let many = 400;
    let code = |says: usize| -> String {
        let each = (0..many).map(|i| format!("fn f{i}() {{\n    {says};\n}}\n"));
        each.collect()
    };
    let diffs = [diff("a.rs", &code(1), &code(2))];
    let of = written(&[r#"{"path":"a.rs","id":"function:f0"}"#], &diffs);
    let files = files(&diffs);
    let began = std::time::Instant::now();
    let (path, text) = (diffs[0].change.path.as_ref(), diffs[0].new.bytes());
    let none = dffy_core::highlight::import_lines(crate::grammars(), path, text);
    assert_eq!(none.len(), 0);
    let once = began.elapsed();
    let began = std::time::Instant::now();
    let sorted = files.sorted(&of);
    let took = began.elapsed();
    assert_eq!(sorted.rest().len(), many - 1);
    assert!(took < once * 100, "{took:?}, where one look takes {once:?}");
}

proptest! {
    /// However pages name a file's changes, every changed line is on a page
    /// or in the rest and never in both, but for imports and blank lines,
    /// which may be in neither; and no page has a line twice.
    #[test]
    fn no_line_is_lost_or_twice(
        body in proptest::collection::vec((0..4_u8, 0..4_u8), 1..14),
        names in proptest::collection::vec(
            proptest::collection::vec((0..5_usize, 1..30_usize, 0..5_usize), 1..4), 1..3),
    ) {
        let text = |side: fn(&(u8, u8)) -> u8| -> String {
            let each = body.iter().enumerate();
            let each = each.map(|(i, of)| match side(of) {
                0 => String::new(),
                n @ (1 | 2) => format!("fn f{i}() {{\n    {n};\n}}\n"),
                _ => format!("const C{i}: u8 = 1;\n"),
            });
            each.collect()
        };
        let diff = diff("d/a.rs", &text(|of| of.0), &text(|of| of.1));
        let file = changed(&diff);
        let outline = file.outline.clone().expect("read");
        let pages: Vec<String> = (names.iter())
            .map(|names| {
                let names = names.iter().map(|&(which, at, len)| match which {
                    0 => r#"{"path":"d/a.rs"}"#.to_owned(),
                    1 => r#"{"path":"d/"}"#.to_owned(),
                    2 => {
                        let id = &file.entries[at % file.entries.len()].id;
                        format!(r#"{{"path":"d/a.rs","id":"{id}"}}"#)
                    }
                    _ => {
                        let side = if which == 3 { "old" } else { "new" };
                        let end = at + len;
                        format!(r#"{{"path":"d/a.rs","side":"{side}","start":{at},"end":{end}}}"#)
                    }
                });
                // One can't be named twice.
                let mut once: Vec<String> = Vec::new();
                for name in names {
                    if !once.contains(&name) {
                        once.push(name);
                    }
                }
                once.join(",")
            })
            .collect();
        let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
        let diffs = [diff];
        let of = written(&pages, &diffs);
        let all = lines_of(&diffs[0], &outline, &file.entries);
        let every = dffy_core::outline::changed_lines(&diffs[0])
            .fold(Lines::default(), |all, (side, at)| {
                let on = |of: Side| (of == side).then_some(at..at + 1);
                all.and(&Lines::new(on(Side::Old), on(Side::New)))
            });
        let lines = |part: &Part| match &part.lines {
            Some(lines) => Lines::clone(lines),
            None if part.change().what == What::File => every.clone(),
            None => all[part.at].clone().unwrap_or_else(|| every.clone()),
        };
        let sorted = sorted(&of, &diffs);
        let mut on_pages = Lines::default();
        for on in sorted.pages() {
            let mut page = Lines::default();
            for part in &on.parts {
                let lines = lines(part);
                let whole = on.page.changes[part.name].which.is_whole();
                prop_assert!(!whole || page.without(&lines) == page, "{part:?}");
                page = page.and(&lines);
            }
            on_pages = on_pages.and(&page);
        }
        let rest = sorted.rest().iter().fold(Lines::default(), |all, part| all.and(&lines(part)));
        prop_assert_eq!(&rest.without(&on_pages), &rest, "in both");
        let lost = every.without(&on_pages).without(&rest);
        prop_assert!(lost.is_empty(), "lost {:?}", lost);
    }
}

/// Code comes before tests and docs in what no page names, and the file with
/// the most lines of it first.
#[test]
fn what_is_left_is_code_first_and_the_most_of_it() {
    let lines = |n: usize| "x\n".repeat(n);
    let diffs = [
        diff("docs/a.md", "", &lines(9)),
        diff("small.rs", "", "fn a() {}\n"),
        diff("large.rs", "", "fn a() {\n    1;\n}\n"),
        diff("tests/t.rs", "", "fn t() {\n    1;\n    2;\n}\n"),
    ];
    let of = written(&[r#"{"path":"other.rs"}"#], &[]);
    let sorted = sorted(&of, &diffs);
    let left: Vec<(usize, usize)> = (sorted.left().iter())
        .map(|left| (left.file, left.lines))
        .collect();
    assert_eq!(left, [(2, 3), (1, 1), (3, 4), (0, 9)]);
    assert!(sorted.pages().is_empty(), "nothing of the page is there");
}

/// An edit leaves a change on its page, marked; one above lines a page names
/// moves them. What's gone by name leaves the page, and what's new is left.
#[test]
fn an_edit_leaves_a_change_on_its_page() {
    let diffs = [diff("a.rs", OLD, NEW)];
    let of = written(
        &[
            r#"{"path":"a.rs","id":"function:find"},{"path":"a.rs","id":"function:other"}"#,
            r#"{"path":"a.rs","start":10,"end":10}"#,
        ],
        &diffs,
    );
    let edited = NEW.replace("    20;\n", "    21;\n    22;\n");
    assert_eq!(
        shape(&of, &[diff("a.rs", OLD, &edited)]),
        expect(&[
            ("Page 0", &["function:find!", "function:other"]),
            ("Page 1", &["function:other"]),
            ("imports in 1 file", &["outside"]),
        ])
    );
    let without = OLD.replace("fn find", "fn gone");
    let renamed = NEW.replace("fn find", "fn look");
    let shape = shape(&of, &[diff("a.rs", &without, &renamed)]);
    assert_eq!(shape[0].1, ["function:other"]);
    assert!(
        shape[2].1.contains(&"function:look".to_owned()),
        "{shape:?}"
    );
}

/// The same code is no change since in another diff of the branch, where
/// less of it's new.
#[test]
fn another_diff_of_the_branch_has_the_same_code() {
    let of = written(
        &[r#"{"path":"a.rs","id":"function:find"},{"path":"a.rs","id":"outside"}"#],
        &[diff("a.rs", OLD, NEW)],
    );
    let between = OLD.replace("    1;\n    2;\n", "    10;\n    2;\n");
    let shape = shape(&of, &[diff("a.rs", &between, NEW)]);
    assert_eq!(shape[0].1, ["function:find", "outside"]);
}

/// A type that only its members changed of names those.
#[test]
fn a_type_names_the_members_that_changed() {
    let [old, new] = [1, 2].map(|n| {
        format!("struct A;\n\nimpl A {{\n    fn a() {{\n        {n};\n    }}\n\n    fn b() {{}}\n\n    fn c() {{\n        {n};\n    }}\n}}\n")
    });
    let diff = diff("a.rs", &old, &new);
    let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
    let parent = outline.items.iter().find(|item| item.mark.is_none());
    let parent = crate::encode::item_id(&parent.expect("the type").id);
    let diffs = [diff];
    let of = written(&[&format!(r#"{{"path":"a.rs","id":"{parent}"}}"#)], &diffs);
    let shape = shape(&of, &diffs);
    assert_eq!(shape[0].1, ["method:A:a", "method:A:c"]);
    assert_eq!(shape[1].1, [""; 0]);
}

/// Kept, it comes back as it was, with what its changes are found by. What
/// another dffy adds beside is left unread.
#[test]
fn a_walkthrough_comes_back_as_it_was() {
    let diffs = [diff("a.rs", OLD, NEW)];
    let mut of = written(
        &[
            r#"{"path":"a.rs","id":"function:find"},{"path":"a.rs","side":"old","start":10,"end":10},{"path":"a.rs"}"#,
        ],
        &diffs,
    );
    let page = Arc::make_mut(&mut of.pages[0]);
    page.diagram = Some(Diagram {
        boxes: vec![("A".to_owned(), 0), ("B".to_owned(), 2)],
        arrows: vec![(0, 1)],
    });
    (of.agent, of.at) = ("claude".to_owned(), "2026-11-17T10:00:00Z".to_owned());
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("walkthrough.json");
    kept::put(&file, "branch main", &of).expect("kept");
    let read = || kept::read_as::<Walkthrough>(&file, "branch main").expect("reads");
    assert_eq!(read().map(|(of, _)| of), Some(of));
    let text = fs::read_to_string(&file).expect("reads");
    fs::write(
        &file,
        text.replace("\"wrote\":false", "\"wrote\":true,\"x\":1"),
    )
    .expect("write");
    let (of, _) = read().expect("there");
    assert_eq!(of.by(), "by claude, who wrote the change");
    assert!(kept::remove(&file, "branch main").expect("removed"));
    assert!(!kept::remove(&file, "branch main").expect("none left"));
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

/// Every diff that ends at what's checked out is of the branch, a review of
/// its head among them, before and after a commit. Any other goes by its
/// revisions, and another review by itself.
#[test]
fn a_walkthrough_is_of_the_branch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(d, &["checkout", "-q", "-b", "topic"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let key = |revisions: &Revisions, reverse: bool, review: Option<&Shown>| {
        let repo = Repo::discover(d).expect("a repository");
        Of::new(&repo, (revisions, reverse), review).key
    };
    let revs = |revs: &[&str]| Revisions {
        revs: revs.iter().map(|rev| (*rev).to_owned()).collect(),
        ..Revisions::default()
    };
    let ours = [
        revs(&[]),
        Revisions {
            staged: true,
            ..revs(&[])
        },
        Revisions {
            since_checkpoint: Some(dffy_core::git::WhichCheckpoint::Latest),
            ..revs(&[])
        },
        revs(&["main"]),
        revs(&["main.."]),
        revs(&["main..."]),
        revs(&["main..HEAD"]),
        revs(&["main...topic"]),
        revs(&["main", "refs/heads/topic"]),
        revs(&["@^!"]),
    ];
    let head = |rev: &str| Shown {
        review: "github 7".to_owned(),
        head: git(d, &["rev-parse", rev]),
    };
    let checked_out = head("HEAD");
    for _ in 0..2 {
        for revisions in &ours {
            assert_eq!(key(revisions, false, None), "branch topic", "{revisions:?}");
        }
        git(d, &["commit", "-q", "--allow-empty", "-m", "more"]);
    }
    let base = revs(&["main...abc"]);
    assert_eq!(key(&base, false, Some(&head("HEAD"))), "branch topic");
    assert_eq!(key(&base, false, Some(&checked_out)), "review github 7");
    assert_eq!(key(&ours[0], true, None), "branch topic -R");
    for elsewhere in ["main", "HEAD~1"] {
        let range = format!("main..{elsewhere}");
        assert_eq!(
            key(&revs(&[&range]), false, None),
            format!("revisions {range}")
        );
    }
    // On no branch, a review that's checked out is what a command there
    // writes of.
    git(d, &["checkout", "-q", "--detach"]);
    let here = key(&revs(&["main..HEAD"]), false, None);
    assert!(here.starts_with("detached "), "{here}");
    assert_eq!(key(&base, false, Some(&head("HEAD"))), here);
}

/// What a page says keeps its lines, given and read again, with no more than
/// one blank one between two.
#[test]
fn a_pages_text_keeps_its_lines() {
    let given = r#"{"what":"W.","pages":[{"title":"One","line":"L.","text":"\nIt's **one**.  \n\n\n- a\n- b\n","changes":[{"path":"a.rs"}]}]}"#;
    let value = json::parse(given.as_bytes()).expect("JSON");
    let (of, problems) = given::parse(&value);
    assert_eq!(problems.len(), 0, "{problems:?}");
    assert_eq!(of.pages[0].text, "It's **one**.\n\n- a\n- b");
    let again = given::read(&value).expect("a walkthrough");
    assert_eq!(again.pages[0].text, of.pages[0].text);
}

/// Everything wrong is said at once, by page: what's missing, too long, too
/// many of, misspelled or twice, and boxes and arrows of nothing.
#[test]
fn every_problem_is_said_at_once() {
    let long = "word ".repeat(80);
    let page = |title: &str, more: &str| {
        format!(
            r#"{{"title":"{title}","line":"L.","text":"T.","changes":[{{"path":"a.rs"}}]{more}}}"#
        )
    };
    let boxes = r#","diagram":{"boxes":[{"label":"A","path":"a.rs"},{"label":"A","path":"a.rs"},{"label":"B","path":"b.rs"}],"arrows":[["A","C"],["A"]]}"#;
    let pages = [
        page("One", ""),
        page("One", boxes),
        r#"{"line":"L.","changes":[{"path":"a.rs","item":"x"},{"path":"a.rs","start":3},{"path":"a.rs"},{"path":"a.rs"}]}"#.to_owned(),
        page("Four", ",\"risk\":\"high\""),
        page("Five", ""),
        page("Six", ""),
        page("Seven", ""),
        page("Eight", ""),
    ];
    let given = format!(r#"{{"what":"{long}","pages":[{}]}}"#, pages.join(","));
    let value = json::parse(given.as_bytes()).expect("JSON");
    let (of, problems) = given::parse(&value);
    let titles: Vec<&str> = of.pages.iter().map(|page| page.title.as_str()).collect();
    insta::assert_snapshot!(problems.words(&titles));
    let none = json::parse(br#"{"what":"W."}"#).expect("JSON");
    assert_eq!(given::parse(&none).1.len(), 1);
}
