use dffy_core::highlight::DefinitionKind;
use dffy_core::outline::Id;
use dffy_core::overview::{At, Because, Spot};

use super::super::looked::Looked;
use super::*;

fn spot(at: At, digest: u64) -> Spot {
    Spot {
        at,
        reasons: vec![Because::Edited],
        digest: Some(digest),
    }
}

/// A definition's, at `line`.
fn definition(name: &str, line: usize, digest: u64) -> Spot {
    let id = Id {
        container: None,
        kind: DefinitionKind::Function,
        name: name.into(),
        nth: 0,
    };
    let place = Place {
        side: Side::New,
        lines: line..line + 1,
    };
    let path = "src/a.rs".into();
    spot(At::Definition { path, id, place }, digest)
}

/// Marks last until the code of their place changes, wherever it is in its
/// file, and are the diff's alone.
#[test]
fn a_mark_lasts_until_its_code_changes() {
    let f = Fixture::new();
    let mark = |spot: &Spot, looked| f.subject().mark(spot, looked).expect("kept");
    let marked = |spot: &Spot| f.subject().kept_looked().expect("reads").at(spot);
    let spots = [
        definition("one", 1, 1),
        definition("two", 5, 2),
        spot(At::File("src/a.rs".into()), u64::MAX),
        spot(At::Part("src/a.rs".into()), 4),
    ];
    assert_eq!(spots.each_ref().map(marked), [false; 4]);
    for spot in &spots {
        mark(spot, true);
        mark(spot, true);
    }
    assert_eq!(spots.each_ref().map(marked), [true; 4]);
    assert!(marked(&definition("one", 9, 1)), "moved");
    assert!(!marked(&definition("one", 1, 9)), "changed");
    assert!(!marked(&definition("three", 1, 1)), "another");
    let last = mark(&spots[1], false).expect("in git");
    assert_eq!(last, f.subject().kept_looked().expect("reads"));
    assert_eq!(spots.each_ref().map(marked), [true, false, true, true]);

    git(f.0.path(), &["checkout", "-qb", "other"]);
    assert!(!marked(&spots[0]), "another diff's");
    git(f.0.path(), &["checkout", "-q", "main"]);
    assert!(marked(&spots[0]));
}

/// What isn't all read can't be said to be as it was.
#[test]
fn a_place_without_a_digest_is_not_marked() {
    let mut place = definition("one", 1, 1);
    let mut looked = Looked::default();
    looked.mark(&place, true);
    assert!(looked.at(&place));
    place.digest = None;
    assert!(!looked.at(&place));
    looked.mark(&place, true);
    place.digest = Some(1);
    assert!(!looked.at(&place));
}

/// Two viewers of one diff each keep what the other marked.
#[test]
fn two_viewers_lose_no_marks() {
    let f = Fixture::new();
    let spots: Vec<Spot> = (0..8).map(|i| definition(&format!("f{i}"), 1, i)).collect();
    std::thread::scope(|scope| {
        for spot in &spots {
            let subject = f.subject();
            scope.spawn(move || subject.mark(spot, true).expect("kept"));
        }
    });
    let looked = f.subject().kept_looked().expect("reads");
    assert!(spots.iter().all(|spot| looked.at(spot)));
}

/// Marks made faster than they're kept are kept one after another, and what
/// another viewer marked meanwhile shows once they all are.
#[test]
fn quick_marks_are_kept_in_order() {
    let f = Fixture::new();
    let [one, two] = [definition("one", 1, 1), definition("two", 5, 2)];
    let mut grouping = Grouping::default();
    assert_eq!(grouping.mark(&one, true), None, "of no diff yet");
    let mut grouping = Grouping::default();
    grouping.show_looked(f.subject(), Looked::default());
    f.subject().mark(&two, true).expect("another's");
    let first = grouping.mark(&one, true).expect("to keep");
    assert_eq!(grouping.mark(&one, false), None, "it waits");
    assert!(!grouping.looked().at(&one));
    let kept = first.keep().expect("kept");
    let second = grouping.marked(kept).expect("the next");
    assert!(!grouping.looked().at(&one), "as the user has it");
    let kept = second.keep().expect("kept");
    assert_eq!(grouping.marked(kept), None);
    assert!(grouping.looked().at(&two) && !grouping.looked().at(&one));
    // Those of another diff aren't this one's.
    let keep = grouping.mark(&one, true).expect("to keep");
    let other = Subject {
        key: "another".to_owned(),
        ..f.subject()
    };
    grouping.show_looked(other, Looked::default());
    assert!(!grouping.looked().at(&two));
    let kept = keep.keep().expect("kept");
    grouping.marked(kept);
    assert_eq!(grouping.looked(), &Looked::default());
}

/// What can't be read may hold marks still.
#[test]
fn marks_that_cant_be_read_are_left_as_they_are() {
    let f = Fixture::new();
    let file = f.0.path().join(".git/dffy/looked.json");
    fs::create_dir_all(file.parent().expect("a folder")).expect("mkdir");
    let key = f.key(&[]);
    for text in [
        "{\"version\":2,\"results\":[]}".to_owned(),
        format!("{{\"version\":1,\"results\":[{{\"key\":\"{key}\",\"places\":[{{}}]}}]}}"),
    ] {
        fs::write(&file, &text).expect("write");
        assert!(f.subject().kept_looked().is_err(), "{text}");
        assert!(f.subject().mark(&definition("one", 1, 1), true).is_err());
        assert_eq!(fs::read_to_string(&file).expect("reads"), text);
    }
}
