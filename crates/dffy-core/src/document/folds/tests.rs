use std::fmt::Write as _;
use std::sync::LazyLock;

use proptest::prelude::*;

use super::*;
use crate::annotation::Placement;
use crate::conflict;
use crate::diff::{Options, Text, Whitespace, hunks};
use crate::document::{
    Attach, Block, BlockId, Content, Document, Found, Hit, Match, Missing, Needle, Origin, Piped,
    Settle, Source, find,
};
use crate::git::{FileChange, FileDiff, Mode, Side as GitSide, Status};
use crate::highlight::Registry;
use crate::patch;
use crate::view::{Arrangement, FileStatus, HunkHeader, display_text};

static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

fn unified(_: &HunkHeader<'_>) -> Arrangement {
    Arrangement::Unified
}

fn split(_: &HunkHeader<'_>) -> Arrangement {
    Arrangement::Split
}

type Arranged = fn(&HunkHeader<'_>) -> Arrangement;

const BOTH: [Arranged; 2] = [unified, split];

fn diff_of(path: &str, old: &str, new: &str) -> FileDiff {
    let side = Some(GitSide::Worktree {
        mode: Mode::File,
        id: None,
    });
    let (old, new) = (Text::new(old.into()), Text::new(new.into()));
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

fn prepared(fd: FileDiff) -> Box<File> {
    Box::new(File::prepare(&GRAMMARS, None).file(fd, Whitespace::Exact, true))
}

/// A document of `files`, each a path, an old text and a new one, diffed.
fn document(files: &[(&str, &str, &str)]) -> Document<()> {
    let mut doc = Document::default();
    for &(path, old, new) in files {
        doc.push(diff_of(path, old, new).change, Source::Repo);
    }
    for (i, &(path, old, new)) in files.iter().enumerate() {
        let _ = doc.load(i, Ok(prepared(diff_of(path, old, new))));
    }
    doc
}

/// `n` lines, `line 0` on, with `edits` made from the last line up: a line
/// and the lines in its place.
fn texts(n: usize, edits: &[(usize, &[&str])]) -> (String, String) {
    let old: Vec<String> = (0..n).map(|i| format!("line {i}\n")).collect();
    let mut new = old.clone();
    let mut edits = edits.to_vec();
    edits.sort_by_key(|&(at, _)| std::cmp::Reverse(at));
    for (at, lines) in edits {
        new.splice(at..=at, lines.iter().map(|l| format!("{l}\n")));
    }
    (old.concat(), new.concat())
}

/// Two functions added 30 lines apart, and one line edited between them: new
/// lines 5 to 9, 20 and 36 to 38.
fn busy() -> (String, String) {
    texts(
        50,
        &[
            (5, &["a", "b", "c", "d", "e", "line 5"]),
            (15, &["edited"]),
            (31, &["x", "y", "z", "line 31"]),
        ],
    )
}

/// Lines as [`rows`] names them, with their last when there are several:
/// `-3 +5-9` is old line 3 and new lines 5 to 9.
fn lines(of: &str) -> Lines {
    let on = |side: &str| -> Vec<Range<usize>> {
        (of.split(' ').filter_map(|range| range.strip_prefix(side)))
            .map(|range| {
                let (first, last) = range.split_once('-').unwrap_or((range, range));
                let number = |n: &str| n.parse::<usize>().expect("a number");
                number(first)..number(last) + 1
            })
            .collect()
    };
    Lines::new(on("-"), on("+"))
}

fn place(file: usize, of: &str) -> Place {
    Place {
        file,
        lines: Some(lines(of)),
    }
}

/// Every position of `file`'s rows from its top, by moving down.
fn walk(doc: &mut Document<()>, file: usize, arrange: Arranged) -> Vec<Pos> {
    let mut pos = Pos {
        file,
        part: doc.first_part(file),
        ..Pos::default()
    };
    let mut out = vec![pos];
    while doc.next_row(&mut pos, arrange) {
        out.push(pos);
    }
    out
}

/// The row at `pos`: its lines' numbers from 0, after `-`, `+` or a space; a
/// fold as `[lines]`, opened `[lines v`; a gap's separator as `~hidden`.
fn shown(doc: &mut Document<()>, pos: Pos, arrange: Arranged) -> String {
    let lines = doc.row_lines(pos, arrange);
    match doc.row(pos, arrange) {
        Some(Content::Start(_)) => "@@".to_owned(),
        Some(Content::Separator { hidden, .. }) => format!("~{hidden}"),
        Some(Content::Block { id, .. }) => format!("#{}", id.0),
        Some(Content::Hunk {
            row: Row::Fold { len, n, .. },
            ..
        }) => format!("[{n}{}", if len == 0 { " v" } else { "]" }),
        Some(Content::Hunk {
            row: Row::Pair(old, new),
            ..
        }) if old != new => {
            let half = |n: Option<usize>| n.map_or_else(|| "_".to_owned(), |n| n.to_string());
            format!("{}|{}", half(lines[0]), half(lines[1]))
        }
        Some(Content::Gap { new, .. }) => format!(" {new}"),
        Some(Content::Hunk { .. }) => match lines {
            [Some(_), Some(new)] => format!(" {new}"),
            [Some(old), None] => format!("-{old}"),
            [None, Some(new)] => format!("+{new}"),
            [None, None] => "\\".to_owned(),
        },
        other => format!("{other:?}"),
    }
}

/// The rows of `file`, one space between them.
fn rows(doc: &mut Document<()>, file: usize, arrange: Arranged) -> String {
    let shown: Vec<String> = (walk(doc, file, arrange).into_iter())
        .map(|pos| shown(doc, pos, arrange).trim().to_owned())
        .collect();
    shown.join(" ")
}

/// Follows `settle` as a host whose screen is one row tall does, its file's
/// diff loaded when it waits for one.
fn follow(doc: &mut Document<()>, settle: Option<Settle>, load: &dyn Fn(usize) -> Box<File>) {
    doc.normalize(unified);
    let at = match settle {
        None | Some(Settle::Keep) => return,
        Some(Settle::Land(at)) => Some(at),
        Some(Settle::Open { file, .. }) => doc.open(file, unified),
        Some(Settle::Edge { file, last }) => doc.edge(file, last, unified),
        Some(Settle::Wait { file, last }) => {
            doc.pending_land = Some((doc.pos, last));
            let settle = doc.load(file, Ok(load(file)));
            return follow(doc, settle, load);
        }
    };
    if let Some(at) = at {
        doc.pos = at;
        doc.landed(at);
    }
}

fn loaded(_: usize) -> Box<File> {
    unreachable!("every diff is loaded")
}

/// Every line that isn't one of `lines`.
fn others(lines: &Lines) -> Lines {
    let all = || Some(0..usize::MAX);
    Lines::new(all(), all()).without(lines)
}

impl Document<()> {
    /// Has only `lines` of `file` show, the others set aside, or with `None`
    /// all of them again.
    fn set_lines(&mut self, file: usize, lines: Option<Lines>, arrange: Arranged) {
        let aside: Vec<Lines> = lines.into_iter().map(|lines| others(&lines)).collect();
        self.set_aside(file, &aside.into(), arrange);
    }
}

/// The first row and the last on a screen of `height` rows.
fn screen(doc: &mut Document<()>, height: usize, arrange: Arranged) -> (Pos, Pos) {
    let (first, mut last) = (doc.pos, doc.pos);
    for _ in 1..height {
        doc.next_row(&mut last, arrange);
    }
    (first, last)
}

/// Reads on through the places as a host whose screen is `height` rows tall
/// does, the row gone to at its top. False once there's nothing more.
fn read(
    doc: &mut Document<()>,
    (height, forward): (usize, bool),
    load: &dyn Fn(usize) -> Box<File>,
) -> bool {
    let from = doc.place(unified);
    let on = screen(doc, height, unified);
    let settle = doc.next_unseen(from, on, forward, unified);
    let goes = settle.is_some();
    follow(doc, settle, load);
    goes
}

/// Where the view is: its file and what its top row shows.
fn top(doc: &mut Document<()>) -> (usize, String) {
    let pos = doc.pos;
    (pos.file, shown(doc, pos, unified).trim().to_owned())
}

/// Chosen lines show with the unchanged lines beside them. The others fold,
/// one row for each run, over the gaps and the hunks between chosen lines,
/// and all shows again once nothing is chosen.
#[test]
fn lines_not_chosen_fold_into_one_row_a_run() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    let whole = rows(&mut doc, 0, unified);
    assert_eq!(
        whole,
        "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 17 18 19 -15 +20 21 22 23 ~9 33 34 35 +36 +37 \
         +38 39 40 41 ~16"
    );
    doc.set_lines(0, Some(lines("+36-38")), unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [7] ~9 33 34 35 +36 +37 +38 39 40 41 ~16"
    );
    doc.set_lines(0, Some(lines("+6-7")), unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 2 3 4 +5 +6 +7 [7] ~16",
        "the one line before shows, and what follows is one fold"
    );
    doc.set_lines(0, Some(Lines::default()), unified);
    assert_eq!(rows(&mut doc, 0, unified), "~2 [10] ~16");
    doc.set_lines(0, None, unified);
    assert_eq!(rows(&mut doc, 0, unified), whole);
}

/// In a hunk with no chosen line, one changed line folds as any other does,
/// and so do blank ones, beside a hunk with some or not.
#[test]
fn one_line_away_from_the_chosen_ones_folds() {
    let (old, new) = texts(
        60,
        &[
            (5, &["", "", "line 5"]),
            (25, &["", "a", "line 25", ""]),
            (45, &["alone", "line 45"]),
        ],
    );
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_lines(0, Some(lines("+28")), unified);
    assert_eq!(rows(&mut doc, 0, unified), "~2 [3] +28 29 [2] ~12");
    doc.set_lines(0, Some(lines("+27 +30")), unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [2] ~14 24 25 26 +27 +28 29 +30 31 32 33 ~13 [1] ~12"
    );
}

/// A run of one changed line, or of blank lines alone, shows beside chosen
/// ones: a fold would take as much room.
#[test]
fn one_line_or_blank_lines_alone_show() {
    let (old, new) = texts(
        40,
        &[
            (5, &["one", "", " ", "two", "three", "line 5"]),
            (20, &["chosen", "line 20", "alone"]),
        ],
    );
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_lines(0, Some(lines("+5 +8 +25")), unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~9 22 23 24 +25 26 +27 28 29 30 ~16"
    );
}

/// Lines are chosen one by one: split view keeps the pairs the whole block
/// has, with an empty half beside a folded line, which its fold counts.
#[test]
fn a_folded_lines_pair_keeps_its_row() {
    let old = "a0\na1\na2\na3\nk\n";
    let new = "b0\nb1\nb2\nb3\nk\n";
    let mut doc = document(&[("a.txt", old, new)]);
    // The old line of the first pair and the new one of the last.
    doc.set_lines(0, Some(lines("-0 -3 +3")), unified);
    assert_eq!(rows(&mut doc, 0, unified), "@@ -0 [2] -3 [3] +3 4");
    assert_eq!(rows(&mut doc, 0, split), "@@ [3] 0|_ [2] 3|3 4");
    assert_eq!(
        doc.shown_counts(0),
        Some(Counts {
            added: 1,
            removed: 2
        })
    );
}

/// What acts on a hunk takes the lines of its places and those only set
/// aside, and leaves out the rest, but for what was replaced by something it
/// takes, or took its place: the other version of an edited line, and where
/// the diff has none of a removed one, the whole block. Those, and what's
/// folded, are to show first.
#[test]
fn a_hunk_goes_with_what_is_only_out_of_sight() {
    let (old, new) = texts(
        20,
        &[
            (3, &["none of", "those before"]),
            (6, &["line 6", "one", "two", "three"]),
        ],
    );
    let mut doc = document(&[("a.txt", &old, &new)]);
    let taken = |doc: &Document<()>| {
        let (picked, first) = doc.taken_lines(0, 0).expect("loaded");
        (picked.old, picked.new, first.len())
    };
    doc.set_aside(0, &[lines("+4 +8-9")].into(), unified);
    assert_eq!(taken(&doc), (vec![3], vec![3, 4, 8, 9, 10], 3));

    // Of the block a line of the new ones is named, and two of those added.
    let place = |lines: Lines| Place {
        file: 0,
        lines: Some(lines),
    };
    doc.set_aside(0, &Arc::default(), unified);
    doc.set_places(vec![place(lines("+4 +8"))], unified);
    assert_eq!(taken(&doc), (vec![3], vec![3, 4, 8], 2));
    doc.set_places(vec![place(lines("+9-10"))], unified);
    assert_eq!(taken(&doc), (vec![], vec![9, 10], 0));

    let (old, new) = texts(9, &[(3, &["line 3 edited", "new one", "new two"])]);
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_places(vec![place(lines("+3"))], unified);
    assert_eq!(taken(&doc), (vec![3], vec![3], 1));
    doc.set_places(vec![place(lines("+4"))], unified);
    assert_eq!(taken(&doc), (vec![], vec![4], 0));
}

/// Opened in place, a fold shows its lines and gaps below its row, which
/// stays; folded again, from any row in it, it's as before. The top goes
/// from the row to the first line, and from a line to the row.
#[test]
fn a_fold_opens_in_place_and_folds_again() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_lines(0, Some(lines("+36-38")), unified);
    let folded = rows(&mut doc, 0, unified);
    let at = walk(&mut doc, 0, unified)[1];
    assert!(!doc.set_opened(at, false, unified), "folded already");
    doc.pos = at;
    assert!(doc.set_opened(at, true, unified));
    assert_eq!(top(&mut doc), (0, "2".to_owned()));
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [7 v 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 17 18 19 -15 +20 21 22 23 ~9 33 34 35 +36 \
         +37 +38 39 40 41 ~16"
    );
    // Part of a gap in it revealed, its lines stay, as two runs.
    assert!(doc.reveal_lines(0, Side::New, 14..15, 0, unified));
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [5 v 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~1 14 ~2 [2 v 17 18 19 -15 +20 21 22 23 ~9 33 \
         34 35 +36 +37 +38 39 40 41 ~16"
    );
    let on = |doc: &mut Document<()>, row: &str| {
        (walk(doc, 0, unified).into_iter())
            .find(|&pos| shown(doc, pos, unified) == row)
            .expect("shown")
    };
    doc.pos = on(&mut doc, "+7");
    assert!(doc.set_opened(doc.pos, false, unified));
    assert_eq!(top(&mut doc), (0, "[5]".to_owned()));
    let first = on(&mut doc, "[2 v");
    assert!(doc.set_opened(first, false, unified));
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [5] ~1 14 ~2 [2] ~9 33 34 35 +36 +37 +38 39 40 41 ~16"
    );
    doc.set_lines(0, Some(lines("+36-37")), unified);
    doc.set_lines(0, Some(lines("+36-38")), unified);
    assert_ne!(rows(&mut doc, 0, unified), folded, "a gap is revealed");
}

/// Opened folds stay open over a reload that leaves the hunks where they
/// were, the diff evicted or not, and close over one that doesn't.
#[test]
fn opened_folds_stay_open_while_the_hunks_stay() {
    let (old, new) = busy();
    let moved = new.replace("line 44\n", "line forty four\n");
    for evicted in [false, true] {
        let mut doc = document(&[("a.txt", &old, &new)]);
        doc.set_lines(0, Some(lines("+36-38")), unified);
        let at = walk(&mut doc, 0, unified)[1];
        assert!(doc.set_opened(at, true, unified));
        let open = rows(&mut doc, 0, unified);
        let mut reload = |new: &str| {
            if evicted {
                doc.evict(0, &(0..0));
            }
            doc.restale();
            let _ = doc.load(0, Ok(prepared(diff_of("a.txt", &old, new))));
            rows(&mut doc, 0, unified)
        };
        assert_eq!(reload(&new), open, "evicted: {evicted}");
        assert!(reload(&moved).starts_with("~2 [7] ~9 33"), "{evicted}");
    }
}

/// Places are read in the order given, from one file to another and back, in
/// a line run two places share too, and wait for a diff: each time on to
/// what wasn't on screen, and back row by row. Which place it's on is known
/// at each. Nothing is past the last, or before the first.
#[test]
fn changes_follow_the_order_of_the_places() {
    let (old, new) = busy();
    let file = |i: usize| prepared(diff_of(["a.txt", "b.txt", "c.txt"][i], &old, &new));
    let mut doc = Document::<()>::default();
    for i in 0..3 {
        doc.push(file(i).diff().change.clone(), Source::Repo);
    }
    let _ = doc.load(0, Ok(file(0)));
    let _ = doc.open(0, unified);
    let places = vec![
        place(0, "+7-9"),
        place(2, "+36-38"),
        // In the same run of added lines, above the first.
        place(0, "+5-6"),
        place(1, "-15 +20 +36"),
    ];
    doc.set_places(places.clone(), unified);
    assert_eq!(doc.places(), places);
    assert_eq!(doc.place(unified), None, "above them all");
    let mut seen = Vec::new();
    while read(&mut doc, (3, true), &file) {
        let (file, row) = top(&mut doc);
        seen.push((doc.place(unified).expect("on one"), file, row));
    }
    let stop = |place, file, row: &str| (place, file, row.to_owned());
    let expected = [
        stop(0, 0, "+7"),
        stop(1, 2, "+36"),
        stop(2, 0, "+5"),
        stop(3, 1, "-15"),
        stop(3, 1, "+36"),
    ];
    assert_eq!(seen, expected);
    let mut back = Vec::new();
    while read(&mut doc, (3, false), &file) {
        let (_, row) = top(&mut doc);
        back.push((doc.place(unified).expect("on one"), row));
    }
    let expected = [
        (3, "+20"),
        (3, "-15"),
        (2, "+6"),
        (2, "+5"),
        (1, "+38"),
        (1, "+37"),
        (1, "+36"),
        (0, "+9"),
        (0, "+8"),
        (0, "+7"),
    ];
    assert_eq!(back, expected.map(|(place, row)| (place, row.to_owned())));
    assert_eq!(top(&mut doc), (0, "+7".to_owned()), "stays on the first");
}

/// The next and previous file follow the places, whose files may come again;
/// a file gone to by itself shows at its next place.
#[test]
fn files_follow_the_order_of_the_places() {
    let (old, new) = busy();
    let mut doc = document(&[
        ("a.txt", &old, &new),
        ("b.txt", &old, &new),
        ("c.txt", &old, &new),
    ]);
    doc.set_places(
        vec![
            place(2, "+5-6"),
            place(2, "+36-38"),
            place(0, "+36-38"),
            place(2, "+20"),
        ],
        unified,
    );
    let settle = doc.goto_place(0, unified);
    follow(&mut doc, settle, &loaded);
    let mut seen = vec![top(&mut doc)];
    for forward in [true, true, false, false] {
        let settle = doc.next_file(forward, unified);
        follow(&mut doc, settle, &loaded);
        seen.push(top(&mut doc));
    }
    let at = |file, row: &str| (file, row.to_owned());
    assert_eq!(
        seen,
        [
            at(2, "+5"),
            at(0, "+36"),
            at(2, "+20"),
            at(0, "+36"),
            at(2, "+5")
        ]
    );
    assert_eq!(doc.next_file(false, unified), None);
    let settle = doc.goto_file(1);
    follow(&mut doc, settle, &loaded);
    assert_eq!(rows(&mut doc, 1, unified), "~2 [10] ~16", "in no place");
    assert_eq!(doc.place(unified), Some(0), "the last gone to");

    doc.set_places(Vec::new(), unified);
    let settle = doc.next_file(true, unified);
    follow(&mut doc, settle, &loaded);
    assert_eq!(doc.pos.file, 2, "the list's order");
}

/// Scrolled away from where it went, the view is in the place it's on or
/// last past, and `n` goes on from there.
#[test]
fn the_place_is_the_one_the_view_is_in() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_places(vec![place(0, "+5-6"), place(0, "+36-38")], unified);
    let settle = doc.goto_place(0, unified);
    follow(&mut doc, settle, &loaded);
    let rows = walk(&mut doc, 0, unified);
    let last = *rows.last().expect("rows");
    for pos in rows {
        doc.pos = pos;
        let row = shown(&mut doc, pos, unified);
        let expected = match row.trim().parse::<usize>() {
            _ if pos == last => 1,
            Ok(line) if line >= 36 => 1,
            _ => 0,
        };
        assert_eq!(doc.place(unified), Some(expected), "at {row}");
    }
    assert!(!read(&mut doc, (1, true), &loaded));
}

/// Blank lines are nothing to go to, such as those a class has between its
/// methods, but where there's nothing else of a place.
#[test]
fn blank_lines_are_no_stop() {
    let added = ["class", "one", "", "two", "", "three", "line 5"];
    let (old, new) = texts(20, &[(5, &added)]);
    let mut doc = document(&[("a.txt", &old, &new)]);
    let places = ["+5 +7 +9", "+6", "+8", "+7"].map(|of| place(0, of));
    doc.set_places(places.to_vec(), unified);
    let mut seen = Vec::new();
    while read(&mut doc, (1, true), &loaded) {
        seen.push((doc.place(unified), top(&mut doc).1));
        assert!(seen.len() < 9, "{seen:?}");
    }
    let at = |place, row: &str| (Some(place), row.to_owned());
    let stops = [at(0, "+5"), at(1, "+6"), at(2, "+8"), at(3, "+7")];
    assert_eq!(seen, stops);
}

/// What's on screen already is passed over, a place or part of one, and how
/// far a place is read is told by the last row that shows.
#[test]
fn what_is_on_screen_is_read() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    let places = ["+5", "+7", "+8-20", "+36-38"].map(|of| place(0, of));
    doc.set_places(places.to_vec(), unified);
    doc.top();
    let mut seen = vec![];
    let mut went = true;
    while went {
        let (_, last) = screen(&mut doc, 8, unified);
        let at = doc.place(unified);
        let progress = at.and_then(|at| doc.place_progress(at, last, unified));
        seen.push((top(&mut doc).1, at, progress));
        went = read(&mut doc, (8, true), &loaded);
    }
    let at = |row: &str, place, down, all| (row.to_owned(), Some(place), Some((down, all)));
    assert_eq!(
        seen,
        [
            ("~2".to_owned(), None, None),
            at("+9", 2, 2, 3),
            at("+20", 2, 3, 3),
            at("+36", 3, 3, 3),
        ]
    );
}

/// What was on screen once isn't gone to again, in the file shown or another,
/// however the places are ordered, until an edit makes it other lines or it's
/// forgotten.
#[test]
fn what_was_on_screen_is_not_gone_back_to() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new), ("b.txt", &old, &new)]);
    let places = [(0, "+20"), (1, "+5"), (0, "+5-9"), (0, "+36-38"), (1, "+6")];
    doc.set_places(places.map(|(file, of)| place(file, of)).to_vec(), unified);
    let stops = |doc: &mut Document<()>| {
        doc.pos = walk(doc, 0, unified)[0];
        let on = screen(doc, 9, unified);
        let mut settle = doc.next_unseen(None, on, true, unified);
        let mut seen = Vec::new();
        while settle.is_some() {
            follow(doc, settle, &loaded);
            let at = doc.place(unified);
            seen.push((at.expect("on one"), top(doc).1));
            let on = screen(doc, 9, unified);
            settle = doc.next_unseen(at, on, true, unified);
        }
        seen
    };
    let at = |place, row: &str| (place, row.to_owned());
    // The first screen has all of the third place, the next a line of the
    // fourth.
    let each = [at(0, "+20"), at(1, "+5"), at(3, "+37")];
    assert_eq!(stops(&mut doc), each);
    assert_eq!(stops(&mut doc), [], "each was on screen");

    let (before, now) = (diff_of("a.txt", &old, &new), new.replace("\nx\n", "\nxx\n"));
    let after = diff_of("a.txt", &old, &now);
    doc.seen_reloaded(0, &before, &after);
    assert_eq!(stops(&mut doc), [at(3, "+36")], "what was edited");
    doc.forget_seen();
    assert_eq!(stops(&mut doc), each);
}

/// A place without a changed line to show, a binary file's or one whose
/// lines changed since, is gone to at its file's top, and gone on from.
#[test]
fn a_place_without_changed_lines_is_its_files_top() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new), ("b.bin", "", "")]);
    doc.set_places(
        vec![
            place(0, "+36-38"),
            Place {
                file: 1,
                lines: None,
            },
            place(0, "+0-1"),
            place(0, "+5-6"),
        ],
        unified,
    );
    let mut seen = Vec::new();
    while read(&mut doc, (3, true), &loaded) {
        seen.push((doc.place(unified), doc.pos.file));
        assert!(seen.len() < 9, "{seen:?}");
    }
    assert_eq!(
        seen,
        [(Some(0), 0), (Some(1), 1), (Some(2), 0), (Some(3), 0)]
    );
}

/// Without an order, `n` goes on through the files as listed, over the
/// folds; a file with nothing shown is one stop, its fold.
#[test]
fn a_file_all_folded_is_one_stop() {
    let (old, new) = busy();
    let mut doc = document(&[
        ("a.txt", &old, &new),
        ("b.txt", &old, &new),
        ("c.txt", &old, &new),
    ]);
    doc.set_lines(0, Some(lines("+5-6 +37-38")), unified);
    doc.set_lines(1, Some(Lines::default()), unified);
    let _ = doc.open(0, unified);
    let mut seen = Vec::new();
    while let Some(settle) = doc.next_change(unified) {
        follow(&mut doc, Some(settle), &loaded);
        seen.push(top(&mut doc));
    }
    let at = |file, row: &str| (file, row.to_owned());
    assert_eq!(
        seen,
        [
            at(0, "+5"),
            at(0, "+37"),
            at(1, "[10]"),
            at(2, "+5"),
            at(2, "-15"),
            at(2, "+36")
        ]
    );
    let settle = doc.goto_file(1);
    follow(&mut doc, settle, &loaded);
    let settle = doc.prev_change(unified);
    follow(&mut doc, settle, &loaded);
    assert_eq!(top(&mut doc), at(0, "+37"));
}

/// Each run of lines set aside is a fold of its kind, with what's among
/// them, next to one of another kind too. A fold is nothing to go to.
#[test]
fn folds_are_of_a_kind() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new), ("b.txt", &old, &new)]);
    let aside = [lines("+5-6 +37-38"), lines("+6-9 -15 +20")];
    doc.set_aside(0, &aside.into(), unified);
    let kinds = |doc: &mut Document<()>, file| -> Vec<(u32, u8)> {
        let rows = walk(doc, file, unified).into_iter();
        let kind = |pos| match doc.row(pos, unified)? {
            Content::Hunk {
                row: Row::Fold { n, kind, .. },
                ..
            } => Some((n, kind)),
            _ => None,
        };
        rows.filter_map(kind).collect()
    };
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [2] [5] ~9 33 34 35 +36 [2] ~16"
    );
    assert_eq!(kinds(&mut doc, 0), [(2, 1), (5, 2), (2, 1)]);

    // With all of a file set aside, the first of its folds is one.
    doc.set_aside(
        1,
        &[lines("+5-9"), others(&Lines::default())].into(),
        unified,
    );
    assert_eq!(rows(&mut doc, 1, unified), "~2 [5] ~4 [5] ~16");
    let stops = |doc: &mut Document<()>| {
        let _ = doc.open(0, unified);
        doc.landed(doc.pos);
        let mut stops = Vec::new();
        while let Some(settle) = doc.next_change(unified) {
            follow(doc, Some(settle), &loaded);
            stops.push(top(doc));
        }
        stops
    };
    let at = |file, row: &str| (file, row.to_owned());
    assert_eq!(stops(&mut doc), [at(0, "+36"), at(1, "[5]")]);

    // In a place, its own fold still.
    doc.set_places(vec![place(0, "+5-9 +36-38")], unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [2] [3] ~4 [2] ~9 33 34 35 +36 [2] ~16"
    );
    assert_eq!(kinds(&mut doc, 0), [(2, 1), (3, 2), (2, 0), (2, 1)]);
    doc.top();
    let mut seen = Vec::new();
    while read(&mut doc, (1, true), &loaded) {
        seen.push(top(&mut doc).1);
    }
    assert_eq!(seen, ["+36"]);
}

/// Files visited while places show are where they were left before, and the
/// one shown keeps its line.
#[test]
fn files_are_where_they_were_before_the_places() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new), ("b.txt", &old, &new)]);
    let whole = rows(&mut doc, 0, unified);
    let _ = doc.open(0, unified);
    let left = (walk(&mut doc, 0, unified).into_iter())
        .find(|&pos| shown(&mut doc, pos, unified) == "+36")
        .expect("it shows");
    doc.pos = left;
    doc.set_places(vec![place(1, "+5-9"), place(0, "+5-9")], unified);
    assert_eq!(top(&mut doc), (0, "[5]".to_owned()), "its line folded");
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 [5] ~16"
    );
    let settle = doc.goto_place(1, unified);
    follow(&mut doc, settle, &loaded);
    let settle = doc.next_file(false, unified);
    follow(&mut doc, settle, &loaded);
    let on = top(&mut doc);
    assert_eq!(on, (1, "+5".to_owned()));
    doc.set_places(Vec::new(), unified);
    assert_eq!(top(&mut doc), (1, "+5".to_owned()), "its line stays");
    assert_eq!(rows(&mut doc, 0, unified), whole);
    let settle = doc.goto_file(0);
    follow(&mut doc, settle, &loaded);
    assert_eq!(doc.pos, left);
}

/// Revealing lines opens the fold they're in, and only that one; those of a
/// gap in a fold show between two.
#[test]
fn revealing_lines_opens_their_fold() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_lines(0, Some(lines("+20")), unified);
    assert_eq!(rows(&mut doc, 0, unified), "~2 [6] +20 21 22 23 ~9 [3] ~16");
    assert!(doc.reveal_lines(0, Side::New, 37..38, 2, unified));
    assert!(!doc.reveal_lines(0, Side::New, 37..38, 2, unified), "shown");
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [6] +20 21 22 23 ~9 [3 v 33 34 35 +36 +37 +38 39 40 41 ~16"
    );
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_lines(0, Some(Lines::default()), unified);
    assert!(doc.reveal_lines(0, Side::New, 28..29, 2, unified));
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 [7] ~2 26 27 28 29 30 ~2 [3] ~16"
    );
}

/// Annotations placed on folded lines leave them folded, those of a gap
/// too, which shows theirs once no fold has it.
#[test]
fn placing_annotations_opens_no_fold() {
    let (old, new) = busy();
    let on = |line: usize| Placement::Placed {
        id: "c".to_owned(),
        side: Side::New,
        lines: line..line + 1,
    };
    let mut doc = document(&[("a.txt", &old, &new)]);
    let shown = "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 17 18 19 -15 +20 21 22 23 ~2 26 27 28 29 30 \
                 ~2 33 34 35 +36 +37 +38 39 40 41 ~16";
    for places in [false, true] {
        let choose = |doc: &mut Document<()>, of: Option<&str>| {
            if places {
                let places = of.map(|of| place(0, of));
                doc.set_places(places.into_iter().collect(), unified);
            } else {
                doc.set_lines(0, of.map(lines), unified);
            }
        };
        choose(&mut doc, Some("+5-9"));
        let folded = rows(&mut doc, 0, unified);
        assert_eq!(folded, "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 [5] ~16");
        assert!(!doc.reveal_annotations(0, &[on(28), on(37)], unified));
        assert_eq!(rows(&mut doc, 0, unified), folded);
        choose(&mut doc, None);
        assert_eq!(rows(&mut doc, 0, unified), shown);
        doc = document(&[("a.txt", &old, &new)]);
    }
    // Opening the fold in place shows them too.
    doc.set_lines(0, Some(lines("+5-9")), unified);
    assert!(!doc.reveal_annotations(0, &[on(28)], unified));
    assert!(doc.open_folds(0, &lines("+20"), &unified));
    let open = rows(&mut doc, 0, unified);
    assert!(open.contains(" 26 27 28 29 30 "), "{open}");
}

/// The overview marks the changed lines that show, those of a fold opened in
/// place too.
#[test]
fn the_overview_marks_what_shows() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    let marked = |doc: &mut Document<()>| -> Vec<usize> {
        doc.marks(0, false).iter().map(|m| m.0).collect()
    };
    let all = [5, 6, 7, 8, 9, 20, 20, 36, 37, 38];
    assert_eq!(marked(&mut doc), all);
    doc.set_lines(0, Some(lines("+36-38")), unified);
    assert_eq!(marked(&mut doc), [36, 37, 38]);
    let fold = walk(&mut doc, 0, unified)[1];
    assert!(doc.set_opened(fold, true, unified));
    assert_eq!(marked(&mut doc), all);
}

/// Places given again, as once one file's lines have other numbers, leave
/// the others' files as they were: the folds opened in them, the place the
/// view is in and the search's matches.
#[test]
fn places_given_again_leave_the_same_ones_alone() {
    let (old, new) = busy();
    let mut doc = document(&[
        ("a.txt", &old, &new),
        ("b.txt", &old, &new),
        ("c.txt", &old, &new),
    ]);
    // Two start on one line: only where it went tells which the view is in.
    let places = vec![place(0, "+5-6"), place(1, "+36-38"), place(1, "+36-37")];
    doc.set_places(places.clone(), unified);
    let settle = doc.goto_place(1, unified);
    follow(&mut doc, settle, &loaded);
    let at = walk(&mut doc, 1, unified)[1];
    assert!(doc.set_opened(at, true, unified));
    let open = rows(&mut doc, 1, unified);
    assert_eq!(doc.place(unified), Some(1));
    let diff = Arc::clone(doc.diff_of(1).expect("loaded"));
    let matches = find(&diff, None, None, &[], &Needle::new("x"), || false);
    doc.search = Some(Found {
        file: 1,
        hidden: Vec::new(),
        blocks_version: 0,
        reading: doc.reading_in(1),
        matches: Arc::new(matches.expect("not cancelled")),
        current: None,
    });

    let mut now = places;
    now[0] = place(0, "+6-7");
    now.insert(1, place(2, "+5-6"));
    doc.set_places(now, unified);
    assert_eq!(doc.place(unified), Some(2));
    assert_eq!(rows(&mut doc, 1, unified), open);
    assert!(doc.search.is_some());
    assert!(rows(&mut doc, 0, unified).starts_with("~2 2 3 4 +5 +6 +7 [7]"));
}

/// What's left of some lines without others are the parts of their runs the
/// others don't reach, on each side by itself.
#[test]
fn lines_are_taken_from_others_and_put_together() {
    let all = lines("-3-9 +1-4 +8-9");
    let some = lines("-1-3 -5-6 -9-12 +8-9");
    let left = all.without(&some);
    assert_eq!(left, lines("-4 -7-8 +1-4"));
    assert_eq!(left.len(), 7);
    assert_eq!(left.and(&lines("-5-6 +5")), lines("-4-8 +1-5"));
    assert!(all.without(&all).is_empty());
}

/// Lines go with their text to a later diff of the file: above an edit they
/// keep their numbers, below it they move, and in it they're what's there
/// now. An edit that only adds or removes lines is one too.
#[test]
fn lines_follow_an_edit_of_their_file() {
    let before = diff_of("a.txt", "o\n", "a\nb\nc\nd\ne\nf\n");
    let follow = |now: &str, of: &str| {
        let now = diff_of("a.txt", "o\n", now);
        lines(of).follow(&before, &now)
    };
    assert_eq!(follow("a\nb\nc\nd\ne\nf\n", "-0 +1-4"), lines("-0 +1-4"));
    assert_eq!(follow("a\nb\nX\nY\nd\ne\nf\n", "+0 +4"), lines("+0 +5"));
    assert_eq!(follow("a\nb\nX\nY\nd\ne\nf\n", "+2"), lines("+2-3"));
    assert_eq!(follow("a\nb\nX\nc\nd\ne\nf\n", "+1-2 +4"), lines("+1-3 +5"));
    // Added right above or below them, it's none of them.
    assert_eq!(follow("a\nb\nX\nc\nd\ne\nf\n", "+2-3"), lines("+3-4"));
    assert_eq!(follow("a\nb\nX\nc\nd\ne\nf\n", "+0-1"), lines("+0-1"));
    assert_eq!(follow("a\nf\n", "+0 +2 +5"), lines("+0 +1"));
}

/// A file no document shows reads as one that does with the same lines
/// chosen.
#[test]
fn a_file_reads_by_itself_as_in_a_document() {
    let (old, new) = busy();
    let file = prepared(diff_of("a.txt", &old, &new));
    let mut doc = document(&[("a.txt", &old, &new)]);
    for of in ["+5-9", "+20", ""] {
        doc.set_places(vec![place(0, of)], unified);
        let shows = doc.chosen(0).expect("some").clone();
        assert_eq!(shows.lines, Some(lines(of)));
        assert_eq!(file.reading(shows), doc.reading_in(0));
    }
    doc.set_places(vec![place(0, "-0-60 +0-60")], unified);
    assert_eq!(file.reading(doc.chosen(0).expect("some").clone()), None);
}

/// A diff's changed lines sort into sets by whose they are. Two versions of
/// an edited line go together: both are in the sets of either.
#[test]
fn an_edits_versions_go_together() {
    let old = "fn one() {}\nlet total = count + 1;\nkept\ngone\n";
    let new = "fn other_name_entirely(x: u8) {}\nlet total = count + 2;\nkept\n";
    let fd = diff_of("a.rs", old, new);
    let of = |line: &Line| match line.kind {
        LineKind::Removed if line.old == 3 => None,
        LineKind::Removed => Some(0),
        LineKind::Added => Some(1),
        LineKind::Context => unreachable!("not changed"),
    };
    assert_eq!(
        Lines::split(&fd, 3, of),
        [lines("-0-1 +1"), lines("-1 +0-1"), Lines::default()]
    );
}

/// Only the hunks that show want emphasis: a fold that goes on over
/// thousands asks for none of them.
#[test]
fn folded_hunks_want_no_work() {
    let (old, new) = busy();
    let mut doc = document(&[("a.rs", &old, &new)]);
    doc.set_lines(0, Some(lines("+36-38")), unified);
    let rows = walk(&mut doc, 0, unified);
    let missing: Vec<Missing> = (doc.missing(rows[0], rows[rows.len() - 1])).collect();
    assert_eq!(missing, [Missing::Emphasis(2)]);
}

/// The lines chosen go with their files, sorted or with a page put first.
#[test]
fn places_go_with_their_files() {
    let (old, new) = busy();
    let mut doc = document(&[
        ("c.txt", &old, &new),
        ("a.txt", &old, &new),
        ("b.txt", &old, &new),
    ]);
    let places = [place(0, "+5-6"), place(2, "+5-6"), place(1, "+36-38")];
    doc.set_places(places.to_vec(), unified);
    let settle = doc.goto_place(2, unified);
    follow(&mut doc, settle, &loaded);
    let folded = rows(&mut doc, 0, unified);
    assert!(doc.sort_by_path());
    let files = |doc: &Document<()>| doc.places().iter().map(|p| p.file).collect::<Vec<_>>();
    assert_eq!(files(&doc), [2, 1, 0]);
    assert_eq!(rows(&mut doc, 2, unified), folded);
    let mut page = diff_of("", "", "").change;
    (page.old, page.new) = (None, None);
    doc.set_page(Some((page, 1)));
    assert_eq!(files(&doc), [3, 2, 1]);
    doc.set_page(None);
    assert_eq!(files(&doc), [2, 1, 0]);
    assert_eq!(doc.place(unified), Some(2), "still in a.txt's");
}

/// A piped file has only its hunks: a fold goes on over the lines between,
/// which never open.
#[test]
fn a_piped_file_folds_its_hunks() {
    let (old, new) = busy();
    let fd = diff_of("a.txt", &old, &new);
    let sides = patch::Sides {
        headings: vec![Vec::new(); fd.hunks.len()],
        old: fd.old,
        new: fd.new,
        hunks: fd.hunks,
    };
    let change = fd.change;
    let mut doc = Document::<()>::default();
    let piped = Piped {
        status: FileStatus::Modified,
        binary: false,
        counts: Counts::default(),
        combined: None,
        patch: (),
    };
    doc.push(change.clone(), Source::Piped(piped.into()));
    let _ = doc.load(0, Ok(Box::new(File::piped(change, sides, false))));
    doc.set_lines(0, Some(lines("+5-9")), unified);
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 [5] ~16"
    );
    let at = walk(&mut doc, 0, unified)[13];
    assert!(doc.set_opened(at, true, unified));
    assert_eq!(
        rows(&mut doc, 0, unified),
        "~2 2 3 4 +5 +6 +7 +8 +9 10 11 12 ~4 [5 v 17 18 19 -15 +20 21 22 23 ~9 33 34 35 +36 \
         +37 +38 39 40 41 ~16"
    );
}

/// Read on one side alone a file shows whole, whatever is chosen, and
/// places lead through it; with both sides again the choice holds, the top
/// line kept or folded.
#[test]
fn file_view_shows_whole_and_keeps_the_places() {
    let (old, new) = busy();
    let mut doc = document(&[("a.txt", &old, &new)]);
    doc.set_places(vec![place(0, "+36-38"), place(0, "+20")], unified);
    let folded = rows(&mut doc, 0, unified);
    doc.set_reading(Some(Side::New), unified, unified);
    assert_eq!(walk(&mut doc, 0, unified).len(), new.lines().count());
    assert_eq!(doc.shown_counts(0), doc.file(0).map(File::counts));
    let mut seen = Vec::new();
    while read(&mut doc, (3, true), &loaded) {
        seen.push((
            doc.place(unified),
            doc.row_lines(doc.pos, unified)[1].expect("a line"),
        ));
    }
    assert_eq!(seen, [(Some(0), 36), (Some(1), 20)]);
    doc.pos = walk(&mut doc, 0, unified)[8];
    doc.set_reading(None, unified, unified);
    assert_eq!(top(&mut doc), (0, "[6]".to_owned()));
    assert_eq!(rows(&mut doc, 0, unified), folded);
}

/// A rendered view shows whole, and places lead to the blocks drawn from
/// their lines; the line diff behind it folds.
#[test]
fn a_rendered_view_shows_whole() {
    let (old, new) = busy();
    let mut doc = document(&[("a.md", &old, &new)]);
    let source = Arc::clone(doc.diff_of(0).expect("loaded"));
    // Every two source lines render as one.
    let drawn = |text: &str| -> (String, Vec<Origin>) {
        let lines: Vec<&str> = text.lines().collect();
        let mut out = String::new();
        let mut origins = Vec::new();
        for (pair, k) in lines.chunks(2).zip(0u32..) {
            let _ = writeln!(out, "{}", pair.join(" "));
            let len = u32::try_from(pair.len()).expect("two");
            origins.push(Origin {
                start: 2 * k,
                end: 2 * k + len,
                first: true,
            });
        }
        (out, origins)
    };
    let ((a, old_origins), (b, new_origins)) = (drawn(&old), drawn(&new));
    let paint = [vec![Vec::new(); 25], vec![Vec::new(); 29]];
    let view = File::rendered_view(
        Arc::clone(&source),
        diff_of("a.md", &a, &b),
        [old_origins, new_origins],
        paint,
        80,
        "same",
    );
    doc.set_places(vec![place(0, "+36-37"), place(0, "+8")], unified);
    let folded = rows(&mut doc, 0, unified);
    let _ = doc.set_rendered(0, &source, Ok(Box::new(view)));
    let _ = doc.set_rendered_mode(true);
    assert!(!rows(&mut doc, 0, unified).contains('['));
    let mut seen = Vec::new();
    while read(&mut doc, (1, true), &loaded) {
        seen.push(doc.row_lines(doc.pos, unified)[1]);
    }
    assert_eq!(seen, [Some(18), Some(4)]);
    let _ = doc.set_rendered_mode(false);
    assert_eq!(rows(&mut doc, 0, unified), folded);
}

/// A conflicted file shows whole: a conflict is never folded away.
#[test]
fn a_conflicted_file_shows_whole() {
    let base = "a\nb\nc\n";
    let text = "a\n<<<<<<< ours\nx\n=======\ny\n>>>>>>> theirs\nc\n";
    let fd = diff_of("a.txt", base, text);
    let regions = conflict::regions(&fd.new, &conflict::Sides::default());
    assert_eq!(regions.len(), 1);
    let conflicts = conflict::Conflicts {
        regions,
        refused: None,
    };
    let mut doc = Document::<()>::default();
    doc.push(fd.change.clone(), Source::Repo);
    let prepare = File::prepare(&GRAMMARS, None);
    let file = prepare.conflicted(fd, conflicts, None, Whitespace::Exact, false);
    let _ = doc.load(0, Ok(Box::new(file)));
    let whole = rows(&mut doc, 0, unified);
    doc.set_lines(0, Some(Lines::default()), unified);
    assert_eq!(rows(&mut doc, 0, unified), whole);
}

/// Blocks on folded lines hang under their fold's row, those on lines of
/// its gaps and later hunks too, as a block under the file's last row does
/// when the last hunk folds into one above.
#[test]
fn blocks_hang_under_the_fold_their_line_is_in() {
    let (old, new) = texts(
        30,
        &[
            (5, &["a", "b", "line 5"]),
            (15, &["c", "line 15"]),
            (29, &["line 29", "d"]),
        ],
    );
    let mut doc = document(&[("a.txt", &old, &new)]);
    let line = |line| Attach::Line {
        side: Side::New,
        line,
    };
    let at = [Attach::End, line(24), line(33), line(5), line(17)];
    let blocks = (at.into_iter().zip(0u32..))
        .map(|(at, i)| Block {
            id: BlockId(i),
            at,
            text: "needle".into(),
        })
        .collect();
    doc.set_blocks(0, blocks, unified);
    doc.set_lines(0, Some(lines("+5-6")), unified);
    for arrange in BOTH {
        assert_eq!(
            rows(&mut doc, 0, arrange).replace("_|", "+"),
            "~2 2 3 4 +5 #3 +6 7 8 9 ~4 [2] #1 #2 #4 #0"
        );
    }
    // On a block's row as its line comes to show, the top stays on it.
    let pos = doc.block_pos(0, BlockId(2), unified).expect("placed");
    doc.pos = pos;
    doc.set_lines(0, None, unified);
    assert_eq!(top(&mut doc), (0, "#2".to_owned()));
    assert_ne!(doc.pos.part, pos.part);
    doc.set_lines(0, Some(lines("+5-6")), unified);
    assert_eq!(doc.pos, pos);

    // In split view the fold's row can have rows of its hunk under it.
    let (old, new) = texts(40, &[(5, &["x"]), (6, &["y"]), (7, &["z"]), (30, &["w"])]);
    let mut doc = document(&[("a.txt", &old, &new)]);
    let below = Block {
        id: BlockId(0),
        at: line(30),
        text: "needle".into(),
    };
    doc.set_blocks(0, vec![below], split);
    doc.set_lines(0, Some(lines("-5-7")), split);
    let shown = rows(&mut doc, 0, split);
    assert!(shown.contains("] #0"), "{shown}");
}

/// A diff of a few hunks: blank lines, lines edited, added and removed in
/// runs, gaps between them, and sides that may end without a newline.
fn any_texts() -> impl Strategy<Value = (String, String)> {
    let line = (0..9u8, 0..5u8);
    (
        prop::collection::vec(line, 0..60),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(lines, a, b)| {
            let (mut old, mut new) = (String::new(), String::new());
            for (i, (kind, word)) in lines.iter().enumerate() {
                let text = if *word == 0 {
                    String::new()
                } else {
                    format!("const A{i}: u32 = {word};")
                };
                match kind {
                    0 => writeln!(new, "{text}"),
                    1 => writeln!(old, "{text}"),
                    2 => writeln!(old, "{text}")
                        .and_then(|()| writeln!(new, "{text} // edited {word}")),
                    _ => {
                        // Enough of them to part two hunks, or one.
                        let lines = if *kind == 8 { 0..8 } else { 0..1 };
                        lines.into_iter().try_for_each(|k| {
                            writeln!(old, "const K{i}{k}: u32 = 0;")?;
                            writeln!(new, "const K{i}{k}: u32 = 0;")
                        })
                    }
                }
                .expect("writes");
            }
            for (text, strip) in [(&mut old, a), (&mut new, b)] {
                if strip {
                    text.pop();
                }
            }
            (old, new)
        })
}

/// Ranges of a side's lines.
fn ranges() -> impl Strategy<Value = Vec<Range<usize>>> {
    let range = (0..90usize, 1..8usize).prop_map(|(at, len)| at..at + len);
    prop::collection::vec(range, 0..5)
}

fn any_lines() -> impl Strategy<Value = Lines> {
    (ranges(), ranges()).prop_map(|(old, new)| Lines::new(old, new))
}

/// What happens to a file with lines chosen.
#[derive(Debug, Clone)]
enum Step {
    Choose(Option<Lines>),
    Place(Option<Lines>),
    Toggle(prop::sample::Index),
    Reveal(bool, usize),
    Expand(usize),
    Full,
    Structural,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        prop::option::weighted(0.8, any_lines()).prop_map(Step::Choose),
        prop::option::weighted(0.8, any_lines()).prop_map(Step::Place),
        any::<prop::sample::Index>().prop_map(Step::Toggle),
        (any::<bool>(), 0..90usize).prop_map(|(old, line)| Step::Reveal(old, line)),
        (0..6usize).prop_map(Step::Expand),
        Just(Step::Full),
        Just(Step::Structural),
    ]
}

fn side_of(old: bool) -> Side {
    if old { Side::Old } else { Side::New }
}

impl Step {
    fn run(&self, doc: &mut Document<()>, arrange: Arranged) {
        match self {
            Self::Choose(lines) => doc.set_lines(0, lines.clone(), arrange),
            Self::Place(lines) => {
                let places = lines.clone().map(|lines| Place {
                    file: 0,
                    lines: Some(lines),
                });
                doc.set_places(places.into_iter().collect(), arrange);
            }
            Self::Toggle(at) => {
                let rows = walk(doc, 0, arrange);
                let pos = rows[at.index(rows.len())];
                let opened = doc.set_opened(pos, true, arrange);
                assert!(opened != doc.set_opened(pos, true, arrange) || !opened);
                if !opened {
                    doc.set_opened(pos, false, arrange);
                }
            }
            Self::Reveal(old, line) => {
                doc.reveal_lines(0, side_of(*old), *line..*line + 1, 1, arrange);
            }
            Self::Expand(gap) => {
                doc.expand(0, *gap, arrange);
            }
            Self::Full => {
                doc.toggle_full(arrange);
            }
            Self::Structural => {
                let on = !doc.structural;
                doc.relayout(arrange, arrange, |doc| doc.structural = on);
            }
        }
        doc.normalize(arrange);
    }
}

/// A one-file document with its syntax diff ready.
fn rust_document(old: &str, new: &str) -> Document<()> {
    let mut doc = document(&[("a.rs", old, new)]);
    let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
    let result = File::prepare(&GRAMMARS, None).structural(&diff);
    doc.set_structural(0, &diff, result);
    doc
}

/// The changed lines of `diff`, each a side and a number.
fn changed(diff: &FileDiff) -> Vec<(Side, usize)> {
    let mut lines: Vec<(Side, usize)> = (diff.hunks.iter().flat_map(|h| &h.lines))
        .filter_map(|l| match l.kind {
            LineKind::Removed => Some((Side::Old, l.old)),
            LineKind::Added => Some((Side::New, l.new)),
            LineKind::Context => None,
        })
        .collect();
    lines.sort_by_key(|&(side, line)| (side.index(), line));
    lines
}

/// The changed lines the rows of `doc` show, and how many their folds say
/// they hide.
fn on_rows(doc: &mut Document<()>, arrange: Arranged) -> (Vec<(Side, usize)>, usize) {
    let (mut lines, mut folded) = (Vec::new(), 0);
    for pos in walk(doc, 0, arrange) {
        let Some(Content::Hunk {
            row, lines: body, ..
        }) = doc.row(pos, arrange)
        else {
            continue;
        };
        let on = match row {
            Row::Line(i) => [Some(i), None],
            Row::Pair(old, new) if old != new => [old, new],
            Row::Fold { len, n, .. } => {
                folded += if len > 0 { n as usize } else { 0 };
                continue;
            }
            _ => continue,
        };
        for i in on.into_iter().flatten() {
            let line = body.line(i);
            match line.state.kind() {
                Kind::Removed => lines.push((Side::Old, line.old.expect("numbered") - 1)),
                Kind::Added => lines.push((Side::New, line.new.expect("numbered") - 1)),
                Kind::Context | Kind::NoNewline => {}
            }
        }
    }
    lines.sort_by_key(|&(side, line)| (side.index(), line));
    (lines, folded)
}

/// The fold with line `line` of `side` in it, for a test without rows.
fn folded_at(doc: &Document<()>, side: Side, line: usize) -> bool {
    doc.reading_in(0)
        .is_some_and(|r| (r.folded.iter()).any(|f| f[side.index()].contains(&line)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Reading places to the end puts each of their lines on screen, however
    /// tall that is, none of the moves showing nothing new, and so does
    /// reading them back from the end of the last.
    #[test]
    fn reading_on_leaves_no_line_out(
        (old, new) in any_texts(),
        each in prop::collection::vec(any_lines(), 1..5),
        aside in any_lines(),
        height in 1..14_usize,
    ) {
        let mut doc = document(&[("a.rs", &old, &new)]);
        let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
        let text = |side: Side, line: usize| match side {
            Side::Old => diff.old.line(line),
            Side::New => diff.new.line(line),
        };
        let wanted: Vec<_> = (changed(&diff).into_iter())
            .filter(|&(side, line)| each.iter().any(|lines| lines.contains(side, line)))
            .filter(|&(side, line)| !aside.contains(side, line))
            .filter(|&(side, line)| !text(side, line).trim_ascii().is_empty())
            .collect();
        doc.set_aside(0, &[aside].into(), unified);
        let places = each.iter().map(|lines| Place { file: 0, lines: Some(lines.clone()) });
        doc.set_places(places.collect(), unified);
        doc.normalize(unified);
        for forward in [true, false] {
            let mut seen = Vec::new();
            if !forward {
                doc.pos = *walk(&mut doc, 0, unified).last().expect("rows");
                doc.rest_on(each.len() - 1);
            }
            loop {
                let (first, last) = screen(&mut doc, height, unified);
                for pos in walk(&mut doc, 0, unified) {
                    if (first..=last).contains(&pos) {
                        let [old, new] = doc.row_lines(pos, unified);
                        seen.extend(old.map(|line| (Side::Old, line)));
                        seen.extend(new.map(|line| (Side::New, line)));
                    }
                }
                let before = doc.pos;
                if !read(&mut doc, (height, forward), &loaded) {
                    break;
                }
                prop_assert!(doc.pos != before, "it goes nowhere");
                prop_assert!(seen.len() < 50_000, "there's no end to it");
            }
            for line in &wanted {
                prop_assert!(seen.contains(line), "{line:?} wasn't on screen, {forward}");
            }
        }
    }

    /// Whatever is chosen, opened and revealed, in both arrangements and
    /// with the syntax diff or without: the changed lines that show and
    /// those the folds count are the diff's, each once; every chosen line
    /// shows, and in a hunk without one none does; moving up visits the rows
    /// moving down did; the counts are of those that show; and what acts on
    /// the hunks takes each of those.
    #[test]
    fn shown_and_folded_lines_are_the_diffs(
        (old, new) in any_texts(),
        steps in prop::collection::vec(step(), 1..6),
        split_view in any::<bool>(),
    ) {
        let arrange = BOTH[usize::from(split_view)];
        let mut doc = rust_document(&old, &new);
        let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
        let all = changed(&diff);
        let (mut lines, mut places, mut opens) = (None, None, false);
        for step in &steps {
            step.run(&mut doc, arrange);
            match step {
                Step::Choose(to) => lines.clone_from(to),
                Step::Place(to) => places.clone_from(to),
                _ => {}
            }
            let (shown, folded) = on_rows(&mut doc, arrange);
            prop_assert_eq!(shown.len() + folded, all.len());
            let hidden: Vec<_> = (all.iter().copied())
                .filter(|&(side, line)| folded_at(&doc, side, line))
                .collect();
            let mut both = [shown.clone(), hidden].concat();
            both.sort_by_key(|&(side, line)| (side.index(), line));
            prop_assert_eq!(&both, &all);
            let chosen = |side: Side, line: usize| {
                let within = |of: &Option<Lines>| of.as_ref().is_none_or(|c| c.contains(side, line));
                within(&places) && within(&lines)
            };
            for &(side, line) in &all {
                if chosen(side, line) {
                    prop_assert!(shown.contains(&(side, line)), "{side:?} {line} folded");
                }
            }

            opens |= matches!(step, Step::Toggle(_) | Step::Reveal(..));
            for hunk in diff.hunks.iter().filter(|_| !opens && !doc.structural) {
                let of = |&(side, line): &(Side, usize)| hunk_lines(hunk, side).contains(&line);
                let on = |&(side, line): &(Side, usize)| chosen(side, line);
                prop_assert!(
                    all.iter().copied().filter(of).any(|line| on(&line)) || !shown.iter().any(of),
                    "lines show in a hunk with none chosen"
                );
            }

            let down = walk(&mut doc, 0, arrange);
            let mut pos = *down.last().expect("a row");
            prop_assert_eq!(doc.bottom(0, arrange), pos);
            for at in down.iter().rev().skip(1) {
                prop_assert!(doc.prev_row(&mut pos, arrange));
                prop_assert_eq!(pos, *at);
            }
            prop_assert!(!doc.prev_row(&mut pos, arrange));

            for part in down.chunk_by(|a, b| a.part == b.part) {
                let lines: Vec<String> = (part.iter())
                    .filter_map(|&pos| match doc.segment(0, pos.part)? {
                        Segment::Hunk(_) => Some(self::shown(&mut doc, pos, arrange)),
                        _ => None,
                    })
                    .collect();
                let changed = |row: &String| !row.starts_with([' ', '[', '\\']);
                let context = |row: &String| row.starts_with(' ');
                prop_assert!(
                    !lines.iter().any(context) || lines.iter().any(changed),
                    "only unchanged lines: {lines:?}"
                );
            }

            let removed = shown.iter().filter(|(side, _)| *side == Side::Old).count();
            let counts = Counts { added: shown.len() - removed, removed };
            prop_assert_eq!(doc.shown_counts(0), Some(counts));
            let (mut acted, mut first) = (Vec::new(), Lines::default());
            for h in 0..diff.hunks.len() {
                let (picked, of) = doc.taken_lines(0, h).expect("a hunk");
                acted.extend(picked.old.into_iter().map(|l| (Side::Old, l)));
                acted.extend(picked.new.into_iter().map(|l| (Side::New, l)));
                first = first.and(&of);
            }
            let own = |(side, line)| places.as_ref().is_none_or(|of| of.contains(side, line));
            prop_assert!((all.iter()).all(|&line| !own(line) || acted.contains(&line)));
            for &(side, line) in acted.iter().filter(|line| all.contains(line)) {
                let unsaid = own((side, line)) && !folded_at(&doc, side, line);
                prop_assert_eq!(first.contains(side, line), !unsaid, "{:?} {}", side, line);
            }
        }
    }

    /// The top stays on the line it showed whatever is chosen, opened or
    /// revealed, or goes to the fold it's in, with the syntax diff's toggle
    /// too. The fold's row stays the fold's, or goes to a line it had.
    #[test]
    fn the_top_keeps_its_line_as_lines_fold(
        (old, new) in any_texts(),
        steps in prop::collection::vec(step(), 1..6),
        at in any::<prop::sample::Index>(),
        split_view in any::<bool>(),
    ) {
        let arrange = BOTH[usize::from(split_view)];
        let mut doc = rust_document(&old, &new);
        doc.set_lines(0, Some(Lines::default()), arrange);
        steps[0].run(&mut doc, arrange);
        let rows = walk(&mut doc, 0, arrange);
        doc.pos = rows[at.index(rows.len())];
        for step in &steps[1..] {
            let pos = doc.pos;
            let lines = doc.row_lines(pos, arrange);
            let found = |doc: &mut Document<()>, side: Side, line: usize| {
                let m = Match {
                    side,
                    line: u32::try_from(line).expect("short"),
                    start: 0,
                    end: 0,
                };
                doc.match_pos(0, &m, arrange)
            };
            let folds = doc.reading_in(0).map(|r| r.folded.to_vec()).unwrap_or_default();
            let fold = (folds.into_iter()).find(|span| {
                let side = side_of(span[1].is_empty());
                found(&mut doc, side, span[side.index()].start) == Some(pos)
            });
            step.run(&mut doc, arrange);
            let now = doc.pos;
            let holds = |doc: &mut Document<()>, side: Side, line: usize| {
                found(doc, side, line) == Some(now)
            };
            if let Some(span) = fold {
                let any = [Side::Old, Side::New].into_iter().any(|side| {
                    span[side.index()].clone().any(|line| holds(&mut doc, side, line))
                });
                prop_assert!(any, "{:?}: {:?} from {:?} to {:?}", step, span, pos, now);
            } else if let Some((side, line)) = lines[1]
                .map(|l| (Side::New, l))
                .or_else(|| lines[0].map(|l| (Side::Old, l)))
            {
                let held = holds(&mut doc, side, line)
                    || lines[0].is_some_and(|l| holds(&mut doc, Side::Old, l));
                prop_assert!(held, "{:?}: {:?} from {:?} to {:?}", step, (side, line), pos, now);
            }
        }
    }

    /// Search goes through the lines that show, each match on its row, in
    /// the order of the rows, with the blocks under them; it only counts
    /// those in folds.
    #[test]
    fn search_counts_folds_and_skips_them(
        (old, new) in any_texts(),
        steps in prop::collection::vec(step(), 1..5),
        blocks in prop::collection::vec((0..5u8, any::<bool>(), 0..60usize), 0..6),
    ) {
        let mut doc = rust_document(&old, &new);
        let blocks: Vec<Block> = (blocks.into_iter().zip(0u32..))
            .map(|((kind, old, line), i)| Block {
                id: BlockId(i),
                at: match kind {
                    0 => Attach::Start,
                    1 => Attach::End,
                    _ => Attach::Line { side: side_of(old), line },
                },
                text: "const in a block".into(),
            })
            .collect();
        doc.set_blocks(0, blocks, unified);
        for step in &steps {
            step.run(&mut doc, unified);
            let down = walk(&mut doc, 0, unified).len();
            let parts = doc.first_part(0)..doc.parts(0);
            prop_assert_eq!(parts.map(|p| doc.rows(0, p, unified)).sum::<usize>(), down);
        }
        let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
        // Each block is under the row showing its line, or folding it.
        for block in doc.blocks(0).to_vec() {
            let Attach::Line { side, line } = block.at else {
                continue;
            };
            let len = [diff.old.len(), diff.new.len()][side.index()];
            let at = doc.block_pos(0, block.id, unified);
            prop_assert_eq!(at.is_some(), line < len && doc.parts(0) > 1);
            let Some(mut above) = at else {
                continue;
            };
            while matches!(doc.row(above, unified), Some(Content::Block { .. })) {
                prop_assert!(doc.prev_row(&mut above, unified));
            }
            let m = Match {
                side,
                line: u32::try_from(line).expect("short"),
                start: 0,
                end: 0,
            };
            prop_assert_eq!(doc.match_pos(0, &m, unified), Some(above));
        }
        let hidden = doc.hidden_lines(0).expect("loaded");
        let needle = Needle::new("const");
        let blocks = doc.search_blocks(0);
        let reading = doc.reading_in(0);
        // With nothing folded, search goes by the line diff's order even
        // while the syntax diff shows its own.
        let ordered = !doc.structural || reading.is_some();
        let found = find(&diff, Some(&hidden), reading.as_ref(), &blocks, &needle, || false)
            .expect("not cancelled");
        let mut on_blocks = 0;
        let mut last = None;
        for i in 0..found.len() {
            let hit = found.get(i).expect("in range");
            let pos = doc.hit_pos(0, &hit, unified).expect("shown");
            prop_assert!(!ordered || last <= Some(pos), "{hit:?} at {pos:?} after {last:?}");
            last = Some(pos);
            match hit {
                Hit::Line(m) => prop_assert_eq!(
                    doc.row_lines(pos, unified)[m.side.index()],
                    Some(m.line as usize)
                ),
                Hit::Block(_) => on_blocks += 1,
            }
        }
        let placed = (walk(&mut doc, 0, unified).into_iter())
            .filter(|&pos| matches!(doc.row(pos, unified), Some(Content::Block { .. })))
            .count();
        prop_assert_eq!(on_blocks, placed);
        let matches = |side: Side, line: usize| {
            let text = match side {
                Side::Old => diff.old.line(line),
                Side::New => diff.new.line(line),
            };
            needle.find_all(display_text(text.strip_suffix(b"\n").unwrap_or(text))).len()
        };
        let folded: usize = (diff.hunks.iter().flat_map(|h| &h.lines))
            .map(|l| match l.kind {
                LineKind::Removed => (Side::Old, l.old),
                LineKind::Added | LineKind::Context => (Side::New, l.new),
            })
            .filter(|&(side, line)| folded_at(&doc, side, line))
            .map(|(side, line)| matches(side, line))
            .sum();
        prop_assert_eq!((found.folded, found.other_side), (folded, 0));
    }
}
