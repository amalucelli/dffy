use std::ops::Range;

use proptest::prelude::*;

use super::*;
use crate::outline::tests::diff;

/// A diff, and an index that may be anything between its sides or neither.
#[derive(Clone)]
struct Case {
    shown: FileDiff,
    index: Text,
    picked: Picked,
}

/// The diff's lines, `*` before those picked, and the index's.
impl std::fmt::Debug for Case {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for step in &self.script().steps {
            let sign = match step.kind {
                LineKind::Context => ' ',
                LineKind::Removed => '-',
                LineKind::Added => '+',
            };
            let says = String::from_utf8_lossy(step.says[1]);
            write!(f, "{}{sign}{says:?} ", if step.picked { "*" } else { "" })?;
        }
        write!(f, "index {:?}", String::from_utf8_lossy(self.index.bytes()))
    }
}

impl Case {
    fn script(&self) -> Script<'_> {
        Script::new(&self.shown, &self.picked)
    }

    /// What `edit` leaves with nothing known of the index, where that's
    /// certain.
    fn take(&self, index: &Text, edit: Edit) -> Result<Text, Cant> {
        let taken = (self.script()).take([index, &self.shown.new], edit, None)?;
        if taken.likely {
            return Err(Cant::Unsure);
        }
        Ok(taken.now)
    }
}

fn sure(lines: Picked) -> Made {
    Made { lines, sure: true }
}

fn text(lines: &[&str]) -> Text {
    Text::new(lines.concat().into())
}

/// The bits of the changes of `script`, in order, that `of` holds for.
fn bits(script: &Script<'_>, of: impl Fn(&Step<'_>) -> bool) -> u32 {
    let changes = script.steps.iter().filter(|step| step.changed());
    let bits = changes
        .enumerate()
        .map(|(n, step)| u32::from(of(step)) << n);
    bits.sum()
}

/// The text that has the changes of `script` that `made` holds for, by their
/// place among them; `None` where a line follows another with no newline.
fn made_of(script: &Script<'_>, made: impl Fn(usize) -> bool) -> Option<Text> {
    let mut n = 0;
    let mut out = Vec::new();
    for step in &script.steps {
        let here = !step.changed() || {
            n += 1;
            made(n - 1) == (step.kind == LineKind::Added)
        };
        if here {
            out.push(step.says[0]);
        }
    }
    joined(&out)
}

fn with(script: &Script<'_>, made: u32) -> Option<Text> {
    made_of(script, |n| made >> n & 1 == 1)
}

/// Every set of changes that makes `index` of the old side.
fn explained(script: &Script<'_>, index: &Text) -> Vec<u32> {
    let changes = script.steps.iter().filter(|step| step.changed()).count();
    let every = 0..1_u32 << changes;
    every
        .filter(|&made| with(script, made).as_ref() == Some(index))
        .collect()
}

/// What `edit` makes of the side it changes, where the index has those `made`.
fn after(script: &Script<'_>, made: u32, edit: Edit) -> Option<Text> {
    let picked = bits(script, |step| step.picked);
    with(
        script,
        match edit {
            Edit::Stage => made | picked,
            Edit::Unstage => made & !picked,
            Edit::Discard => !picked | made,
        },
    )
}

/// Functions with the same body or not, blank lines and others that say the
/// same; sometimes with other line endings or none at the end.
fn code() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        3 => prop::sample::select(vec!["a\n", "b\n", "}\n", "\n"]).prop_map(str::to_owned),
        1 => (0..3_u8).prop_map(|n| format!("f{n} {{\n  x\n}}\n\n")),
    ];
    let pieces = prop::collection::vec(piece, 0..8);
    (pieces, 0..10_u8).prop_map(|(pieces, ends)| {
        let code = pieces.concat();
        match ends {
            0 | 1 => code.trim_end_matches('\n').to_owned(),
            2 => code.replace('\n', "\r\n"),
            3 => code.replacen('\n', "\r\n", 2),
            _ => code,
        }
    })
}

/// Picks of the changes: any, or a run of them.
fn picks() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        (0..12_u32, 1..9_u32).prop_map(|(from, len)| ((1 << len) - 1) << from),
    ]
}

fn cases() -> impl Strategy<Value = Case> {
    let other = prop::option::weighted(0.3, code());
    let all = (code(), code(), picks(), picks(), other);
    all.prop_filter_map("too many to try", |(old, new, made, pick, other)| {
        let shown = diff("f", &old, &new);
        let mut picked = Picked::default();
        let changes = (shown.hunks.iter().flat_map(|hunk| &hunk.lines))
            .filter(|line| line.kind != LineKind::Context);
        let changes: Vec<_> = changes.collect();
        if changes.len() > 12 {
            return None;
        }
        for (n, line) in changes.iter().enumerate() {
            match line.kind {
                _ if pick >> n & 1 == 0 => {}
                LineKind::Removed => picked.old.push(line.old),
                _ => picked.new.push(line.new),
            }
        }
        let script = Script::new(&shown, &picked);
        let index = match other {
            Some(other) => text(&[&other]),
            None => with(&script, made)?,
        };
        drop(script);
        Some(Case {
            shown,
            index,
            picked,
        })
    })
}

const EDITS: [Edit; 3] = [Edit::Stage, Edit::Unstage, Edit::Discard];

/// So many cases, or as many as `PROPTEST_CASES` has.
fn at_least(cases: u32) -> ProptestConfig {
    let config = ProptestConfig::default();
    let cases = cases.max(config.cases);
    ProptestConfig {
        cases,
        max_local_rejects: u32::MAX,
        ..config
    }
}

proptest! {
    #![proptest_config(at_least(8192))]

    /// Where the index can be made of some of the changes, what's certain is
    /// what every way to make it comes to, and no less. Where they differ
    /// nothing is discarded, and what the index gets is said to be likely, and
    /// is what one of them comes to.
    #[test]
    fn every_way_to_read_the_index_agrees(case in cases()) {
        let script = case.script();
        let ways = explained(&script, &case.index);
        if ways.is_empty() {
            return Ok(());
        }
        for edit in EDITS {
            let was = if edit == Edit::Discard { &case.shown.new } else { &case.index };
            let mut each: Vec<_> = ways.iter().map(|&made| after(&script, made, edit)).collect();
            each.dedup();
            let sides = [&case.shown.old, &case.shown.new];
            let known = [0, bits(&script, |_| true)];
            let side = sides.iter().position(|side| **side == case.index);
            // A side is what it is, with nothing staged or all of it.
            if let Some(side) = side {
                each = vec![after(&script, known[side], edit)];
            }
            let taken = case.take(&case.index, edit);
            if let Ok(taken) = script.take([&case.index, &case.shown.new], edit, None)
                && taken.likely
            {
                prop_assert!(edit != Edit::Discard && each.len() > 1, "{edit:?}");
                prop_assert!(each.contains(&Some(taken.now)), "{edit:?}: one of {each:?}");
            }
            match &each[..] {
                [None] => prop_assert!(taken.is_err(), "{edit:?}: {taken:?}"),
                [Some(now)] if now == was => {
                    prop_assert_eq!(taken, Err(Cant::Nothing), "{:?}", edit);
                }
                [Some(now)] => prop_assert_eq!(taken.as_ref(), Ok(now), "{:?}", edit),
                _ => prop_assert!(
                    matches!(taken, Err(Cant::Unsure | Cant::Alike)),
                    "{edit:?}: {taken:?} of {each:?}"
                ),
            }
        }
    }

    /// With what the index has known, exactly the lines picked are taken and
    /// nothing is refused, and what it has after is known as well.
    #[test]
    fn what_is_known_is_never_refused(case in cases(), made in picks(), then in picks()) {
        let script = case.script();
        let all = bits(&script, |_| true);
        let made = made & all;
        let Some(index) = with(&script, made) else {
            return Ok(());
        };
        let lines = |script: &Script<'_>, made: u32| {
            let each = script.steps.iter().filter(|step| step.changed()).enumerate();
            let mut out = Picked::default();
            for (_, step) in each.filter(|(n, _)| made >> n & 1 == 1) {
                match step.kind {
                    LineKind::Removed => out.old.push(step.line),
                    _ => out.new.push(step.line),
                }
            }
            out
        };
        for edit in EDITS {
            // One of the sides is said to be just that.
            let sides = [(&case.shown.old, 0), (&case.shown.new, all)];
            let side = sides.iter().find(|(side, _)| **side == index);
            let made = side.map_or(made, |(_, made)| *made);
            let was = if edit == Edit::Discard { &case.shown.new } else { &index };
            let known = sure(lines(&script, made));
            let taken = script.take([&index, &case.shown.new], edit, Some(&known));
            let Some(now) = after(&script, made, edit) else {
                prop_assert_eq!(taken.map(|of| of.now), Err(Cant::Newline));
                continue;
            };
            if now == *was {
                prop_assert_eq!(taken.map(|of| of.now), Err(Cant::Nothing));
                continue;
            }
            let taken = taken.expect("known");
            prop_assert_eq!(&taken.now, &now);
            prop_assert!(!taken.likely);
            let known = taken.made.expect("known after");
            prop_assert!(known.sure);
            // The diff that's shown next, if it has those as changes.
            let next = if edit == Edit::Discard { &now } else { &case.shown.new };
            let of = |side: &Text| String::from_utf8(side.bytes().to_vec()).expect("text");
            let shown = diff("f", &of(&case.shown.old), &of(next));
            let staged = if edit == Edit::Discard { &index } else { &now };
            let mut picked = Picked::default();
            let script = Script::new(&shown, &picked);
            let Some(has) = script.made(&known.lines) else {
                prop_assert!(edit == Edit::Discard, "the same diff");
                continue;
            };
            let given = script.given(&has, staged, Edit::Stage).is_some();
            prop_assert!(given || edit == Edit::Discard);
            for (n, step) in script.steps.iter().filter(|step| step.changed()).enumerate() {
                if then >> n & 1 == 1 {
                    match step.kind {
                        LineKind::Removed => picked.old.push(step.line),
                        _ => picked.new.push(step.line),
                    }
                }
            }
            drop(script);
            let script = Script::new(&shown, &picked);
            if given {
                let again = script.take([staged, next], Edit::Unstage, Some(&known));
                prop_assert!(!matches!(again, Err(Cant::Unsure | Cant::Alike)), "{again:?}");
            }
        }
    }

    /// An index that has what neither side does: it only ever gets lines of
    /// the sides, the file only those and the index's, and the key again does
    /// nothing.
    #[test]
    fn what_nothing_explains_is_kept_or_goes_whole(case in cases()) {
        let script = case.script();
        if !explained(&script, &case.index).is_empty() {
            return Ok(());
        }
        let sides = [&case.shown.old, &case.shown.new, &case.index];
        for edit in EDITS {
            let taken = script.take([&case.index, &case.shown.new], edit, None);
            let Ok(Taken { now, .. }) = taken else {
                continue;
            };
            for line in now.lines() {
                prop_assert!(sides.iter().any(|side| side.lines().any(|of| of == line)));
            }
            let again = match edit {
                Edit::Discard => script.take([&case.index, &now], edit, None),
                _ => script.take([&now, &case.shown.new], edit, None),
            };
            prop_assert!(again.is_err(), "{edit:?} again: {now:?}, then {again:?}");
        }
    }

    /// What was staged is taken back as it was, or not at all.
    #[test]
    fn unstaging_takes_back_what_was_staged(case in cases()) {
        let script = case.script();
        let picked = bits(&script, |step| step.picked);
        let ways = explained(&script, &case.index);
        if ways.is_empty() || ways.iter().any(|made| made & picked != 0) {
            return Ok(());
        }
        if let Ok(staged) = script.take([&case.index, &case.shown.new], Edit::Stage, None) {
            let known = staged.made.as_ref();
            let back = script.take([&staged.now, &case.shown.new], Edit::Unstage, known);
            let back = back.map(|back| back.now);
            prop_assert!(back.as_ref().map_or(true, |back| *back == case.index), "{back:?}");
        }
    }

    /// A file edited since it was shown keeps the edit, and loses the lines
    /// picked or none. What's staged of it is never a line that it lost.
    #[test]
    fn an_edit_since_is_kept(
        case in cases(),
        at in any::<prop::sample::Index>(),
        cut in 0..3_usize,
        put in code(),
    ) {
        let script = case.script();
        let shown = &case.shown.new;
        let from = at.index(shown.len() + 1);
        let to = (from + cut).min(shown.len());
        let parts = [&shown.bytes()[..shown.offset(from)], put.as_bytes(), &shown.bytes()[shown.offset(to)..]];
        let file = Text::new(parts.concat());
        if file == *shown {
            return Ok(());
        }
        let alone = case.take(&case.index, Edit::Discard);
        let taken = script.take([&case.index, &file], Edit::Discard, None);
        let staged = script.take([&case.index, &file], Edit::Stage, None);
        if let Ok(taken) = taken {
            let alone = alone.expect("taken with no edit too");
            // The same lines go of it as without the edit.
            let count = |of: &Text, line: &[u8]| {
                of.lines().filter(|is| *is == line).count().cast_signed()
            };
            for side in [shown, &file, &case.index, &alone] {
                for line in side.lines().filter(|line| line.ends_with(b"\n")) {
                    prop_assert_eq!(
                        count(&taken.now, line) - count(&file, line),
                        count(&alone, line) - count(shown, line),
                        "{:?} of {:?}", line, taken.now
                    );
                }
            }
        }
        if staged.is_ok() {
            for step in script.steps.iter().filter(|step| step.picked && step.kind == LineKind::Added) {
                prop_assert!(file.lines().any(|line| line == step.says[1]), "{step:?}");
            }
        }
    }

    /// With nothing staged any lines can be, and with all of it any can be
    /// taken back: exactly those.
    #[test]
    fn nothing_is_unsure_of_one_side(case in cases()) {
        let script = case.script();
        let picked = bits(&script, |step| step.picked);
        let all = bits(&script, |_| true);
        if picked == 0 {
            return Ok(());
        }
        // A line taken from before others that say the same and put after
        // them changes nothing.
        let or_nothing = |made: u32, was: &Text| {
            let now = with(&script, made).ok_or(Cant::Newline)?;
            if now == *was { Err(Cant::Nothing) } else { Ok(now) }
        };
        let [old, new] = [&case.shown.old, &case.shown.new];
        prop_assert_eq!(case.take(old, Edit::Stage), or_nothing(picked, old));
        let left = all & !picked;
        prop_assert_eq!(case.take(new, Edit::Unstage), or_nothing(left, new));
        prop_assert_eq!(case.take(old, Edit::Discard), or_nothing(left, new));
        prop_assert_eq!(case.take(new, Edit::Discard), Err(Cant::Nothing));
    }
}

/// A run of a long change, some of it staged: whole functions, blocks, runs of
/// a few lines.
#[derive(Debug, Clone, Copy)]
enum Run {
    Function(usize),
    Block(usize),
    Lines(usize, usize),
}

/// How many functions the long change adds, and the lines of each.
const FUNCTIONS: usize = 12;
const SIZE: usize = 9;

impl Run {
    fn lines(self) -> Range<usize> {
        match self {
            Self::Function(n) => n * SIZE..(n + 1) * SIZE,
            Self::Block(n) => n * SIZE + 2..n * SIZE + 5,
            Self::Lines(from, len) => from..(from + len).min(FUNCTIONS * SIZE),
        }
    }
}

fn run() -> impl Strategy<Value = Run> {
    prop_oneof![
        (0..FUNCTIONS).prop_map(Run::Function),
        (0..FUNCTIONS).prop_map(Run::Block),
        (0..FUNCTIONS * SIZE, 3..10_usize).prop_map(|(from, len)| Run::Lines(from, len)),
    ]
}

/// New functions, every other one with the same body.
fn long() -> String {
    let function = |n: usize| {
        let says = if n.is_multiple_of(2) { n } else { 1 };
        format!(
            "fn total_{n}() {{\n    let mut sum = 0;\n    for one in all {{\n        sum += {says};\n    \
             }}\n    log();\n    sum\n}}\n\n"
        )
    };
    (0..FUNCTIONS).map(function).collect()
}

proptest! {
    #![proptest_config(at_least(4096))]

    /// In a long change, what's done with any of it staged is what's done
    /// where it's known which. With whole functions and blocks what's likeliest
    /// is that too; with runs of lines it's said to be only likely.
    #[test]
    fn a_long_change_is_read_right_or_not_at_all(
        staged in prop::collection::vec(run(), 0..5),
        picks in prop::collection::vec(run(), 1..3),
        head in any::<bool>(),
    ) {
        let (old, new) = (if head { "use all;\n\n" } else { "" }, long());
        let shown = diff("f", old, &format!("{old}{new}"));
        let by = old.lines().count();
        let of = |runs: &[Run]| {
            let mut lines: Vec<usize> =
                runs.iter().flat_map(|run| run.lines()).map(|line| line + by).collect();
            lines.sort_unstable();
            lines.dedup();
            Picked { old: Vec::new(), new: lines }
        };
        let (known, picked) = (of(&staged), of(&picks));
        let script = Script::new(&shown, &picked);
        let Some(made) = script.made(&known) else {
            return Ok(());
        };
        let has = |n: usize| made[n + by];
        let index = made_of(&script, has).expect("every line ends");
        let lines = |runs: &[Run]| runs.iter().any(|run| matches!(run, Run::Lines(..)));
        let lines = lines(&staged) || lines(&picks);
        for edit in EDITS {
            let read = script.take([&index, &shown.new], edit, None);
            let right = script.take([&index, &shown.new], edit, Some(&sure(known.clone())));
            match (read, right) {
                (Ok(read), _) if read.likely && lines => prop_assert!(edit != Edit::Discard),
                (Ok(read), Ok(right)) => prop_assert_eq!(read.now, right.now, "{:?}", edit),
                (Ok(read), right) => prop_assert!(false, "{edit:?}: {read:?}, {right:?}"),
                (Err(Cant::Nothing), right) => {
                    prop_assert_eq!(right.map(|of| of.now), Err(Cant::Nothing));
                }
                (Err(_), right) => {
                    let sure = matches!(right, Ok(_) | Err(Cant::Nothing));
                    prop_assert!(sure, "{right:?}");
                }
            }
        }
    }
}

/// Files that only have lines like each other are read while that's quick,
/// and taken whole whatever their size.
#[test]
fn all_of_it_is_taken_at_any_size() {
    let alike = |n: usize| Text::new(b"x\n".repeat(n));
    for (size, some) in [(600, true), (4200, false)] {
        let of = |n| String::from_utf8(alike(n).bytes().to_vec()).expect("text");
        let shown = diff("f", "", &of(size));
        let index = alike(size / 2);
        let pick = |lines: Range<usize>| Picked {
            old: Vec::new(),
            new: lines.collect(),
        };
        let take = |picked: &Picked, edit| {
            let taken = Script::new(&shown, picked).take([&index, &shown.new], edit, None);
            taken.map(|taken| taken.now)
        };
        let all = pick(0..size);
        assert_eq!(take(&all, Edit::Stage), Ok(shown.new.clone()));
        assert_eq!(take(&all, Edit::Unstage), Ok(Text::default()));
        assert_eq!(take(&all, Edit::Discard), Ok(index.clone()));
        let few = take(&pick(10..20), Edit::Stage);
        assert_eq!(
            few,
            Err(if some { Cant::Alike } else { Cant::TooLarge }),
            "{size}"
        );
    }
}
