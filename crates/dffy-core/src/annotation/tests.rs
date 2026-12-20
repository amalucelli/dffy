use std::sync::LazyLock;

use super::*;
use crate::diff::{Options, Whitespace, hunks};
use crate::document::{Document, File, Source};
use crate::git::{FileChange, Mode, Side as GitSide, Status};
use crate::highlight::Registry;

static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

fn text(s: &str) -> Text {
    Text::new(s.as_bytes().to_vec())
}

fn diff(path: &str, old: &str, new: &str) -> FileDiff {
    let side = Some(GitSide::Worktree {
        mode: Mode::File,
        id: None,
    });
    let (old, new) = (text(old), text(new));
    FileDiff {
        change: FileChange {
            path: path.into(),
            status: Status::Modified,
            old: side,
            new: side,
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

fn on(id: &str, side: Side, lines: Range<usize>, anchor: Option<Anchor>) -> Annotation {
    Annotation {
        id: id.to_owned(),
        source: "test",
        path: "a.rs".into(),
        old_path: None,
        side,
        lines,
        anchor,
    }
}

fn placed(id: &str, side: Side, lines: Range<usize>) -> Placement {
    Placement::Placed {
        id: id.to_owned(),
        side,
        lines,
    }
}

fn lost(id: &str) -> Placement {
    Placement::Lost { id: id.to_owned() }
}

#[test]
fn anchors_take_two_lines_of_context_without_terminators() {
    let t = text("one\ntwo\r\nthree\nfour\nfive\nsix");
    assert_eq!(
        Anchor::new(&t, 2..4),
        Anchor {
            before: vec!["one".to_owned(), "two\r".to_owned()],
            lines: vec!["three".to_owned(), "four".to_owned()],
            after: vec!["five".to_owned(), "six".to_owned()],
        }
    );
    let edge = Anchor::new(&t, 0..1);
    assert_eq!(edge.before, [""; 0]);
    assert_eq!(edge.after, ["two\r", "three"]);
    let lossy = Anchor::new(&Text::new(b"a\xff\n".to_vec()), 0..1);
    assert_eq!(lossy.lines, ["a\u{fffd}"]);
    assert_eq!(
        lossy.place(&Text::new(b"a\xff\n".to_vec()), 0),
        Place::Same(0..1)
    );
}

/// Exact at the recorded lines wins; else the lines with their context
/// found once nearby; found twice, or not at all, they're lost, as is an
/// anchor without lines (a file written by hand).
#[test]
fn anchors_find_their_lines_exactly_or_once_nearby() {
    let original = text("a\nb\nx\ny\nc\nd\n");
    let anchor = Anchor::new(&original, 2..4);
    let at = |text: &Text, at: usize| (anchor.place(text, at), anchor.exact(text, at));
    let same = |lines: Range<usize>| (Place::Same(lines.clone()), Some(lines));

    assert_eq!(at(&original, 2), same(2..4), "exact");
    let moved = text("new\nnew\na\nb\nx\ny\nc\nd\n");
    assert_eq!(at(&moved, 2), same(4..6), "moved, found once");
    let twice = text("a\nb\nx\ny\nc\nd\nz\na\nb\nx\ny\nc\nd\n");
    assert_eq!(at(&twice, 2), same(2..4), "exact wins");
    assert_eq!(at(&twice, 3), (Place::Lost, None), "ambiguous");
    let mut far = "pad\n".repeat(NEARBY + 10);
    far.push_str("a\nb\nx\ny\nc\nd\n");
    assert_eq!(at(&text(&far), 2), (Place::Lost, None), "too far away");
    assert_eq!(at(&text("a\n"), 5), (Place::Lost, None), "past the end");
    assert_eq!(
        Anchor::default().place(&original, 2),
        Place::Lost,
        "no lines to find"
    );
}

/// `lines` of `original` as they were commented on, placed in `now`.
fn follow(original: &str, lines: Range<usize>, now: &str) -> Place {
    let at = lines.start;
    let anchor = Anchor::new(&text(original), lines);
    let (now, exact) = (text(now), anchor.exact(&text(now), at));
    assert_eq!(exact, None, "a writer finds nothing: {now:?}");
    anchor.place(&now, at)
}

const PAID: &str = "def cancel(order):\n    log(order)\n    total = order.sum()\n    pay_back(total)\n    order.state = 1\n    order.save()\n}\n\ndef ship(order):\n    take(order)\n";

/// Lines that are as they were are found though what's beside them changed:
/// by the context of one side, else on their own.
#[test]
fn lines_are_found_when_whats_beside_them_changed() {
    let paid = |from: &str, to: &str| format!("import log\n{}", PAID.replace(from, to));
    let above = paid("    log(order)\n", "    log(order, 1)\n");
    assert_eq!(follow(PAID, 2..4, &above), Place::Same(3..5), "one side");
    let both = above.replace("state = 1", "state = 2");
    assert_eq!(follow(PAID, 2..4, &both), Place::Same(3..5), "no side");
    let between = paid("    pay_back", "    check(total)\n    pay_back")
        .replace("    total", "    guard()\n    total");
    assert_eq!(
        follow(PAID, 3..4, &between),
        Place::Same(6..7),
        "more came between them and their context"
    );

    let again = format!("{both}\ndef undo(order):\n    total = order.sum()\n    pay_back(total)\n");
    assert_eq!(follow(PAID, 2..4, &again), Place::Lost, "found twice");
    let brace = paid("    order.save()\n", "    order.keep()\n").replace("\n\ndef", "\ndef");
    assert_eq!(follow(PAID, 6..7, &brace), Place::Lost, "a brace alone");
}

/// Lines that changed are what's between their context now, which is known
/// to be something else; once they're removed, the line next to them.
#[test]
fn changed_lines_are_whats_between_their_context() {
    let paid = |to: &str| {
        let was = "    total = order.sum()\n    pay_back(total)\n";
        format!("import log\n{}", PAID.replace(was, to))
    };
    let edited = |lines| Place::Changed(lines, Since::Edited);
    let fixed = paid("    if order.paid:\n        pay_back(order.sum())\n        log(order)\n");
    assert_eq!(follow(PAID, 2..4, &fixed), edited(3..6));
    assert_eq!(
        follow(PAID, 2..4, &paid("")),
        Place::Changed(2..3, Since::Removed)
    );
    let most = "    step()\n".repeat(most_between(2));
    assert_eq!(follow(PAID, 2..4, &paid(&most)), edited(3..15));
    let more = format!("{most}    step()\n");
    assert_eq!(follow(PAID, 2..4, &paid(&more)), Place::Lost, "too many");
    let twice = format!("{0}\n{0}", paid("    total = 0\n"));
    assert_eq!(follow(PAID, 2..4, &twice), Place::Lost, "in two places");
}

/// Equal lines elsewhere aren't the ones commented on while the context of
/// those is still where they were: whole, or of one side.
#[test]
fn equal_lines_elsewhere_are_not_taken_for_changed_ones() {
    let was = format!("{PAID}\n\ndef undo(order):\n    total = order.sum()\n    pay_back(total)\n");
    let now = was.replacen("    pay_back(total)\n", "    pay_back(total, 1)\n", 1);
    assert_eq!(
        follow(&was, 2..4, &now),
        Place::Changed(2..4, Since::Edited)
    );
    let removed = was.replacen("    total = order.sum()\n    pay_back(total)\n", "", 1);
    assert_eq!(
        follow(&was, 2..4, &removed),
        Place::Changed(1..2, Since::Removed)
    );
    let side = now.replacen("state = 1", "state = 2", 1);
    assert_eq!(follow(&was, 2..4, &side), Place::Lost);
}

/// A function taken out leaves one beside it alone, though the same lines
/// come before and after both: the blank lines around it become one, or an
/// `end` says nothing of which it closes.
#[test]
fn what_is_beside_removed_lines_is_not_taken_for_them() {
    let functions = "fn a() {\n    1\n}\n\nfn b() {\n    2\n}\n\nfn c() {\n    3\n}\n\nfn d() {}\n";
    let removed = functions.replace("fn c() {\n    3\n}\n\n", "");
    assert_eq!(follow(functions, 8..11, &removed), Place::Lost);
    let methods =
        "class A\n  def a\n    1\n  end\n\n  def b\n    2\n  end\n\n  def c\n    3\n  end\nend\n";
    let removed = methods.replace("\n  def c\n    3\n  end\n", "");
    assert_eq!(follow(methods, 9..12, &removed), Place::Lost);
}

/// The start of the file stands for context above the lines that were its
/// first. Its end stands for what's below its last only for an anchor
/// dffy made: one another program wrote may just not have that.
#[test]
fn the_files_ends_stand_for_context_when_thats_certain() {
    let now = PAID.replace("def cancel(order):", "# Orders.\ndef cancel(order, by):");
    assert_eq!(
        follow(PAID, 0..1, &now),
        Place::Changed(0..2, Since::Edited)
    );
    let gone = PAID.replace("def cancel(order):\n", "");
    assert_eq!(
        follow(PAID, 0..1, &gone),
        Place::Changed(0..1, Since::Removed)
    );
    let now = PAID.replace("    take(order)\n", "    take(order, 1)\n    log()\n");
    assert_eq!(follow(PAID, 9..10, &now), Place::Lost);
    let own = |lines: Range<usize>, now: &str| {
        let at = lines.start;
        Anchor::new(&text(PAID), lines).place_own(&text(now), at)
    };
    assert_eq!(own(9..10, &now), Place::Changed(9..11, Since::Edited));
    assert_eq!(own(0..10, &now), Place::Changed(0..11, Since::Edited));
    assert_eq!(own(0..10, ""), Place::Lost);
    let anchor = Anchor {
        before: Vec::new(),
        ..Anchor::new(&text(PAID), 4..5)
    };
    let now = text(&PAID.replace("state = 1", "state = 2"));
    assert_eq!(anchor.place(&now, 4), Place::Lost, "not the file's first");
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(4096))]

    /// What's given as unchanged is the lines, the only ones with as much
    /// of their context around them; what's given as changed is all there is
    /// between their context, which is so nowhere else.
    #[test]
    fn a_place_is_never_wrong_nor_one_of_two(
        lines in proptest::collection::vec(0..7_usize, 1..14),
        (first, count) in (0..14_usize, 1..4_usize),
        edits in proptest::collection::vec((0..14_usize, 0..3_usize, 0..7_usize), 1..5),
        at in 0..14_usize,
    ) {
        const WORDS: [&str; 7] = ["", "}", "end", "a", "b", "c", "d e"];
        let of = |lines: &[usize]| -> Vec<&str> { lines.iter().map(|&i| WORDS[i]).collect() };
        let file = |lines: &[&str]| text(&lines.iter().flat_map(|line| [line, "\n"]).collect::<String>());
        let first = first % lines.len();
        let range = first..(first + count).min(lines.len());
        let anchor = Anchor::new(&file(&of(&lines)), range.clone());
        let mut now = lines;
        for (place, edit, line) in edits {
            let place = place % (now.len() + 1);
            match edit {
                0 => now.insert(place, line),
                1 if place < now.len() => drop(now.remove(place)),
                _ if place < now.len() => now[place] = line,
                _ => {}
            }
        }
        let at = if at % 2 == 0 { range.start } else { at };
        let now = of(&now);
        let len = anchor.lines.len();
        let is = |from: usize, side: &[String]| {
            now.get(from..from + side.len()).is_some_and(|has| has == side)
        };
        let above = |i: usize| {
            (i.checked_sub(anchor.before.len())).is_some_and(|from| is(from, &anchor.before))
        };
        let below = |i: usize| is(i + len, &anchor.after);
        let all: Vec<usize> = (0..now.len()).filter(|&i| is(i, &anchor.lines)).collect();
        let some = |of: &dyn Fn(usize) -> bool| -> Vec<usize> {
            all.iter().copied().filter(|&i| of(i)).collect()
        };
        let whole = some(&|i| above(i) && below(i));
        let beside = some(&|i| above(i) || below(i));
        // What's between the context, wherever that is.
        let top = anchor.before.is_empty();
        let mut between = Vec::new();
        for end in (0..=now.len()).filter(|&i| if top { i == 0 && at == 0 } else { above(i) }) {
            let from = if top { 0 } else { end + 1 - anchor.before.len() };
            let sides = (from..=end + most_between(len)).filter(|&i| is(i, &anchor.after));
            between.extend(sides.map(|i| end..i.max(end)));
        }
        if anchor.after.is_empty() || !tells(&[&anchor.before, &anchor.after]) {
            between.clear();
        }
        let there = is(at, &anchor.lines);
        match anchor.place(&file(&now), at) {
            Place::Same(lines) => {
                let start = lines.start;
                proptest::prop_assert!(is(start, &anchor.lines) && lines.len() == len);
                let sure = match (&whole[..], &between[..]) {
                    _ if there => start == at,
                    ([only], _) => *only == start,
                    ([], [only]) => {
                        some(&|i| only.start <= i && i + len <= only.end) == [start]
                    }
                    ([], _) => beside == [start] || all == [start],
                    _ => false,
                };
                proptest::prop_assert!(sure, "{lines:?} of {all:?} in {now:?}");
            }
            Place::Changed(lines, since) => {
                proptest::prop_assert!(whole.is_empty() && !there);
                proptest::prop_assert_eq!(between.len(), 1, "{:?} in {:?}", between, now);
                let expected = match since {
                    Since::Edited => between[0].clone(),
                    Since::Removed => {
                        proptest::prop_assert!(between[0].is_empty());
                        let next = between[0].start.saturating_sub(1);
                        next..next + 1
                    }
                };
                proptest::prop_assert_eq!(&lines, &expected);
                proptest::prop_assert!(!lines.is_empty() && lines.end <= now.len());
                proptest::prop_assert!(since == Since::Removed || now[lines] != anchor.lines);
            }
            Place::Lost => proptest::prop_assert!(whole.len() != 1 && !there),
        }
    }
}

/// Each annotation is placed on its own side's text; one without an anchor
/// stays at its lines while the side has them.
#[test]
fn annotations_place_on_their_side_of_the_diff() {
    let old = "a\nb\nx\ny\nc\nd\n";
    let new = "new\nnew\na\nb\nx\ny\nc\nd\ntwice\ntwice\n";
    let fd = diff("a.rs", old, new);
    let anchored = |id, side, lines: Range<usize>| {
        let source = if side == Side::Old { &fd.old } else { &fd.new };
        on(id, side, lines.clone(), Some(Anchor::new(source, lines)))
    };
    let annotations = [
        anchored("exact-old", Side::Old, 2..4),
        on(
            "moved",
            Side::New,
            2..4,
            Some(Anchor::new(&text(old), 2..4)),
        ),
        on(
            "ambiguous",
            Side::New,
            0..1,
            Some(Anchor {
                lines: vec!["twice".to_owned()],
                ..Anchor::default()
            }),
        ),
        on(
            "missing",
            Side::Old,
            1..2,
            Some(Anchor {
                lines: vec!["gone".to_owned()],
                ..Anchor::default()
            }),
        ),
        on(
            "changed",
            Side::New,
            2..4,
            Some(Anchor::new(&text("a\nb\nwas\nthis\nx\ny\n"), 2..4)),
        ),
        on("bare", Side::New, 9..10, None),
        on("bare-past-the-end", Side::Old, 5..7, None),
    ];
    assert_eq!(
        place(&annotations, &fd),
        [
            placed("exact-old", Side::Old, 2..4),
            placed("moved", Side::New, 4..6),
            lost("ambiguous"),
            lost("missing"),
            Placement::Changed {
                id: "changed".to_owned(),
                side: Side::New,
                lines: 3..4,
                since: Since::Removed,
            },
            placed("bare", Side::New, 9..10),
            lost("bare-past-the-end"),
        ]
    );
}

/// An old-side annotation on a renamed file sits on its path's diff and on
/// its old path's too, for a list that shows a deletion and an addition;
/// a new-side one only on its path's.
#[test]
fn an_old_side_annotation_of_a_rename_sits_on_both_paths() {
    let renamed = |id: &str, side| Annotation {
        path: "new.rs".into(),
        old_path: Some("old.rs".into()),
        ..on(id, side, 0..1, None)
    };
    let mut set = AnnotationSet::default();
    set.replace([renamed("o", Side::Old), renamed("n", Side::New)]);
    let ids = |path: &str| -> Vec<String> {
        set.on(path.as_bytes())
            .map(|a| a.annotations.iter().map(|a| a.id.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(ids("new.rs"), ["o", "n"]);
    assert_eq!(ids("old.rs"), ["o"]);
    let deleted = diff("old.rs", "kept\n", "");
    let annotations = &set.on(b"old.rs").expect("on the old path").annotations;
    assert_eq!(place(annotations, &deleted), [placed("o", Side::Old, 0..1)]);
}

/// Only the paths whose annotations changed take the new generation, so a
/// placement on the others stays current; one made before a path's change
/// isn't.
#[test]
fn a_change_restamps_only_its_paths() {
    let mut set = AnnotationSet::default();
    let b = Annotation {
        path: "b.rs".into(),
        ..on("b", Side::New, 0..1, None)
    };
    assert_eq!(
        set.replace([on("a", Side::New, 0..1, None), b.clone()]),
        ["a.rs", "b.rs"]
    );
    let first = set.generation();
    assert!(set.is_current(b"a.rs", first) && set.is_current(b"b.rs", first));
    assert_eq!(
        set.replace([on("a", Side::New, 3..4, None), b.clone()]),
        ["a.rs"]
    );
    assert!(!set.is_current(b"a.rs", first), "a.rs moved on");
    assert!(set.is_current(b"b.rs", first));
    assert_eq!(
        set.on(b"a.rs").map(|a| a.generation),
        Some(set.generation())
    );
    let second = set.generation();
    assert_eq!(
        set.replace([on("a", Side::New, 3..4, None), b]),
        Vec::<BString>::new()
    );
    assert_eq!(set.generation(), second, "nothing changed");
    assert_eq!(set.replace([]), ["a.rs", "b.rs"], "removed");
    assert!(set.is_current(b"a.rs", 0), "nothing left to place");
}

/// A placement made for one set is never current for another that took
/// its place, though both hold the path.
#[test]
fn another_sets_placement_is_not_current() {
    let (mut old, mut new) = (AnnotationSet::default(), AnnotationSet::default());
    old.replace([on("a", Side::New, 0..1, None)]);
    let placed = old.generation();
    new.replace([on("x", Side::New, 5..6, None)]);
    assert!(!new.is_current(b"a.rs", placed));
}

/// The lines a gap hides around a placed annotation show, with two lines
/// around them; a lost one reveals nothing.
#[test]
fn placed_annotations_reveal_their_lines() {
    let old = (1..=80)
        .map(|i| format!("line {i}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("line 3\n", "line three\n")
        .replace("line 60\n", "line sixty\n");
    let fd = diff("a.rs", &old, &new);
    let mut doc = Document::<()>::default();
    doc.push(fd.change.clone(), Source::Repo);
    let loaded = File::prepare(&GRAMMARS, None).file(fd, Whitespace::Exact, false);
    let _ = doc.load(0, Ok(Box::new(loaded)));
    assert_eq!(doc.hidden_lines(0), Some(vec![6..56, 63..80]));
    let unified = |_: &crate::view::HunkHeader<'_>| crate::view::Arrangement::Unified;
    assert!(!doc.reveal_annotations(0, &[lost("gone")], unified));
    assert!(doc.reveal_annotations(0, &[placed("a", Side::New, 29..30)], unified));
    assert_eq!(doc.hidden_lines(0), Some(vec![6..27, 32..56, 63..80]));
}
