//! An agent's summary on the overview's page.

use super::overview::{FILES, Fixture, git};
use super::support::*;
use crate::plugin::agent::{Agent, Answer, Request, Said};
use crate::plugin::review::CheckState;

const QUESTION: &str = "send 6 files twice to an agent · a few minutes";

const ANSWER: &str = r#"{"summary":"Flags take a number now, so that a start can count them. A new module starts things.","decisions":[]}
{"what":"Flags take a number now, so that a start can count them."}
{"page":{"title":"Starting up","line":"it turns things on","text":"Starting was two steps.","changes":[{"path":"src/fresh/"}]}}
{"page":{"title":"Command line","line":"flags are numbers","text":"It reads its flags as numbers.","changes":[{"path":"src/flags.rs"},{"path":"src/main.rs"}]}}
{"done":true}"#;

impl Fixture {
    /// The runs asked for, as their id and prompt.
    pub(super) fn asks(&mut self) -> Vec<(u64, String)> {
        let (asks, _) = self.app.take_agent_work();
        (asks.into_iter())
            .map(|(id, request, _)| match request {
                Request::Ask {
                    agent: None,
                    prompt,
                    ..
                } => (id, prompt),
                request => panic!("{request:?}"),
            })
            .collect()
    }

    /// Presses the key on the page and says yes to the question. Returns
    /// the run's id.
    pub(super) fn ask(&mut self) -> u64 {
        self.keys("R");
        let status = self.status();
        assert!(status.contains("enter sends · esc: no"), "{status}");
        assert_eq!(self.asks(), [], "nothing's sent before the answer");
        self.press(Key::Enter);
        let [(id, one), (other, two)] = self.asks().try_into().expect("two reads");
        assert_eq!(other, twin(id));
        assert!(one.starts_with(&two), "the same files, and the pages after");
        id
    }

    /// Ask `id` says `said`. What ends it ends its [`twin`] the same way:
    /// each read of the change says it.
    pub(super) fn said(&mut self, id: u64, said: Said) {
        if matches!(said, Said::Answered(_)) && id >> 32 == 0 {
            self.app.event(Event::Agent {
                id: twin(id),
                said: said.clone(),
            });
        }
        self.app.event(Event::Agent { id, said });
        self.settle();
    }

    pub(super) fn answered(&mut self, id: u64, text: &str) {
        let answer = Answer {
            text: text.to_owned(),
            suggestion: None,
        };
        self.said(id, Said::Answered(Ok(answer)));
    }

    /// The overview of what's uncommitted, summed up.
    fn summed() -> Self {
        let mut f = Self::new();
        f.keys(":");
        let id = f.ask();
        f.said(id, Said::Asking(claude()));
        f.answered(id, ANSWER);
        f
    }

    /// What the page says above the list: the headline, what the change is
    /// and where a run stands.
    fn says(&mut self) -> String {
        let shown = self.screen();
        let rows = shown.lines().skip(1).take(9);
        let rows = rows.map(|row| row.trim_matches(['│', ' ']));
        rows.collect::<Vec<_>>().join("\n")
    }
}

/// The ask of the second read of what ask `id` reads.
pub(super) fn twin(id: u64) -> u64 {
    id + (1 << 32)
}

pub(super) fn claude() -> Agent {
    Agent {
        name: "claude".to_owned(),
        default: true,
        mark: Some("read-only".to_owned()),
        still: None,
        with: None,
    }
}

/// `R` on the page says who reads the change, and `enter` has them read it;
/// how far that is shows until then, and the rest of the page works.
#[test]
fn the_key_has_an_agent_read_the_change() {
    let mut f = Fixture::new();
    f.keys(":R");
    let status = f.status();
    assert!(status.contains(QUESTION), "{status}");
    assert!(f.app.overview_shown());
    f.press(Key::Enter);
    let [(id, _), _] = f.asks().try_into().expect("two reads");
    let says = f.says();
    assert!(says.contains("an agent is reading it ·"), "{says}");
    f.said(id, Said::Asking(claude()));
    f.said(id, Said::Progress("thinking…".to_owned()));
    // It's said once, where the answer comes, a row under the rest.
    let says = f.says();
    let rows: Vec<&str> = says.lines().map(str::trim).collect();
    assert!(rows.contains(&"READING    thinking…"), "{says}");
    let at = rows
        .iter()
        .position(|row| row.contains("claude is reading"));
    let at = at.unwrap_or_else(|| panic!("{says}"));
    let going = "claude is reading it · decisions first, then the parts · 0s";
    assert!(
        rows[at].contains(going) && rows[at - 1].is_empty(),
        "{says}"
    );
    let said = f.screen().matches("claude is reading").count();
    assert_eq!(said, 1, "{}", f.screen());
    let status = f.status();
    assert!(status.contains("x stops it"), "{status}");
    assert!(!status.contains("has it explained"), "{status}");
    f.keys("R");
    let status = f.status();
    assert!(status.contains("still reading: asking claude…"), "{status}");
    f.keys("jj:");
    (f.app.message, f.app.dirty) = (None, true);
    let status = f.status();
    assert!(status.contains("reading: asking claude…"), "{status}");
    f.press(Key::Backspace);
    f.keys("::");
    f.answered(id, ANSWER);
    let shown = f.screen();
    for text in [
        "Flags take a number now, so that a start can count them.",
        "by claude",
        "Nothing left to decide",
        "Starting up",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    assert!(!shown.contains("to have an agent"), "{shown}");
    assert!(f.status().contains("claude read the change"));
    assert_eq!(f.asks(), []);
    // The rest of what it said is in the details, with whose words it is.
    f.press(Key::Tab);
    let shown = f.screen();
    for text in [
        "A new module starts things.",
        "claude, read-only · just now",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
}

/// While an agent reads the change, the row that says so is selected, where
/// the answer comes, with the map beside it, and then the first part is:
/// unless the user went somewhere else since.
#[test]
fn the_selection_waits_where_the_answer_comes() {
    for (before, meanwhile) in [("", ""), ("jj", ""), ("", "jj")] {
        let mut f = Fixture::new();
        f.keys(":");
        f.keys(before);
        let id = f.ask();
        f.said(id, Said::Asking(claude()));
        let shown = f.screen();
        for text in ["▸ IN PARTS  claude is reading it", " MAP "] {
            assert!(shown.contains(text), "{before}: {text}:\n{shown}");
        }
        f.keys(meanwhile);
        f.answered(id, ANSWER);
        let first = f.screen().contains("▸ 1 Starting up");
        assert_eq!(first, meanwhile.is_empty(), "{}", f.screen());
    }
}

/// `enter` does it too on the row that says the key, which is selected as the
/// page opens: that `enter`, held down, isn't the question's answer. Pressed
/// again soon after, it is, once it's known not to be held down.
#[test]
fn enter_has_a_change_read_that_isnt() {
    let mut f = Fixture::new();
    f.keys(":");
    let says = f.says();
    assert!(says.contains("R  has an agent explain it"), "{says}");
    f.press(Key::Enter);
    for _ in 0..3 {
        assert!(f.status().contains(QUESTION), "{}", f.status());
        f.press(Key::Enter);
        assert_eq!(f.asks(), []);
    }
    f.app.enters.age(Duration::from_millis(300));
    f.press(Key::Enter);
    assert_eq!(f.asks(), [], "it may be the first that it repeats");
    let at = f.app.enters.deadline().expect("a wait");
    assert!(f.app.deadline().is_some_and(|first| first <= at));
    f.app.enters.age(Duration::from_millis(200));
    f.app.event(Event::Tick);
    f.settle();
    let [(id, _), _] = f.asks().try_into().expect("two reads");
    f.press(Key::Enter);
    assert!(f.app.confirm.is_none(), "{}", f.status());
    f.answered(id, ANSWER);
    f.press(Key::Enter);
    assert!(f.app.confirm.is_none(), "{}", f.status());
}

/// A press answers a question only when that was on screen: one that opened
/// it, however long after the last `enter`, never does by itself later, nor
/// does one typed before it showed.
#[test]
fn a_press_never_answers_the_question_it_opened() {
    let mut f = Fixture::new();
    f.keys(":");
    // Half a second after an `enter`, so that it may be that one held down.
    f.app.enters.press();
    f.app.enters.age(Duration::from_millis(500));
    press(&mut f.app, Key::Enter);
    f.settle();
    f.app.enters.age(Duration::from_millis(300));
    f.app.event(Event::Tick);
    f.settle();
    assert!(f.status().contains(QUESTION), "{}", f.status());
    assert_eq!(f.asks(), [], "nothing runs");
    f.app.enters.age(Duration::from_secs(2));
    f.press(Key::Enter);
    assert_eq!(f.asks().len(), 2, "answered once it shows");
}

/// What the first read of the change says.
const FIRST_READ: &str = r#"{"summary":"Flags take a number now.","decisions":[
{"stake":"customer data","says":"Starting anew forgets what was there","proof":[{"path":"src/fresh/mod.rs","lines":"3-5"}]},
{"stake":"existing users","says":"A flag above 255 wraps","proof":[{"path":"src/flags.rs","lines":"2"}]}]}"#;

/// What the other says: the first decision in other words, and another.
const OTHER_READ: &str = r#"{"summary":"Flags take a number now.","decisions":[
{"stake":"customer data","says":"Starting anew keeps what was there","proof":[{"path":"src/fresh/mod.rs","lines":"3-5"}]},
{"stake":"API","says":"Every caller has to pass a number now","proof":[{"path":"src/main.rs","lines":"5"}]}]}"#;

/// Each decision says which of the two reads raised it, and where they say
/// the opposite of the same code it's one decision with what each says: on
/// a page with the code beside the list, and one without room for that.
#[test]
fn a_decision_says_which_reads_raised_it() {
    for size in [(120, 40), (80, 24)] {
        let mut f = Fixture::of(&[], size);
        f.keys(":");
        let id = f.ask();
        f.said(id, Said::Asking(claude()));
        let other = Answer {
            text: OTHER_READ.to_owned(),
            suggestion: None,
        };
        let said = Said::Answered(Ok(other));
        f.app.event(Event::Agent { id: twin(id), said });
        f.answered(id, FIRST_READ);
        let [(order, prompt)] = f.asks().try_into().expect("an ask that orders them");
        let words = "  The other read says: Starting anew keeps what was there";
        assert!(prompt.contains(words), "{prompt}");
        f.answered(order, r#"{"order":[[1],[2],[3]],"opposite":[[1]]}"#);
        let shown = |f: &mut Fixture, texts: &[&str]| {
            if size.0 < 100 {
                f.press(Key::Enter);
            }
            let screen = f.screen();
            for text in texts {
                assert!(screen.contains(text), "{size:?} {text}:\n{screen}");
            }
            if size.0 < 100 {
                f.keys("h");
            }
        };
        f.keys("j");
        let disagree = [
            "the two readings disagree",
            "one says: Starting anew forgets what was there",
            "the other: Starting anew keeps what was there",
        ];
        shown(&mut f, &disagree);
        f.keys("j");
        shown(&mut f, &["found in one of two readings"]);
        assert!(f.screen().contains("3 decisions before this can go in"));
    }
}

/// Of uncommitted code in two folders, `core` and `web`, of so many lines
/// each.
pub(super) fn large(lines: [usize; 2]) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("README.md"), "# demo\n").expect("write");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "first"]);
    for (folder, lines) in ["core", "web"].into_iter().zip(lines) {
        std::fs::create_dir(dir.path().join(folder)).expect("mkdir");
        let code = "pub fn f() {}\n".repeat(lines);
        std::fs::write(dir.path().join(folder).join("mod.rs"), code).expect("write");
    }
    Fixture::open(std::rc::Rc::new(dir), &[], (120, 40))
}

/// A change that's more than one run reads lists its pieces, each in the
/// order to read it with its lines and whether it's read. `R` reads the
/// first that isn't, on its own page, and `esc` goes back to the list.
#[test]
fn a_large_change_is_read_in_pieces() {
    let mut f = large([17_000, 16_000]);
    f.keys(":");
    let shown = f.screen();
    for text in [
        "2 PIECES",
        "33,000 lines, too big to review as one · read them from the first on",
        "1  core  ",
        "2  web  ",
        "17,000 lines   not read yet",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    f.keys("R");
    let status = f.status();
    let question = "send piece 1 of 2, 1 file, twice to an agent";
    assert!(status.contains(question), "{status}");
    f.press(Key::Enter);
    let [(id, prompt), _] = f.asks().try_into().expect("two reads");
    assert!(prompt.contains("core/mod.rs") && !prompt.contains("web/mod.rs"));
    f.said(id, Said::Asking(claude()));
    f.answered(id, ANSWER);
    let shown = f.screen();
    for text in ["piece 1 of 2 · core", "Flags take a number now"] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    f.press(Key::Esc);
    let shown = f.screen();
    for text in ["1  core", "YOUR CALL", "16,000 lines   not read yet"] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    // And again it opens, with what it said.
    f.press(Key::Enter);
    assert!(
        f.screen().contains("Flags take a number now"),
        "{}",
        f.screen()
    );
    // There, `R` asks to read it again, and `esc` goes back out.
    f.keys("jR");
    assert!(f.status().contains("enter sends"), "{}", f.status());
    for shown in [true, true, false] {
        f.press(Key::Esc);
        assert_eq!(f.app.overview_shown(), shown);
    }
    assert_eq!(f.asks(), []);
}

/// What's kept of a piece comes for that piece's page alone: not once the
/// list, or another piece, was turned to, each read on a thread of its own.
#[test]
fn what_is_kept_of_a_piece_left_isnt_shown() {
    let mut f = large([17_000, 16_000]);
    f.keys(":");
    let whole = f.app.subject(&f.repo, &[]).expect("a diff");
    f.press(Key::Enter);
    let piece = f.app.subject(&f.repo, &[]).expect("a piece");
    assert!(piece.is_piece() && f.app.grouping.shows(&piece));
    let late = |f: &Fixture| Event::Kept {
        diff: f.app.diffs(),
        kept: Kept::read(&piece, true),
        subject: piece.clone(),
        then: Then::Opened,
    };
    f.press(Key::Esc);
    f.app.event(late(&f));
    assert!(f.app.grouping.shows(&whole));
    f.keys("j");
    f.press(Key::Enter);
    let other = f.app.subject(&f.repo, &[]).expect("a piece");
    f.app.event(late(&f));
    assert!(other != piece && f.app.grouping.shows(&other));
}

/// What was decided of a piece is kept as of that, also when another shows by
/// the time it's its turn.
#[test]
fn what_was_decided_of_a_piece_left_is_kept() {
    let mut f = large([17_000, 16_000]);
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":R");
    f.press(Key::Enter);
    let [(id, _), _] = f.asks().try_into().expect("two reads");
    f.said(id, Said::Asking(claude()));
    let raised = |stake: &str, line: usize| {
        format!(
            r#"{{"stake":"{stake}","says":"Of {stake}.","wrong":"It's gone.","needs":"fix","proof":[{{"path":"core/mod.rs","lines":"{line}"}}]}}"#
        )
    };
    let decisions = [raised("API", 3), raised("cost", 900)].join(",");
    f.answered(
        id,
        &format!(r#"{{"summary":"Adds f.","decisions":[{decisions}]}}"#),
    );
    f.keys("gf");
    f.app.enters.age(Duration::from_secs(2));
    for key in [Key::Enter, Key::Esc, Key::Char('j'), Key::Enter] {
        press(&mut f.app, key);
    }
    f.settle();
    assert_eq!(f.app.piece_shown(), Some((2, 2)), "{}", f.screen());
    assert_eq!(f.threads(), 2, "{}", f.screen());
}

/// Of a diff between two revisions, a new commit leaves what was read of a
/// piece whose files are as they were. Of one whose files changed it says
/// so, and `R` reads that one first.
#[test]
fn a_piece_keeps_its_reading_after_new_commits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("README.md"), "# demo\n").expect("write");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "first"]);
    git(d, &["tag", "base"]);
    for (folder, lines) in [("core", 17_000), ("web", 16_000)] {
        std::fs::create_dir(d.join(folder)).expect("mkdir");
        std::fs::write(
            d.join(folder).join("mod.rs"),
            "pub fn f() {}\n".repeat(lines),
        )
        .expect("write");
    }
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "large"]);
    let dir = std::rc::Rc::new(dir);
    let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["base", "main"], (120, 40));
    f.keys(":");
    for _ in 0..2 {
        f.keys("R");
        f.press(Key::Enter);
        let [(id, _), _] = f.asks().try_into().expect("two reads");
        f.said(id, Said::Asking(claude()));
        f.answered(id, ANSWER);
        f.press(Key::Esc);
    }
    let shown = f.screen();
    for text in [
        "core      17,000 lines   YOUR CALL",
        "web       16,000 lines   YOUR CALL",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }

    let d = dir.path();
    let web = d.join("web/mod.rs");
    let more = format!("{}pub fn g() {{}}\n", "pub fn f() {}\n".repeat(16_000));
    std::fs::write(web, more).expect("write");
    git(d, &["commit", "-q", "-am", "more"]);
    let mut f = Fixture::open(dir, &["base", "main"], (120, 40));
    f.keys(":");
    let shown = f.screen();
    for text in [
        "33,001 lines, too big to review as one · 1 of 2 pieces changed since read",
        "core      17,000 lines   YOUR CALL",
        "web       16,001 lines   changed since read",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    f.keys("R");
    let status = f.status();
    assert!(status.contains("send piece 2 of 2"), "{status}");
}

/// A piece that gains a file keeps its reading: it shows its decisions,
/// with what the user decided of them, and says it changed since it was
/// read, in this viewer and the next.
#[test]
fn a_piece_that_gains_a_file_keeps_its_reading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("README.md"), "# demo\n").expect("write");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "first"]);
    git(d, &["tag", "base"]);
    for (folder, lines) in [("core", 17_000), ("web", 16_000)] {
        std::fs::create_dir(d.join(folder)).expect("mkdir");
        std::fs::write(
            d.join(folder).join("mod.rs"),
            "pub fn f() {}\n".repeat(lines),
        )
        .expect("write");
    }
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "large"]);
    let dir = std::rc::Rc::new(dir);
    let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["base", "main"], (120, 40));
    f.keys(":R");
    f.press(Key::Enter);
    let [(id, _), _] = f.asks().try_into().expect("two reads");
    f.said(id, Said::Asking(claude()));
    let answer = r#"{"summary":"Adds functions.","decisions":[{"stake":"API","says":"It breaks.","proof":[{"path":"core/mod.rs","lines":"1"}]}]}
{"page":{"title":"The functions","line":"L.","text":"T.","changes":[{"path":"core/mod.rs"}]}}"#;
    f.answered(id, answer);
    assert!(f.screen().contains("IN 1 PART"), "{}", f.screen());
    f.keys("ja");
    assert!(f.screen().contains("API  ✓ It breaks."), "{}", f.screen());

    let d = dir.path();
    std::fs::write(d.join("core/extra.rs"), "pub fn g() {}\n").expect("write");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "more"]);
    for _ in 0..2 {
        let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["base", "main"], (120, 40));
        f.keys(":");
        let shown = f.screen();
        assert!(
            shown.contains("core      17,001 lines   changed since read"),
            "{shown}"
        );
        f.press(Key::Enter);
        let shown = f.screen();
        for text in [
            "piece 1 of 2 · core",
            "Adds functions.",
            "API  ✓ It breaks.",
            "1 The functions",
        ] {
            assert!(shown.contains(text), "{text}:\n{shown}");
        }
        f.press(Key::Esc);
        f.keys("R");
        let status = f.status();
        assert!(status.contains("send piece 1 of 2, 2 files"), "{status}");
    }
}

/// The list's headline sums its pieces up: what's worst of them, else that
/// some aren't read, else that every piece is ready or is the user's call.
#[test]
fn the_pieces_headline_sums_them_up() {
    use crate::plugin::agent::Heard;
    let answer = |file: &str, decides: bool| {
        let decision = format!(
            r#"{{"stake":"API","says":"It breaks.","proof":[{{"path":"{file}","lines":"1"}}]}}"#
        );
        let decisions = if decides { decision } else { String::new() };
        format!(r#"{{"summary":"Adds functions.","decisions":[{decisions}]}}"#)
    };
    for (passed, decides, word, says) in [
        (true, false, " READY ", "all 2 pieces are ready"),
        (
            false,
            false,
            " YOUR CALL ",
            "all 2 pieces are read, and some are your call",
        ),
        (
            true,
            true,
            " HOLD ",
            "2 decisions before this can go in, in 2 pieces",
        ),
    ] {
        let mut f = large([17_000, 16_000]);
        if passed {
            f.review_with_checks();
            f.ci(CheckState::Passed);
        }
        f.keys(":");
        assert!(f.screen().contains(" 2 PIECES "), "{}", f.screen());
        for file in ["core/mod.rs", "web/mod.rs"] {
            f.keys("R");
            f.press(Key::Enter);
            let [(id, _), _] = f.asks().try_into().expect("two reads");
            for id in [id, twin(id)] {
                let heard = Heard::Read(Some(vec![file.to_owned()]));
                f.app.event(Event::AgentHeard { id, heard });
            }
            f.answered(id, &answer(file, decides));
            f.press(Key::Esc);
        }
        let shown = f.screen();
        assert!(
            shown.contains(word) && shown.contains(says) && !shown.contains("2 PIECES"),
            "{word}:\n{shown}"
        );
    }
}

/// A run that would let go of what's kept of older changes, as no more than
/// twenty are, says so, and what those cost.
#[test]
fn the_question_says_what_a_run_would_drop() {
    let mut f = large([17_000, 16_000]);
    let kept: Vec<String> = (0..20)
        .map(|i| {
            format!(
                r#"{{"key":"range {i}","took":{{"ms":1000,"agents":2,"cost":700000,"whole_cost":true}}}}"#
            )
        })
        .collect();
    let file = format!(
        "{{\"version\":{},\"results\":[{}]}}\n",
        crate::listed::VERSION,
        kept.join(",")
    );
    std::fs::create_dir_all(f.dir.path().join(".git/dffy")).expect("mkdir");
    std::fs::write(f.dir.path().join(".git/dffy/summaries.json"), file).expect("write");
    f.keys(":R");
    let status = f.status();
    let drops = "drops kept results of 1 older change";
    assert!(status.contains(drops) && !status.contains('$'), "{status}");
}

/// What one run reads has no pieces: the page is as it always was.
#[test]
fn a_change_one_run_reads_has_no_pieces() {
    let mut f = large([16_000, 14_000]);
    f.keys(":");
    let shown = f.screen();
    assert!(
        !shown.contains("PIECES") && shown.contains("NOT READ YET"),
        "{shown}"
    );
}

/// Of a large change whose `web` part runs a program: its pieces, `core`
/// first, then `web`.
fn large_with_a_power() -> Fixture {
    let f = large([17_000, 16_000]);
    let web = f.dir.path().join("web/mod.rs");
    let runs = "use std::process::Command;\n\npub fn run() {\n    Command::new(\"git\").arg(\"status\");\n}\n";
    let code = format!("{runs}{}", "pub fn f() {}\n".repeat(16_000));
    std::fs::write(web, code).expect("write");
    Fixture::open(f.dir, &[], (140, 40))
}

/// A piece's page says what dffy is sure of in the piece's files alone:
/// their size and their facts. The review's CI is the whole change's, and
/// says so.
#[test]
fn a_pieces_page_is_of_its_own_files() {
    let mut f = large_with_a_power();
    f.review_with_checks();
    f.ci(CheckState::Passed);
    f.keys(":");
    f.press(Key::Enter);
    let shown = f.screen();
    for text in [
        "piece 1 of 2 · core",
        "+17,000 in 1 file",
        "of the whole change",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    for text in ["runs git", "2 files"] {
        assert!(!shown.contains(text), "{text}:\n{shown}");
    }
    f.press(Key::Esc);
    f.keys("j");
    f.press(Key::Enter);
    let shown = f.screen();
    for text in ["piece 2 of 2 · web", "+16,005 in 1 file", "runs git"] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
}

/// The list of pieces says what's strongest of each before it's read, and
/// how long a read of it would take where earlier runs here say. What a run
/// costs is in the details, of runs on an API key alone.
#[test]
fn the_pieces_list_says_what_each_has_and_would_take() {
    let f = large_with_a_power();
    let shown = |f: &mut Fixture| {
        f.keys(":");
        f.screen()
    };
    let mut f = Fixture::open(f.dir, &[], (140, 40));
    let screen = shown(&mut f);
    assert!(screen.contains("1 new power"), "{screen}");
    assert!(!screen.contains("about "), "{screen}");
    // An earlier run: a minute and $2.00 for 10,000 lines, by 4 readers.
    let file = |api_key: &str| {
        let kept = format!(
            r#"{{"key":"range 0","took":{{"ms":60000,"agents":9,"cost":2000000,"whole_cost":true{api_key},"lines":10000,"readers":4}}}}"#
        );
        format!(
            "{{\"version\":{},\"results\":[{kept}]}}\n",
            crate::listed::VERSION
        )
    };
    let summaries = f.dir.path().join(".git/dffy/summaries.json");
    std::fs::create_dir_all(f.dir.path().join(".git/dffy")).expect("mkdir");
    for api_key in [false, true] {
        let keyed = if api_key { r#","api_key":true"# } else { "" };
        std::fs::write(&summaries, file(keyed)).expect("write");
        let mut f = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (140, 40));
        let screen = shown(&mut f);
        // 17,000 lines read by one reader, at 24ms a line.
        assert!(screen.contains("a read: about 7m "), "{screen}");
        assert!(!screen.contains('$'), "{screen}");
        f.press(Key::Tab);
        let screen = f.screen();
        // A minute a reader for 2,500 lines.
        assert!(
            screen.contains("a read takes about 24s per 1,000 lines"),
            "{screen}"
        );
        assert!(screen.contains("(1 run here)"), "{screen}");
        // $0.20 for each 1,000 lines.
        let cost = screen.contains("$0.20") && screen.contains("API prices");
        assert_eq!((cost, screen.contains('$')), (api_key, api_key), "{screen}");
    }
}

/// Pressed before the lines are counted, the key waits until it can say how
/// much is sent.
#[test]
fn the_key_waits_for_the_count() {
    let mut f = Fixture::new();
    key(&mut f.app, ':');
    key(&mut f.app, 'R');
    let status = f.status();
    assert!(
        status.contains("still counting the changes to read · any other key drops it"),
        "{status}"
    );
    f.settle();
    let status = f.status();
    assert!(status.contains(QUESTION), "{status}");
}

/// Anything but `enter` to the question sends nothing.
#[test]
fn another_key_sends_nothing() {
    for key in [Key::Esc, Key::Char('j'), Key::Char('R')] {
        let mut f = Fixture::new();
        f.keys(":R");
        f.press(key);
        let status = f.status();
        assert!(status.contains("nothing sent"), "{status}");
        f.press(Key::Down);
        assert!(!f.app.grouping.busy() && f.app.overview_shown());
        assert_eq!(f.asks(), []);
    }
}

/// The question is asked again when what it said isn't so once it's answered,
/// and an `enter` that comes before it's on screen isn't its answer.
#[test]
fn a_question_out_of_date_is_asked_again() {
    let mut f = Fixture::new();
    f.keys(":R");
    f.edit("README.md", FILES[0].1);
    f.press(Key::Enter);
    assert!(!f.app.grouping.busy());
    let status = f.status();
    assert!(status.contains("send 5 files"), "{status}");
    assert_eq!(f.asks(), []);

    let mut f = Fixture::new();
    f.keys(":");
    key(&mut f.app, 'R');
    press(&mut f.app, Key::Enter);
    f.settle();
    assert!(!f.app.grouping.busy());
    f.press(Key::Esc);
    // Another key before it comes drops it.
    key(&mut f.app, 'R');
    let kept = f.work();
    key(&mut f.app, 'j');
    for event in kept {
        f.app.event(event);
    }
    let status = f.status();
    assert!(
        status.contains("not asked: other input came before the question"),
        "{status}"
    );
    assert!(f.app.confirm.is_none());
}

/// While the list is on its way the key waits for it, saying so, as the one
/// shown may be another diff's. Any other key drops that, and one that can't
/// be had is said.
#[test]
fn the_key_waits_for_the_list() {
    let mut f = Fixture::new();
    f.keys(":");
    f.app.enumerating = true;
    f.keys("R");
    let status = f.status();
    let waits = "still listing the changes to read · any other key drops it";
    assert!(status.contains(waits), "{status}");
    f.app.event(Event::EnumerationDone(None));
    f.settle();
    assert!(f.status().contains(QUESTION), "{}", f.status());
    f.press(Key::Esc);

    f.app.enumerating = true;
    f.keys("Rj");
    assert!(!f.status().contains(waits), "{}", f.status());
    f.app.event(Event::EnumerationDone(None));
    f.settle();
    assert!(f.app.confirm.is_none());
    let failed = Event::EnumerationDone(Some("no such revision".to_owned()));
    f.app.event(failed);
    f.keys("R");
    assert!(f.status().contains("couldn't be listed"), "{}", f.status());
    assert!(f.app.confirm.is_none());
}

/// A run's answer is kept off the thread that draws, which shows it once it
/// is; until then the run goes on, and nothing stops it.
#[test]
fn an_answer_is_taken_on_another_thread() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(id, Said::Asking(claude()));
    let file = f.dir.path().join(".git/dffy/walkthrough.json");
    for id in [twin(id), id] {
        let said = Said::Answered(Ok(Answer {
            text: ANSWER.to_owned(),
            suggestion: None,
        }));
        f.app.event(Event::Agent { id, said });
    }
    assert!(!file.exists());
    assert!(f.app.grouping.busy());
    key(&mut f.app, 'x');
    let status = f.status();
    assert!(status.contains("keeping claude's answer…"), "{status}");
    f.settle();
    assert!(file.exists());
    assert!(f.screen().contains("IN 2 PARTS"), "{}", f.screen());
}

/// A suggestion isn't applied for someone else while an agent reads the
/// change, as it isn't while one answers, and the terminal hears of the work.
#[test]
fn an_agent_reading_is_one_running() {
    use crate::control::viewer::{Command, Inbound, Reply};
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(id, Said::Asking(claude()));
    let work = f.app.review_status().and_then(|status| status.message);
    assert_eq!(work.as_deref(), Some("Asking claude"));
    let (reply, answer) = Reply::channel();
    let apply = Command::ApplySuggestion { id: "x".to_owned() };
    f.app.event(Event::Control(Inbound::Command(apply, reply)));
    let refused = answer.recv().expect("an answer");
    assert!(refused.contains("an agent ask is running"), "{refused}");
}

/// The command panel's row does what the key does, and says so.
#[test]
fn the_command_panel_has_the_change_read_on_the_page() {
    let mut f = Fixture::new();
    f.keys(": /read the");
    assert!(
        f.screen().contains("Read the change with AI"),
        "{}",
        f.screen()
    );
    // Out of the filter, then on the row.
    f.press(Key::Enter);
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains(QUESTION), "{status}");
}

/// `esc` on the page goes back while its run goes on; `x` there stops it
/// and stays, what it still says ignored.
#[test]
fn x_on_the_page_stops_the_run_and_esc_goes_back() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(id, Said::Asking(claude()));
    let status = f.status();
    assert!(status.contains("· x stops it · esc back"), "{status}");
    f.press(Key::Esc);
    assert!(!f.app.overview_shown() && f.app.grouping.busy());
    f.keys(":");
    f.keys("x");
    assert!(f.status().contains("stopped asking claude"));
    assert_eq!(f.app.take_agent_work(), (vec![], vec![id, twin(id)]));
    assert!(f.app.overview_shown());
    f.answered(id, ANSWER);
    assert!(f.says().contains("NOT READ YET"), "{}", f.says());
    f.press(Key::Esc);
    assert!(!f.app.overview_shown());
}

/// Off the page, `esc` backs out in the left panel and the diff as it
/// does with no run, and the run goes on; `ctrl+x` stops it there.
#[test]
fn off_the_page_esc_leaves_the_run_and_ctrl_x_stops_it() {
    for pane in [Pane::Tree, Pane::Diff] {
        let mut f = Fixture::new();
        f.keys(":");
        let id = f.ask();
        f.said(id, Said::Asking(claude()));
        f.press(Key::Esc);
        if f.app.pane != pane {
            f.press(Key::Tab);
        }
        assert_eq!(f.app.pane, pane);
        (f.app.message, f.app.dirty) = (None, true);
        let status = f.status();
        assert!(status.contains("ctrl+x stops it"), "{status}");
        f.press(Key::Esc);
        assert!(f.app.grouping.busy(), "{pane:?}");
        assert_eq!(f.app.pane, Pane::Diff, "out of the tree, as with no run");
        ctrl(&mut f.app, 'x');
        f.settle();
        assert!(f.status().contains("stopped asking claude"), "{pane:?}");
        assert_eq!(f.app.take_agent_work(), (vec![], vec![id, twin(id)]));
    }
}

/// A run goes on with the page closed, and the status bar has where it is.
#[test]
fn a_run_goes_on_past_the_page() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(id, Said::Asking(claude()));
    f.keys("q");
    let status = f.status();
    assert!(
        status.contains("reading: asking claude… · ctrl+x stops it"),
        "{status}"
    );
    f.answered(id, ANSWER);
    let status = f.status();
    assert!(
        status.contains("claude read the change · : shows it"),
        "{status}"
    );
    f.keys(":");
    assert!(f.says().contains("Flags take a number"));
}

/// A run that fails says why, in the status bar until it's seen and on the
/// page, which keeps the summary there was.
#[test]
fn a_failed_run_says_why() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(
        id,
        Said::Answered(Err("claude failed: overloaded".to_owned())),
    );
    (f.app.message, f.app.dirty) = (None, true);
    assert!(f.status().contains("claude failed: overloaded"));
    f.keys("j");
    assert!(!f.status().contains("overloaded"));
    for says in ["claude failed: overloaded", "R  has an agent explain it"] {
        assert!(f.says().contains(says), "{}", f.says());
    }

    let mut f = Fixture::summed();
    let id = f.ask();
    f.answered(id, "I'd rather not.");
    let says = f.says();
    assert!(
        says.contains("answer isn't what it was asked for"),
        "{says}"
    );
    assert!(says.contains("Flags take a number"), "{says}");
}

/// A summary comes back as the page opens, in the next viewer too, its
/// parts named, and asks nothing.
#[test]
fn a_kept_summary_comes_back() {
    let f = Fixture::summed();
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    let shown = f.screen();
    assert!(f.says().contains("Flags take a number"), "{shown}");
    assert!(shown.contains("Starting up"), "{shown}");
    // The README, of which nothing is read for its uses, is as it was.
    assert!(!shown.contains("changed since"), "{shown}");
    f.keys("q:");
    assert!(f.says().contains("Flags take a number"));
    assert_eq!(f.asks(), []);
    assert!(!f.app.grouping.busy());
}

/// One that another viewer had written meanwhile shows in place of the
/// question.
#[test]
fn a_summary_another_viewer_asked_for_shows_unasked() {
    let mut other = Fixture::new();
    let mut f = Fixture::open(std::rc::Rc::clone(&other.dir), &[], (120, 40));
    f.keys(":");
    other.keys(":");
    let id = other.ask();
    other.answered(id, ANSWER);
    f.keys("R");
    assert!(f.app.confirm.is_none(), "{}", f.status());
    assert!(f.says().contains("Flags take a number"));
    f.ask();
}

/// The page says how many files changed since the summary was written, the
/// ones that aren't code too, until they're as they were.
#[test]
fn a_summary_says_what_changed_since() {
    let mut f = Fixture::summed();
    assert!(!f.says().contains("changed"), "{}", f.says());
    f.edit("README.md", "# demo\n\nLess.\n");
    assert!(f.says().contains("1 file changed since"), "{}", f.says());
    f.edit("src/main.rs", "mod flags;\n");
    assert!(f.says().contains("2 files changed since"), "{}", f.says());
    for at in [0, 4] {
        f.edit(FILES[at].0, FILES[at].2);
    }
    assert!(!f.says().contains("changed"), "{}", f.says());
}

/// With a summary shown the key asks again, the same way, and the new one
/// takes its place.
#[test]
fn the_key_asks_again() {
    let mut f = Fixture::summed();
    let id = f.ask();
    assert!(f.says().contains("an agent is reading it"), "{}", f.says());
    assert!(f.screen().contains("Flags take a number"), "until then");
    let page =
        r#"{"page":{"title":"All of it","line":"L.","text":"T.","changes":[{"path":"src/"}]}}"#;
    f.answered(
        id,
        &format!("{{\"summary\":\"Another.\",\"decisions\":[]}}\n{page}"),
    );
    assert!(f.says().contains("Another."), "{}", f.says());
    assert!(!f.screen().contains("Starting up"), "its pages go too");
}

/// A summary comes in place of a commit's own words.
#[test]
fn a_summary_is_in_place_of_a_commits_message() {
    let mut f = Fixture::of(&["HEAD~6..HEAD"], (120, 50));
    f.keys(":");
    assert!(f.says().contains("as its 6 commits say"), "{}", f.says());
    let id = f.ask();
    f.answered(id, ANSWER);
    let shown = f.screen();
    assert!(shown.contains("Flags take a number"), "{shown}");
    assert!(!shown.contains("6 commits"), "{shown}");
}

/// The words may hold anything: they're drawn as text.
#[test]
fn a_summarys_words_are_drawn_as_text() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.answered(id, r#"{"summary":"\u001b[31mred"}"#);
    assert!(f.says().contains("^[[31mred"), "{}", f.says());
    assert!(!f.app.screen.text().contains('\u{1b}'));
}

/// Nothing but the key, or `enter` on the headline, and `enter` to the
/// question starts a run: not the page opening, a refresh, a move through
/// its entries, or what it opens.
#[test]
fn only_the_key_starts_a_summary() {
    let mut f = Fixture::new();
    f.keys(":jjkGgj");
    f.press(Key::Enter);
    f.press(Key::Backspace);
    f.press(Key::Right);
    f.edit("src/main.rs", "fn main() { 2; }\n");
    f.edit("README.md", FILES[0].1);
    let update = f.set_rescanned();
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.keys(":::");
    f.press(Key::Esc);
    f.keys(":?");
    f.press(Key::Esc);
    f.keys("q");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":jq:j");
    f.press(Key::Enter);
    assert_eq!(f.asks(), []);
    assert!(!f.app.grouping.busy() && f.app.confirm.is_none());
}

/// Without the agent plugin the key says what's missing, and starts
/// nothing.
#[test]
fn without_the_agent_plugin_the_key_says_so() {
    let mut f = Fixture::new();
    f.app.find_agent = || false;
    f.keys(":R");
    let status = f.status();
    assert!(status.contains("dffy-agent isn't installed"), "{status}");
    assert!(!f.app.grouping.busy());
    assert_eq!(f.asks(), []);
}

/// What's kept that can't be read is said, and nothing is asked: what came
/// of it couldn't be kept.
#[test]
fn a_summary_that_cant_be_read_is_said() {
    let f = Fixture::summed();
    let file = f.dir.path().join(".git/dffy/summaries.json");
    std::fs::write(&file, "{\"version\":9}").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    let said = "summaries.json can't be read (version 9";
    assert!(f.status().contains(said), "{}", f.status());
    f.app.message = None;
    f.keys("R");
    assert!(f.status().contains(said), "{}", f.status());
    assert!(f.app.confirm.is_none());
    assert_eq!(f.asks(), []);
}

/// Without the overview, nothing is said of what's kept for it that can't be
/// read.
#[test]
fn the_outline_alone_says_nothing_of_a_summary() {
    let f = Fixture::summed();
    let file = f.dir.path().join(".git/dffy/summaries.json");
    std::fs::write(&file, "{\"version\":9}").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.app.show_outline();
    f.settle();
    assert!(!f.status().contains("summaries.json"), "{}", f.status());
}
