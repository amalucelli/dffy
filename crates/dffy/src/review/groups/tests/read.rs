use super::super::What as EntryWhat;
use super::super::read::{Few, ReadMarks, State, What, all_of};
use super::super::walkthrough::{Of, Shown};
use super::*;

const WAS: &str = "fn one() {\n    1;\n}\n\nfn two() {\n    2;\n}\n";
const NOW: &str = "fn one() {\n    10;\n    11;\n}\n\nfn two() {\n    20;\n}\n";

/// What changes in `src/a.rs`, by name.
fn changes(old: &str, new: &str) -> Vec<Entry> {
    let diff = diff("src/a.rs", old, new);
    let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
    entries(&diff, &outline)
}

fn named(entries: &[Entry], name: &str) -> Entry {
    let id = format!("function:{name}");
    let entry = entries.iter().find(|entry| entry.id == id);
    entry.unwrap_or_else(|| panic!("{name}")).clone()
}

fn uncommitted(f: &Fixture) -> Of {
    Of::new(&f.repo(), (&Revisions::default(), false), None)
}

/// A mark lasts until its code is other code, wherever that is in its file:
/// as it then was read once, it's said to have changed.
#[test]
fn a_mark_lasts_until_its_code_changes() {
    let was = changes(WAS, NOW);
    let mut marks = ReadMarks::default();
    marks.mark(&vec![(named(&was, "one"), None)], true);
    let state = |marks: &ReadMarks, new: &str, name: &str| {
        marks.state(&named(&changes(WAS, new), name), None)
    };
    assert_eq!(state(&marks, NOW, "one"), State::Read);
    assert_eq!(state(&marks, NOW, "two"), State::Unread);
    assert!(!marks.all(&was), "the file isn't");
    assert_eq!(
        state(&marks, &format!("// Moved.\n\n{NOW}"), "one"),
        State::Read
    );
    let edited = NOW.replace("11", "12");
    assert_eq!(state(&marks, &edited, "one"), State::Changed);
    assert_eq!(state(&marks, &NOW.replace("20", "21"), "one"), State::Read);

    marks.mark(&vec![(named(&was, "two"), None)], true);
    assert!(marks.all(&was), "all that changes in it is");
    marks.mark(&vec![(named(&was, "one"), None)], false);
    assert_eq!(state(&marks, NOW, "one"), State::Unread);
}

/// Who read a change read what's left of it after some was committed, in
/// another diff of the branch; who read what's left didn't read all of it.
#[test]
fn what_is_left_of_a_change_that_was_read_is_read() {
    let halfway = WAS.replace("    1;", "    10;");
    let (all, left) = (changes(WAS, NOW), changes(&halfway, NOW));
    let (all, left) = (named(&all, "one"), named(&left, "one"));
    let mut marks = ReadMarks::default();
    marks.mark(&vec![(all.clone(), None)], true);
    assert_eq!(marks.state(&left, None), State::Read);
    let mut marks = ReadMarks::default();
    marks.mark(&vec![(left, None)], true);
    assert_eq!(marks.state(&all, None), State::Changed);
}

/// What a change takes out is read with it: the same code in the place of
/// other lines, as after a rebase, isn't what was read.
#[test]
fn a_change_that_takes_out_other_lines_isnt_read() {
    let checked = WAS.replace("    1;", "    check();");
    let (was, now) = (changes(WAS, NOW), changes(&checked, NOW));
    let mut marks = ReadMarks::default();
    marks.mark(&all_of(&was), true);
    let state = |entries: &[Entry], name| marks.state(&named(entries, name), None);
    assert_eq!(state(&now, "one"), State::Changed);
    assert_eq!(state(&now, "two"), State::Read);

    let file = |old: &str| changes(old, "// now\n");
    assert_eq!(file("// one\n")[0].what, EntryWhat::File);
    let mut marks = ReadMarks::default();
    marks.mark(&all_of(&file("// one\n// two\n")), true);
    assert!(marks.all(&file("// one\n")), "it's less of the same");
    assert!(!marks.all(&file("// other\n")));
}

/// The time it takes grows with the lines, not with their square.
#[test]
fn a_change_with_many_lines_is_marked_and_told_at_once() {
    let one = named(&changes(WAS, NOW), "one");
    let all: Vec<u64> = (0..400_000).map(|n| n ^ 0x5555).collect();
    let (some, rest) = all.split_at(200_000);
    let few = |these: &[u64]| Some(Arc::new(Few::new(these.to_vec(), all.clone())));
    let start = Instant::now();
    let mut marks = ReadMarks::default();
    marks.mark(&vec![(one.clone(), few(some))], true);
    assert_eq!(marks.state(&one, few(some).as_deref()), State::Read);
    assert_eq!(marks.state(&one, few(rest).as_deref()), State::Unread);
    marks.mark(&vec![(one.clone(), few(rest))], true);
    assert_eq!(marks.state(&one, None), State::Read);
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// Lines of a change have a mark of their own, and with all of them read it
/// is; so they are once it is, and taking theirs back leaves the rest.
#[test]
fn some_lines_have_a_mark_of_their_own() {
    let one = named(&changes(WAS, NOW), "one");
    let now = |these: &[u64], all: &[u64]| Some(Arc::new(Few::new(these.to_vec(), all.to_vec())));
    let few = |these: &[u64]| now(these, &[1, 2, 3]);
    let mark = |marks: &mut ReadMarks, these: &[u64], read| {
        marks.mark(&vec![(one.clone(), few(these))], read);
    };
    let state = |marks: &ReadMarks, these: &[u64]| marks.state(&one, few(these).as_deref());
    let mut marks = ReadMarks::default();
    mark(&mut marks, &[1, 2], true);
    assert_eq!(state(&marks, &[1, 2]), State::Read);
    assert_eq!(state(&marks, &[3]), State::Unread);
    assert_eq!(state(&marks, &[2, 3]), State::Partly, "both are there");
    let edited = now(&[2, 4], &[2, 3, 4]);
    let edited = marks.state(&one, edited.as_deref());
    assert_eq!(edited, State::Changed, "one is another");
    assert_eq!(marks.state(&one, None), State::Unread);
    mark(&mut marks, &[3], true);
    assert_eq!(marks.state(&one, None), State::Read);
    mark(&mut marks, &[2], false);
    assert_eq!(marks.state(&one, None), State::Unread);
    assert_eq!(state(&marks, &[1, 3]), State::Read);
    marks.mark(&vec![(one.clone(), None)], true);
    assert_eq!(state(&marks, &[2]), State::Read);
}

/// Marks are the branch's, whichever of its diffs they were made in, or the
/// review's, and come back as they were kept.
#[test]
fn marks_are_kept_by_branch_or_review() {
    let f = Fixture::new();
    let what = all_of(&changes(WAS, NOW));
    let few = Few::new(vec![u64::MAX], vec![u64::MAX, 2]);
    let mut other = named(&changes(WAS, NOW), "two");
    other.path = "src/b.rs".into();
    let of = uncommitted(&f);
    assert_eq!(of.read_marks(), Ok(ReadMarks::default()));
    of.mark(&what, true).expect("kept");
    let lines = vec![(other, Some(Arc::new(few)))];
    let kept = of.mark(&lines, true).expect("kept").expect("in git");
    assert_eq!(of.read_marks().as_ref(), Ok(&kept));

    git(f.0.path(), &["add", "."]);
    git(f.0.path(), &["commit", "-qm", "more"]);
    let range = Of::new(&f.repo(), (&revisions(&["HEAD~1.."]), false), None);
    assert_eq!(range.read_marks().as_ref(), Ok(&kept));
    let review = Shown {
        review: "test 7".to_owned(),
        head: "another".to_owned(),
    };
    let review = Of::new(&f.repo(), (&revisions(&["a..b"]), false), Some(&review));
    assert_eq!(review.read_marks(), Ok(ReadMarks::default()));
    git(f.0.path(), &["checkout", "-qb", "other"]);
    assert_eq!(uncommitted(&f).read_marks(), Ok(ReadMarks::default()));
}

/// Two viewers of one change each keep what the other marked.
#[test]
fn two_viewers_lose_no_marks() {
    let f = Fixture::new();
    let one = named(&changes(WAS, NOW), "one");
    let each: Vec<What> = (0..8)
        .map(|i| {
            let mut entry = one.clone();
            entry.path = format!("src/{i}.rs").into();
            vec![(entry, None)]
        })
        .collect();
    std::thread::scope(|scope| {
        for what in &each {
            let of = uncommitted(&f);
            scope.spawn(move || of.mark(what, true).expect("kept"));
        }
    });
    let marks = uncommitted(&f).read_marks().expect("reads");
    assert!(each.iter().all(|what| marks.all(&[what[0].0.clone()])));
}

/// What can't be read may hold marks still.
#[test]
fn marks_that_cant_be_read_are_left_as_they_are() {
    let f = Fixture::new();
    let file = f.0.path().join(".git/dffy/read.json");
    fs::create_dir_all(file.parent().expect("a folder")).expect("mkdir");
    let key = f.key(&[]);
    for text in [
        "{\"version\":2,\"results\":[]}".to_owned(),
        format!("{{\"version\":1,\"results\":[{{\"key\":\"{key}\",\"read\":[{{}}]}}]}}"),
    ] {
        fs::write(&file, &text).expect("write");
        let of = uncommitted(&f);
        assert!(of.read_marks().is_err(), "{text}");
        assert!(of.mark(&all_of(&changes(WAS, NOW)), true).is_err());
        assert_eq!(fs::read_to_string(&file).expect("reads"), text);
    }
}
