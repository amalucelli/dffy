use std::sync::LazyLock;

use super::*;
use crate::diff::{Options, Text, hunks};
use crate::git::Side as GitSide;
use crate::highlight::Registry;

static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

/// A capital letter makes the search match case.
#[test]
fn smart_case() {
    assert_eq!(Needle::new("needle").find_all(b"Needle needle").len(), 2);
    assert_eq!(Needle::new("Needle").find_all(b"Needle needle").len(), 1);
}

fn unified(_: &HunkHeader<'_>) -> Arrangement {
    Arrangement::Unified
}

/// 80 lines of `path`, changed at lines 3 and 60: the first hunk's `@@`
/// row, then a gap of 50 lines between the hunks and one of 17 after the
/// last, so parts 1 to 5 are start, hunk, gap, hunk, gap.
fn long_diff(path: &str) -> FileDiff {
    let old = (1..=80)
        .map(|i| format!("int line_{i};\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("int line_3;\n", "int line_three;\n")
        .replace("int line_60;\n", "int line_sixty;\n");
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

fn at(file: usize, part: usize, row: usize) -> Pos {
    Pos {
        file,
        part,
        row,
        offset: 0,
    }
}

/// The work missing for drawn rows: emphasis of the hunks among them, syntax
/// runs of a gap only once rows with its lines are among them, then the
/// syntax diff when it shows; nothing across files, nothing done twice.
#[test]
fn missing_names_the_work_for_the_rows_shown() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.c"))));
    let missing = |doc: &Document<()>, first, last| doc.missing(first, last).collect::<Vec<_>>();
    let (top, bottom) = (at(0, 1, 0), at(0, 5, 0));
    assert_eq!(
        missing(&doc, top, bottom),
        [Missing::Emphasis(0), Missing::Emphasis(1)],
        "the gaps show only their separators"
    );
    assert_eq!(missing(&doc, top, at(1, 1, 0)), Vec::<Missing>::new());

    let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
    let (emphasis, syntax) = File::prepare(&GRAMMARS, None).emphasis(&diff, 0, None);
    doc.set_emphasis(0, &diff, 0, emphasis, syntax);
    assert_eq!(missing(&doc, top, bottom), [Missing::Emphasis(1)]);

    // Ten lines each side of the separator: rows 0..10, 10, 11..21.
    assert!(doc.expand(0, 1, unified));
    assert_eq!(doc.shown(0, 1).map(Shown::rows), Some(21));
    assert_eq!(
        missing(&doc, at(0, 3, 10), at(0, 3, 10)),
        Vec::<Missing>::new()
    );
    assert_eq!(
        missing(&doc, at(0, 3, 10), at(0, 3, 11)),
        [Missing::GapSyntax(1, Side::New)]
    );
    assert_eq!(
        missing(&doc, at(0, 2, 0), at(0, 3, 0)),
        [Missing::GapSyntax(1, Side::New)]
    );

    doc.structural = true;
    assert_eq!(
        missing(&doc, top, bottom),
        [
            Missing::Emphasis(1),
            Missing::GapSyntax(1, Side::New),
            Missing::Structural
        ]
    );
}

/// A file renamed without edits counts only its text until its lines show
/// and their highlighting is prepared, as when it had no gap to show; then
/// the highlighting counts, in the document's estimate too.
#[test]
fn a_renamed_files_highlighting_counts_once_prepared() {
    let mut fd = long_diff("new.c");
    fd.new = fd.old.clone();
    fd.hunks = Vec::new();
    fd.change.status = Status::Renamed {
        from: "old.c".into(),
        similarity: 100,
    };
    let text = fd.old.bytes().len() + fd.new.bytes().len();
    let mut doc = Document::<()>::default();
    doc.push(fd.change.clone(), Source::Repo);
    let _ = doc.load(0, Ok(prepared(fd)));
    let file = doc.file(0).expect("loaded");
    assert_eq!(file.bytes(), text, "no highlighting counted yet");
    let (diff, slot) = (
        Arc::clone(file.diff()),
        file.syntax().cloned().expect("highlighted"),
    );
    let lines = file.gap_lines(0, Side::New);
    let spans = File::prepare(&GRAMMARS, None).gap_syntax(&diff, &slot, Side::New, lines);
    doc.set_gap_syntax(0, &diff, 0, Side::New, spans);
    let file = doc.file(0).expect("loaded");
    assert_eq!(file.bytes(), text + 20 * text);
    assert_eq!(doc.loaded_bytes(), file.bytes());
}

/// A file's definitions are their own step, asked for once its
/// highlighting is ready: until then it has no scopes, as before the
/// highlighting.
#[test]
fn scopes_are_missing_once_the_highlighting_is_ready() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.c"))));
    let missing = |doc: &Document<()>| doc.missing(at(0, 1, 0), at(0, 5, 0)).collect::<Vec<_>>();
    assert_eq!(missing(&doc), [Missing::Emphasis(0), Missing::Emphasis(1)]);

    let prepare = File::prepare(&GRAMMARS, None);
    let file = doc.file(0).expect("loaded");
    let (diff, slot) = (Arc::clone(file.diff()), file.syntax().cloned());
    let (emphasis, syntax) = prepare.emphasis(&diff, 0, slot.as_ref());
    doc.set_emphasis(0, &diff, 0, emphasis, syntax);
    assert_eq!(missing(&doc), [Missing::Emphasis(1), Missing::Scopes]);
    let file = doc.file(0).expect("loaded");
    assert_eq!(file.scopes(Side::New, 2), None);

    prepare.scopes(&diff, slot.as_ref().expect("highlighted"));
    assert_eq!(missing(&doc), [Missing::Emphasis(1)]);
    let file = doc.file(0).expect("loaded");
    assert_eq!(file.scopes(Side::New, 2), Some(Vec::new()));
}

/// Each separator counts the lines it hides, and only the last carries the
/// hunk's numbers; search scans the revealed lines. A position on a
/// separator stays on its line, one on a line moves with it, and so does
/// the place another file was left at. A window reaching an edge or another
/// window joins it, and `x` opens the rest as before.
#[test]
fn lines_revealed_inside_a_gap_show_between_two_separators() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.c").change, Source::Repo);
    doc.push(long_diff("other.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.c"))));
    doc.open(0, unified);
    let separator = |doc: &mut Document<()>, row| match doc.row(at(0, 3, row), unified) {
        Some(Content::Separator { hidden, next }) => Some((hidden, next.is_some())),
        _ => None,
    };
    // Gap 1 holds lines 7 to 56; line 30 is its 24th, so offset 23.
    doc.pos = at(0, 3, 0);
    assert!(doc.reveal_lines(0, Side::New, 29..30, 2, unified));
    assert!(
        !doc.reveal_lines(0, Side::New, 29..30, 2, unified),
        "already shown"
    );
    let shown = doc.shown(0, 1).expect("loaded");
    let lines: Vec<Option<usize>> = (0..shown.rows()).map(|r| shown.line(r)).collect();
    assert_eq!(
        lines,
        [None, Some(21), Some(22), Some(23), Some(24), Some(25), None]
    );
    assert_eq!((shown.row(10), shown.row(23), shown.row(40)), (0, 3, 6));
    assert_eq!(separator(&mut doc, 0), Some((21, false)));
    assert_eq!(separator(&mut doc, 6), Some((24, true)));
    assert_eq!(
        doc.pos,
        at(0, 3, 0),
        "its first hidden line is still hidden"
    );
    assert_eq!(doc.hidden_lines(0), Some(vec![6..27, 32..56, 63..80]));

    // On line 24 of the gap, then lines next to the top edge join it.
    doc.pos = at(0, 3, 4);
    assert!(doc.reveal_lines(0, Side::Old, 7..8, 2, unified));
    let shown = doc.shown(0, 1).expect("loaded");
    assert_eq!((shown.top, shown.rows()), (4, 4 + 1 + 5 + 1));
    assert_eq!(doc.pos, at(0, 3, 4 + 1 + 3), "on the same line");

    // 41 hidden lines: `x` reveals 20 from the edges.
    assert!(doc.expand(0, 1, unified));
    assert_eq!(doc.shown(0, 1).map(Shown::hidden), Some(21));
    assert_eq!(doc.pos, at(0, 3, 14 + 1 + 3));

    // Left for another file, then lines just above the window join it.
    let _ = doc.goto_file(1);
    assert!(doc.reveal_lines(0, Side::New, 24..25, 2, unified));
    assert_eq!(doc.goto_file(0), Some(Settle::Keep));
    assert_eq!(doc.pos, at(0, 3, 14 + 1 + 8));

    // 16 hidden lines: `x` opens them whole.
    assert!(doc.expand(0, 1, unified));
    assert_eq!(
        doc.shown(0, 1).map(|s| (s.hidden(), s.rows())),
        Some((0, 50))
    );
    assert_eq!(doc.pos, at(0, 3, 24));
}

/// Revealing one gap leaves a position in another where it was, down to
/// the screen row inside its line.
#[test]
fn revealing_a_gap_keeps_a_position_in_another() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.c"))));
    assert!(doc.expand(0, 1, unified));
    let on_a_line = Pos {
        offset: 2,
        ..at(0, 3, 2)
    };
    doc.pos = on_a_line;
    assert!(doc.expand(0, 2, unified));
    assert_eq!(doc.pos, on_a_line);
}

#[test]
fn an_edge_revealed_past_a_window_keeps_its_lines() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.c"))));
    // Line 53, the gap's 47th: 49 lines stay hidden, so ten from each edge.
    assert!(doc.reveal_lines(0, Side::New, 52..53, 0, unified));
    assert!(doc.expand(0, 1, unified));
    let shown = doc.shown(0, 1).expect("loaded");
    assert_eq!((shown.top, shown.bottom, shown.windows), (10, 10, &[][..]));
}

/// Swapping to the rendered view and back drops what the user revealed and
/// keeps the lines the host revealed, those that showed already included.
#[test]
fn a_view_swap_keeps_only_the_lines_the_host_revealed() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.md").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.md"))));
    // Ten lines from each edge of gap 1, which holds lines 7 to 56.
    assert!(doc.expand(0, 1, unified));
    assert!(
        !doc.reveal_lines(0, Side::New, 9..10, 0, unified),
        "in the top edge"
    );
    assert!(doc.reveal_lines(0, Side::New, 29..30, 0, unified));
    let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
    let _ = doc.set_rendered(0, &diff, Ok(prepared(long_diff("long.md"))));
    let _ = doc.set_rendered_mode(true);
    let _ = doc.set_rendered_mode(false);
    let shown = doc.shown(0, 1).expect("loaded");
    assert_eq!(
        (shown.top, shown.bottom, shown.windows),
        (0, 0, &[3..4, 23..24][..])
    );

    // A diff cut into other gaps drops them, swapped in or not.
    doc.restale();
    let mut fd = long_diff("long.md");
    fd.hunks.pop();
    let _ = doc.load(0, Ok(prepared(fd)));
    let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
    let _ = doc.set_rendered(0, &diff, Ok(prepared(long_diff("long.md"))));
    let _ = doc.set_rendered_mode(true);
    let _ = doc.set_rendered_mode(false);
    assert_eq!(doc.shown(0, 1).map(|s| s.windows.len()), Some(0));
}

/// Lines revealed while the rendered view shows leave it as it is and show
/// once the line diff is back.
#[test]
fn lines_revealed_under_the_rendered_view_show_in_the_line_diff() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("long.md").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("long.md"))));
    let diff = Arc::clone(doc.diff_of(0).expect("loaded"));
    let _ = doc.set_rendered_mode(true);
    let _ = doc.set_rendered(0, &diff, Ok(prepared(long_diff("long.md"))));
    assert!(!doc.reveal_lines(0, Side::New, 29..30, 0, unified));
    assert_eq!(doc.shown(0, 1).map(|s| s.windows.len()), Some(0));
    let _ = doc.set_rendered_mode(false);
    assert_eq!(
        doc.shown(0, 1)
            .map(|s| (s.windows.len(), s.windows.first().cloned())),
        Some((1, Some(23..24)))
    );
}

/// The place a file was left at stays on its gap line when lines are
/// revealed there after the list moved under it.
#[test]
fn a_saved_place_follows_a_reveal_after_the_list_moved() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("a.c").change, Source::Repo);
    doc.push(long_diff("b.c").change, Source::Repo);
    let _ = doc.load(0, Ok(prepared(long_diff("a.c"))));
    doc.open(0, unified);
    assert!(doc.expand(0, 1, unified));
    // Gap line 44, in the bottom edge.
    doc.pos = at(0, 3, 15);
    let _ = doc.goto_file(1);
    let page = FileChange {
        path: "".into(),
        status: Status::Modified,
        old: None,
        new: None,
        staging: None,
    };
    assert_eq!(doc.set_page(Some((page, 1))), 1);
    assert!(doc.reveal_lines(1, Side::New, 29..30, 2, unified));
    let _ = doc.goto_file(1);
    // Below a window of five lines and its separator.
    assert_eq!(doc.pos, at(1, 3, 15 + 6));
}

/// A file shown outside the diff closes, the position moving with the
/// entries after it or to the one before; one of the diff's doesn't. One
/// read at another snapshot takes its place, not diffed yet.
#[test]
fn an_unchanged_file_closes_and_takes_another_side_in_place() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("b.c").change, Source::Repo);
    let side = |id: u8| GitSide::Object {
        id: ObjectId::from_bytes_or_panic(&[id; 20]),
        mode: Mode::File,
    };
    let x = doc.show_unchanged(FileChange::unchanged("x.c".into(), side(1)));
    let y = doc.show_unchanged(FileChange::unchanged("y.c".into(), side(2)));
    assert!(!doc.close_unchanged(0), "the diff's own file");
    doc.pos.file = y;
    assert!(doc.close_unchanged(x));
    assert_eq!(doc.pos.file, 1, "on y.c, moved up");
    assert!(doc.replace_unchanged(1, FileChange::unchanged("y.c".into(), side(3))));
    let entry = &doc.files()[1];
    assert_eq!(entry.change().new, Some(side(3)));
    assert!(entry.wants_diff());
    assert!(doc.close_unchanged(1));
    assert_eq!(doc.pos.file, 0, "from the file closed to the one before");
    assert_eq!(doc.files().len(), 1);

    // The only entry, of an empty diff: none is left.
    let mut empty = Document::<()>::default();
    let only = empty.show_unchanged(FileChange::unchanged("x.c".into(), side(1)));
    empty.pos.file = only;
    assert!(empty.close_unchanged(only));
    assert!(empty.files().is_empty());
    assert_eq!(empty.pos, Pos::default());
}

/// A file the diff doesn't list shows whole after the files, every line
/// unchanged and highlighted, whatever the view shows of the others. It
/// needs no counts and no syntax diff, is added once, isn't a commit's,
/// and stays last when the files are sorted.
#[test]
fn an_unchanged_file_shows_every_line_after_the_files() {
    let mut doc = Document::<()>::default();
    let commit = Arc::new(patch::Commit::new("abc".to_owned(), Vec::new()));
    let label = FileChange {
        path: "abc".into(),
        status: Status::Modified,
        old: None,
        new: None,
        staging: None,
    };
    doc.push(label, Source::Commit(commit));
    doc.push(long_diff("z.c").change, Source::Repo);
    doc.push(long_diff("b.c").change, Source::Repo);
    let change = FileChange::unchanged(
        "a.c".into(),
        GitSide::Worktree {
            mode: Mode::File,
            id: None,
        },
    );
    assert_eq!(doc.show_unchanged(change.clone()), 3);
    assert_eq!(doc.show_unchanged(change.clone()), 3, "added once");
    assert_eq!(
        doc.show_unchanged(long_diff("b.c").change),
        2,
        "a listed file is its own entry"
    );
    assert_eq!(doc.commit_files(0), 1..3);
    assert_eq!(doc.commit_of(3), None);
    assert!(doc.sort_by_path());
    let paths: Vec<_> = doc
        .files()
        .iter()
        .map(|e| e.change().path.clone())
        .collect();
    assert_eq!(paths, ["abc", "b.c", "z.c", "a.c"]);

    let entry = &doc.files()[3];
    assert!(entry.wants_diff() && !entry.wants_counts());
    assert!(doc.is_full(entry) && !doc.full);
    let text = long_diff("a.c").old;
    let fd = FileDiff {
        change,
        old: text.clone(),
        new: text,
        hunks: Vec::new(),
        binary: false,
        too_large: false,
        note: None,
    };
    let loaded = File::prepare(&GRAMMARS, None).unchanged(fd, true);
    let _ = doc.load(3, Ok(Box::new(loaded)));
    let part = doc.first_part(3);
    assert_eq!(doc.rows(3, part, unified), 80);
    assert!(matches!(
        doc.row(at(3, part, 79), unified),
        Some(Content::Gap { new: 79, .. })
    ));
    let missing = |doc: &Document<()>| {
        doc.missing(at(3, part, 0), at(3, part, 9))
            .collect::<Vec<_>>()
    };
    assert_eq!(missing(&doc), [Missing::GapSyntax(0, Side::New)]);

    let prepare = File::prepare(&GRAMMARS, None);
    let file = doc.file(3).expect("loaded");
    let (diff, slot) = (
        Arc::clone(file.diff()),
        file.syntax().cloned().expect("highlighted"),
    );
    let spans = prepare.gap_syntax(&diff, &slot, Side::New, file.gap_lines(0, Side::New));
    assert!(spans.is_some());
    doc.set_gap_syntax(3, &diff, 0, Side::New, spans);
    assert_eq!(missing(&doc), [Missing::Scopes]);
    prepare.scopes(&diff, &slot);
    assert_eq!(missing(&doc), Vec::<Missing>::new());
    doc.structural = true;
    assert_eq!(
        missing(&doc),
        Vec::<Missing>::new(),
        "no syntax diff: nothing changed"
    );
}

/// `n` lands on each change of the file shown, then shows the next file;
/// one not diffed yet waits, and opens landing on its first change once
/// its diff is loaded. Each file keeps the place it was left at.
#[test]
fn changes_lead_across_files_and_wait_for_a_diff() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("a.c").change, Source::Repo);
    doc.push(long_diff("b.c").change, Source::Repo);
    assert_eq!(
        doc.load(0, Ok(prepared(long_diff("a.c")))),
        Some(Settle::Open {
            file: 0,
            landing: false
        })
    );
    let first = doc.open(0, unified).expect("a change");
    assert_eq!(doc.pos, at(0, 1, 0), "opened at its top");

    let mut landed = Vec::new();
    let past = loop {
        match doc.next_change(unified) {
            Some(Settle::Land(change)) => {
                doc.pos = change;
                doc.landed(change);
                landed.push(change);
            }
            other => break other,
        }
    };
    assert_eq!(landed.len(), 2);
    assert_eq!(landed[0], first);
    assert_eq!(
        past,
        Some(Settle::Wait {
            file: 1,
            last: false
        })
    );
    assert_eq!(doc.pos.file, 1, "past the last change, the next file");

    doc.pending_land = Some((doc.pos, false));
    assert_eq!(
        doc.load(1, Ok(prepared(long_diff("b.c")))),
        Some(Settle::Open {
            file: 1,
            landing: true
        })
    );
    assert_eq!(doc.pending_land, None);

    assert_eq!(doc.goto_file(0), Some(Settle::Keep));
    assert_eq!(doc.pos, landed[1], "back where it was left");
    assert_eq!(doc.goto_file(0), None, "already shown");
}

/// A page goes first and stays there: the entries after it move down and
/// the position stays on the file it was on, a refreshed list and a sort
/// keep it first, and taking it away moves them back. Its rows are the
/// host's count; it has no changes, so `n` passes over it.
#[test]
fn a_page_stays_first_and_files_move_around_it() {
    let mut doc = Document::<()>::default();
    doc.push(long_diff("b.c").change, Source::Repo);
    doc.push(long_diff("a.c").change, Source::Repo);
    let _ = doc.load(1, Ok(prepared(long_diff("a.c"))));
    let _ = doc.goto_file(1);
    doc.pos = at(1, 3, 2);
    let page = |rows| {
        Some((
            FileChange {
                path: "".into(),
                status: Status::Modified,
                old: None,
                new: None,
                staging: None,
            },
            rows,
        ))
    };
    assert_eq!(doc.set_page(page(3)), 1);
    assert!(doc.files()[0].is_page() && doc.files()[0].is_sheet());
    assert_eq!(doc.pos, at(2, 3, 2), "on the same file");
    assert_eq!(doc.rows(0, 0, unified), 3);
    assert_eq!(doc.set_page(page(5)), 0, "already first");
    assert_eq!(doc.rows(0, 0, unified), 5);

    assert!(doc.sort_by_path());
    let paths: Vec<String> = doc
        .files()
        .iter()
        .map(|e| e.change().path.to_string())
        .collect();
    assert_eq!(paths, ["", "a.c", "b.c"]);
    assert_eq!(doc.pos.file, 1, "a.c, sorted first after the page");
    let _ = doc.goto_file(0);
    assert_eq!(doc.pos, at(0, 0, 0));
    assert_eq!(doc.next_change(unified).map(|_| doc.pos.file), Some(1));

    assert_eq!(doc.set_page(None), -1);
    assert_eq!(doc.files().len(), 2);
    assert!(!doc.files()[0].is_page());
    assert_eq!(doc.set_page(None), 0, "none to take away");
}

/// Eviction drops the least recently shown diffs first, never one in the
/// range kept, and a dropped file wants its diff again.
#[test]
fn eviction_drops_the_least_recently_shown_outside_the_kept_range() {
    let mut doc = Document::<()>::default();
    for (i, path) in ["a.c", "b.c"].into_iter().enumerate() {
        doc.push(long_diff(path).change, Source::Repo);
        let _ = doc.load(i, Ok(prepared(long_diff(path))));
    }
    doc.touch(0, 2);
    doc.touch(1, 1);
    let total: usize = (0..2).filter_map(|i| doc.file(i)).map(File::bytes).sum();
    doc.evict(total - 1, &(0..0));
    assert!(doc.file(0).is_some());
    assert!(doc.file(1).is_none() && doc.files()[1].wants_diff());
    doc.evict(0, &(0..1));
    assert!(doc.file(0).is_some(), "the kept range stays");
}

proptest::proptest! {
    /// A line's row is the one a scan of the body and then of the rows
    /// finds, in either arrangement, whatever the order of the hunk's
    /// kinds of line, its blocks and its no-newline markers.
    #[test]
    fn a_lines_row_is_the_row_a_scan_finds(
        kinds in proptest::collection::vec((0..3usize, proptest::bool::ANY), 0..40),
        no_newline in proptest::bool::ANY,
        split in proptest::bool::ANY,
    ) {
        let (mut old, mut new) = (0, 0);
        let lines: Vec<diff::Line> = kinds
            .iter()
            .map(|&(k, block_start)| {
                let kind = [LineKind::Context, LineKind::Removed, LineKind::Added][k];
                let line = diff::Line {
                    kind,
                    old,
                    new,
                    emphasis: Vec::new(),
                    unchanged: diff::Unchanged::No,
                    block_start,
                    paired: false,
                };
                old += usize::from(kind != LineKind::Added);
                new += usize::from(kind != LineKind::Removed);
                line
            })
            .collect();
        // The last line of each side may end without a newline.
        let last = |not: LineKind| lines.iter().rposition(|l| l.kind != not);
        let marked = [last(LineKind::Added), last(LineKind::Removed)];
        let mut body = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let line_index = u32::try_from(i).unwrap();
            body.push(BodyLine { line: line_index, state: LineState::of(line) });
            if no_newline && marked.contains(&Some(i)) {
                body.push(BodyLine { line: line_index, state: LineState::NoNewline });
            }
        }
        let arrangement = if split { Arrangement::Split } else { Arrangement::Unified };
        let mut arranged = Vec::new();
        let kind = |i: usize| {
            let BodyLine { line, state } = body[i];
            let block_start = state != LineState::NoNewline && lines[line as usize].block_start;
            (state.kind(), block_start)
        };
        rows(arrangement, body.len(), kind, &mut arranged);
        let core = Hunk { old_start: 0, old_len: old, new_start: 0, new_len: new, lines };
        let view = HunkView {
            heading: None,
            body,
            rows: arranged,
            starts: Vec::new(),
            layout: Some(Layout::Arranged(arrangement)),
            other: None,
            emphasis: None,
            syntax: None,
        };
        let scan = |side: Side, line: usize| {
            let body = view.body.iter().position(|b| {
                let l = &core.lines[b.line as usize];
                b.state != LineState::NoNewline
                    && match side {
                        Side::Old => l.kind != LineKind::Added && l.old == line,
                        Side::New => l.kind != LineKind::Removed && l.new == line,
                    }
            })?;
            view.rows.iter().position(|r| match *r {
                Row::Line(i) => i == body,
                Row::Pair(old, new) => old == Some(body) || new == Some(body),
                Row::Header
                | Row::Marker
                | Row::One { .. }
                | Row::Hidden { .. }
                | Row::Fold { .. } => false,
            })
        };
        for (side, len) in [(Side::Old, old), (Side::New, new)] {
            for line in 0..=len {
                proptest::prop_assert_eq!(
                    line_row(&core, &view, side, line),
                    scan(side, line),
                    "{:?} line {}",
                    side,
                    line
                );
            }
        }
    }
}
