use dffy_core::git::Stat;
use dffy_core::overview::{self, Overview};

use super::super::decisions::raised::Raised;
use super::super::decisions::{Agreement, Around, Headline, Reads};
use super::super::summary::order::{self, Order};
use super::super::summary::request::{ENDS, MAX_BYTES, MAX_CODE_BYTES, TURNS};
use super::super::summary::split::{self, Code, Split, split};
use super::decisions::{DONE, SAYS, opens, passed, says, stakes};
use super::summary::prompt_of;
use super::*;
use crate::plugin::agent::Ends;

/// A change that adds files with these paths, each of so many lines.
fn overview(files: &[(&str, usize)]) -> Overview {
    let files: Vec<(&str, usize, bool)> = files.iter().map(|&(path, n)| (path, n, true)).collect();
    changed(&files)
}

/// A change to files with these paths, each of so many lines, and new or
/// there before.
fn changed(files: &[(&str, usize, bool)]) -> Overview {
    let files = files.iter().map(|&(path, added, new)| {
        let stat = Stat {
            added,
            ..Stat::default()
        };
        let old = if new { "" } else { "old\n" };
        overview::File::new(&diff(path, old, "new\n").change, &stat, crate::grammars())
    });
    Overview::new(files.collect())
}

/// What a line of code takes of a prompt here, in bytes.
const LINE_BYTES: usize = 40;

/// What each reader is given, and what none is, an image being only named.
fn given(overview: &Overview, risk: impl Fn(usize) -> usize) -> (Vec<Vec<String>>, Vec<String>) {
    let room = (MAX_CODE_BYTES, |file: usize| {
        let file = &overview.files()[file];
        if file.path.ends_with(b".png") {
            Code::Named
        } else {
            Code::Sent(LINE_BYTES * split::lines(file))
        }
    });
    names(overview, &split((overview, None), |_| true, risk, room))
}

/// The paths of what each reader of `split` is given, and of what none is.
fn names(overview: &Overview, split: &Split) -> (Vec<Vec<String>>, Vec<String>) {
    let name = |file: &usize| overview.files()[*file].path.to_string();
    let names = |files: &Vec<usize>| files.iter().map(name).collect::<Vec<_>>();
    (
        split.readers.iter().map(names).collect(),
        names(&split.left),
    )
}

/// One reads all of a change until that's too much for one. Then each reads
/// about as much, in folders near each other, with what's by its code.
#[test]
fn a_large_change_is_split() {
    for (last, n) in [(1900, 1), (1901, 2)] {
        let small = [("a/x.rs", 1600), ("b/y.rs", last), ("README.md", 9000)];
        let (readers, left) = given(&overview(&small), |_| 0);
        assert_eq!((readers.len(), left.len()), (n, 0), "{readers:?}");
    }

    let large = [
        ("api/a.rs", 750),
        ("api/b.rs", 750),
        ("web/one/a.rs", 1000),
        ("web/one/b.rs", 1200),
        ("web/two/a.rs", 1300),
        ("web/two/b.rs", 1250),
        ("web/two/notes.md", 9000),
        ("web/tests/b_test.rs", 350),
        ("api/README.md", 10),
        ("CHANGELOG.md", 10),
    ];
    let overview = overview(&large);
    let (mut readers, left) = given(&overview, |_| 0);
    readers.sort();
    assert_eq!(left, [""; 0]);
    let lines = |files: &Vec<String>| -> usize {
        let lines = |path| large.iter().find(|(p, _)| *p == path).expect("one").1;
        let code = files.iter().filter(|path| !path.ends_with("md"));
        code.map(|path| lines(path.as_str())).sum()
    };
    assert_eq!(readers.len(), 3, "{readers:?}");
    for reader in &readers {
        assert!((1500..=3000).contains(&lines(reader)), "{readers:?}");
    }
    let with = |path: &str| {
        let mut all = readers.iter();
        all.find(|files| files.iter().any(|of| of == path))
            .expect("given")
    };
    for [a, b] in [
        ["api/a.rs", "api/b.rs"],
        ["web/one/a.rs", "web/one/b.rs"],
        ["web/two/a.rs", "web/two/b.rs"],
        ["web/two/a.rs", "web/two/notes.md"],
        ["api/a.rs", "api/README.md"],
    ] {
        assert_eq!(with(a), with(b), "{readers:?}");
    }
    assert_eq!(readers.concat().len(), large.len(), "each once");
    let reads = Reads::of(overview.files());
    assert_eq!(reads.readers, 3);
    // Each twice, and one that puts in order what they raise.
    let words = "sends the change's 10 files twice to claude, as up to 7 agents";
    assert_eq!(reads.words("claude", None, true), words);
    let words = "sends piece 2 of 3, 10 files, twice to claude, as up to 7 agents";
    assert_eq!(reads.words("claude", Some("piece 2 of 3"), true), words);
    let one = Reads {
        readers: 1,
        ..reads
    };
    assert_eq!(one.agents(), 3);
    let words = "sends the change's 10 files twice to claude";
    assert_eq!(one.words("claude", None, true), words);
}

/// What's said before a run is what leaves the machine: no credential file
/// a tool keeps by its name for it is in the copy an agent reads, and in
/// the working tree, which has them, it's asked not to open them.
#[test]
fn the_question_says_which_files_are_sent() {
    let reads =
        Reads::of(overview(&[("src/a.rs", 10), (".npmrc", 1), ("deploy/id_ed25519", 1)]).files());
    assert_eq!((reads.files, reads.credentials), (1, 2));
    let words = "sends the change's 1 file twice to claude, apart from 2 credential files";
    assert_eq!(reads.words("claude", None, true), words);
    let words = "sends the change's 1 file twice to claude, asked not to open 2 credential files";
    assert_eq!(reads.words("claude", None, false), words);
}

/// Of more code than the most readers take, each reads more, as much as its
/// prompt holds, and what's past that isn't read: the least at risk,
/// whatever it's called.
#[test]
fn the_riskiest_is_read_when_not_all_can_be() {
    let paths: Vec<String> = (0..60).map(|i| format!("p/f{i}.rs")).collect();
    let files: Vec<(&str, usize)> = paths.iter().map(|path| (path.as_str(), 1000)).collect();
    let (readers, left) = given(&overview(&files), |_| 0);
    assert_eq!((readers.len(), left.len()), (12, 0));
    assert!(readers.iter().all(|files| files.len() == 5), "{readers:?}");

    // Three of these fill a prompt.
    let paths: Vec<String> = (0..50).map(|i| format!("p{}/f{i}.rs", i / 5)).collect();
    let files: Vec<(&str, usize)> = paths.iter().map(|path| (path.as_str(), 2000)).collect();
    let (readers, left) = given(&overview(&files), |file| usize::from(file < 20));
    assert_eq!((readers.len(), left.len()), (12, 50 - 12 * 3));
    assert!(
        left.iter().all(|path| paths[..20].contains(path)),
        "{left:?}"
    );
}

/// Each file that was there before takes its reader a look around its
/// changes, so many of them weigh more than their lines: a folder of small
/// edits beside a few large new files is shared out, not one reader's.
#[test]
fn a_reader_is_given_what_it_must_open_as_well_as_lines() {
    let paths: Vec<String> = (0..4)
        .map(|i| format!("a/new{i}.rs"))
        .chain((0..40).map(|i| format!("z/edit{i:02}.rs")))
        .collect();
    let files: Vec<(&str, usize, bool)> = (paths.iter())
        .map(|path| {
            let new = path.starts_with("a/");
            (path.as_str(), if new { 1500 } else { 25 }, new)
        })
        .collect();
    let (readers, left) = given(&changed(&files), |_| 0);
    assert_eq!((readers.len(), left.len()), (3, 0), "{readers:?}");
    for reader in &readers {
        let edits = reader.iter().filter(|path| path.starts_with("z/")).count();
        assert!(edits <= 25, "{edits} of 40 edited files: {readers:?}");
    }
}

/// A reader is given no more code than its prompt holds: what doesn't fit
/// goes to another reader, and isn't left to open.
#[test]
fn no_reader_is_given_more_than_its_prompt_holds() {
    let paths: Vec<String> = (0..6).map(|i| format!("p/f{i}.rs")).collect();
    let files: Vec<(&str, usize)> = paths.iter().map(|path| (path.as_str(), 1000)).collect();
    let overview = overview(&files);
    let room = 100_000;
    let split = split(
        (&overview, None),
        |_| true,
        |_| 0,
        (room, |_| Code::Sent(60_000)),
    );
    let (readers, left) = names(&overview, &split);
    assert_eq!(left, [""; 0]);
    assert_eq!(readers.len(), 6, "one file fills a prompt: {readers:?}");

    // One that no prompt holds is the only one to open, wherever it is.
    let code = |file| match file {
        2 => Code::Open,
        _ => Code::Sent(30_000),
    };
    let split = split::split((&overview, None), |_| true, |_| 0, (room, code));
    for reader in &split.readers {
        let sent = reader.iter().filter(|&&file| file != 2).count();
        assert!(sent * 30_000 <= room, "{:?}", split.readers);
    }
    assert_eq!(split.readers.concat().len(), 6, "each once");
}

/// A file that's only named, as an image is, takes its reader nothing, so
/// many of them don't take a reader's place.
#[test]
fn what_is_only_named_takes_no_reading() {
    let paths: Vec<String> = (0..3)
        .flat_map(|i| [format!("a/f{i}.rs"), format!("b/f{i}.rs")])
        .chain((0..100).map(|i| format!("z/icons/i{i:03}.png")))
        .collect();
    let is_code = |path: &str| !path.starts_with("z/");
    let files: Vec<(&str, usize)> = (paths.iter())
        .map(|path| (path.as_str(), if is_code(path) { 1000 } else { 0 }))
        .collect();
    let (readers, left) = given(&overview(&files), |_| 0);
    assert_eq!((readers.len(), left.len()), (2, 0), "{readers:?}");
    for reader in &readers {
        let code = reader.iter().filter(|path| is_code(path)).count();
        assert_eq!(code, 3, "{readers:?}");
    }
    assert_eq!(readers.concat().len(), paths.len(), "each once");
}

/// How this repository's change between `DFFY_SPLIT_REVS`, or else what's
/// uncommitted, in the paths `DFFY_SPLIT_PATHS` names if any, is split: for
/// each reader the files it's given, how many of them existed before, their
/// lines, its prompt's bytes and the files it's to open. It asks nobody.
#[test]
#[ignore = "a measure, of this repository"]
fn how_a_change_is_split() {
    let repo = Repo::discover(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("a repository");
    let words = |key| std::env::var(key).unwrap_or_default();
    let revs = words("DFFY_SPLIT_REVS");
    let revisions = revisions(&revs.split_whitespace().collect::<Vec<_>>());
    let paths = words("DFFY_SPLIT_PATHS");
    let paths: Vec<BString> = paths.split_whitespace().map(BString::from).collect();
    let spec = repo.resolve_revisions(&revisions).expect("resolves");
    let mut changes = Vec::new();
    dffy_core::git::ChangeSet::new(repo.clone(), spec, revisions.clone(), &paths, false)
        .enumerate(|change| {
            changes.push(change);
            std::ops::ControlFlow::Continue(())
        })
        .expect("lists");
    // By path: the lines that change, and whether the file is new.
    let lines: HashMap<String, (usize, bool)> = (changes.iter())
        .map(|change| {
            let diff = repo.file_diff(change.clone(), &Options::default());
            let new = diff.as_ref().is_ok_and(|diff| diff.old.is_empty());
            let lines = diff.map_or(0, |diff| {
                let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
                lines.filter(|of| of.kind != LineKind::Context).count()
            });
            (change.path.to_string(), (lines, new))
        })
        .collect();
    let diff = Diff {
        changes,
        options: Options::default(),
        revisions,
        reverse: false,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let prepared = Reading::new(Job::Summary, stop, None).prepare(&repo, diff);
    let prepared = prepared.unwrap_or_else(|why| panic!("{why}"));
    let took = start.elapsed();
    let Asked::Summary(described) = &prepared.asked else {
        panic!("a summary's");
    };
    println!(
        "{} readers, {} files too many, in {took:?}",
        prepared.prompts.len(),
        described.left,
    );
    let shares = described.shares.iter().zip(&described.sent);
    for (prompt, (share, sent)) in prepared.prompts.iter().zip(shares) {
        let files: Vec<&String> = (share.iter())
            .filter(|path| described.to_read.contains(path))
            .collect();
        let open: Vec<&&String> = files.iter().filter(|path| !sent.contains(**path)).collect();
        let open_lines: usize = open.iter().map(|path| lines[**path].0).sum();
        let edited = files.iter().filter(|path| !lines[**path].1).count();
        let total: usize = files.iter().map(|path| lines[*path].0).sum();
        let named: Vec<String> = (open.iter())
            .map(|path| format!("{path} ({})", lines[**path].0))
            .collect();
        println!(
            "{} files, {edited} edited, {total} lines, {} KiB, {} to open ({open_lines} lines) {}",
            files.len(),
            prompt.len() >> 10,
            open.len(),
            named.join(", "),
        );
    }
}

/// Code with a call on each of `lines`.
fn calls(lines: usize) -> String {
    format!("pub fn f() {{\n{}}}\n", "    call();\n".repeat(lines - 2))
}

/// A file in each of these folders, which a reader is needed for.
const FOLDERS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

/// What's said of line `line` of the file in `folder`, with this at stake.
fn raises(folder: &str, stake: &str, line: usize) -> String {
    format!(
        r#"{{"decision":{{"stake":"{stake}","says":"Of {stake}.","undo":true,"harm":3,"proof":[{{"path":"{folder}/mod.rs","lines":"{line}"}}]}}}}"#
    )
}

impl Fixture {
    /// With a change that takes `n` readers.
    fn large(n: usize) -> Self {
        let f = Self::new();
        for folder in &FOLDERS[..n] {
            fs::create_dir(f.0.path().join(folder)).expect("mkdir");
            f.call(folder, 5000);
        }
        f.write(SUM[0]);
        git(f.0.path(), &["add", "-N", "."]);
        f
    }

    /// Has the file in `folder` be this many lines.
    fn call(&self, folder: &str, lines: usize) {
        let path = self.0.path().join(folder).join("mod.rs");
        fs::write(path, calls(lines)).expect("write");
    }

    /// Run `id`, up to what's asked first: of each share, its first read.
    fn readers(&self, grouping: &mut Grouping, id: u64) -> Vec<Ask> {
        let first = self.summarize(grouping, id);
        grouping.said(first.id, claude());
        let mut asks = vec![first];
        asks.extend(grouping.take_asks());
        firsts(asks)
    }
}

/// Those of `asks` of a share's first read: the other's is its [`twin`].
fn firsts(asks: Vec<Ask>) -> Vec<Ask> {
    asks.into_iter()
        .filter(|ask| (ask.id >> 32) % 2 == 0)
        .collect()
}

/// The folder whose file the reader of `ask` is given.
fn folder(ask: &Ask) -> &'static str {
    let (_, files) = prompt_of(ask).split_once("\nTo read:\n").expect("a list");
    let mut folders = FOLDERS.iter().filter(|of| {
        let path = format!(" {of}/mod.rs, new +");
        files.contains(&path)
    });
    let folder = folders.next().expect("one of its own");
    assert_eq!(folders.next(), None, "{files}");
    folder
}

/// Ends `ask` and its [`twin`] with these lines said, and what it opened.
fn ends(grouping: &mut Grouping, ask: &Ask, lines: &[&str]) -> Option<Taking> {
    let mut taking = None;
    for id in [ask.id, twin(ask.id)] {
        grouping.opened(id, vec![format!("{}/mod.rs", folder(ask))]);
        let (said, effects) = grouping.said(id, answered(&lines.join("\n")));
        assert_eq!(effects, [Effect::Redraw]);
        taking = taking.or(said);
    }
    taking
}

/// Has `ask` and its [`twin`] fail.
fn fails(grouping: &mut Grouping, ask: &Ask) -> Option<Taking> {
    let why = || Said::Answered(Err("it has no time left".to_owned()));
    both_said(grouping, ask.id, why).0
}

/// Has the ask that puts them in order fail.
fn unordered(grouping: &mut Grouping, order: &Ask) -> Option<Taking> {
    let why = "it has no time left".to_owned();
    grouping.said(order.id, Said::Answered(Err(why))).0
}

/// A large change is read by several side by side, six of them at once,
/// each its own files, and each of those twice. The first alone says what
/// it is. What they raise is one list, as it comes and once it's done.
#[test]
fn several_read_a_large_change() {
    let f = Fixture::large(8);
    let mut grouping = Grouping::default();
    let mut asks = f.readers(&mut grouping, 1);
    assert_eq!(asks.len(), 3, "of six at once, each read twice");
    let mut ids: Vec<u64> = asks.iter().map(|ask| ask.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|&id| grouping.runs(id)) && !grouping.runs(2));
    let mut folders: Vec<&str> = asks.iter().map(folder).collect();
    for (i, ask) in asks.iter().enumerate() {
        let prompt = prompt_of(ask);
        assert!(prompt.contains("so 8 of you read it side by side"));
        assert_eq!(prompt.contains("say the `summary`"), i == 0, "{prompt}");
        assert_eq!(prompt.contains("`several changes` at stake"), i == 0);
        let code = prompt.matches("\n=== ").count();
        assert_eq!(code, 1, "its own alone");
    }
    let words = "asking claude… 6 readers, 0/16 done · 0 decisions so far";
    let doing = |grouping: &Grouping, words: &str| {
        let asking = State::Asking(words.to_owned());
        assert_eq!(grouping.summary_state(), asking);
    };
    doing(&grouping, words);
    let checks = [passed("lint")];
    let so_far = |grouping: &Grouping| {
        grouping.sheet(&Around {
            checks: &checks,
            ..Around::default()
        })
    };

    let data = raises(folder(&asks[1]), "customer data", 2);
    let heard = grouping.heard(asks[1].id, &format!("{data}\n"));
    assert_eq!(heard, [Effect::Redraw]);
    let sheet = so_far(&grouping);
    assert_eq!(stakes(&sheet), ["customer data"]);
    assert_eq!((&sheet.headline, sheet.partial), (&Headline::Hold(1), true));
    assert!(ends(&mut grouping, &asks[1], &[&data, DONE]).is_none());
    let next = grouping.take_asks();
    assert_eq!(next.len(), 2, "as one ends, the next twice");
    asks.extend(firsts(next));
    doing(
        &grouping,
        "asking claude… 6 readers, 2/16 done · 1 file in the prompt, of 8 · 1 decision so far",
    );
    let api = raises(folder(&asks[0]), "API", 3);
    ends(&mut grouping, &asks[0], &[SAYS, &api, DONE]);
    asks.extend(firsts(grouping.take_asks()));
    let mut taking = None;
    let mut at = 2;
    while at < asks.len() {
        taking = ends(&mut grouping, &asks[at], &[DONE]);
        let next = firsts(grouping.take_asks());
        asks.extend(next);
        at += 1;
    }
    assert_eq!(asks.len(), 8);
    folders.extend(asks[3..].iter().map(folder));
    folders.sort_unstable();
    assert_eq!(folders, FOLDERS);
    let taking = taking.expect("they all ended");
    assert!(grouping.take_asks().is_empty(), "nothing to put in order");
    let said = grouping.taken(asks[7].id, taking.take(), None);
    assert_eq!(said[0], Effect::Say("claude read the change".to_owned()));
    // Of as much harm, in the order of the files they're of.
    let sheet = f.sheet(&f.opens());
    assert_eq!(stakes(&sheet), ["API", "customer data"]);
    assert_eq!(sheet.read.expect("known").words(), "8 files in the prompt");
    assert!(!sheet.partial && sheet.notes.is_empty(), "{sheet:?}");
    assert!(sheet.sentence.is_some());
}

/// How far several readers are says one reader as one, and keeps its parts
/// short, the decisions last.
#[test]
fn how_far_the_readers_are_is_said_short() {
    let so_far = "69 files in the prompt, 1 more opened, of 70";
    let one = super::super::readers::progress((1, 17, 18), Some(so_far), 8);
    assert_eq!(
        one,
        "1 reader, 17/18 done · 69 files in the prompt, 1 more opened, of 70 · 8 decisions so far"
    );
    let two = super::super::readers::progress((2, 0, 4), None, 1);
    assert_eq!(two, "2 readers, 0/4 done · 1 decision so far");
}

/// Through the prompts: of a change whose code is long for its lines, each
/// reader is sent all of its code, and the only file left to open is one
/// that no prompt holds, a line of it being too long.
#[test]
fn a_reader_opens_only_what_no_prompt_holds() {
    let f = Fixture::new();
    let line = format!("    call(\"{}\");\n", "x".repeat(110));
    for folder in &FOLDERS[..4] {
        fs::create_dir(f.0.path().join(folder)).expect("mkdir");
        let code = format!("pub fn f() {{\n{}}}\n", line.repeat(1500));
        fs::write(f.0.path().join(folder).join("mod.rs"), code).expect("write");
    }
    let long = format!("pub const A: &str = \"{}\";\n", "y".repeat(2100));
    fs::write(f.0.path().join("d/long.rs"), long).expect("write");
    f.write(SUM[0]);
    git(f.0.path(), &["add", "-N", "."]);
    let mut grouping = Grouping::default();
    let mut asks = f.readers(&mut grouping, 1);
    let mut to_open = Vec::new();
    // Its reader runs out of turns before it opens it: that one isn't read.
    let mut taking = None;
    let mut at = 0;
    while at < asks.len() {
        let ask = &asks[at];
        let prompt = prompt_of(ask);
        assert!(prompt.len() <= MAX_BYTES, "{}", prompt.len());
        let Some((_, list)) = prompt.split_once("\nTo open:\n") else {
            taking = ends(&mut grouping, ask, &[SAYS, DONE]).or(taking);
            asks.extend(firsts(grouping.take_asks()));
            at += 1;
            continue;
        };
        let (list, _) = list.split_once("\n\n").expect("its end");
        to_open.extend(list.lines().map(str::to_owned));
        for id in [ask.id, twin(ask.id)] {
            grouping.out_of_turns(id);
            grouping.opened(id, Vec::new());
            taking = grouping.said(id, answered("")).0.or(taking);
        }
        asks.extend(firsts(grouping.take_asks()));
        at += 1;
    }
    assert_eq!(asks.len(), 4, "a prompt holds one file of these");
    assert_eq!(to_open.len(), 1, "{to_open:?}");
    assert!(to_open[0].contains("d/long.rs"), "{to_open:?}");
    grouping.taken(1, taking.expect("all").take(), None);
    let sheet = f.sheet(&grouping);
    assert_eq!(*sheet.unread, ["d/long.rs"], "{sheet:?}");
    // Each had its own in the prompt, and none opened the one that wasn't.
    let read = "4 files in the prompt · 1 not read";
    assert_eq!(sheet.read.expect("known").words(), read);
}

/// What a run took is of all its agents, and kept: a cost that one of them
/// doesn't say is the least it was, and the rest isn't known then. It's
/// what an API key was charged only when every agent ran on one.
#[test]
fn a_run_says_what_it_took() {
    let keyed = |cost, api_key| Used {
        first_ms: Some(1000),
        turns: Some(20),
        tokens: Some(1500),
        cost,
        api_key,
    };
    let used = |cost| keyed(cost, true);
    let took = |spent: [Option<Used>; 2]| {
        let f = Fixture::large(2);
        let mut grouping = Grouping::default();
        let asks = f.readers(&mut grouping, 1);
        let data = raises(folder(&asks[1]), "customer data", 2);
        let mut taking = None;
        for (ask, (spent, raised)) in asks.iter().zip(spent.into_iter().zip(["", &data])) {
            if let Some(spent) = spent {
                grouping.used(ask.id, spent);
                grouping.used(twin(ask.id), spent);
            }
            taking = ends(&mut grouping, ask, &[SAYS, raised, DONE]);
        }
        grouping.taken(1, taking.expect("all").take(), None);
        let took = |grouping: &Grouping| grouping.summary().expect("there").took;
        assert_eq!(took(&grouping), took(&f.opens()), "kept");
        took(&grouping).expect("known")
    };
    let all = took([Some(used(Some(500_000))), Some(used(Some(340_000)))]);
    assert_eq!(
        (all.agents, all.turns, all.tokens),
        (4, Some(80), Some(6000))
    );
    let cost = all.cost.expect("known");
    assert_eq!(
        (cost.millionths, cost.whole, cost.api_key),
        (1_680_000, true, true)
    );
    assert!(all.first.is_some_and(|first| first <= all.time), "{all:?}");
    let plan = took([Some(used(Some(1))), Some(keyed(Some(1), false))]);
    assert!(!plan.cost.expect("known").api_key);

    let some = took([Some(used(Some(500_000))), None]);
    assert_eq!((some.turns, some.tokens), (None, None));
    let cost = some.cost.expect("in part");
    assert_eq!(
        (cost.millionths, cost.whole, cost.api_key),
        (1_000_000, false, false)
    );
    assert_eq!(took([None, None]).cost, None);
    assert_eq!(took([Some(used(None)); 2]).turns, Some(80));
}

/// The one that puts in order what they raise is one of a run's agents, and
/// one that nobody asked isn't.
#[test]
fn a_run_took_the_agents_that_were_asked() {
    let f = Fixture::large(8);
    let mut grouping = Grouping::default();
    f.readers(&mut grouping, 1);
    let (taking, _) = {
        grouping.heard(1, &format!("{SAYS}\n"));
        grouping.stop()
    };
    let (id, taking) = taking.expect("what it said");
    grouping.taken(id, taking.take(), None);
    let took = grouping.summary().and_then(|summary| summary.took);
    let took = took.expect("known");
    assert_eq!((took.agents, took.first), (6, None), "with none raised");

    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    for ask in &asks {
        let same = |n: usize| raises(folder(ask), &format!("thing {n}"), 2);
        ends(&mut grouping, ask, &[SAYS, &same(1), &same(2), DONE]);
    }
    let [order] = grouping.take_asks().try_into().expect("one more");
    let ends = |ask: &Ask| match ask.request {
        Request::Ask { ends, .. } => ends,
        Request::Doctor => panic!("an ask"),
    };
    assert!(asks.iter().all(|ask| ends(ask) == ENDS));
    assert_eq!(ends(&order), Ends::default(), "it says one thing");
    let spent = Used {
        cost: Some(7),
        ..Used::default()
    };
    grouping.used(order.id, spent);
    let taking = unordered(&mut grouping, &order).expect("all the same");
    grouping.taken(1, taking.take(), None);
    let took = grouping.summary().and_then(|summary| summary.took);
    let took = took.expect("known");
    let cost = took.cost.expect("of one");
    assert_eq!((took.agents, cost.millionths, cost.whole), (5, 7, false));
}

/// The plugin runs them side by side, and what each says is its own.
#[test]
fn several_read_through_the_plugin() {
    let f = Fixture::large(3);
    let mut grouping = Grouping::default();
    let first = f.summarize(&mut grouping, 1);
    grouping.said(first.id, claude());
    let mut asks = vec![first];
    asks.extend(grouping.take_asks());
    assert_eq!(asks.len(), 6, "each share twice");
    let root = f.0.path().canonicalize().expect("a directory");
    let events = [
        says(SAYS),
        opens(&root, "a/mod.rs"),
        opens(&root, "b/mod.rs"),
        says(&raises("a", "API", 3)),
        says(DONE),
    ];
    let (_, taking, _) = f.through_the_plugin(&mut grouping, &asks, &events, |_| ());
    grouping.taken(1, taking.expect("they all ended").take(), None);
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), ["API"], "the same of each");
    assert_eq!(sheet.read.expect("known").words(), "3 files in the prompt");
    assert!(!sheet.partial, "{sheet:?}");
}

/// Of a change that isn't the working tree's, they all read one copy, which
/// goes once the last is done with it.
#[test]
fn several_share_a_copy() {
    let f = Fixture::large(7);
    git(f.0.path(), &["add", "."]);
    git(f.0.path(), &["commit", "-qm", "feat: calls"]);
    let mut grouping = Grouping::default();
    let mut going = vec![f.summarize_diff(&mut grouping, 1, f.committed())];
    going.extend(grouping.take_asks());
    let path = |ask: &Ask| ask.copy.as_ref().expect("a copy").path().to_owned();
    let at = path(&going[0]);
    assert!(going.iter().all(|ask| path(ask) == at));
    // Each share's reads end as the next share's are asked, but the last.
    let mut done = Vec::new();
    while going.len() > 2 {
        let (first, other) = (going.remove(0), going.remove(0));
        ends(&mut grouping, &first, &[SAYS, DONE]);
        going.extend(grouping.take_asks());
        done.extend([first, other]);
    }
    assert!(going.iter().all(|ask| path(ask) == at), "the last share's");
    drop(done);
    assert!(at.join("a/mod.rs").exists(), "the last share reads it");
    drop(going);
    let gone = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        !at.exists()
    });
    assert!(gone, "{}", at.display());
}

/// One that fails doesn't fail the run: what it was given isn't read, which
/// is said, and what was raised in that before stays.
#[test]
fn one_reader_that_fails_is_said() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let [first, second] = &asks[..] else {
        panic!("two");
    };
    let (api, data) = (
        raises(folder(first), "API", 3),
        raises(folder(second), "customer data", 2),
    );
    ends(&mut grouping, first, &[SAYS, &api, DONE]);
    let taking = ends(&mut grouping, second, &[&data, DONE]);
    grouping.taken(1, taking.expect("all").take(), None);
    assert_eq!(stakes(&f.sheet(&grouping)), ["API", "customer data"]);

    // All of it again, as all of it changed.
    for of in &FOLDERS[..2] {
        f.call(of, 5010);
    }
    let mut again = f.opens();
    let asks = f.readers(&mut again, 2);
    ends(&mut again, &asks[0], &[SAYS, DONE]);
    let taking = fails(&mut again, &asks[1]).expect("the other's");
    let said = again.taken(2, taking.take(), None);
    let words = "claude read some of the change · 2 of 4 readers failed: it has no time left";
    assert_eq!(said, [Effect::Say(words.to_owned()), Effect::Redraw]);
    assert!(matches!(again.summary_state(), State::Done(_)));
    let sheet = f.sheet(&again);
    assert!(sheet.partial);
    assert_eq!(stakes(&sheet), ["customer data", "API"]);
    let unsaid: Vec<bool> = sheet.decisions.iter().map(|of| of.unsaid).collect();
    assert_eq!(unsaid, [false, true], "of what the other read");
    assert_eq!(sheet.notes, ["2 of 4 readers failed: it has no time left"]);
    assert_eq!(*sheet.unread, [format!("{}/mod.rs", folder(&asks[1]))]);
    for decision in &sheet.decisions {
        f.accept(&mut again, decision);
    }
    let why = "2 of 4 readers failed: it has no time left, dffy didn't see claude open 1 file";
    let headline = f.sheet(&again).headline;
    assert_eq!(headline, Headline::YourCall(why.to_owned()));

    // With all of them, the run fails.
    let mut none = Grouping::default();
    let asks = f.readers(&mut none, 3);
    assert!(fails(&mut none, &asks[0]).is_none() && none.busy());
    assert!(fails(&mut none, &asks[1]).is_none() && !none.busy());
    let failed = State::Failed("it has no time left");
    assert_eq!(none.summary_state(), failed);
}

/// Two reads agree only of what they were both given: one read of each of
/// two shares raising the same is raised by one read of each.
#[test]
fn reads_of_other_shares_dont_agree() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let [first, second] = &asks[..] else {
        panic!("two");
    };
    let api = raises(folder(first), "API", 3);
    let api = api.as_str();
    let mut taking = None;
    for (id, ask, lines) in [
        (first.id, first, [SAYS, api, DONE]),
        (twin(first.id), first, [SAYS, DONE, ""]),
        (second.id, second, [SAYS, DONE, ""]),
        (twin(second.id), second, [SAYS, api, DONE]),
    ] {
        grouping.opened(id, vec![format!("{}/mod.rs", folder(ask))]);
        let (said, _) = grouping.said(id, answered(&lines.join("\n")));
        taking = taking.or(said);
    }
    grouping.taken(1, taking.expect("all").take(), None);
    let sheet = f.sheet(&grouping);
    let reads: Vec<Agreement> = sheet.decisions.iter().map(|of| of.reads.clone()).collect();
    assert_eq!(reads, [Agreement::One], "{sheet:?}");
}

/// A reader stopped at its turns keeps what it said and doesn't fail: what
/// it was sent or opened is read, and the page says that it ran out. Its
/// answer isn't whole, so the change isn't ready.
#[test]
fn a_reader_out_of_turns_keeps_what_it_said() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let [first, second] = &asks[..] else {
        panic!("two");
    };
    let ends_of = |ask: &Ask| match ask.request {
        Request::Ask { ends, .. } => ends.turns,
        Request::Doctor => panic!("an ask"),
    };
    let (turns, said) = ends_of(first).expect("held to some");
    assert!(
        turns == TURNS && said.contains(&format!(" {TURNS} turns")),
        "{said}"
    );
    let api = raises(folder(first), "API", 3);
    ends(&mut grouping, first, &[SAYS, &api, DONE]);
    let data = raises(folder(second), "customer data", 2);
    let mut taking = None;
    for id in [second.id, twin(second.id)] {
        grouping.heard(id, &format!("{data}\n"));
        grouping.out_of_turns(id);
        grouping.opened(id, Vec::new());
        taking = grouping.said(id, answered("")).0;
    }
    grouping.taken(1, taking.expect("all").take(), None);
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), ["API", "customer data"]);
    assert!(sheet.partial, "{sheet:?}");
    let note = format!("2 of 4 readers ran out of its {TURNS} turns");
    assert_eq!(sheet.notes, std::slice::from_ref(&note));
    assert_eq!(sheet.read.expect("known").words(), "2 files in the prompt");
    for decision in &sheet.decisions {
        f.accept(&mut grouping, decision);
    }
    let headline = f.sheet(&grouping).headline;
    assert_eq!(headline, Headline::YourCall(note));
}

/// Stopping it stops all that read, and asks no more.
#[test]
fn one_stop_stops_all_readers() {
    let f = Fixture::large(7);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    grouping.heard(asks[0].id, &format!("{SAYS}\n"));
    ends(&mut grouping, &asks[2], &[DONE]);
    let (taking, effects) = grouping.stop();
    // Both reads of the first two shares, and of the fourth.
    let both = |share: u64| [1 + ((2 * share) << 32), 1 + ((2 * share + 1) << 32)];
    let mut going: Vec<u64> = [0, 1, 3].into_iter().flat_map(both).collect();
    let Effect::StopAgents(stopped) = &effects[0] else {
        panic!("{effects:?}");
    };
    let mut stopped = stopped.clone();
    stopped.sort_unstable();
    going.sort_unstable();
    assert_eq!(stopped, going);
    assert!(grouping.take_asks().is_empty());
    let (id, taking) = taking.expect("what it said");
    grouping.taken(id, taking.take(), None);
    let sheet = f.sheet(&grouping);
    assert!(sheet.partial && sheet.sentence.is_some());
}

/// After a small edit only what changed is read again, and what was raised
/// in the rest stays, with what the user did about it. What's kept by
/// another than this user's dffy doesn't spare it any reading.
#[test]
fn a_run_again_reads_what_changed() {
    let f = Fixture::large(3);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let mut taking = None;
    for (ask, stake) in asks.iter().zip(["API", "customer data", "security"]) {
        let raised = raises(folder(ask), stake, 3);
        taking = ends(&mut grouping, ask, &[SAYS, &raised, DONE]);
    }
    grouping.taken(1, taking.expect("all").take(), None);
    let sheet = f.sheet(&grouping);
    let accepted = sheet.decisions.iter().find(|of| of.stake == "API");
    f.accept(&mut grouping, accepted.expect("there"));

    let edited = folder(&asks[1]);
    f.call(edited, 4990);
    let mut grouping = f.opens();
    let first = f.summarize(&mut grouping, 2);
    grouping.said(first.id, claude());
    assert!(firsts(grouping.take_asks()).is_empty(), "one share is that");
    let prompt = prompt_of(&first);
    assert!(
        prompt.contains("The change was read before"),
        "what changed since: {prompt}"
    );
    assert!(!prompt.contains("say the `summary`"));
    for (i, of) in asks.iter().enumerate() {
        let path = format!(" {}/mod.rs, new +", folder(of));
        assert_eq!(prompt.contains(&path), i == 1, "{path}: {prompt}");
    }
    for id in [first.id, twin(first.id)] {
        grouping.opened(id, vec![format!("{edited}/mod.rs")]);
    }
    let cost = raises(edited, "cost", 9);
    let said = taken(&mut grouping, 2, &format!("{cost}\n{DONE}"), None);
    assert_eq!(said[0], Effect::Say("claude read the change".to_owned()));
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        let mut now = stakes(&sheet);
        now.sort_unstable();
        assert_eq!(now, ["API", "cost", "customer data", "security"]);
        assert_eq!(sheet.left, 3, "what was accepted is");
        let unsaid = sheet.decisions.iter().filter(|of| of.unsaid);
        let unsaid: Vec<&str> = unsaid.map(|of| of.stake.as_str()).collect();
        assert_eq!(unsaid, ["customer data"], "of what it read again");
        assert!(sheet.sentence.is_some() && !sheet.partial);
        assert_eq!(sheet.read.expect("known").words(), "3 files in the prompt");
        assert_eq!(sheet.since, Some(0));
    }

    f.call(edited, 5000);
    fs::remove_dir_all(f.0.path().join(".git/state")).expect("rm");
    assert_eq!(f.readers(&mut f.opens(), 3).len(), 3);
}

/// What several raised, some of it alike, is put in order by one more ask,
/// which has no code. If that fails, what's most at stake goes first. What's
/// past the seventh is counted.
#[test]
fn what_several_raise_is_put_in_order() {
    let f = Fixture::large(2);
    // Ten, two of them on the same line.
    let run = |id: u64| {
        let mut grouping = Grouping::default();
        let asks = f.readers(&mut grouping, id);
        for (n, ask) in asks.iter().enumerate() {
            let raised: Vec<String> = (0..5)
                .map(|i| {
                    let harm = format!(r#""harm":{}"#, 1 + (i + n) % 5);
                    let line = if i == 4 { 5 } else { 2 + i };
                    raises(folder(ask), &format!("thing {n}{i}"), line)
                        .replace(r#""harm":3"#, &harm)
                })
                .collect();
            let mut lines: Vec<&str> = vec![SAYS];
            lines.extend(raised.iter().map(String::as_str));
            lines.push(DONE);
            assert!(ends(&mut grouping, ask, &lines).is_none(), "not yet");
        }
        let [order] = grouping.take_asks().try_into().expect("one more");
        (grouping, order)
    };
    let (mut grouping, order): (Grouping, Ask) = run(1);
    assert_eq!((order.cwd, order.copy.is_none()), (Cwd::Empty, true));
    let prompt = prompt_of(&order);
    let both =
        "\n10. thing 14 (harm 1 of 5, can be undone, raised by both reads)\n  Of thing 14.\n";
    assert!(prompt.contains(both), "{prompt}");
    assert!(!prompt.contains("call();"), "no code: {prompt}");
    assert_eq!(
        grouping.summary_state(),
        State::Asking("claude puts 10 decisions in order…".to_owned())
    );
    // Those on the same line are one; the others aren't, whatever it says.
    let text = r#"Here: {"order":[[10],2,[99],[2],[5,4],[9,8]],"leave":[1,3,10]}"#;
    let (taking, _) = grouping.said(order.id, answered(text));
    grouping.taken(order.id, taking.expect("all").take(), None);
    let sheet = f.sheet(&grouping);
    assert_eq!(
        stakes(&sheet),
        [
            "thing 14", "thing 01", "thing 04", "thing 13", "thing 12", "thing 11", "thing 10"
        ]
    );
    assert_eq!(sheet.notes, ["2 decisions left out"]);
    let one = "1 decision merged into another";
    assert_eq!(sheet.merged_words().as_deref(), Some(one));

    fs::remove_file(f.0.path().join(".git/dffy/summaries.json")).expect("rm");
    let (mut grouping, order) = run(2);
    let taking = unordered(&mut grouping, &order).expect("all the same");
    let said = grouping.taken(2, taking.take(), None);
    assert!(
        !said.iter().any(|of| matches!(of, Effect::Fail(_))),
        "{said:?}"
    );
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.decisions.len(), 7);
    assert_eq!(sheet.notes, ["3 decisions left out"]);
    assert_eq!(stakes(&sheet)[..2], ["thing 04", "thing 13"]);
    assert!(!sheet.partial, "they read all of it");
}

/// What can't be undone goes first, then what does the most harm, whatever
/// it's called; and whether it can be is shown and kept.
#[test]
fn what_cant_be_undone_goes_first() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let raise = |stake: &str, line: usize, says: &str| {
        format!(
            r#"{{"decision":{{"stake":"{stake}","says":"S.",{says}"proof":[{{"path":"src/sum.rs","lines":{line}}}]}}}}"#
        )
    };
    f.reads(
        &mut grouping,
        1,
        &[
            SAYS,
            &raise("customer data", 4, r#""undo":true,"harm":4,"#),
            &raise("API", 5, r#""undo":"no","harm":"2","#),
            &raise("cost", 8, ""),
            &raise("legal", 9, r#""undo":true,"harm":5,"#),
            DONE,
        ],
    );
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        assert_eq!(stakes(&sheet), ["API", "legal", "customer data", "cost"]);
        let undo: Vec<Option<bool>> = sheet.decisions.iter().map(|of| of.undo).collect();
        assert_eq!(undo, [Some(false), Some(true), Some(true), None]);
    }
}

/// Two decisions with the same at stake in other files don't look alike, so
/// they take no ask to order them. But they may be one, shown by other
/// code, as a default and what it turns on: an order that's asked for
/// anyway can make one of them, which shows what it took in.
#[test]
fn what_has_the_same_at_stake_may_be_one() {
    let f = Fixture::new();
    f.changes("src/more.rs", b"", b"pub fn more() {\n    one();\n}\n");
    let mut grouping = Grouping::default();
    let data = |path: &str, says: &str| {
        let raised = raises("src", "customer data", 1).replace("mod.rs", path);
        raised.replace("Of customer data.", says)
    };
    let saved = data("sum.rs", "Prompts are saved.");
    let kept = data("more.rs", "Prompts are kept by default.");
    f.reads(&mut grouping, 1, &[SAYS, &saved, &kept, DONE]);
    let summary = grouping.summary().expect("read");
    let mut put: Vec<Raised> = summary.raised().expect("raised").to_vec();
    assert_eq!(put.len(), 2);
    assert!(!order::is_needed(&put, true), "not alike");
    order::put(&mut put, Order::read(r#"{"order":[[1,2]]}"#, 2).as_ref());
    let kept = (
        "customer data".to_owned(),
        "Prompts are kept by default.".to_owned(),
    );
    assert_eq!(put.len(), 1);
    assert_eq!(put[0].merged, [kept]);
}

/// An order is only of what was raised: whatever else is in the answer, it
/// adds nothing, and names nothing twice.
#[test]
fn an_order_adds_nothing() {
    for (text, read) in [
        ("No.", false),
        (r#"{"order":[]}"#, false),
        (r#"{"order":[0,4,"1",{"a":1}]}"#, false),
        (r#"{"order":[[3],1]}"#, true),
    ] {
        assert_eq!(Order::read(text, 3).is_some(), read, "{text}");
    }
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let lines: Vec<String> = [("API", 4), ("cost", 5)]
        .iter()
        .map(|(stake, line)| raises("src", stake, *line).replace("mod.rs", "sum.rs"))
        .collect();
    f.reads(&mut grouping, 1, &[SAYS, &lines[0], &lines[1], DONE]);
    let raised: Vec<Raised> = grouping
        .summary()
        .and_then(|summary| summary.raised())
        .expect("raised")
        .to_vec();
    let text = r#"{"order":[{"says":"Other."},[2,2,7],[1]],"leave":[2]}"#;
    let order = Order::read(text, 2);
    let mut put = raised.clone();
    assert_eq!(order::put(&mut put, order.as_ref()), 0);
    assert_eq!(put, [raised[1].clone(), raised[0].clone()]);

    // Nor does it make one of what isn't alike, whatever it says is.
    let text = r#"{"order":[[2,1]]}"#;
    let mut put = raised.clone();
    assert_eq!(order::put(&mut put, Order::read(text, 2).as_ref()), 0);
    assert_eq!(put.len(), 2);
    let mut alike = vec![raised[0].clone(), raised[0].clone()];
    let order = Order::read(text, 2);
    assert_eq!(order::put(&mut alike, order.as_ref()), 0);
    assert_eq!(alike, [raised[0].clone()]);
}
