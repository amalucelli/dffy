//! An agent's summary on the overview's page.

use super::overview::{FILES, Fixture};
use super::support::*;
use crate::plugin::agent::{Agent, Answer, Request, Said};

const QUESTION: &str = "enter: an agent reads this whole change, 6 files, in a few minutes";

const ANSWER: &str = r#"{"summary":"Flags take a number now, so that a start can count them. A new module starts things.","decisions":[],"parts":[{"part":1,"name":"Command line","does":"Reads its flags as numbers."},{"part":2,"name":"Starting up","does":"Turns things on."}]}"#;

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
        assert!(status.contains("enter: "), "{status}");
        assert_eq!(self.asks(), [], "nothing's sent before the answer");
        self.press(Key::Enter);
        let [(id, _)] = self.asks().try_into().expect("one ask");
        id
    }

    pub(super) fn said(&mut self, id: u64, said: Said) {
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

fn claude() -> Agent {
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
    let [(id, _)] = f.asks().try_into().expect("one ask");
    assert!(f.says().contains(" asking…"), "{}", f.says());
    f.said(id, Said::Asking(claude()));
    f.said(id, Said::Progress("thinking…".to_owned()));
    let says = f.says();
    assert!(says.contains("READING  "), "{says}");
    assert!(says.contains("asking claude… thinking…"), "{says}");
    let status = f.status();
    assert!(status.contains("esc stops it"), "{status}");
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
        "▸ Flags take a number now, so that a start can count them.",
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

/// The key that sorts the outline does it too, and so does `enter` on a
/// headline that says the change isn't read, until it is: that `enter`,
/// held down or not, isn't the question's answer.
#[test]
fn enter_has_a_change_read_that_isnt() {
    let mut f = Fixture::new();
    f.keys(":`");
    assert!(f.status().contains(QUESTION), "{}", f.status());
    f.press(Key::Esc);
    let says = f.says();
    assert!(
        says.contains("NOT READ YET     R  has an agent read it"),
        "{says}"
    );
    f.press(Key::Enter);
    for _ in 0..3 {
        assert!(f.status().contains(QUESTION), "{}", f.status());
        f.press(Key::Enter);
        assert_eq!(f.asks(), []);
    }
    let last = f.app.entered.as_mut().expect("pressed");
    *last -= Duration::from_secs(2);
    f.press(Key::Enter);
    let [(id, _)] = f.asks().try_into().expect("one ask");
    f.press(Key::Enter);
    assert!(f.app.confirm.is_none(), "{}", f.status());
    f.answered(id, ANSWER);
    f.press(Key::Enter);
    assert!(f.app.confirm.is_none(), "{}", f.status());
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

/// With the page left, `` ` `` is the outline's again.
#[test]
fn the_key_sorts_the_outline_elsewhere() {
    let mut f = Fixture::new();
    f.keys("::`");
    let status = f.status();
    assert!(status.contains("sort? enter sends"), "{status}");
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

/// `esc` on the page stops its run and stays there, what it still says
/// ignored; again, it goes back.
#[test]
fn esc_on_the_page_stops_the_run() {
    let mut f = Fixture::new();
    f.keys(":");
    let id = f.ask();
    f.said(id, Said::Asking(claude()));
    let status = f.status();
    assert!(status.contains("· esc stops it ·"), "{status}");
    f.press(Key::Esc);
    assert!(f.status().contains("stopped asking claude"));
    assert_eq!(f.app.take_agent_work(), (vec![], vec![id]));
    assert!(f.app.overview_shown());
    f.answered(id, ANSWER);
    assert!(f.says().contains("NOT READ YET"), "{}", f.says());
    f.press(Key::Esc);
    assert!(!f.app.overview_shown());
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
        status.contains("reading: asking claude… · esc stops it"),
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
    let says = "claude failed: overloaded · R asks again";
    assert!(f.says().contains(says), "{}", f.says());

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
    assert!(f.says().contains(" asking…"), "{}", f.says());
    // Nothing found so far isn't nothing to decide.
    assert_eq!(press(&mut f.app, Key::Enter), None);
    f.settle();
    assert!(f.screen().contains("Flags take a number"), "until then");
    f.answered(id, r#"{"summary":"Another.","decisions":[],"parts":[]}"#);
    assert!(f.says().contains("Another."), "{}", f.says());
    assert!(!f.screen().contains("Starting up"), "its words go too");
}

/// A summary comes in place of a commit's own words.
#[test]
fn a_summary_is_in_place_of_a_commits_message() {
    let mut f = Fixture::of(&["HEAD~6..HEAD"], (120, 50));
    f.keys(":");
    assert!(
        f.says()
            .contains("▸ 6 commits, the last one: feat: tests/api.rs")
    );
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
    f.answered(
        id,
        r#"{"summary":"\u001b[31mred","parts":[{"part":1,"name":"\u001b[2Jgone","does":"x"}]}"#,
    );
    assert!(f.says().contains("▸ ^[[31mred"), "{}", f.says());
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
    assert!(status.contains("dffy-agent isn't on PATH"), "{status}");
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

/// Without the overview, what's kept for it isn't read.
#[test]
fn the_outline_alone_reads_no_summary() {
    let f = Fixture::summed();
    let file = f.dir.path().join(".git/dffy/summaries.json");
    std::fs::write(&file, "{\"version\":9}").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.app.show_outline();
    f.settle();
    assert!(!f.status().contains("summaries.json"), "{}", f.status());
}

/// The groups' run goes on under the page, whose key says so, and `esc`
/// there goes back.
#[test]
fn a_run_of_the_groups_is_not_the_pages() {
    let mut f = Fixture::new();
    f.keys("::`");
    f.press(Key::Enter);
    let [(id, _)] = f.asks().try_into().expect("one ask");
    f.said(id, Said::Asking(claude()));
    f.keys("::");
    assert!(f.app.overview_shown());
    f.keys("R");
    let status = f.status();
    assert!(status.contains("still sorting: asking claude…"), "{status}");
    assert!(!status.contains("stops it"), "{status}");
    f.press(Key::Esc);
    assert!(!f.app.overview_shown() && f.app.grouping.busy());
}
