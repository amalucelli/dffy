//! Having the change checked from the overview.

use dffy_core::git::WhichCheckpoint;

use super::super::summary::{claude, large};
use super::*;
use crate::plugin::agent::{Heard, Used};
use crate::review::groups::findings::checks::{Checked, Ran};
use crate::tui::app::Handed;

const WRAPS: &str = r#"{"path":"src/flags.rs","start":2,"check":"wrong","says":"A flag above 255 wraps.","because":"It turns on another one.","known":"ran"}"#;
const FLAGS: &str =
    r#"{"title":"Flags","line":"L.","text":"T.","changes":[{"path":"src/flags.rs"}]}"#;

impl Fixture {
    /// The page, with a walkthrough of one part, `src/flags.rs`.
    fn to_check() -> Self {
        Self::explained(&format!(r#"{{"what":"W.","pages":[{FLAGS}]}}"#), &[])
    }

    fn explained(given: &str, review_with: &[&str]) -> Self {
        let f = Self::commented();
        keep(&f.repo, &[], given);
        let mut f = Self::open(f.dir, &[], (120, 50));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.app.agent_found = true;
        let own = review_with.iter().map(ToString::to_string);
        f.app.checks = super::super::super::checks::Checks::new(own.collect());
        f.keys(":");
        f
    }

    /// The one ask there is, with its prompt.
    fn one_ask(&mut self) -> (u64, String) {
        let [ask] = self.asks().try_into().expect("one ask");
        ask
    }
}

/// `C` lists what to check, and only `enter` there sends anything: to one
/// agent, to report and change nothing. Meanwhile the page says how far that
/// is, then what came of it, and the problems it found.
#[test]
fn the_change_is_checked_for_everything() {
    let mut f = Fixture::to_check();
    f.keys("g");
    f.has(" C  has an agent check it for problems");
    f.keys("C");
    f.has("check the change for");
    f.has("everything  wrong, unsafe, slow, untested, simpler");
    f.has("enter  checks 6 files for everything: an agent reads it, changes nothing");
    assert_eq!(f.asks(), [], "nothing's sent before enter");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    for says in ["- `unsafe`:", "Change nothing", "fn alpha(x: u8) {}"] {
        assert!(prompt.contains(says), "{says}: {prompt}");
    }
    f.said(id, AgentSaid::Asking(claude()));
    f.said(id, AgentSaid::Progress("thinking…".to_owned()));
    f.has("claude is checking it for everything");
    f.has("x  stops it");
    f.keys("C");
    let status = f.status();
    assert!(status.contains("claude is checking it"), "{status}");
    f.app.event(Event::AgentHeard {
        id,
        heard: Heard::Used(Used {
            tokens: Some(1200),
            ..Used::default()
        }),
    });
    f.answered(id, &format!("I read it.\n\n{WRAPS}\n"));
    f.has("1 problem before this can go in");
    f.has("by claude, just now");
    f.has("checked for everything · 1 open · by");
    f.lacks("has claude check it");
    // Nothing changed since, and the list opens on the last one.
    f.keys("C");
    f.has("last time 0s");
    f.press(Key::Esc);
    f.edit("src/main.rs", "mod flags;\n\nfn main() { 1; }\n");
    f.has("1 file changed since");
    f.keys("C");
    f.has("enter  checks 1 changed file for everything: ");
    f.press(Key::Enter);
    let (_, prompt) = f.one_ask();
    assert!(prompt.contains("fn main() { 1; }") && !prompt.contains("fn alpha"));
}

impl Fixture {
    /// The page of a change that two agents read, `core` and `web`, a check
    /// of it for everything asked of both: their ids.
    fn two_readers() -> (Self, [u64; 2]) {
        let mut f = large([2_400, 2_400]);
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.app.agent_found = true;
        f.keys(":C");
        f.press(Key::Enter);
        let [(one, core), (two, web)] = f.asks().try_into().expect("two readers");
        assert!(core.contains("=== core/mod.rs") && web.contains("=== web/mod.rs"));
        (f, [one, two])
    }

    /// Ask `id` alone says `said`.
    fn ends(&mut self, id: u64, said: AgentSaid) {
        self.app.event(Event::Agent { id, said });
        self.settle();
    }
}

fn answer(text: &str) -> AgentSaid {
    AgentSaid::Answered(Ok(Answer {
        text: text.to_owned(),
        suggestion: None,
    }))
}

/// What a reader that failed, or that gave no list, was to read counts as not
/// checked: the status bar and the page say so, and the same check again is of
/// that. What it alone could know of what was asked for isn't said either.
#[test]
fn what_a_reader_failed_to_read_isnt_checked() {
    let found = r#"{"path":"core/mod.rs","start":1,"check":"slow","says":"S.","because":"B.","known":"ran"}
{"asked":"Say so","state":"missing"}"#;
    for failed in [
        AgentSaid::Answered(Err("it broke".to_owned())),
        answer("I read it, and it's fine."),
    ] {
        let (mut f, [one, two]) = Fixture::two_readers();
        f.ends(one, answer(found));
        f.ends(two, failed);
        f.app.resize(200, 50);
        let status = f.status();
        assert!(
            status.contains("1 problem · 1 file not checked: 1 of 2 readers didn't finish"),
            "{status}"
        );
        f.has("checked for everything · 1 open");
        f.has("1 file not checked");
        f.lacks("changed since");
        f.lacks("not found");
        let kept = f.app.checked().expect("kept");
        let last = kept.last().expect("made");
        assert!(last.files.contains_key("core/mod.rs") && !last.files.contains_key("web/mod.rs"));
        assert!(
            last.dropped
                .iter()
                .any(|of| of.contains("1 file not checked"))
        );
        f.keys("C");
        f.press(Key::Enter);
        let (_, prompt) = f.one_ask();
        assert!(prompt.contains("=== web/mod.rs") && !prompt.contains("=== core/mod.rs"));
    }
}

/// One that was stopped at its turns read who knows what of its files: what it
/// found is there, and they aren't checked.
#[test]
fn what_a_reader_had_no_turns_for_isnt_checked() {
    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    let heard = Heard::OutOfTurns;
    f.app.event(Event::AgentHeard { id, heard });
    f.answered(id, WRAPS);
    f.has("1 problem before this can go in");
    f.has("files not checked");
}

/// Files that no agent is given, by what they are, aren't kept as checked: the
/// page says how many, and they aren't left to check either.
#[test]
fn what_no_agent_is_given_isnt_checked() {
    let mut f = Fixture::to_check();
    f.edit("Cargo.lock", "version = 4\n");
    f.edit(".npmrc", "registry=https://example.com/\n");
    f.keys("gC");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    assert!(!prompt.contains("registry="), "{prompt}");
    f.app.resize(200, 50);
    f.answered(id, r#"{"findings":[]}"#);
    let status = f.status();
    let left_out = "1 doc, 1 lock file, 1 credential file left out";
    assert!(status.contains(left_out), "{status}");
    f.has("checked for unsafe, not for the rest · nothing open");
    f.has(left_out);
    f.lacks("not checked");
    f.lacks("changed since");
    let last = f.app.checked().and_then(|kept| kept.last()).expect("made");
    assert!(last.files.contains_key("src/flags.rs"));
    assert!(!last.files.contains_key("Cargo.lock") && !last.files.contains_key(".npmrc"));
}

/// A check of a part after one of everything leaves that as it was: what
/// changed since it is still said, and is what checking again reads.
#[test]
fn a_part_checked_leaves_what_changed_since() {
    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    f.answered(id, r#"{"findings":[]}"#);
    f.edit("src/main.rs", "mod flags;\n\nfn main() { 1; }\n");
    f.keys("gjCpjj");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    f.answered(id, r#"{"findings":[]}"#);
    f.has("checked for everything · nothing open");
    f.has("1 file changed since");
    f.keys("gC");
    f.press(Key::Up);
    f.press(Key::Up);
    f.has("enter  checks 1 changed file for everything: ");
}

/// Checked again after an edit, what was still to do of what was asked for
/// goes along, to a reader here and to a session, whose command names the
/// files it's of: it adds to the check before.
#[test]
fn a_check_again_is_told_what_was_left() {
    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    let here = r#","path":"src/flags.rs","start":2}"#;
    f.answered(
        id,
        &format!(
            r#"{{"asked":"Flags are numbers","state":"done"{here}
{{"asked":"Start with them","state":"missing"}}"#
        ),
    );
    f.edit("src/main.rs", "mod flags;\n\nfn main() { 1; }\n");
    f.keys("gCs");
    let handoff = f.app.take_handoff().expect("handed over");
    let Handed::Check(words) = &handoff.what else {
        panic!("{handoff:?}");
    };
    assert!(
        words.contains(r#"in its words: "Start with them". "#),
        "{words}"
    );
    assert!(words.contains(" --checked everything --change "), "{words}");
    assert!(
        words.ends_with("--as <your name> -- src/main.rs"),
        "{words}"
    );
    f.keys("x");
    f.keys("C");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    let left = "found still to do of it:\n  - Start with them\n";
    assert!(prompt.contains(left), "{prompt}");
    let done = r#"{"asked":"Start with them","state":"done","path":"src/main.rs","start":3}
{"asked":"Flags are numbers","state":"missing"}"#;
    f.answered(id, done);
    assert_eq!(f.listed(), ["Done ✓ done", "Done ✓ done"]);
    f.lacks("changed since");
}

/// `enter` says what it checks and how much of it, whatever is selected, and
/// on a narrow screen the time goes before that does.
#[test]
fn the_list_says_what_enter_checks() {
    let mut f = Fixture::to_check();
    f.keys("gjC");
    f.has(
        "enter  checks 6 files for everything: an agent reads it, changes nothing · a few minutes",
    );
    f.keys("jjjj");
    f.has("enter  checks 6 files for untested: ");
    f.keys("p");
    f.has("enter  checks 1 file of \"Flags\" for untested: ");
    f.keys("pjj");
    f.has("enter  checks 6 files for what you type: ");
    f.keys("is every flag a u8?");
    f.has("enter  checks 6 files for is every flag a u8?: ");
    f.app.resize(78, 22);
    f.has("enter  checks 6 files for is every flag a u8?: ");
    f.keys(&" And".repeat(30));
    f.has("enter  checks 6 files for is every flag a u8? And And ");
    f.press(Key::Esc);
    f.keys("C");
    f.has("enter  checks 6 files for everything: an agent only reads it");
    f.lacks("a few minutes");
}

/// A problem outside the change is left out of what an answer found, and said
/// to be, and the rest of it is there.
#[test]
fn a_problem_elsewhere_costs_no_other() {
    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    f.app.resize(200, 50);
    let elsewhere = WRAPS.replace("src/flags.rs", "src/nowhere.rs");
    f.answered(id, &format!("{elsewhere}\n{WRAPS}"));
    let status = f.status();
    assert!(
        status.contains("1 problem · not used: 1 problem with no line of the change to show"),
        "{status}"
    );
    assert_eq!(f.listed(), ["Wrong"]);
}

/// Stopped, or left, the agents are stopped and nothing is kept; once the
/// answer is being kept, stopping says so and that goes on.
#[test]
fn a_check_is_stopped() {
    let (mut f, ids) = Fixture::two_readers();
    f.ends(ids[0], answer(r#"{"findings":[]}"#));
    f.keys("x");
    let status = f.status();
    assert!(status.contains("stopped the check"), "{status}");
    assert_eq!(f.app.take_agent_work(), (vec![], vec![ids[1]]));
    f.ends(ids[1], answer(r#"{"findings":[]}"#));
    f.lacks("checked for");
    f.has(" C  has an agent check it for problems");

    let (mut f, ids) = Fixture::two_readers();
    f.keys("q");
    assert!(!f.app.overview_shown());
    assert_eq!(press(&mut f.app, Key::Char('q')), None, "asks first");
    let status = f.status();
    assert!(
        status.contains("again quits and loses the rest"),
        "{status}"
    );
    f.app.leave_run();
    f.ends(ids[0], answer(r#"{"findings":[]}"#));
    f.ends(ids[1], answer(r#"{"findings":[]}"#));
    let subject = f.app.subject(&f.repo, &[]).expect("there");
    assert_eq!(subject.kept_checked().expect("reads").last(), None);

    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    f.app.event(Event::Agent {
        id,
        said: answer(WRAPS),
    });
    press(&mut f.app, Key::Char('x'));
    let status = f.status();
    assert!(status.contains("keeping what it found"), "{status}");
    f.settle();
    f.has("1 problem before this can go in");
}

/// With no agent, or one that fails, the page says why, the check is over and
/// the key is there to try again.
#[test]
fn a_check_that_fails_says_why() {
    for (said, why) in [
        (AgentSaid::NotInstalled, "(see docs/plugins.md)"),
        (AgentSaid::Answered(Err("it broke".to_owned())), "it broke"),
    ] {
        let mut f = Fixture::to_check();
        f.keys("gC");
        f.press(Key::Enter);
        let (id, _) = f.one_ask();
        f.ends(id, said);
        assert!(f.status().contains(why), "{}", f.status());
        f.lacks("is checking it");
        f.lacks("checked for");
        f.has(" C  has an agent check it for problems");
    }
}

/// With a part selected it checks that part alone, for the one thing picked,
/// and says so.
#[test]
fn a_part_is_checked_for_one_thing() {
    let mut f = Fixture::to_check();
    f.keys("gjC");
    f.has("check the change for");
    f.has("p  only \"Flags\"");
    f.keys("p");
    f.has("check only \"Flags\" for");
    f.keys("jj");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    assert!(prompt.contains("- `unsafe`:") && !prompt.contains("- `slow`:"));
    assert!(prompt.contains("fn alpha(x: u8)") && !prompt.contains("fresh::start()"));
    f.has("an agent is checking it for unsafe in");
    f.has("\"Flags\" · 0s");
    f.answered(id, r#"{"findings":[]}"#);
    f.has("checked for unsafe in \"Flags\", not for the");
    f.has("rest · nothing open · by the agent");
}

/// A change read in pieces is checked a piece at a time, on its page, and a
/// piece isn't held to all that was asked for.
#[test]
fn a_piece_is_checked_alone() {
    let mut f = large([17_000, 16_000]);
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.app.agent_found = true;
    f.keys(":C");
    f.has("that's on a piece's page");
    f.press(Key::Enter);
    f.keys("Cs");
    let handoff = f.app.take_handoff().expect("handed over");
    let Handed::Check(words) = &handoff.what else {
        panic!("{handoff:?}");
    };
    assert!(
        words.contains(" Review only the files after -- "),
        "{words}"
    );
    assert!(words.ends_with(" -- core/mod.rs"), "{words}");
    f.keys("x");
    f.keys("C");
    f.press(Key::Enter);
    let asks = f.asks();
    assert!(!asks.is_empty(), "{}", f.screen());
    for (_, prompt) in &asks {
        assert!(prompt.contains("core/mod.rs") && !prompt.contains("=== web/mod.rs"));
        assert!(!prompt.contains(r#"{"asked""#));
    }
    // The list says which is being checked.
    f.said(asks[0].0, AgentSaid::Asking(claude()));
    f.press(Key::Esc);
    f.has("17,000 lines   claude is checking it  ");
    f.has("16,000 lines   not read yet");
    f.keys("x");
    f.lacks("is checking it");
}

/// A piece that another file came to keeps which checks were made of it, as it
/// keeps what was read: only that file is left to check.
#[test]
fn a_piece_with_another_file_stays_checked() {
    let mut f = large([17_000, 16_000]);
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.app.agent_found = true;
    f.keys(":");
    f.press(Key::Enter);
    let id = f.ask();
    f.answered(id, r#"{"summary":"Calls.","decisions":[]}"#);
    f.keys("C");
    f.press(Key::Enter);
    for (id, _) in f.asks() {
        f.ends(id, answer(r#"{"findings":[]}"#));
    }
    f.has("checked for everything · nothing open");
    f.edit("core/more.rs", "pub fn g() {}\n");
    // It's another piece, which the list opens.
    f.has("2 PIECES");
    f.press(Key::Enter);
    f.has("piece 1 of 2");
    f.has("checked for everything · nothing open");
    f.has("1 file not checked");
}

/// `y` copies the walkthrough, with nothing of what was found.
#[test]
fn the_walkthrough_is_copied() {
    let mut f = Fixture::to_check();
    f.keys("gC");
    f.press(Key::Enter);
    let (id, _) = f.one_ask();
    f.answered(id, WRAPS);
    let Some(Action::Copy { text, note }) = press(&mut f.app, Key::Char('y')) else {
        panic!("a copy:\n{}", f.screen());
    };
    assert_eq!(note, "copied the walkthrough as Markdown: 1 part");
    let text = String::from_utf8(text).expect("utf-8");
    assert!(text.starts_with("W.\n\n### 1. Flags\n"), "{text}");
    assert!(text.contains("### Not covered\n\n`src/"), "{text}");
    assert!(!text.contains("wraps"), "{text}");
}

/// What's typed is checked once, after it as it is what's to be reported,
/// and kept only where the user says so.
#[test]
fn a_sentence_is_checked_once() {
    let mut f = Fixture::to_check();
    f.app.checks = super::super::super::checks::Checks::new(vec!["dead code: /deadcode".into()]);
    f.settle();
    f.keys("gC");
    f.has("dead code   /deadcode");
    for _ in 0..7 {
        f.press(Key::Down);
    }
    f.keys("is every flag a u8?");
    f.has("is every flag a u8?");
    f.has("tab keeps it in this list");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    assert!(prompt.starts_with("is every flag a u8?\n\n"), "{prompt}");
    f.answered(id, "All are.");
    f.has("answer isn't what it was asked for: it has no JSON line of what it found");
    f.lacks("checked for is every");
    f.keys("gC");
    f.lacks("is every flag");
}

/// A session, or the user's agent in a new tab, can do it instead, where the
/// change is checked out: it's handed what to check and the command to give
/// what it finds with. The page waits for that until it comes.
#[test]
fn a_check_is_handed_over_to_run_things() {
    let mut f = Fixture::explained(
        &format!(r#"{{"what":"W.","pages":[{FLAGS}]}}"#),
        &["tests: /run-tests"],
    );
    f.keys("gC");
    f.has("s  an agent in a new tab does it instead, and can run things");
    for _ in 0..6 {
        f.press(Key::Down);
    }
    f.keys("s");
    assert_eq!(f.asks(), []);
    let handoff = f.app.take_handoff().expect("handed over");
    let Handed::Check(words) = &handoff.what else {
        panic!("{handoff:?}");
    };
    assert!(
        words.starts_with("/run-tests · Do that on the change"),
        "{words}"
    );
    let command = "dffy findings apply --checked tests --change 'branch main' --as <your name>";
    assert!(words.ends_with(command), "{words}");
    f.reached(Vec::new());
    f.has("claude is checking it for tests");
    let subject = f.app.subject(&f.repo, &[]).expect("there");
    let ran = Ran {
        what: "tests".to_owned(),
        part: None,
        by: "claude".to_owned(),
        at: review::timestamp(SystemTime::now()),
        took: None,
        files: HashMap::new(),
        left_out: HashMap::new(),
        dropped: Vec::new(),
    };
    subject.keep_checked(Some(ran), None, false).expect("kept");
    f.app.event(Event::WalkthroughFile);
    f.settle();
    f.lacks("claude is checking it");
    f.has("checked for tests, not for the rest ·");
    f.has("nothing open · by claude, just now");
}

/// The command that a session is handed compares what the viewer shows, and
/// the checkpoint by its number: the next one isn't what's shown. None is
/// taken for the check either.
#[test]
fn a_check_handed_over_is_of_what_shows() {
    let mut f = Fixture::to_check();
    let last = f.repo.take_checkpoint().expect("taken");
    f.app.event(Event::Checkpoint(Some(last)));
    let plain = Revisions::default;
    for (revisions, flag) in [
        (
            Revisions {
                staged: true,
                ..plain()
            },
            "--staged",
        ),
        (
            Revisions {
                since_checkpoint: Some(WhichCheckpoint::Latest),
                ..plain()
            },
            "--since-checkpoint 1",
        ),
    ] {
        f.app
            .set_selected(revisions, Config::default().default_diff);
        f.keys("gCs");
        let handoff = f.app.take_handoff().expect("handed over");
        let Handed::Check(words) = &handoff.what else {
            panic!("{handoff:?}");
        };
        assert!(
            words.ends_with(&format!(" --as <your name> {flag}")),
            "{words}"
        );
        assert!(handoff.checkpointed, "none is taken for it");
        f.keys("x");
    }
    // A viewer that was given paths shows no other file.
    let some = (f.app.subject(&f.repo, &["src".into()])).expect("there");
    f.app.checked_read(some, Ok(Checked::default()));
    f.keys("gCs");
    let handoff = f.app.take_handoff().expect("handed over");
    let Handed::Check(words) = &handoff.what else {
        panic!("{handoff:?}");
    };
    assert!(
        words.contains(" Review only the files after -- "),
        "{words}"
    );
    let shown = f.app.doc.document.files();
    let last = shown.last().expect("files").change().path.to_string();
    assert!(words.ends_with(&last), "{words}");
}

/// A check that a session has is of the change it was handed for: another one
/// shown meanwhile isn't said to be checked, and can be.
#[test]
fn a_check_handed_over_is_of_its_change_alone() {
    let mut f = large([17_000, 16_000]);
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.app.agent_found = true;
    f.keys(":");
    f.press(Key::Enter);
    f.keys("Cs");
    f.app.take_handoff().expect("handed over");
    f.reached(Vec::new());
    f.has("claude is checking it for everything");
    f.press(Key::Esc);
    f.keys("gj");
    f.press(Key::Enter);
    f.has("piece 2 of 2");
    f.lacks("is checking it");
    f.keys("C");
    f.has("check the change for");
    f.press(Key::Enter);
    let asks = f.asks();
    assert!(!asks.is_empty(), "{}", f.screen());
    // `x` stops the one here, then the wait for the other where that is.
    f.keys("x");
    f.lacks("is checking it");
    f.press(Key::Esc);
    f.has("claude is checking it");
}

/// What's plain from a change is what the list opens on, with why. Turned
/// down it's not said again, but for a new reason, and once it was checked
/// for that neither.
#[test]
fn what_is_plain_suggests_a_check() {
    let mut f = Fixture::to_check();
    f.lacks("check: ");
    std::fs::create_dir_all(f.dir.path().join("db/migrations")).expect("mkdir");
    let migration = "ALTER TABLE a ADD COLUMN b text;\n";
    f.edit("db/migrations/1_b.up.sql", migration);
    f.has("it changes the database · check: unsafe");
    f.click_on("has an agent check it");
    f.has("not now");
    f.keys("a");
    f.lacks("check: unsafe");
    f.has("not suggested again for this change");
    f.edit("go.mod", "module m\n\nrequire example.com/x v1.2.3\n");
    f.has("it changes the database, new dependency ·");
    f.keys("gC");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    assert!(prompt.contains("- `unsafe`:") && !prompt.contains("- `slow`:"));
    f.answered(id, r#"{"findings":[]}"#);
    f.lacks("check: unsafe");
}

/// A suggestion whose turning down can't be kept is said to come back.
#[test]
fn a_suggestion_not_kept_as_turned_down_is_said() {
    let mut f = Fixture::to_check();
    f.edit("go.mod", "module m\n\nrequire example.com/x v1.2.3\n");
    f.click_on("has an agent check it");
    let file = f.dir.path().join(".git/dffy/checked.json");
    std::fs::create_dir_all(file).expect("mkdir");
    f.keys("a");
    let status = f.status();
    assert!(
        status.contains("it's suggested again next time: "),
        "{status}"
    );
}

/// What was asked for is said by a reviewer, thing by thing: what's missing
/// or done in part holds the change until it's fixed or accepted, what
/// nobody asked for doesn't, and what's said to be done on no line of the
/// change isn't found.
#[test]
fn what_was_asked_for_is_answered() {
    let asked = r#""asked":["Flags are numbers","Start with them"]"#;
    let mut f = Fixture::explained(
        &format!(r#"{{"what":"W.",{asked},"pages":[{FLAGS}]}}"#),
        &[],
    );
    f.keys("gC");
    f.press(Key::Enter);
    let (id, prompt) = f.one_ask();
    assert!(prompt.contains("says they were asked:\n"), "{prompt}");
    assert!(prompt.contains("- Start with them"));
    let line = |asked: &str, state: &str, place: &str| {
        format!(r#"{{"asked":"{asked}","state":"{state}"{place}}}"#)
    };
    let here = r#","path":"src/flags.rs","start":2"#;
    let answer = [
        line("Flags are numbers", "done", here),
        line(
            "Start with them",
            "done",
            r#","path":"README.md","start":90"#,
        ),
        line(
            "Say so",
            "part",
            &format!(r#"{here},"missing":"Not in the help.""#),
        ),
        line(
            "A new module",
            "extra",
            r#","path":"src/fresh/mod.rs","start":3"#,
        ),
        line("Made up", "extra", ""),
    ];
    f.said(id, AgentSaid::Asking(claude()));
    f.answered(id, &answer.join("\n"));
    f.has("YOU ASKED FOR");
    f.has("claude, of claude's words");
    f.lacks("whether it's what you asked for");
    f.has("checked for everything · 2 open · by");
    assert_eq!(
        f.listed(),
        ["✗ not found", "~ in part", "+ not asked", "Done ✓ done"]
    );
    f.has("2 things asked for before this can go in");
    f.keys("g");
    while f.stake() != "~ in part" {
        f.keys("j");
    }
    f.has("What's missing: Not in the help.");
    f.keys("a");
    f.has("1 thing asked for before this can go in");
    f.keys("g");
    while f.stake() != "✗ not found" {
        f.keys("j");
    }
    f.lacks("reading its code");
    f.keys("f");
    f.press(Key::Enter);
    let comments = f.comments_of("✗ not found");
    assert_eq!(comments[0].1, "This was asked for: Start with them");
    f.lacks("before this can go in");
    let root = f.root_of("✗ not found");
    f.fixer_says(&root, "Not so: it does.");
    f.has("1 thing asked for before this can go in");
    f.fixer_says(&root, "Fixed. It starts with them.");
    assert!(f.listed().contains(&"✗ not found ✓ fixed".to_owned()));
}
