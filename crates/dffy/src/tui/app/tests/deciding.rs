//! What the overview's page has one decide by, and what its keys start.

mod checks;
mod findings;
mod rounds;

use std::time::SystemTime;

use super::overview::{FILES, Fixture, git};
use super::review::plugin_run;
use super::support::*;
use crate::control::viewer::{Command, Inbound, Reply};
use crate::plugin::agent::{Agent, Answer, Ready, Said as AgentSaid};
use crate::plugin::review::CheckState;
use crate::review::groups::walkthrough::tests::keep;
use crate::tui::overview::{Paragraph, Purpose};

/// Answers with three things to decide.
const DECISIONS: &str = r#"{"summary":"Flags take a number now. It may wrap.","decisions":[
{"stake":"customer data","says":"Starting anew forgets what was there","wrong":"what people wrote is gone.","undo":false,"needs":"fix","proof":[{"path":"src/fresh/mod.rs","lines":"3-5","note":"It turns more on."}]},
{"stake":"existing users","says":"A flag above 255 wraps","wrong":"someone turns on what they didn't ask for.","proof":[{"path":"src/flags.rs","lines":"2"}]},
{"stake":"API","says":"Every caller has to pass a number now","wrong":"other code doesn't build.","proof":[{"path":"src/main.rs","lines":"5"}]}]}"#;

impl Fixture {
    /// Of what's uncommitted, with a comments file.
    fn commented() -> Self {
        let mut f = Self::new();
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f
    }

    /// The page, the change read by an agent.
    fn judged() -> Self {
        let mut f = Self::commented();
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f
    }

    /// The keys in the pane of the decision selected that act, each with
    /// what it does in full: `f fix it`.
    fn chips(&mut self) -> Vec<String> {
        let page = self.app.overview.as_mut().expect("open").page();
        let keys = page.decision().map_or(&[][..], |of| &of.keys);
        let works = keys.iter().filter(|chip| chip.works);
        works
            .map(|chip| format!("{} {}", chip.key, chip.does))
            .collect()
    }

    /// The decision that's selected, by what's at stake.
    fn stake(&mut self) -> String {
        let page = self.app.overview.as_mut().expect("open").page();
        page.decision().map_or(String::new(), |of| of.stake.clone())
    }

    /// Selects the last decision, over what dffy is sure of under them.
    fn last_decision(&mut self) {
        self.keys("G");
        for _ in 0..20 {
            if !self.stake().is_empty() {
                return;
            }
            self.keys("k");
        }
        panic!("no decision:\n{}", self.screen());
    }

    /// What's at stake, down the list, with what was decided.
    fn listed(&mut self) -> Vec<String> {
        let page = self.app.overview.as_mut().expect("open").page();
        let decisions = page.said().decisions.iter();
        let says = |of: &board::Decision| match &of.made {
            Some((sign, _, made)) => format!("{} {sign} {made}", of.stake),
            None => of.stake.clone(),
        };
        decisions.map(says).collect()
    }

    /// Has the user ask an agent for something.
    fn prompt(&self, text: &str) {
        crate::asked::say_in(self.dir.path(), SystemTime::now(), text);
    }

    /// The editor closes with this text of what they asked for in `file`.
    fn wrote(&mut self, text: &str, file: &Path) {
        std::fs::write(file, text).expect("write");
        self.app.asked_edited(Wrote {
            text: text.to_owned(),
            file: file.to_owned(),
        });
        self.settle();
    }

    fn has(&mut self, text: &str) {
        let shown = self.screen();
        assert!(shown.contains(text), "{text}:\n{shown}");
    }

    fn lacks(&mut self, text: &str) {
        let shown = self.screen();
        assert!(!shown.contains(text), "{text}:\n{shown}");
    }

    /// Clicks the first cell of `text` where the screen has it.
    fn click_on(&mut self, text: &str) {
        let shown = self.screen();
        let at = (shown.lines().enumerate())
            .find_map(|(y, row)| Some((row[..row.find(text)?].chars().count(), y)));
        let (x, y) = at.unwrap_or_else(|| panic!("{text}:\n{shown}"));
        let at = |n: usize| u16::try_from(n).expect("on screen");
        let (x, y) = (at(x), at(y));
        assert_eq!(self.app.event(Event::Input(Input::Click { x, y })), None);
        self.settle();
    }

    fn command(&mut self, command: Command) {
        let (reply, _answer) = Reply::channel();
        let command = Event::Control(Inbound::Command(command, reply));
        assert_eq!(self.app.event(command), None);
        self.settle();
    }

    /// The viewer was asked to send nothing.
    fn did_nothing(&mut self) {
        let (asks, stops) = self.app.take_agent_work();
        assert!(asks.is_empty() && stops.is_empty(), "{asks:?} {stops:?}");
        assert!(self.app.take_handoff().is_none());
        let asked = self.app.confirm.as_ref().map(|(question, ..)| question);
        assert_eq!(asked.cloned(), None, "{}", self.screen());
        assert!(!self.app.grouping.busy());
    }
}

/// `enter` opens a part, so the key that goes into its diagram is said to be
/// another, with something left to decide and without.
#[test]
fn a_part_says_the_key_into_its_diagram() {
    let f = Fixture::commented();
    let page = r#"{"title":"Starting","line":"L.","text":"T.","changes":[{"path":"src/main.rs"}],
        "diagram":{"boxes":[{"label":"Main","path":"src/main.rs"}]}}"#;
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    let keys = " enter  reads it    l  goes into the diagram, arrows move there";
    f.has(keys);
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("3 decisions before this can go in");
    f.has(keys);
    f.app.resize(78, 30);
    f.app.dirty = true;
    // It's under the list, with no room for the diagram.
    f.has(" enter  reads it    l  shows all of it");
    f.app.resize(78, 22);
    f.app.dirty = true;
    f.has(" enter  reads it    l  what it says");
}

/// A decision is in the parts whose changes its code is in, or in what none
/// covers, which the list and the panel say until it's decided.
#[test]
fn a_decision_is_in_the_parts_its_code_is_in() {
    let f = Fixture::commented();
    let page = |title: &str, change: &str| {
        format!(r#"{{"title":"{title}","line":"L.","text":"T.","changes":[{change}]}}"#)
    };
    let pages = [
        page(
            "Starting",
            r#"{"path":"src/fresh/mod.rs","id":"function:start"}"#,
        ),
        page("Flags", r#"{"path":"src/flags.rs","id":"function:alpha"}"#),
        page("Others", r#"{"path":"src/flags.rs","id":"function:beta"}"#),
    ];
    let given = format!(r#"{{"what":"W.","pages":[{}]}}"#, pages.join(","));
    keep(&f.repo, &[], &given);
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("1 Starting  1 to decide");
    f.has("2 Flags  1 to decide");
    f.has("NOT COVERED  1 to decide  4 code files");
    f.has("3 Others    ");
    // What's accepted is decided, and the panel says the same.
    f.keys("gjl");
    f.press(Key::Enter);
    assert_eq!(f.stake(), "Customer data");
    f.keys("a");
    f.lacks("1 Starting  1 to decide");
    f.keys("gj");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    f.has("▼ 1 Starting  ");
    f.has("▶ 2 Flags · 1 to decide (1)");
}

/// The panel of a part says what was decided in it as it is, also where that
/// was decided on its own pane.
#[test]
fn a_part_says_what_was_decided_since() {
    let f = Fixture::commented();
    let change = r#"{"path":"src/flags.rs"}"#;
    let page = format!(r#"{{"title":"Flags","line":"L.","text":"T.","changes":[{change}]}}"#);
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.keys("gj");
    f.press(Key::Right);
    f.press(Key::Enter);
    assert_eq!(f.stake(), "Existing users", "{}", f.screen());
    f.keys("agj");
    f.has("✓ Existing users: A flag above");
    f.press(Key::Right);
    f.press(Key::Enter);
    f.keys("u");
    assert_eq!(f.stake(), "Existing users", "{}", f.screen());
    f.press(Key::Esc);
    f.has("▸ 1 Flags");
    f.has("• Existing users: A flag above");
}

/// What can't be started of all that are to be fixed is said, and the others
/// are fixed.
#[test]
fn one_that_cant_be_fixed_stops_no_other() {
    let mut f = Fixture::judged();
    f.app.agent_found = true;
    f.keys("jA");
    typed(&mut f.app, "Why?");
    // Its thread is being started as the others' are to be.
    press(&mut f.app, Key::Enter);
    for key in ['g', 'f'] {
        press(&mut f.app, Key::Char(key));
    }
    assert!(f.app.confirm.is_some(), "{}", f.status());
    press(&mut f.app, Key::Enter);
    let status = f.status();
    assert!(status.contains("its thread is being started"), "{status}");
    f.settle();
    let fixed = f.listed();
    assert_eq!(fixed[0], "Customer data");
    assert!(
        fixed[1..].iter().all(|of| of.contains("to be fixed")),
        "{fixed:?}"
    );
    let handoff = f.app.take_handoff().expect("handed over");
    assert_eq!(handoff.what.roots().len(), 2);
}

/// On a small screen with nothing read yet, the key that shows the map is
/// said.
#[test]
fn the_key_to_the_map_is_said_before_a_read() {
    let mut f = Fixture::commented();
    f.app.resize(78, 22);
    f.keys(":");
    f.has("NOT READ YET");
    f.has(" l  the map");
    f.keys("l");
    f.has("MAP");
    f.press(Key::Esc);
    f.has("▸  R  has an agent explain it");
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains("enter sends"), "{status}");
}

/// A note that came of no key stays as the user moves on, though one that did
/// was there before it.
#[test]
fn a_note_of_no_key_stays() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.press(Key::Esc);
    f.has("nothing decided");
    f.app.message("a walkthrough came");
    f.keys("j");
    f.has("a walkthrough came");
}

/// The facts come as the overview opens, each added to those that show: none
/// goes away to come back, and all are there with nothing turned to, whether
/// an agent read the change or not.
#[test]
fn facts_are_added_as_the_overview_opens() {
    for judged in [false, true] {
        let f = if judged {
            Fixture::judged()
        } else {
            Fixture::commented()
        };
        let unused = "fn main() {}\n\nfn nobody_calls() {\n    let a = 1;\n    let b = 2;\n}\n";
        std::fs::write(f.dir.path().join("src/main.rs"), unused).expect("write");
        let mut f = Fixture::open(f.dir, &[], (160, 60));
        assert_eq!(press(&mut f.app, Key::Char(':')), None);
        let facts = |f: &mut Fixture| {
            let shown = f.screen();
            let rows = shown.lines().skip_while(|row| !row.contains("SURE"));
            let rows = rows.map(|row| row.chars().skip(2).take(50).collect::<String>());
            let rows = rows.map(|row| row.trim_end().trim_end_matches('│').trim().to_owned());
            rows.filter(|row| !row.is_empty()).collect::<Vec<_>>()
        };
        let mut before: Vec<String> = Vec::new();
        loop {
            let now = facts(&mut f);
            for row in &before {
                assert!(
                    now.contains(row),
                    "{judged}: {row} went: {before:#?} {now:#?}"
                );
            }
            before = now;
            let events = f.work();
            if events.is_empty() {
                break;
            }
            for event in events {
                f.app.event(event);
            }
        }
        assert!(
            before.concat().contains("that nothing uses"),
            "{judged}: {before:#?}"
        );
    }
}

/// The panel says how much there's to decide in each part by what's kept of a
/// run, with the overview never opened.
#[test]
fn the_outline_alone_says_what_there_is_to_decide() {
    let f = Fixture::judged();
    let change = r#"{"path":"src/flags.rs"}"#;
    let page = format!(r#"{{"title":"Flags","line":"L.","text":"T.","changes":[{change}]}}"#);
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    f.app.show_outline();
    f.settle();
    assert!(f.app.overview.is_none());
    f.has("1 Flags · 1 to decide (1)");
    f.has("Not covered · 2 to decide");
}

/// `n` and `N` go through the places of what's selected, and where that has
/// none they do nothing and say nothing of it. What was said of them goes as
/// something else is selected.
#[test]
fn n_on_the_overview_is_for_places() {
    let f = Fixture::commented();
    let page = r#"{"title":"Flags","line":"L.","text":"T.","changes":[{"path":"src/flags.rs"}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (120, 50));
    f.keys(":");
    for key in ["n", "gn", "N"] {
        f.keys(key);
        f.lacks("in one place");
    }
    f.click_on("1 declaration changed");
    f.keys("n");
    f.has("its code is in one place");
    f.keys("gj");
    f.lacks("in one place");
}

/// One `esc` closes the overview where its hint says it goes back, on a page
/// with no map beside the list, whatever is selected.
#[test]
fn one_esc_goes_back_where_it_says_so() {
    let mut f = Fixture::judged();
    f.app.resize(78, 22);
    f.app.message = None;
    f.keys("jj");
    f.has("esc back");
    f.press(Key::Esc);
    assert!(!f.app.overview_shown(), "{}", f.screen());

    // In a decision's pane over the list it says that, and does it.
    let mut f = Fixture::judged();
    f.app.resize(78, 22);
    f.app.message = None;
    f.keys("jl");
    f.has("esc list");
    f.press(Key::Esc);
    f.has("esc back");
    assert_eq!(f.stake(), "Customer data");
}

/// What the agent answered to a question on a decision is in its pane, under
/// the question, a long answer cut with the key that opens its thread.
#[test]
fn the_answer_is_where_the_question_is() {
    for (answer, shown) in [
        ("Nothing is lost.", "claude: Nothing is lost."),
        ("Two do:\n\n- `one`\n- two", "• one"),
        (&*"It goes on. ".repeat(60), "(enter opens its thread)"),
    ] {
        let mut f = Fixture::judged();
        f.keys("jAIs it gone?");
        f.press(Key::Enter);
        let (asks, _) = f.app.take_agent_work();
        let [(id, ..)] = &asks[..] else {
            panic!("{asks:?}");
        };
        f.has("Is it gone?");
        let asking = AgentSaid::Asking(super::summary::claude());
        f.app.event(Event::Agent {
            id: *id,
            said: asking,
        });
        let answer = Answer {
            text: answer.to_owned(),
            suggestion: None,
        };
        let said = AgentSaid::Answered(Ok(answer));
        f.app.event(Event::Agent { id: *id, said });
        f.settle();
        f.has(shown);
        assert_eq!(f.stake(), "Customer data");
    }
}

/// Where the panel is over the diff, `enter` on the overview shows the code it
/// opens with no panel over it, whatever that's of, and `esc` goes back.
#[test]
fn the_code_shows_on_a_narrow_screen() {
    for size in [(48, 40), (78, 22)] {
        let opens = |f: &mut Fixture, what: &str, code: &str| {
            for _ in 0..3 {
                if f.app.overview_shown() {
                    f.press(Key::Enter);
                }
            }
            let shown = f.screen();
            assert!(!f.app.overview_shown(), "{what}, {size:?}:\n{shown}");
            assert!(!f.app.tree_shown, "{what}, {size:?}:\n{shown}");
            assert_eq!(f.app.pane, Pane::Diff, "{what}, {size:?}");
            assert!(shown.contains(code), "{what}, {size:?}:\n{shown}");
            let status = f.status();
            assert!(status.contains("esc overview"), "{what}: {status}");
            f.press(Key::Esc);
            assert!(f.app.overview_shown(), "{what}, {size:?}: back");
        };
        let mut judged = Fixture::judged();
        judged.keys("jAIs it gone?");
        judged.press(Key::Enter);
        let (asks, _) = judged.app.take_agent_work();
        let answer = Answer {
            text: "It goes on. ".repeat(60),
            suggestion: None,
        };
        let said = AgentSaid::Answered(Ok(answer));
        judged.app.event(Event::Agent {
            id: asks[0].0,
            said,
        });
        judged.settle();

        let mut f = Fixture::open(judged.dir, &[], size);
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.settle();
        f.keys(":gj");
        assert_eq!(f.stake(), "Customer data");
        opens(&mut f, "an answer's thread", "It goes on.");
        f.keys("j");
        assert_eq!(f.stake(), "Existing users");
        opens(&mut f, "a decision", "fn flags");

        let f = Fixture::commented();
        let page = r#"{"title":"Starting","line":"L.","text":"T.","changes":[{"path":"src/main.rs"}],
            "diagram":{"boxes":[{"label":"Main","path":"src/main.rs"}]}}"#;
        let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
        keep(&f.repo, &[], &given);
        let mut f = Fixture::open(f.dir, &[], size);
        f.keys(":");
        opens(&mut f, "a part", "fn main");
        f.keys("gj");
        f.press(Key::Down);
        opens(&mut f, "what's not covered", "fn ");
        f.keys("gj");
        while !f.screen().contains("│ Main │") {
            f.keys("l");
        }
        f.keys("l");
        opens(&mut f, "a diagram's box", "fn main");
        while !f.screen().contains("IN 1 PART") {
            f.press(Key::Esc);
        }
        f.keys("G");
        if f.screen().contains("▸ what dffy is sure of") {
            f.click_on("▸ what dffy is sure of");
        }
        f.click_on("1 declaration changed");
        opens(&mut f, "a fact's place", "fn ");
        f.press(Key::Tab);
        f.click_on("src/main.rs");
        opens(&mut f, "a file", "fn main");
    }
}

/// After all of it is read, with no agent to list what there's to decide, the
/// pane says that there's nothing more to do here.
#[test]
fn with_no_agent_nothing_more_is_said() {
    let f = Fixture::commented();
    let page = r#"{"title":"All","line":"L.","text":"T.","changes":[{"path":"src/"},{"path":"tests/"},{"path":"README.md"}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (120, 50));
    (f.app.find_agent, f.app.agent_found) = (|| false, false);
    f.keys(":v");
    f.has("all read · not reviewed yet");
    f.has("You read all of it. There's nothing more to do here.");
}

/// With a run kept and its walkthrough removed, the place of the parts says
/// that there are none and the key that has them written again.
#[test]
fn a_walkthrough_that_was_removed_can_be_asked_for() {
    let f = Fixture::judged();
    let mut f = Fixture::open(f.dir, &[], (120, 50));
    f.keys(":");
    f.has("IN PARTS  it has no walkthrough · R asks for one");
    f.keys("j");
    assert_eq!(f.stake(), "Customer data");
}

/// A hand-over that failed is said until a key comes, not for seconds.
#[test]
fn a_failed_hand_over_is_said_until_its_seen() {
    let mut f = Fixture::judged();
    f.app
        .handed_off(Err("claude couldn't start".to_owned()), None, None, None);
    f.app.message = None;
    f.has("claude couldn't start");
    f.keys("j");
    f.lacks("claude couldn't start");
}

/// A run whose decisions can't be shown isn't said to have raised none.
#[test]
fn what_cant_be_shown_was_raised() {
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    let gone = r#"{"summary":"S.","decisions":[
{"stake":"data","says":"It's lost","proof":[{"path":"src/nowhere.rs","lines":"3"}]}]}"#;
    f.answered(id, gone);
    f.has("1 decision with no line of the change to show");
    f.lacks("nothing raised");
}

/// Without a watch a file may change under what's shown of it: a decision's
/// code is found by what it said, or is what took its place, and says so.
/// Where it can't be found no other code shows for it.
#[test]
fn a_decisions_code_is_what_the_run_read() {
    let write = |f: &Fixture, text: &str| {
        std::fs::write(f.dir.path().join("src/flags.rs"), text).expect("write");
    };
    let mut f = Fixture::judged();
    write(&f, &format!("// one\n// two\n// three\n{}", FILES[1].2));
    f.app.overview.as_mut().expect("open").page().prove_again();
    f.keys("jj");
    f.has("src/flags.rs:5");
    f.has("fn alpha(x: u8) {}");
    f.lacks("Its code changed since");
    write(
        &f,
        &FILES[1].2.replace("fn alpha(x: u8) {}", "fn other() {}"),
    );
    f.app.overview.as_mut().expect("open").page().prove_again();
    f.settle();
    f.has("Its code changed since: this is what's there now.");
    f.has("▌   2 +│ fn other() {}");
    write(&f, "pub fn flags(x: u8) {}\nfn other() {}\n");
    f.app.overview.as_mut().expect("open").page().prove_again();
    f.settle();
    f.has("line 2 not found any more");
    f.lacks("fn other() {}");
}

/// Nothing asks an agent but the keys for that: not the page opening, or
/// again with a verdict kept, a refresh, another diff, the mouse, the moves
/// in it, or the control API.
#[test]
fn only_their_keys_ask_an_agent() {
    let f = Fixture::judged();
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    f.has("3 decisions before this can go in");
    f.did_nothing();
    f.keys("q:jjkGgv");
    f.did_nothing();
    // Every key of the decisions, to none left. A box opened asks nothing.
    f.keys("jaJKc");
    f.press(Key::Esc);
    f.keys("AWhy?");
    f.press(Key::Esc);
    f.keys("fx");
    f.press(Key::Enter);
    f.keys("ua");
    f.has("Nothing left to decide");
    f.keys("jukujufh");
    f.press(Key::Esc);
    f.did_nothing();
    // A refresh, and the list read again.
    f.edit("src/main.rs", "fn main() { 2; }\n");
    f.edit("README.md", FILES[0].1);
    let update = f.set_rescanned();
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.has(" changed since");
    f.did_nothing();
    // Everything on the page clicked, twice as that opens it.
    for y in 1..39 {
        for x in [10, 40] {
            for _ in 0..2 {
                f.app.event(Event::Input(Input::Click { x, y }));
                f.settle();
                // The row that says who explains a change asks first.
                if f.app.confirm.is_some() {
                    f.press(Key::Esc);
                }
                f.did_nothing();
            }
            let wheel = Event::Input(Input::Scroll { delta: 1, x, y });
            f.app.event(wheel);
            f.settle();
            f.press(Key::Esc);
            if !f.app.overview_shown() {
                f.app.end_overview();
                f.app.leave_outline();
                f.app.cycle_overview();
                f.settle();
            }
        }
    }
    assert!(f.app.overview_shown());
    for command in [
        Command::State,
        Command::Selection,
        Command::Comment {
            path: "src/main.rs".to_owned(),
            line: 0,
            side: document::Side::New,
            text: "Why?".to_owned(),
            author: "a bot".to_owned(),
        },
        Command::Focus { id: "x".to_owned() },
        Command::ApplySuggestion { id: "x".to_owned() },
        Command::Open {
            path: "src/main.rs".to_owned(),
            line: None,
            side: document::Side::New,
        },
    ] {
        f.command(command);
        f.did_nothing();
    }
    // Of another diff, in this viewer and in the next.
    f.app.end_overview();
    f.app.leave_outline();
    f.keys(":");
    f.app.set_selected(
        Revisions {
            revs: vec!["HEAD".to_owned()],
            ..Revisions::default()
        },
        Config::default().default_diff,
    );
    f.app.event(Event::Retargeted {
        asked: 1,
        listed: true,
    });
    f.settle();
    assert!(f.app.overview_shown());
    f.did_nothing();
    let mut f = Fixture::open(f.dir, &["HEAD"], (120, 40));
    f.keys(":l");
    f.did_nothing();
}

/// With no CI on a review's host nothing says whether the change works, and
/// the page says so; `r` runs nothing.
#[test]
fn without_ci_nothing_says_whether_it_works() {
    let mut f = Fixture::new();
    f.keys(":");
    f.has("whether it works: no CI ran on this");
    f.lacks("checks");
    f.keys("r");
    f.did_nothing();
}

/// Bad news under the headline goes once it isn't so, after a run too.
#[test]
fn bad_news_goes_with_what_it_is_of() {
    let f = Fixture::new();
    let test = "#[test]\nfn works() {\n    assert!(true);\n}\n";
    let file = f.dir.path().join("tests/works.rs");
    std::fs::write(&file, format!("fn one() {{}}\n{test}")).expect("write");
    git(f.dir.path(), &["add", "tests/works.rs"]);
    git(f.dir.path(), &["commit", "-q", "-m", "a test"]);
    std::fs::write(&file, "fn one() {}\n").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    f.has("1 test removed");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("3 decisions before this can go in");
    f.has("1 test removed");
    f.edit("tests/works.rs", &format!("fn one() {{ 1; }}\n{test}"));
    f.lacks("1 test removed");
}

/// The question before an agent runs says what leaves the machine: all of
/// the change, what goes with it, and how long it takes. It names the agent,
/// which is waited for and said to be: no `enter` is lost meanwhile.
#[test]
fn the_question_names_who_reads_the_change() {
    let f = Fixture::commented();
    f.prompt("Make flags take a number");
    let mut f = Fixture::open(f.dir, &[], (80, 24));
    f.agents = None;
    f.keys(":");
    for _ in 0..2 {
        f.press(Key::Enter);
        f.has("getting ready to ask · any other key drops it");
        assert!(f.app.confirm.is_none());
    }
    let agent = Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: Some("runs your own hooks".to_owned()),
        with: None,
    };
    f.app.event(Event::Agents(Ok(vec![agent].into())));
    f.settle();
    // What's sent first, and how long it takes as the width lets it.
    f.has("send 6 files twice to claude, your prompts");
    f.has("? enter sends · esc: no");
    f.app.enters.age(Duration::from_secs(2));
    f.press(Key::Enter);
    let [(_, prompt), _] = f.asks().try_into().expect("two reads");
    assert!(prompt.contains("Make flags take a number"), "{prompt}");
}

/// Of a diff that may be a stranger's, the question says what the agent can
/// still do; and how many agents it may take, however many it asks at first.
#[test]
fn the_question_says_what_a_run_may_do() {
    let agent = || Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: Some("runs your own hooks".to_owned()),
        with: None,
    };
    let mut f = Fixture::of(&["HEAD~5..HEAD"], (160, 40));
    f.keys(":");
    f.app.event(Event::Agents(Ok(vec![agent()].into())));
    f.keys("R");
    f.has("send 5 files twice to claude, runs your own hooks");
    let mut f = Fixture::judged();
    f.app.event(Event::Agents(Ok(vec![agent()].into())));
    f.keys("R");
    f.has("send 6 files twice");
    f.lacks("runs your own hooks");
}

/// What a run took is in the details, its tokens and, where its agents ran
/// on an API key, what that was charged, and how long it took is in the
/// question before the next one, which also says what of the config the
/// agent is run with.
#[test]
fn a_run_that_was_says_what_it_took() {
    use crate::plugin::agent::{Heard, Used};
    let used = |cost, api_key| Used {
        turns: Some(61),
        tokens: Some(1_050_000),
        cost,
        api_key,
        ..Used::default()
    };
    let agent = Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: None,
        with: Some("sonnet · low".to_owned()),
    };
    // Of both reads of the change.
    for (cost, api_key, words) in [
        (
            Some(420_000),
            true,
            "122 turns · 2.1M tokens · $0.84 at API prices · first decision after 38s",
        ),
        (
            Some(900),
            true,
            "2.1M tokens · under $0.01 at API prices · ",
        ),
        (
            Some(420_000),
            false,
            "122 turns · 2.1M tokens · first decision after 38s",
        ),
        (None, false, "122 turns · 2.1M tokens · first decision"),
    ] {
        let mut f = Fixture::commented();
        f.keys(":");
        let id = f.ask();
        for id in [id, super::summary::twin(id)] {
            let heard = Heard::Used(used(cost, api_key));
            f.app.event(Event::AgentHeard { id, heard });
        }
        f.app
            .grouping
            .ran_for(id, [130, 38].map(Duration::from_secs));
        f.answered(id, DECISIONS);
        f.press(Key::Tab);
        f.has("took 2m 10s · 2 agents · ");
        f.has(words);
        if !api_key {
            f.lacks("$");
        }
        let ready = Ready {
            agents: vec![agent.clone()],
            outdated: None,
        };
        f.app.event(Event::Agents(Ok(ready)));
        f.keys("R");
        f.has("send 6 files twice to claude · sonnet · low · last time: 2m 10s? enter sends");
        assert!(!f.status().contains('$'), "{}", f.status());
        // Where not all of it has room, what's sent and its keys stay.
        f.prompt("Make flags take a number");
        let mut f = Fixture::open(f.dir, &[], (120, 40));
        f.keys(":");
        let agents = vec![Agent {
            name: "an-agent-with-a-long-name".to_owned(),
            ..agent.clone()
        }];
        f.app.event(Event::Agents(Ok(agents.into())));
        f.keys("R");
        for width in [120, 78, 48] {
            f.app.resize(width, 40);
            f.has("send 6 files twice");
            f.has("? enter sends · esc: no");
        }
    }
}

/// A plugin that can't do what this dffy asks of one is named on the page,
/// whatever it answered.
#[test]
fn an_old_plugin_is_named() {
    let mut f = Fixture::judged();
    let words = "dffy-agent 0.6.0 is older than this dffy: update it";
    f.lacks(words);
    f.app.event(Event::Agents(Ok(Ready {
        agents: Vec::new(),
        outdated: Some(words.to_owned()),
    })));
    f.settle();
    f.has(words);
}

/// The headline says what's left, and each decision has its proof beside it,
/// which `enter` opens and `backspace` comes back from.
#[test]
fn a_decision_has_its_proof_beside_it() {
    let mut f = Fixture::judged();
    for text in [
        " HOLD ",
        "3 decisions before this can go in",
        "▸ WHAT'S THIS",
        "Flags take a number now.",
        "Customer data",
        "the 3 things to decide, one key on each",
    ] {
        f.has(text);
    }
    f.lacks("has an agent explain");
    assert_eq!(f.stake(), "");
    f.keys("j");
    f.has("If it goes in as is, with no way back: what people wrote is gone.");
    f.has("found in both readings");
    f.has("! Customer data: Starting anew");
    f.keys("j");
    assert_eq!(f.stake(), "Existing users");
    for text in [
        "src/flags.rs:2",
        "  2 +│ fn alpha(x: u8) {}",
        "If it goes in as is: someone turns on what they didn't ask for.",
        " a  accept   f  fix it   c  comment   A  ask your agent",
    ] {
        f.has(text);
    }
    f.lacks(" c  author");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 1)));
    f.press(Key::Backspace);
    assert!(f.app.overview_shown());
    assert_eq!(f.stake(), "Existing users");
}

/// `a` accepts, which counts at once, and goes to the next one left; it
/// sinks, and `u` takes it back, the one key its pane shows: `a` again says
/// so. It's so in the next viewer too, until its code changes.
#[test]
fn a_decision_is_accepted_and_taken_back() {
    let mut f = Fixture::judged();
    assert_eq!(f.listed(), ["Customer data", "Existing users", "API"]);
    f.keys("ja");
    f.has("2 decisions before this can go in");
    assert_eq!(f.stake(), "Existing users");
    assert_eq!(
        f.listed(),
        ["Existing users", "API", "Customer data ✓ accepted"]
    );
    f.last_decision();
    assert_eq!(f.stake(), "Customer data");
    f.has(" u  undo");
    f.lacks(" a  accept");
    f.keys("a");
    f.has("2 decisions before this can go in");
    assert!(
        f.status().contains("it's accepted: u takes that back"),
        "{}",
        f.status()
    );
    f.keys("u");
    f.has("3 decisions before this can go in");
    assert_eq!(f.stake(), "Customer data");

    f.keys("a");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.app
        .set_comments(review::local_file(&f.repo).expect("a file").expect("there"));
    f.keys(":");
    f.has("2 decisions before this can go in");
    f.edit(
        "src/fresh/mod.rs",
        "mod more;\n\npub fn start() {\n    more::off();\n}\n",
    );
    f.has("3 decisions before this can go in");
    f.keys("gj");
    assert_eq!(f.stake(), "Customer data");
    f.has("Its code changed since the agent read it.");
}

/// `f` leaves a thread to fix it, which nothing is handed yet, and `u` takes
/// it back. `f` again makes no other, and says that `e` is for your words in
/// it.
#[test]
fn a_decision_is_to_be_fixed() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.press(Key::Enter);
    f.has("2 decisions before this can go in");
    assert!(f.app.take_handoff().is_none());
    let threads = |f: &Fixture| f.app.comments.as_ref().expect("there").counts().0;
    assert_eq!(threads(&f), 1);
    f.last_decision();
    f.has("○ to be fixed");
    f.keys("f");
    let status = f.status();
    assert!(
        status.contains("it's to be fixed: e edits your words in it"),
        "{status}"
    );
    assert_eq!((f.writing(), threads(&f)), (None, 1));
    f.keys("e");
    assert_eq!(f.writing().as_deref(), Some("Fix this."));
    f.press(Key::Esc);
    assert!(f.status().contains("kept as it was"), "{}", f.status());
    assert_eq!(f.writing(), None);
    f.has("2 decisions before this can go in");
    assert_eq!(threads(&f), 1);
    f.keys("u");
    f.has("3 decisions before this can go in");
    assert_eq!(threads(&f), 0);
    assert_eq!(f.stake(), "Customer data");
}

/// With no decision selected `f` has all that's left fixed: it asks once,
/// with whom they go to, and hands their threads over together. Right after,
/// `u` takes them all back, but for those that were handed over.
#[test]
fn all_thats_left_is_fixed_at_once() {
    let mut f = Fixture::judged();
    f.has("3 decisions before this can go in    f  fixes all ");
    f.has(" f  have your agent fix them all");
    f.app.resize(160, 40);
    f.has("3 decisions before this can go in    f  has your agent fix them all ");
    let question = "have your agent fix all 3? enter sends · esc: no";
    f.keys("f");
    assert!(f.status().contains(question), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.status().contains("nothing sent"), "{}", f.status());
    assert_eq!(f.threads(), 0);
    let send = |f: &mut Fixture| {
        f.keys("f");
        f.app.enters.age(Duration::from_secs(2));
        f.press(Key::Enter);
        assert_eq!(f.threads(), 3);
    };
    send(&mut f);
    f.has("Nothing left to decide");
    f.lacks("fix them all");
    f.keys("gu");
    assert!(f.status().contains("3 fixes taken back"), "{}", f.status());
    f.has("3 decisions before this can go in");
    assert_eq!(f.threads(), 0);
    assert!(f.app.take_handoff().is_none(), "called back");

    send(&mut f);
    let handoff = f.app.take_handoff().expect("handed over");
    let roots = handoff.what.roots();
    assert!(
        matches!(&handoff.what, Handed::Threads(of) if of.len() == 3),
        "in one go: {roots:?}"
    );
    for stake in ["customer data", "existing users", "api"] {
        let comments = f.comments_of(stake);
        assert_eq!(comments[1..], [("you".to_owned(), "Fix this.".to_owned())]);
    }
    f.app.fixes_reached(&Reached {
        to: "claude".to_owned(),
        roots,
    });
    f.settle();
    f.keys("u");
    assert!(f.status().contains("sent already"), "{}", f.status());
    assert_eq!(f.threads(), 3);
}

/// Only what nothing was done about goes: what's accepted or commented on
/// stays as it is, and a fix that waits goes along, as the question says.
#[test]
fn whats_decided_stays_when_the_rest_is_fixed() {
    let mut f = Fixture::judged();
    f.keys("jacWhy?");
    f.press(Key::Enter);
    f.press(Key::Esc);
    f.has(" f  fixes 1 of them ");
    f.has(" f  have your agent fix the one you said nothing of");
    f.keys("f");
    let status = f.status();
    assert!(
        status.contains("have your agent fix the one you said nothing of? enter sends"),
        "{status}"
    );
    f.press(Key::Esc);
    // The comment's made its fix, which waits.
    f.keys("jf");
    f.press(Key::Esc);
    f.keys("f");
    let status = f.status();
    let question = "have your agent fix the one left, with the fix that waits?";
    assert!(status.contains(question), "{status}");
    f.app.enters.age(Duration::from_secs(2));
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    assert_eq!(handoff.what.roots().len(), 2);
    let comments = f.comments_of("existing users");
    assert_eq!(comments[1..], [("you".to_owned(), "Why?".to_owned())]);
    assert!(
        f.listed().contains(&"Customer data ✓ accepted".to_owned()),
        "{:?}",
        f.listed()
    );
    f.keys("f");
    assert!(
        f.status().contains("nothing is left to decide"),
        "{}",
        f.status()
    );
}

/// Where nothing can be fixed, as someone's review isn't checked out or
/// there's no agent, `f` on the change says why, with the key that suggests
/// a fix where that can be done, and no key is shown that fixes them all.
#[test]
fn what_cant_be_fixed_isnt_offered_for_all() {
    let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
    let repo = Repo::discover(dir.path()).expect("repo");
    let head = repo.resolve_show("HEAD").expect("a commit").0.to_string();
    let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["HEAD~5..HEAD"], (120, 40));
    described(&mut f.app, DESCRIBED);
    let prepare = (f.app).start_review("test".to_owned(), session(&dir, &head, None));
    said(&mut f.app, prepare, Said::Done(Ok(())));
    f.app.set_comments(dir.path().join("comments.json"));
    f.app.set_head(None);
    f.settle();
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.lacks(" f  ");
    f.keys("gf");
    let status = f.status();
    for says in ["check out PR #7 first", " · F on one suggests a fix to"] {
        assert!(status.contains(says), "{status}");
    }
    assert!(f.app.confirm.is_none());

    let mut f = Fixture::judged();
    f.app.reviewing = Reviewing::default();
    f.app.agent_found = false;
    f.app.listeners.any = false;
    f.app.dirty = true;
    f.lacks("fix them all");
    f.keys("f");
    let status = f.status();
    assert!(status.contains("so no agent can fix it"), "{status}");
    assert!(f.app.confirm.is_none());
}

/// In a decision's pane a click on a key, or on what it does, is the key,
/// and one on a place of its code that's a line opens that place where it
/// is among them. One on the place that's open leaves it so, and one on a
/// line of its code opens that line in the diff. `n` and `N`, the diff's
/// keys for the next change and the one before, go through the places,
/// round from either end.
#[test]
fn a_click_in_a_decisions_pane() {
    const TWO: &str = r#"{"summary":"Flags take a number now.","decisions":[
{"stake":"existing users","says":"A flag above 255 wraps","wrong":"someone turns on what they didn't ask for.","needs":"fix","proof":[{"path":"src/flags.rs","lines":"2"},{"path":"src/main.rs","lines":"5"}]},
{"stake":"API","says":"Every caller has to pass a number now","wrong":"other code doesn't build.","proof":[{"path":"src/main.rs","lines":"5"}]}]}"#;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.answered(id, TWO);
    f.keys("j");
    let in_order = |f: &mut Fixture| {
        let shown = f.screen();
        let at = |place: &str| shown.find(&format!(" src/{place}"));
        assert!(at("flags.rs:2") < at("main.rs:5"), "{shown}");
    };
    f.has("▾ src/flags.rs:2");
    f.has("WHERE IT SHOWS   1 of 2 · n next · N previous");
    f.click_on("▸ src/main.rs:5");
    f.has("▾ src/main.rs:5");
    f.has("▸ src/flags.rs:2");
    f.has("WHERE IT SHOWS   2 of 2");
    in_order(&mut f);
    f.click_on("▾ src/main.rs:5");
    f.has("▾ src/main.rs:5");
    f.click_on("▸ src/flags.rs:2");
    f.has("▾ src/flags.rs:2");
    in_order(&mut f);
    f.keys("n");
    f.has("▾ src/main.rs:5");
    in_order(&mut f);
    f.keys("n");
    f.has("▾ src/flags.rs:2");
    assert!(
        f.status().contains("back to its first place"),
        "{}",
        f.status()
    );
    f.keys("N");
    f.has("▾ src/main.rs:5");
    assert!(
        f.status().contains("on to its last place"),
        "{}",
        f.status()
    );
    f.keys("N");
    f.has("▾ src/flags.rs:2");
    f.click_on("fix it");
    f.has("what should change?");
    f.press(Key::Esc);
    // A line of its code, in the diff.
    f.click_on("alpha(x: u8)");
    assert!(!f.app.overview_shown(), "in the diff");
    let doc = &f.app.doc.document;
    assert_eq!(doc.files()[doc.pos.file].change().path, "src/flags.rs");
    f.press(Key::Backspace);
    f.has("▾ src/flags.rs:2");
    f.click_on(" a  accept");
    assert_eq!(f.listed(), ["API", "Existing users ✓ accepted"]);
    // Under a list that has the page.
    f.app.resize(80, 24);
    f.lacks("▾ src/main.rs:5");
    f.click_on(" a  accept");
    assert_eq!(f.listed(), ["Existing users ✓ accepted", "API ✓ accepted"]);
}

/// Your own work has no author to suggest a fix to, and without an agent
/// nothing can be handed one, nor asked: the keys say why.
#[test]
fn a_key_that_cant_says_why() {
    let mut f = Fixture::judged();
    f.keys("jF");
    let status = f.status();
    assert!(status.contains("there's no author"), "{status}");
    (f.app.find_agent, f.app.agent_found) = (|| false, false);
    f.keys("f");
    let status = f.status();
    assert!(status.contains("no agent can fix it"), "{status}");
    f.lacks(" f  fix it");
    f.keys("A");
    let status = f.status();
    assert!(status.contains("no agent can answer"), "{status}");
    assert_eq!(f.writing(), None);
    f.lacks(" A  ask");
    f.keys("u");
    assert!(f.status().contains("it isn't decided yet"));
    f.keys("ga");
    let status = f.status();
    assert!(status.contains("j goes to the first thing"), "{status}");
    assert_eq!(f.listed(), ["Customer data", "Existing users", "API"]);
}

/// At none left the page says what's next, one key away: the fixes first,
/// then what the change is there for.
#[test]
fn at_none_left_it_says_whats_next() {
    let mut f = Fixture::judged();
    f.keys("jaaa");
    f.lacks("checks");
    assert_eq!(f.stake(), "");
    f.has(" YOUR CALL ");
    f.has("Nothing left to decide");
    f.has("dffy can't say that it's ready: no CI ran on this");
    f.has("open a terminal here to commit it");
    assert_eq!(press(&mut f.app, Key::Enter), Some(Action::OpenTerminal));

    f.keys("jjjufx");
    f.press(Key::Enter);
    f.has("send the fix to your agent");
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    assert!(
        matches!(handoff.what, Handed::Thread(_)),
        "{:?}",
        handoff.what
    );
    assert!(f.app.overview_shown());

    // Accepted, it's to be fixed after all.
    f.keys("juf");
    f.press(Key::Enter);
    f.has("send the 2 fixes to your agent");
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    assert!(
        matches!(&handoff.what, Handed::Threads(roots) if roots.len() == 2),
        "{:?}",
        handoff.what
    );
}

/// A fix says where it goes and that `S` sends it now, the end going first
/// where there's no room; the top of the page counts those waiting, while an
/// agent reads too.
#[test]
fn a_fix_says_how_it_reaches_your_agent() {
    let mut f = Fixture::judged();
    f.lacks("to send");
    f.keys("jf");
    f.press(Key::Enter);
    f.has("1 fix to send · S sends now");
    f.last_decision();
    assert_eq!(f.stake(), "Customer data");
    f.has("○ to be fixed · S sends it now");
    f.lacks("goes to your agent");
    f.app.resize(160, 40);
    f.has("○ to be fixed · goes to your agent once you're done here · S sends it now");
    f.keys("gjfKeep flags under 256");
    f.press(Key::Enter);
    f.has("2 fixes to send · S sends now");
    f.ask();
    f.has(" READING ");
    f.has("2 fixes to send · S sends now");
}

/// `S` sends every fix waiting now, as `enter` does once nothing is left;
/// once they're taken each says by whom and when, in the next viewer too,
/// and `u` says it's too late.
#[test]
fn s_sends_the_fixes_now() {
    let mut f = Fixture::judged();
    f.keys("S");
    let status = f.status();
    assert!(status.contains("no fix waits to be sent"), "{status}");
    f.did_nothing();
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("fKeep flags under 256");
    f.press(Key::Enter);
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over");
    let Handed::Threads(roots) = handoff.what else {
        panic!("{:?}", handoff.what);
    };
    assert_eq!((roots.len(), handoff.to), (2, To::Anyone));
    f.has("2 fixes to send");
    // Threads other than these reaching it say nothing of them.
    for roots in [vec!["another".to_owned()], roots] {
        f.app.event(Event::HandedOff {
            started: Ok("sent 2 threads to claude".to_owned()),
            left: None,
            unmarked: None,
            reached: Some(Reached {
                to: "claude".to_owned(),
                roots,
            }),
        });
        f.settle();
    }
    f.lacks("to send");
    f.last_decision();
    f.sent_to_claude();
    f.keys("u");
    let status = f.status();
    assert!(status.contains("it was sent to claude already"), "{status}");
    f.sent_to_claude();
    assert_eq!(f.threads(), 2);

    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    f.last_decision();
    f.sent_to_claude();
    f.lacks("to send");
}

/// Fixes reaching an agent once the page is closed are sent all the same,
/// in the next viewer too.
#[test]
fn a_fix_is_sent_with_the_page_closed() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over");
    f.press(Key::Esc);
    f.press(Key::Esc);
    assert!(f.app.overview.is_none(), "closed");
    f.reached(handoff.what.roots());
    f.keys(":");
    f.last_decision();
    f.sent_to_claude();
    f.lacks("to send");

    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    f.last_decision();
    f.sent_to_claude();
}

/// `h` in the diff sends every open thread of yours, which counts for the
/// fixes among them, with more to say of them or not.
#[test]
fn sending_your_open_threads_sends_your_fixes() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("fKeep flags under 256");
    f.press(Key::Enter);
    let fixes = [f.root_of("customer data"), f.root_of("existing users")];
    f.press(Key::Esc);
    f.press(Key::Esc);
    f.keys("h");
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    let roots = handoff.what.roots();
    assert_eq!(roots.len(), 2);
    assert!(fixes.iter().all(|fix| roots.contains(fix)), "{roots:?}");
    f.reached(roots);
    f.keys(":");
    f.lacks("to send");
    f.last_decision();
    f.sent_to_claude();
}

impl Fixture {
    /// The threads with these first comments reached claude.
    fn reached(&mut self, roots: Vec<String>) {
        self.app.event(Event::HandedOff {
            started: Ok("sent to claude".to_owned()),
            left: None,
            unmarked: None,
            reached: Some(Reached {
                to: "claude".to_owned(),
                roots,
            }),
        });
        self.settle();
    }

    /// The first comment of the thread the decision at `stake` became.
    fn root_of(&self, stake: &str) -> String {
        use crate::review::groups::decisions::State;
        let overview = self.app.overview.as_ref().expect("open");
        let sheet = overview.sheet.as_ref().expect("said");
        let mut decisions = sheet.decisions.iter();
        let decision = decisions.find(|of| of.stake.eq_ignore_ascii_case(stake));
        match &decision.expect("there").state {
            State::Fixing(root, _) => root.clone(),
            made => panic!("{stake}: {made:?}"),
        }
    }

    /// The decision selected says it was sent to claude, at the hour and
    /// minute it was, which are the machine's.
    fn sent_to_claude(&mut self) {
        let screen = self.screen();
        let said = "● sent to claude · ";
        let at = screen.find(said).expect(&screen) + said.len();
        let digit = u8::is_ascii_digit;
        let time = matches!(
            screen.as_bytes()[at..at + 5],
            [h, hh, b':', m, mm] if [h, hh, m, mm].iter().all(digit)
        );
        assert!(time, "{screen}");
    }
}

/// What an agent said before its run was stopped stays, and is said to be
/// less than it all.
#[test]
fn a_run_that_was_stopped_leaves_what_it_said() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    let said = r#"{"decision":{"stake":"API","says":"It's so","proof":[{"path":"src/main.rs","lines":"5"}]}}"#;
    let heard = Heard::Said(format!("{said}\n"));
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    f.has("IN PARTS  an agent is still reading · 1 decision so far, then the parts · 0s");
    f.keys("x");
    f.settle();
    assert_eq!(f.listed(), ["API"]);
    f.has("1 decision before this can go in");
    f.has("the agent didn't finish");
    f.has("IN PARTS  stopped before the parts were written · R reads it again");
    f.keys("ja");
    f.has("didn't finish reading it.");
}

/// The details are a key away, and so is the way back.
#[test]
fn the_details_are_a_key_away() {
    let mut f = Fixture::judged();
    f.keys("j");
    f.press(Key::Tab);
    f.has("LOOK AT");
    f.lacks(" HOLD ");
    f.keys("a");
    let status = f.status();
    assert!(
        status.contains("tab goes back to what there's to decide"),
        "{status}"
    );
    f.press(Key::Esc);
    f.has(" HOLD ");
    assert_eq!(f.stake(), "Customer data");
}

/// Without an agent the page has what dffy is sure of, whose places show
/// beside it and open, and nothing to decide.
#[test]
fn a_change_not_read_has_what_dffy_is_sure_of() {
    let f = Fixture::commented();
    for (path, text) in [
        (
            "db/migrations/1_add_b.up.sql",
            "alter table a add b text;\n",
        ),
        ("package.json", "{}\n"),
        ("web/package.json", "{\"a\": 1}\n"),
    ] {
        let path = f.dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    let mut f = Fixture::open(f.dir, &[], (140, 40));
    f.keys(":");
    for text in [
        "1 table changed",
        "Dependencies  2 files",
        "Size          +22 -7 in 9 files",
        "whether it works: no CI ran on this",
        "whether it's what you asked for",
        "+ fresh",
    ] {
        f.has(text);
    }
    f.keys("a");
    let status = f.status();
    assert!(
        status.contains("nothing to decide before an agent"),
        "{status}"
    );
    f.keys("jjj");
    f.has("▌ 1 +│ {}");
    f.has("web/package.json");
    // Through its places, and back to where that left.
    f.keys("lj");
    f.has("{\"a\": 1}");
    f.press(Key::Enter);
    assert_eq!(f.app.doc.landed(), None);
    f.has("web/package.json · +1");
    f.press(Key::Backspace);
    f.has("{\"a\": 1}");
    f.keys("hk");
    f.has("▌ 1 +│ alter table a add b text;");
}

/// How long it has been shows while an agent reads, and once it says
/// nothing for a while, for how long.
#[test]
fn a_run_says_how_long_it_has_been() {
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.said(id, AgentSaid::Progress("thinking…".to_owned()));
    f.has("READING    thinking…");
    f.has("an agent is reading it · decisions first, then the parts · 0s of a few minutes");
    assert!(f.app.deadline().is_some());
    let clock = f.app.read_for.as_mut().expect("it runs");
    clock.started -= Duration::from_secs(192);
    clock.heard -= Duration::from_secs(125);
    f.app.event(Event::Tick);
    f.has("then parts · 3m 12s of a few minutes · nothing heard for 2m");
    f.has(" x  stops it");
    f.said(id, AgentSaid::Progress("reading…".to_owned()));
    f.lacks("nothing heard");
    f.has("reading…");
}

/// What an agent raises shows as it reads, over what dffy is sure of, with
/// nothing moved that's selected, and it's all in order at the end.
#[test]
fn decisions_come_as_the_agent_reads() {
    use crate::plugin::agent::Heard;
    let decision = |stake: &str, lines: &str| {
        format!(
            r#"{{"decision":{{"stake":"{stake}","says":"It's so","proof":[{{"path":"src/main.rs","lines":"{lines}"}}]}}}}"#
        ) + "\n"
    };
    let (api, data) = (decision("API", "5"), decision("customer data", "6"));
    let f = Fixture::commented();
    std::fs::write(f.dir.path().join("go.mod"), "module m\n").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    f.keys("jj");
    let fact = "▸ Dependencies  1 file  go.mod";
    f.has(fact);
    let id = f.ask();
    let hear = |f: &mut Fixture, words: &str| {
        let heard = Heard::Said(words.to_owned());
        f.app.event(Event::AgentHeard { id, heard });
        f.settle();
    };
    f.has("▸ IN PARTS  an agent is reading it");
    f.keys("jj");
    f.has(fact);
    hear(&mut f, &api);
    f.has("1 decision so far");
    assert_eq!(f.listed(), ["API"]);
    f.has(fact);
    f.keys("g");
    f.lacks(fact);
    f.has("  Dependencies  1 file  go.mod");
    f.keys("jja");
    hear(&mut f, &data);
    assert_eq!(f.listed(), ["API ✓ accepted", "Customer data"]);
    f.keys("jjj");
    assert_eq!(f.stake(), "Customer data");
    f.answered(id, "{\"done\":true}");
    f.has("1 decision before this can go in");
    assert_eq!(f.listed(), ["Customer data", "API ✓ accepted"]);
    assert_eq!(f.stake(), "Customer data");

    // Those are none of another read's.
    f.ask();
    f.has("an agent is reading it · decisions first");
    f.lacks("so far");
}

/// What the change is comes long before the rest. Until that does, the page
/// says under it what's to come and how long such a run took before, and
/// opened again after a run was left there, that it's to be read again.
#[test]
fn a_sentence_alone_is_not_the_whole_answer() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.answered(id, r#"{"summary":"It counts.","done":true}"#);
    f.edit("src/more.rs", "fn more() {}\n");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    let id = f.ask();
    let heard = Heard::Said("{\"summary\":\"It counts more.\"}\n".to_owned());
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    f.has("It counts more.");
    f.has("IN PARTS  an agent is still reading · decisions first, then the parts · 0s of about 1m");
    // Longer than the one before took.
    f.app.read_for.as_mut().expect("it runs").started -= Duration::from_secs(192);
    f.app.event(Event::Tick);
    f.has("then the parts · 3m 12s     x  stops it");
    f.app.leave_run();
    f.settle();
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    f.has("It counts more.");
    f.has("IN PARTS  stopped before the parts were written · R reads it again");
}

/// Under the decisions is what dffy is sure of, which `j` goes into from
/// the last decision. `esc` on either selects the change itself, whose pane
/// has the map, as `k` from the first decision does, and `esc` again leaves
/// the page.
#[test]
fn esc_goes_back_to_the_map() {
    let f = Fixture::commented();
    std::fs::write(f.dir.path().join("go.mod"), "module m\n").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    let on_change = |f: &mut Fixture| f.app.overview.as_mut().expect("open").page().on_change();
    f.has("MAP ");
    f.has("  Dependencies  1 file  go.mod");
    f.keys("j");
    assert_eq!(f.stake(), "Customer data");
    f.lacks("MAP ");
    f.has(" esc  map");
    assert!(f.status().contains("esc map"), "{}", f.status());
    f.press(Key::Esc);
    assert!(on_change(&mut f));
    f.has("MAP ");
    assert!(f.status().contains("esc back"), "{}", f.status());
    f.keys("jk");
    assert!(on_change(&mut f));
    f.keys("jjj");
    assert_eq!(f.stake(), "API");
    f.keys("jj");
    assert!(f.stake().is_empty() && !on_change(&mut f));
    f.has("▸ Dependencies  1 file  go.mod");
    assert!(f.status().contains("esc map"), "{}", f.status());
    f.press(Key::Esc);
    assert!(on_change(&mut f));
    f.lacks("▸ Dependencies");
    f.has("MAP ");
    f.press(Key::Esc);
    assert!(!f.app.overview_shown());
}

/// What the review's CI says is a fact before an agent reads the change,
/// and once the headline says it, it's there alone.
#[test]
fn the_ci_is_said_once() {
    let mut f = Fixture::with_ci();
    f.keys(":");
    let ci = |f: &mut Fixture| f.screen().matches("✓ passed").count();
    assert_eq!(ci(&mut f), 1, "{}", f.screen());
    f.has("  CI  ");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("SURE");
    f.has("CI ✓ passed");
    assert_eq!(ci(&mut f), 1, "{}", f.screen());
}

/// Answers that there's nothing to decide.
const READY: &str = r#"{"summary":"Flags take a number now.","decisions":[]}"#;

impl Fixture {
    /// The page, nothing to decide on it, of a review whose CI passed.
    fn ready() -> Self {
        let mut f = Self::with_ci();
        f.keys(":");
        let id = f.ask();
        f.answered(id, READY);
        f.has("Nothing left to decide");
        f.has("CI ✓ ");
        f
    }

    /// Of a review whose host says how its checks went, with a comments
    /// file.
    fn on_review() -> Self {
        let mut f = Self::commented();
        f.review_with_checks();
        f
    }

    /// Shows a review whose host says how its checks went.
    pub(super) fn review_with_checks(&mut self) {
        let dir = std::rc::Rc::clone(&self.dir);
        let prepare = (self.app).start_review("test".to_owned(), session(&dir, HEAD, None));
        said(&mut self.app, prepare, Said::Done(Ok(())));
        let offers = r#"{"capabilities":{"checks":true},"#;
        described(&mut self.app, &DESCRIBED.replacen('{', offers, 1));
        self.settle();
    }

    /// [`Fixture::on_review`], its CI passed.
    fn with_ci() -> Self {
        let mut f = Self::on_review();
        f.ci(CheckState::Passed);
        f
    }

    /// The review's one check, `build`, came to `state`.
    pub(super) fn ci(&mut self, state: CheckState) {
        use crate::plugin::review::{HostCheck, HostChecks, Push};
        self.app.watched_checks();
        let build = HostCheck {
            name: "build".to_owned(),
            state,
            required: true,
            reason: None,
            url: None,
        };
        let checks = HostChecks {
            head: HEAD.to_owned(),
            checks: vec![build],
            unread: None,
            merge: None,
        };
        self.app.event(Event::ReviewPush(Push::Checks {
            id: "7".to_owned(),
            said: Ok(checks),
        }));
        self.settle();
    }
}

/// A change is ready only once its review's CI passed: with none, nothing
/// left to decide is the user's call.
#[test]
fn only_a_change_whose_ci_passed_is_ready() {
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.answered(id, READY);
    f.has(" YOUR CALL ");
    f.has("dffy can't say that it's ready: no CI ran on this");

    let mut f = Fixture::on_review();
    f.keys(":");
    let id = f.ask();
    f.answered(id, READY);
    f.ci(CheckState::Failed);
    f.has(" FAILING ");
    f.ci(CheckState::Passed);
    f.lacks("no CI ran on this");
    f.has("CI ✓ ");
}

/// It's ready once nothing's left, the CI passes and an agent read all of
/// the code, what it wasn't sent too, and else what wasn't read is said at
/// the top and on the map, under it for the part selected.
#[test]
fn it_is_ready_once_all_of_it_was_read() {
    use crate::plugin::agent::Heard;
    for all in [true, false] {
        let f = Fixture::new();
        let more = f.dir.path().join("src/fresh/more.rs");
        let wide = format!("pub fn on() {{}}\n// {}\n", "x".repeat(3000));
        std::fs::write(more, wide).expect("write");
        let mut f = Fixture::open(f.dir, &[], (120, 40));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.review_with_checks();
        f.ci(CheckState::Passed);
        f.keys(":");
        let id = f.ask();
        let files = all.then(|| "src/fresh/more.rs".to_owned());
        for id in [id, super::summary::twin(id)] {
            let heard = Heard::Read(Some(files.iter().cloned().collect()));
            f.app.event(Event::AgentHeard { id, heard });
        }
        f.answered(id, READY);
        f.has("Nothing left to decide");
        f.has("read it twice · nothing raised");
        let shown = f.screen();
        assert_eq!(shown.matches("4 files in the prompt").count(), 1, "{shown}");
        if all {
            f.has(" READY ");
            f.has("4 files in the prompt · 1 more opened");
            f.lacks("not read");
            f.app.resize(160, 40);
            f.has("4 files in the prompt · 1 more opened · 1 doc left out");
        } else {
            f.has(" YOUR CALL ");
            f.has("didn't see the agent open 1");
            f.lacks("1 file not read");
            f.keys("l");
            f.press(Key::Right);
            f.has("new · 1 file not read");
            f.app.resize(160, 40);
            f.has("4 files in the prompt · 1 not read · 1 doc left out");
        }
    }
}

/// On a review `c` makes a decision a question to its author, which is
/// posted once nothing's left.
#[test]
fn a_decision_is_asked_of_the_author() {
    let mut f = Fixture::commented();
    let dir = std::rc::Rc::clone(&f.dir);
    let prepare = (f.app).start_review("test".to_owned(), session(&dir, HEAD, None));
    said(&mut f.app, prepare, Said::Done(Ok(())));
    described(&mut f.app, DESCRIBED);
    f.settle();
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.keys("jj");
    f.has(" c  author");
    let drafts = |f: &Fixture| f.app.comments.as_ref().expect("there").counts().0;
    f.keys("c");
    f.press(Key::Enter);
    f.has("2 decisions before this can go in");
    assert_eq!(drafts(&f), 1);
    f.last_decision();
    f.has("○ asked the author · draft, not posted yet");
    f.keys("u");
    f.has("3 decisions before this can go in");
    assert_eq!(drafts(&f), 0);
    f.keys("c");
    f.press(Key::Enter);
    f.keys("aa");
    f.has("Nothing left to decide: post your 1 question");
    // Which isn't to approve it.
    let (plan, _) = plugin_run(press(&mut f.app, Key::Enter));
    said(&mut f.app, plan, Said::Done(Ok(())));
    f.has("( ) a  approve");
}

impl Fixture {
    /// The page of a review, read by an agent.
    fn reviewed() -> Self {
        let mut f = Self::commented();
        let dir = std::rc::Rc::clone(&f.dir);
        let prepare = (f.app).start_review("test".to_owned(), session(&dir, HEAD, None));
        said(&mut f.app, prepare, Said::Done(Ok(())));
        described(&mut f.app, DESCRIBED);
        f.settle();
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f
    }

    /// The threads in the comments file.
    pub(super) fn threads(&self) -> usize {
        self.app.comments.as_ref().expect("there").counts().0
    }
}

/// With nothing left but something that keeps it from being ready, what's
/// next isn't to approve.
#[test]
fn only_a_ready_change_is_approved() {
    let mut f = Fixture::reviewed();
    f.keys("jaaa");
    f.has(" YOUR CALL ");
    f.has("Nothing left to decide: post your review");
    let (plan, _) = plugin_run(press(&mut f.app, Key::Enter));
    said(&mut f.app, plan, Said::Done(Ok(())));
    f.has("( ) a  approve");
}

/// A review that only waits for the user's is ready, and says what it waits
/// for. One that waits for more isn't.
#[test]
fn a_review_that_waits_for_the_user_is_ready() {
    use crate::plugin::agent::Heard;
    use crate::plugin::review::{HostCheck, HostChecks, Merge, Push, Unmerged};
    let reason = |words: &str, review| Unmerged {
        words: words.to_owned(),
        review,
    };
    for (more, ready) in [(None, true), (Some("it's a draft"), false)] {
        let mut f = Fixture::commented();
        let dir = std::rc::Rc::clone(&f.dir);
        let prepare = (f.app).start_review("test".to_owned(), session(&dir, HEAD, None));
        said(&mut f.app, prepare, Said::Done(Ok(())));
        let offers = r#"{"capabilities":{"checks":true},"#;
        described(&mut f.app, &DESCRIBED.replacen('{', offers, 1));
        f.settle();
        f.keys(":");
        let id = f.ask();
        let read = FILES.map(|(path, ..)| path.to_owned()).to_vec();
        let heard = Heard::Read(Some(read));
        f.app.event(Event::AgentHeard { id, heard });
        f.answered(id, READY);
        f.app.watched_checks();
        let mut why = vec![reason("it needs an approving review", true)];
        why.extend(more.map(|more| reason(more, false)));
        let passed = HostCheck {
            name: "build".to_owned(),
            state: CheckState::Passed,
            required: true,
            reason: None,
            url: None,
        };
        let checks = HostChecks {
            head: HEAD.to_owned(),
            checks: vec![passed],
            unread: None,
            merge: Some(Merge { can: false, why }),
        };
        f.app.event(Event::ReviewPush(Push::Checks {
            id: "7".to_owned(),
            said: Ok(checks),
        }));
        f.settle();
        f.app.resize(160, 40);
        if ready {
            f.has(" READY ");
            f.has("waits for your approval");
            f.has("approve the review");
        } else {
            f.has(" YOUR CALL ");
            f.has("it's ready: can't be merged: it's a draft.");
            f.lacks("your approval");
        }
    }
}

/// What the author would be asked shows before it's drafted, and `c` opens
/// it in a box to say otherwise, on a page with no room for it too: what's
/// in the box is the draft, and an empty one is none.
#[test]
fn what_the_author_is_asked_is_yours_to_edit() {
    let mut f = Fixture::reviewed();
    f.keys("jj");
    let asks = "A flag above 255 wraps. Is that meant?";
    f.has(&format!("c asks: {asks}"));
    f.app.resize(80, 22);
    f.lacks(asks);
    f.keys("c");
    let question = format!("{asks} If it isn't: someone turns on what they didn't ask for.");
    assert_eq!(f.writing(), Some(question));
    f.has("what to ask the author?");
    f.has("enter drafts it to the author");
    f.has(asks);
    f.press(Key::Esc);
    assert_eq!((f.threads(), f.writing()), (0, None));
    f.keys("c");
    f.ctrl('u');
    f.press(Key::Enter);
    assert!(
        f.status().contains("nothing written; nothing kept"),
        "{}",
        f.status()
    );
    assert_eq!((f.threads(), f.writing()), (0, None));
    f.keys("c");
    f.ctrl('u');
    f.keys("Up to 255, or more?");
    f.press(Key::Enter);
    assert_eq!(f.threads(), 1);
    let asked = ("you".to_owned(), "Up to 255, or more?".to_owned());
    assert_eq!(f.thread_of("existing users"), asked);
}

/// A draft to the author shows in its decision's pane, all of it, with where
/// it stands in words that don't pass for a key, and `e` opens it to edit,
/// as on a thread: `enter` saves the edit to the same draft, and `esc`
/// leaves it as it was. `c` only adds, so it says `e` is for that. `u` still
/// takes it back.
#[test]
fn your_draft_to_the_author_is_yours_to_edit() {
    let mut f = Fixture::reviewed();
    f.keys("jjc");
    f.ctrl('u');
    f.keys("Up to 255, or more?");
    f.press(Key::Enter);
    f.last_decision();
    assert_eq!(f.stake(), "Existing users");
    f.has("your question to the author: Up to 255, or more?");
    f.has("○ asked the author · draft, not posted yet");
    f.lacks("? asked");
    f.has(" e  edit your question");
    f.has(" u  undo");
    f.lacks(" c  ");
    f.keys("c");
    assert_eq!(f.writing(), None);
    let status = f.status();
    assert!(
        status.contains("it's your draft, not posted yet: e edits it"),
        "{status}"
    );
    f.keys("e");
    assert_eq!(f.writing().as_deref(), Some("Up to 255, or more?"));
    f.has("enter saves your edit · esc keeps it as it was");
    f.press(Key::Esc);
    let asked = |text: &str| ("you".to_owned(), text.to_owned());
    assert_eq!(f.thread_of("existing users"), asked("Up to 255, or more?"));
    f.keys("e");
    f.ctrl('u');
    f.keys("Up to 65535?");
    f.press(Key::Enter);
    assert_eq!(f.writing(), None);
    assert_eq!(f.threads(), 1);
    assert_eq!(f.comments_of("existing users"), [asked("Up to 65535?")]);
    f.has("your question to the author: Up to 65535?");
    f.keys("u");
    assert_eq!(f.threads(), 0);
}

/// Once your draft to the author is posted, `c` adds a reply to it in a
/// draft, and the box and the key say so: what's posted is the host's.
#[test]
fn a_posted_question_gets_a_reply() {
    let mut f = Fixture::reviewed();
    f.keys("jjc");
    f.press(Key::Enter);
    f.last_decision();
    let root = f.root_of_any("existing users");
    let posted = Op::Set {
        target: Target::Id(root),
        change: Box::new(Change {
            reference: Some(Some("r1".to_owned())),
            ..Change::default()
        }),
    };
    f.app
        .write_comments(vec![posted], "posted")
        .expect("written");
    f.settle();
    f.has("● asked the author · posted");
    f.has(" c  reply to the author");
    f.lacks(" u  undo");
    f.lacks(" e  ");
    f.keys("c");
    assert_eq!(f.writing().as_deref(), Some(""));
    f.has("enter adds a reply to what you posted · it posts with your review");
    f.keys("Any news?");
    f.press(Key::Enter);
    let said = f.comments_of("existing users");
    let texts: Vec<&str> = said.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts[1..], ["Any news?"], "{said:?}");
    assert!(texts[0].starts_with("A flag above 255 wraps"), "{said:?}");
}

/// A comment on your own work shows in its decision's pane, and `e` opens
/// it to edit, the same comment changed, not another; `c` adds another to its
/// thread, and the pane shows both. `u` takes back the last one, and while
/// any is left the list says so and `f` for all leaves it out.
#[test]
fn your_comment_is_yours_to_edit() {
    let mut f = Fixture::judged();
    f.keys("jcCheck the old data");
    f.press(Key::Enter);
    f.has("your comment: Check the old data");
    let chips = f.chips();
    assert!(
        chips.contains(&"e edit your comment".to_owned()),
        "{chips:?}"
    );
    assert!(chips.contains(&"c comment".to_owned()), "{chips:?}");
    f.keys("e");
    assert_eq!(f.writing().as_deref(), Some("Check the old data"));
    f.has("enter saves your edit · esc keeps it as it was");
    f.ctrl('u');
    f.keys("Check the old rows");
    f.press(Key::Enter);
    assert!(f.status().contains("your edit is saved"), "{}", f.status());
    f.has("your comment: Check the old rows");
    let [thread] = &all_threads(&f)[..] else {
        panic!("{:?}", all_threads(&f));
    };
    let texts: Vec<&str> = thread.iter().map(|(_, text, _)| text.as_str()).collect();
    assert_eq!(texts[1..], ["Check the old rows"]);
    f.keys("cAnd the new ones");
    f.press(Key::Enter);
    assert_eq!(all_threads(&f).len(), 1);
    f.has("your comment: Check the old rows");
    f.has("your comment: And the new ones");
    f.keys("u");
    f.lacks("And the new ones");
    f.has("your comment: Check the old rows");
    f.has("commented");
    f.keys("gf");
    f.has("the 2 you said nothing of?");
    f.press(Key::Esc);
    f.keys("ju");
    assert_eq!(all_threads(&f).len(), 0);
    f.lacks("commented");
}

/// A fix that waits to be sent shows your words, and `e` opens them to
/// edit, which `S` sends as edited. Once it's sent, there's nothing of yours
/// to edit, and `f` adds a follow-up in its thread, which waits for the
/// next `S`.
#[test]
fn your_fix_is_yours_to_edit_and_follow_up() {
    let mut f = Fixture::judged();
    f.keys("jfKeep the old data");
    f.press(Key::Enter);
    f.last_decision();
    assert_eq!(f.stake(), "Customer data");
    f.has("your fix for your agent: Keep the old data");
    f.has(" e  edit your fix");
    f.keys("e");
    assert_eq!(f.writing().as_deref(), Some("Keep the old data"));
    f.ctrl('u');
    f.keys("Keep the old rows");
    f.press(Key::Enter);
    f.has("your fix for your agent: Keep the old rows");
    assert_eq!(f.threads(), 1);
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over");
    let roots = handoff.what.roots();
    let prompt = match f.app.root_prompt(&roots[0], None, false) {
        Some(Ok(made)) => made.text,
        other => panic!("{:?}", other.map(|made| made.map(|of| of.text))),
    };
    assert!(prompt.contains("you:\n  Keep the old rows\n"), "{prompt}");
    assert!(!prompt.contains("old data"), "{prompt}");
    f.reached(roots.clone());
    f.last_decision();
    f.sent_to_claude();
    f.has("your fix for claude: Keep the old rows");
    f.has(" f  add a follow-up");
    f.lacks(" u  undo");
    f.lacks(" e  ");
    f.keys("f");
    assert_eq!(f.writing().as_deref(), Some(""));
    f.has("enter adds it to the fix as a follow-up · S sends it");
    f.keys("And the tests");
    f.press(Key::Enter);
    let texts: Vec<String> = f
        .comments_of("customer data")
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert_eq!(texts[1..], ["Keep the old rows", "And the tests"]);
    f.has("1 fix to send · S sends now");
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over again");
    assert_eq!(handoff.what.roots(), roots);
}

/// What you wrote that hasn't left your machine, `u` removes, and so does
/// its edit saved empty: your comment, the last of several, and your draft.
#[test]
fn what_you_wrote_is_removed_by_u_or_an_empty_edit() {
    let mut f = Fixture::judged();
    f.keys("jcCheck the old data");
    f.press(Key::Enter);
    f.keys("cAnd the new");
    f.press(Key::Enter);
    assert!(
        f.chips().contains(&"u remove your comment".to_owned()),
        "{:?}",
        f.chips()
    );
    f.keys("u");
    let status = f.status();
    assert!(status.contains("your last comment removed"), "{status}");
    let [thread] = &all_threads(&f)[..] else {
        panic!("{:?}", all_threads(&f));
    };
    assert_eq!(thread[1].1, "Check the old data", "the last one went");
    // Saved empty, the edit is `u`.
    f.keys("cOne more");
    f.press(Key::Enter);
    f.keys("e");
    f.ctrl('u');
    f.keys("   ");
    f.press(Key::Enter);
    assert!(
        f.status().contains("your last comment removed"),
        "{}",
        f.status()
    );
    assert_eq!(all_threads(&f).len(), 1);

    let mut f = Fixture::reviewed();
    f.keys("jjc");
    f.press(Key::Enter);
    f.last_decision();
    f.keys("e");
    f.ctrl('u');
    f.press(Key::Enter);
    assert!(
        f.status().contains("your question removed"),
        "{}",
        f.status()
    );
    assert_eq!(f.threads(), 0);
}

/// A follow-up to a fix that was handed over waits to be handed over, and
/// `u` removes only it: never what was handed over, which the agent may be
/// at work on, a fix with nothing more to say of it too.
#[test]
fn undo_after_a_follow_up_keeps_what_was_sent() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("S");
    let roots = f.app.take_handoff().expect("handed over").what.roots();
    f.reached(roots);
    f.last_decision();
    f.sent_to_claude();
    f.keys("fAnd the tests");
    f.press(Key::Enter);
    f.has("1 fix to send · S sends now");
    let chips = f.chips();
    assert!(
        chips.contains(&"u remove your follow-up".to_owned()),
        "{chips:?}"
    );
    f.keys("u");
    assert!(
        f.status().contains("your follow-up removed"),
        "{}",
        f.status()
    );
    let said = f.comments_of("customer data");
    assert_eq!(said.len(), 2, "what was sent stays: {said:?}");
    f.lacks("to send");
    f.sent_to_claude();
    f.lacks(" u  ");
    f.keys("u");
    assert!(
        f.status().contains("it was sent to claude already"),
        "{}",
        f.status()
    );
    assert_eq!(f.comments_of("customer data").len(), 2);
}

/// A follow-up to a fix whose thread was resolved opens it again, so `S`
/// sends it as it says.
#[test]
fn a_follow_up_on_a_resolved_fix_opens_it_again() {
    let mut f = Fixture::judged();
    f.keys("jfKeep it");
    f.press(Key::Enter);
    f.keys("S");
    let roots = f.app.take_handoff().expect("handed over").what.roots();
    f.reached(roots.clone());
    let resolve = Op::Set {
        target: Target::Id(roots[0].clone()),
        change: Box::new(Change {
            resolved: Some(true),
            ..Change::default()
        }),
    };
    f.app
        .write_comments(vec![resolve], "resolved")
        .expect("written");
    f.settle();
    f.last_decision();
    f.keys("fAnd the tests");
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains("its thread is open again"), "{status}");
    let comments = f.app.comments.as_ref().expect("there");
    assert!(!comments.thread(&roots[0])[0].resolved);
    f.has("1 fix to send · S sends now");
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over again");
    assert_eq!(handoff.what.roots(), roots);
}

/// Every key that acts on the decision selected is in its pane, whatever it
/// stands at, and no key there that doesn't: what each state's keys say is
/// what pressing them does.
#[test]
fn a_decisions_keys_are_what_acts_on_it() {
    // Each with whether it's on a review, and the keys that make it so.
    let states = [
        ("open", false, "j"),
        ("open with your comment", false, "jcCheck it\n"),
        ("accepted", false, "jaG"),
        ("to be fixed", false, "jf\nG"),
        ("sent", false, "jf\n⇒G"),
        ("open on a review", true, "jj"),
        ("asked of the author", true, "jjc\nG"),
        ("posted to the author", true, "jjc\nG✓"),
        ("suggested to the author", true, "jjFKeep it\nG"),
        ("open on your own review", true, "♦jj"),
        ("asked on your own review", true, "jjc\n♦G"),
    ];
    for (state, review, keys) in states {
        for key in ['a', 'f', 'c', 'e', 'A', 'F', 'u'] {
            let mut f = if review {
                Fixture::reviewed()
            } else {
                Fixture::judged()
            };
            for c in keys.chars() {
                match c {
                    '\n' => f.press(Key::Enter),
                    'G' => f.last_decision(),
                    // The fixes waiting are sent, and reach claude.
                    '⇒' => {
                        f.keys("S");
                        let handoff = f.app.take_handoff().expect("handed over");
                        f.reached(handoff.what.roots());
                    }
                    // What the decision selected became is posted.
                    '✓' => {
                        let stake = f.stake();
                        let root = f.root_of_any(&stake);
                        let posted = Op::Set {
                            target: Target::Id(root),
                            change: Box::new(Change {
                                reference: Some(Some("r1".to_owned())),
                                ..Change::default()
                            }),
                        };
                        f.app
                            .write_comments(vec![posted], "posted")
                            .expect("written");
                        f.settle();
                    }
                    // The review is the user's own.
                    '♦' => {
                        f.app
                            .reviewing
                            .mode
                            .as_mut()
                            .expect("a review")
                            .session
                            .yours = true;
                        f.app.dirty = true;
                    }
                    c => f.keys(&c.to_string()),
                }
            }
            f.app.take_agent_work();
            let stake = f.stake();
            let page = f.app.overview.as_mut().expect("open").page();
            let decision = page.decision().expect("selected").clone();
            let shown =
                (decision.keys.iter()).any(|chip| chip.works && chip.key == key.to_string());
            let before = (f.listed(), all_threads(&f), f.writing());
            f.keys(&key.to_string());
            let (asks, _) = f.app.take_agent_work();
            let acted = before != (f.listed(), all_threads(&f), f.writing())
                || !asks.is_empty()
                || f.app.take_handoff().is_some();
            assert_eq!(
                shown,
                acted,
                "{state}, {stake}, {key}: {:?}\n{}",
                decision.keys,
                f.status()
            );
        }
    }
}

/// A key is for the decision that was on screen: not for the one that's in
/// its place once the agent took it back, nor for it saying something else.
#[test]
fn a_key_is_for_what_was_on_screen() {
    use crate::plugin::agent::Heard;
    let one = |stake: &str, says: &str, lines: &str| {
        let proof = format!(r#"{{"path":"src/main.rs","lines":"{lines}"}}"#);
        format!(r#"{{"decision":{{"stake":"{stake}","says":"{says}","proof":[{proof}]}}}}"#) + "\n"
    };
    for (heard, status) in [
        (
            "{\"drop\":\"API\"}\n".to_owned(),
            "that's for something to decide: select one first",
        ),
        (one("API", "It deletes all", "5"), "that changed just now"),
    ] {
        let mut f = Fixture::commented();
        f.keys(":");
        let id = f.ask();
        let hear = |f: &mut Fixture, words: String| {
            let heard = Heard::Said(words);
            f.app.event(Event::AgentHeard { id, heard });
        };
        hear(&mut f, one("API", "It's so", "5"));
        hear(&mut f, one("cost", "It costs", "6"));
        f.settle();
        f.keys("j");
        assert_eq!(f.stake(), "API");
        hear(&mut f, heard);
        // Given to the page before it's drawn, as by another key.
        f.app.sync_deciding();
        typed_ahead(&mut f.app, Key::Char('a'));
        f.settle();
        assert!(f.status().contains(status), "{}", f.status());
        assert!(f.listed().iter().all(|of| !of.contains("accepted")));
    }
}

/// While what was decided is being kept, nothing's said to be left, nor
/// that it's ready.
#[test]
fn what_is_being_kept_isnt_left() {
    let mut f = Fixture::judged();
    f.keys("jaa");
    for key in [Key::Char('f'), Key::Char('x'), Key::Enter] {
        assert_eq!(press(&mut f.app, key), None);
    }
    f.has(" YOUR CALL ");
    f.lacks("0 decisions");
    f.settle();
    f.has("send the fix to your agent");
}

/// A viewer that ends as a thread is being started keeps it once.
#[test]
fn a_quick_quit_starts_a_thread_once() {
    let mut f = Fixture::judged();
    f.keys("j");
    // The second needs words: only the user can say what to do of it.
    for key in [
        Key::Char('f'),
        Key::Enter,
        Key::Char('f'),
        Key::Char('x'),
        Key::Enter,
    ] {
        assert_eq!(press(&mut f.app, key), None);
    }
    let kept: Vec<Event> = f.work();
    assert!(kept.iter().any(|event| matches!(event, Event::Decided(_))));
    let unkept = crate::tui::keep_left(&mut f.app, kept, Some(&f.repo), false);
    assert_eq!(unkept, [""; 0]);
    let file = f.app.comments.as_ref().expect("there").file().to_owned();
    let kept = review::read(&file).expect("reads");
    let roots = kept.comments.iter().filter(|of| of.in_reply_to.is_none());
    let threads: Vec<&str> = roots.map(|of| of.text.as_str()).collect();
    assert_eq!(threads.len(), 2, "one each: {threads:?}");
}

/// A change that isn't checked out isn't an agent's to fix: it'd be in a
/// tree without that code. One that is, is, whether the agent or only you
/// can say what to do.
#[test]
fn what_isnt_checked_out_isnt_fixed() {
    let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
    for (range, fixes) in [("HEAD~6..HEAD~1", false), ("HEAD~5..HEAD", true)] {
        let mut f = Fixture::open(std::rc::Rc::clone(&dir), &[range], (120, 40));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.app.set_head_tree(f.repo.head_tree().ok());
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f.keys("jj");
        assert_eq!(f.stake(), "Existing users", "{}", f.screen());
        let says = f.screen().contains(" f  fix");
        assert_eq!(says, fixes, "{range}");
        f.keys("kf");
        assert_eq!(f.writing().is_some(), fixes, "{range}: {}", f.status());
        assert_eq!(f.status().contains("isn't checked out"), !fixes, "{range}");
        if fixes {
            f.press(Key::Enter);
        }
        assert_eq!(f.threads(), usize::from(fixes), "{range}: {}", f.status());
    }
}

/// On a review no agent can fix here, `F` opens a box for what should
/// change, and an agent that reads nothing of the working tree writes the
/// change: a draft of yours on the decision's code, your words first and
/// its lines as the suggestion, that posts with your review. A change that
/// isn't one of those lines isn't put in, and the draft says so.
#[test]
fn a_fix_is_suggested_on_a_review() {
    use crate::plugin::agent::{Answer, Cwd, Request};
    for (lines, suggested) in [("fn alpha(x: u16) {}", true), ("fn alpha(x: u8) {}", false)] {
        let mut f = Fixture::reviewed();
        f.keys("jj");
        assert_eq!(f.stake(), "Existing users");
        f.has(" F  suggest");
        f.keys("F");
        f.has("what should change?");
        f.press(Key::Enter);
        assert!(
            f.status().contains("nothing written; nothing kept"),
            "{}",
            f.status()
        );
        f.keys("FKeep flags under 256");
        f.press(Key::Enter);
        let (asks, _) = f.app.take_agent_work();
        let [(id, Request::Ask { prompt, .. }, cwd)] = asks.as_slice() else {
            panic!("one ask: {asks:?}");
        };
        assert_eq!(*cwd, Cwd::Empty, "nothing of the working tree");
        assert!(prompt.contains("```suggestion"), "{prompt}");
        assert!(prompt.contains("Keep flags under 256"), "{prompt}");
        let answer = Answer {
            text: String::new(),
            suggestion: Some(lines.to_owned()),
        };
        let said = AgentSaid::Answered(Ok(answer));
        f.app.event(Event::Agent { id: *id, said });
        f.settle();
        let root = {
            use crate::review::groups::decisions::State;
            let sheet = f.app.overview.as_ref().and_then(|o| o.sheet.as_ref());
            let mut decisions = sheet.expect("said").decisions.iter();
            let decision = decisions.find(|of| of.stake == "existing users");
            match &decision.expect("there").state {
                State::Asked(root) => root.clone(),
                made => panic!("{made:?}"),
            }
        };
        let comments = f.app.comments.as_ref().expect("there");
        let draft = *comments.thread(&root).first().expect("the draft");
        assert_eq!(draft.author, "", "yours");
        assert_eq!(draft.reference, None, "not posted");
        if suggested {
            assert_eq!(draft.text, "Keep flags under 256");
            assert_eq!(draft.suggestion.as_deref(), Some(lines));
        } else {
            assert!(draft.text.contains("didn't apply"), "{}", draft.text);
            assert_eq!(draft.suggestion, None);
        }
        f.last_decision();
        f.has("○ suggested a fix to the author · draft, not posted yet");
        if suggested {
            f.has("your suggestion to the author: Keep flags under 256");
        }
    }
    // Where an agent can fix it in the working tree, that's the key.
    let mut f = Fixture::judged();
    f.keys("jj");
    f.lacks(" F  suggest");
    f.keys("F");
    assert!(f.status().contains("there's no author"), "{}", f.status());
}

/// A review whose head is what's checked out is fixed in the working tree,
/// as a branch is. Of a checkout behind or ahead of the review's head, the
/// key says so instead.
#[test]
fn a_review_at_the_checkout_is_fixed_there() {
    let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
    let commit = |rev: &str| {
        let repo = Repo::discover(dir.path()).expect("repo");
        let (id, _) = repo.resolve_show(rev).expect("a commit");
        id.to_string()
    };
    let (head, before) = (commit("HEAD"), commit("HEAD~1"));
    let ahead = "the checkout is ahead of review 7: push, or p updates the review";
    for (checked_out, review, says) in [
        (Some(&head), &head, None),
        (Some(&head), &before, Some(ahead)),
        (
            Some(&before),
            &head,
            Some("the checkout is behind review 7: pull first"),
        ),
        // HEAD not read yet.
        (None, &head, Some("check out review 7 first")),
    ] {
        let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["HEAD~5..HEAD"], (120, 40));
        let prepare = (f.app).start_review("test".to_owned(), session(&dir, review, None));
        said(&mut f.app, prepare, Said::Done(Ok(())));
        described(&mut f.app, DESCRIBED);
        f.app.set_comments(dir.path().join("comments.json"));
        f.app.set_head(checked_out.cloned());
        f.settle();
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f.keys("jj");
        assert_eq!(f.stake(), "Existing users", "{}", f.screen());
        let fixes = f.screen().contains(" f  fix");
        assert_eq!(fixes, says.is_none(), "{says:?}: {}", f.screen());
        f.keys("f");
        assert_eq!(f.writing().is_some(), says.is_none(), "{}", f.status());
        if let Some(says) = says {
            assert!(f.status().contains(says), "{}", f.status());
        }
    }
}

/// A plugin that answers from a session kept from before `yours` and then
/// says it again with `yours`, as it learns it from its host, has the
/// review be yours from then on, the decision selected as it was.
#[test]
fn a_review_said_again_as_yours_is_yours() {
    let mut f = Fixture::reviewed();
    let dir = std::rc::Rc::clone(&f.dir);
    f.keys("jj");
    f.has(" c  author");
    let prepare = (f.app).start_review("test".to_owned(), session(&dir, HEAD, None));
    let shown = f.screen();
    let mut yours = session(&dir, HEAD, None);
    yours.yours = true;
    said(&mut f.app, prepare, Said::Session(yours));
    f.settle();
    assert!(f.app.reviewing.yours());
    f.lacks(" c  author");
    f.has(" c  comment");
    said(&mut f.app, prepare, Said::Done(Ok(())));
    f.settle();
    assert!(f.app.reviewing.yours());
    assert_eq!(f.stake(), "Existing users", "{shown}");
}

/// On a review that's your own, as its plugin says, there's no author to
/// ask: `c` is a comment of yours, as on your own work, and there's no `F`.
/// With its head not checked out, `f` says so in words, not as a key;
/// checked out, it fixes as on your own work, and a draft to yourself kept
/// from before becomes the fix, kept local, which the status bar tells
/// apart from the drafts that post.
#[test]
fn your_own_review_is_fixed_as_your_work() {
    for checked_out in [false, true] {
        let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
        let repo = Repo::discover(dir.path()).expect("repo");
        let head = repo.resolve_show("HEAD").expect("a commit").0.to_string();
        let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["HEAD~5..HEAD"], (120, 40));
        described(&mut f.app, DESCRIBED);
        let prepare = (f.app).start_review("test".to_owned(), session(&dir, &head, None));
        said(&mut f.app, prepare, Said::Done(Ok(())));
        f.app.set_comments(dir.path().join("comments.json"));
        f.app.set_head(checked_out.then(|| head.clone()));
        f.settle();
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        // Two drafts to the author, before it's known to be yours.
        for (keys, asks) in [("jc", "Why?"), ("c", "How?")] {
            f.keys(keys);
            f.ctrl('u');
            f.keys(asks);
            f.press(Key::Enter);
        }
        assert_eq!(f.threads(), 2);
        f.app
            .reviewing
            .mode
            .as_mut()
            .expect("a review")
            .session
            .yours = true;
        f.app.dirty = true;
        f.keys("gj");
        assert_eq!(f.stake(), "API");
        f.lacks(" F  suggest");
        f.lacks("c asks:");
        f.has(" c  comment");
        if !checked_out {
            f.app.resize(200, 40);
            f.has("f needs PR #7's head checked out");
            f.lacks(" f  ");
            assert!(
                !f.chips().iter().any(|chip| chip.starts_with("f ")),
                "{:?}",
                f.chips()
            );
            continue;
        }
        f.has(" f  fix");
        f.keys("cCheck the callers");
        f.has("enter keeps it as a comment · f makes it a fix for your agent");
        f.press(Key::Enter);
        f.has("your comment: Check the callers");
        f.last_decision();
        f.has("your question to the author: How?");
        let chips = [
            "e edit your question",
            "f make your question the fix",
            "u undo",
        ];
        assert_eq!(f.chips()[..3], chips);
        f.keys("f");
        let status = f.status();
        assert!(
            status.contains("your question goes to your agent as the fix · S sends"),
            "{status}"
        );
        let draft = f.comments_of("existing users");
        assert_eq!(draft, [("you".to_owned(), "How?".to_owned())]);
        let comments = f.app.comments.as_ref().expect("there");
        let file = review::read(comments.file()).expect("reads");
        let fix = file
            .comments
            .iter()
            .find(|c| c.text == "How?")
            .expect("there");
        assert!(
            fix.local_only && fix.purpose == Some(review::Purpose::Fix),
            "{fix:?}"
        );
        f.app.message = None;
        f.app.dirty = true;
        // Beside the headline, where it's said once.
        f.has("1 fix to send · S sends now");
        let status = f.status();
        assert!(
            status.contains("1 draft posts with your review"),
            "{status}"
        );
        assert!(!status.contains("1 fix"), "{status}");
        // In the diff that key is another's.
        f.app.resize(160, 40);
        f.press(Key::Enter);
        assert!(!f.app.overview_shown());
        let status = f.status();
        assert!(
            status.contains("1 draft posts with your review · 1 fix to send on the overview"),
            "{status}"
        );
        f.press(Key::Backspace);
        f.keys("S");
        let handoff = f.app.take_handoff().expect("handed over");
        assert_eq!(handoff.what.roots(), [f.root_of("existing users")]);
    }
}

/// Once the review has commits newer than those shown, the headline says
/// that in place of the verdict, with how many where git knows, and `p`,
/// which stays the user's to press, brings the verdict back. A push of the
/// head shown changes nothing.
#[test]
fn a_review_with_newer_commits_is_out_of_date() {
    let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
    let commit = |rev: &str| {
        let repo = Repo::discover(dir.path()).expect("repo");
        let (id, _) = repo.resolve_show(rev).expect("a commit");
        id.to_string()
    };
    let (head, before) = (commit("HEAD"), commit("HEAD~1"));
    let mut f = Fixture::open(std::rc::Rc::clone(&dir), &["HEAD~5..HEAD"], (120, 40));
    described(&mut f.app, DESCRIBED);
    let prepare = (f.app).start_review("test".to_owned(), session(&dir, &before, None));
    said(&mut f.app, prepare, Said::Done(Ok(())));
    f.app.set_comments(dir.path().join("comments.json"));
    f.settle();
    f.keys(":");
    let id = f.ask();
    f.answered(id, READY);
    f.has("the agent read it twice · nothing raised");
    f.has(" YOUR CALL ");
    let push = |f: &mut Fixture, head: &str| {
        let moved = Push::HeadMoved {
            id: "7".to_owned(),
            head: head.to_owned(),
        };
        f.app.event(Event::ReviewPush(moved));
        f.settle();
    };
    push(&mut f, &before);
    f.has(" YOUR CALL ");
    f.lacks("OUT OF DATE");
    push(&mut f, "cccc333000000000000000000000000000000000");
    f.has(" OUT OF DATE ");
    f.has("PR #7 has new commits · p updates");
    f.lacks(" YOUR CALL ");
    push(&mut f, &head);
    f.has(" OUT OF DATE ");
    f.has("PR #7 has 1 new commit · p updates");
    f.lacks("Nothing left to decide");
    // A key that the page takes for something else isn't the one named.
    f.app.keys.bind("p=unbind").expect("valid");
    f.app.keys.bind("u=review_pull").expect("valid");
    f.app.dirty = true;
    f.has("PR #7 has 1 new commit ");
    f.lacks("updates");
    f.app.keys.bind("Z=review_pull").expect("valid");
    f.app.dirty = true;
    f.has("PR #7 has 1 new commit · Z updates");
    let (pull, request) = plugin_run(press(&mut f.app, Key::Char('Z')));
    assert_eq!(request, Request::Pull { id: "7".to_owned() });
    said(&mut f.app, pull, Said::Session(session(&dir, &head, None)));
    f.settle();
    f.lacks("OUT OF DATE");
    f.has(" YOUR CALL ");
}

impl Fixture {
    /// What the box for the decision selected holds, while it's open.
    fn writing(&mut self) -> Option<String> {
        let page = self.app.overview.as_mut().expect("open").page();
        page.writing().map(|writing| writing.text.text().to_owned())
    }

    /// What the thread that the decision at `stake` became says first, under
    /// whose name.
    fn thread_of(&self, stake: &str) -> (String, String) {
        use crate::review::groups::decisions::State;
        let overview = self.app.overview.as_ref().expect("open");
        let sheet = overview.sheet.as_ref().expect("said");
        let mut decisions = sheet.decisions.iter();
        let decision = decisions.find(|of| of.stake.eq_ignore_ascii_case(stake));
        let made = &decision.expect("there").state;
        let (State::Fixing(root, _) | State::Asked(root)) = made else {
            panic!("{stake}: {made:?}");
        };
        let comments = self.app.comments.as_ref().expect("there");
        let first = comments.thread(root)[0];
        (review::who(&first.author).into_owned(), first.text.clone())
    }

    /// The thread that the decision at `stake` became, each comment under
    /// whose name.
    fn comments_of(&self, stake: &str) -> Vec<(String, String)> {
        let comments = self.app.comments.as_ref().expect("there");
        let thread = comments.thread(&self.root_of_any(stake));
        let said = thread.iter().map(|of| (review::who(&of.author), &of.text));
        said.map(|(who, text)| (who.into_owned(), text.clone()))
            .collect()
    }

    /// The first comment of the thread the decision at `stake` became,
    /// whatever for.
    fn root_of_any(&self, stake: &str) -> String {
        use crate::review::groups::decisions::State;
        let overview = self.app.overview.as_ref().expect("open");
        let sheet = overview.sheet.as_ref().expect("said");
        let mut decisions = sheet.decisions.iter();
        let decision = decisions.find(|of| of.stake.eq_ignore_ascii_case(stake));
        match &decision.expect("there").state {
            State::Fixing(root, _) | State::Asked(root) => root.clone(),
            made => panic!("{stake}: {made:?}"),
        }
    }

    fn ctrl(&mut self, c: char) {
        self.app
            .event(Event::Input(Input::Key(Key::Char(c), Mods::CTRL)));
        self.settle();
    }
}

/// `f` opens a box to say what to change, empty as the agent says no more
/// than what the decision does: what's written is your reply in the thread,
/// under what the agent said, and `u` takes both back. Left empty it's to be
/// fixed as the decision says, whatever that needs, which your reply says;
/// `esc` leaves nothing. A comment or a question with no words is none.
#[test]
fn what_you_say_to_fix_is_your_reply() {
    let mut f = Fixture::judged();
    f.keys("jjf");
    assert_eq!(f.stake(), "Existing users");
    assert_eq!(f.writing().as_deref(), Some(""));
    f.has("what should change?");
    f.has("enter makes it a fix for your agent · S sends it · esc cancels");
    // Under the keys.
    let shown = f.screen();
    let at = |text: &str| shown.lines().position(|row| row.contains(text));
    assert!(at(" a  accept") < at("what should change?"), "{shown}");
    // What `enter` does is said once.
    f.has("▏as it says, or type what to change");
    assert_eq!(shown.matches(" enter makes").count(), 1, "{shown}");
    assert!(!shown.contains("enter has"), "{shown}");
    f.press(Key::Esc);
    assert_eq!((f.threads(), f.writing()), (0, None));
    for key in ["c", "A"] {
        f.keys(key);
        f.lacks("as it says, or type");
        f.press(Key::Enter);
        let status = f.status();
        assert!(status.contains("nothing written; nothing kept"), "{status}");
        assert_eq!((f.threads(), f.writing()), (0, None));
    }
    f.keys("f");
    f.press(Key::Enter);
    assert_eq!(f.writing(), None);
    f.has("2 decisions before this can go in");
    let thread = f.comments_of("existing users");
    assert_eq!(
        thread[1..],
        [("you".to_owned(), "Fix this.".to_owned())],
        "{thread:?}"
    );
    f.last_decision();
    f.has("1 fix to send");
    f.keys("u");
    assert_eq!((f.threads(), f.stake()), (0, "Existing users".to_owned()));
    f.keys("fKeep flags under 256");
    f.lacks("as it says, or type");
    // Where it has no room beside the list, it's over it.
    f.app.resize(80, 24);
    f.has("Keep flags under 256▏");
    f.lacks("API");
    f.app.resize(120, 40);
    f.press(Key::Enter);
    assert_eq!(f.writing(), None);
    f.has("2 decisions before this can go in");
    // The agent's words under its name, and the user's alone under theirs,
    // as what's under the user's name is what to do.
    let said = "A flag above 255 wraps\n\n\
                If it goes in as is: someone turns on what they didn't ask for.";
    let thread = f.comments_of("existing users");
    let [(agent, first), (you, second)] = &thread[..] else {
        panic!("{thread:?}");
    };
    assert_ne!(agent, "you");
    assert_eq!((first.as_str(), you.as_str()), (said, "you"));
    assert_eq!(second, "Keep flags under 256");
    assert_eq!(purposes(&f), [Some(review::Purpose::Fix)]);
    assert!(f.app.take_handoff().is_none());
    // Taken back whole, by `u`.
    f.last_decision();
    assert_eq!(f.stake(), "Existing users");
    f.keys("u");
    assert_eq!((f.threads(), f.stake()), (0, "Existing users".to_owned()));
    f.keys("fKeep flags under 256");
    f.press(Key::Enter);

    f.keys("gj");
    assert_eq!(f.stake(), "Customer data");
    f.keys("f");
    assert_eq!(f.writing().as_deref(), Some(""));
    f.press(Key::Enter);
    assert_eq!(f.threads(), 2);
    // The agent's words alone are the agent's.
    let said = "Starting anew forgets what was there\n\n\
                If it goes in as is: what people wrote is gone.\n\nIt turns more on.";
    let (by, text) = f.thread_of("customer data");
    assert_eq!(text, said);
    assert_ne!(by, "you");
}

/// A fix answered in since it was started stays: `u` says where to resolve
/// it.
#[test]
fn an_answered_fix_isnt_taken_back() {
    use crate::review::{Comment, Op, Target};
    let mut f = Fixture::judged();
    f.keys("jjfKeep flags under 256");
    f.press(Key::Enter);
    let answer = Op::Add {
        comment: Box::new(Comment {
            text: "Done.".to_owned(),
            author: "claude".to_owned(),
            ..Comment::default()
        }),
        reply_to: Some(Target::Id(f.root_of("existing users"))),
    };
    f.app
        .write_comments(vec![answer], "answered")
        .expect("written");
    f.settle();
    f.last_decision();
    assert_eq!(f.stake(), "Existing users");
    f.keys("u");
    let status = f.status();
    assert!(status.contains("it was answered"), "{status}");
    assert_eq!(f.comments_of("existing users").len(), 3);
}

/// What an agent that a fix is handed to reads has only the user's words
/// under `you:`: what the agent that read the change said is under its own
/// name, however it reads, as on a stranger's change it may be theirs.
#[test]
fn a_fix_hands_over_only_your_words_as_yours() {
    let mut f = Fixture::judged();
    f.keys("jjfKeep flags under 256");
    f.press(Key::Enter);
    let root = f.root_of("existing users");
    let prompt = match f.app.root_prompt(&root, None, false) {
        Some(Ok(made)) => made.text,
        other => panic!("{:?}", other.map(|made| made.map(|of| of.text))),
    };
    // What's under each unindented name, up to the next unindented line.
    let mut under: Vec<(String, Vec<&str>)> = Vec::new();
    for line in prompt.lines() {
        if let Some(name) = line.strip_suffix(':').filter(|_| !line.starts_with(' ')) {
            under.push((name.to_owned(), Vec::new()));
        } else if let Some(text) = line.strip_prefix("  ") {
            if let Some((_, lines)) = under.last_mut() {
                lines.push(text);
            }
        } else if !line.is_empty() {
            under.push((String::new(), Vec::new()));
        }
    }
    let yours: Vec<&Vec<&str>> = (under.iter())
        .filter(|(name, _)| name == "you")
        .map(|(_, lines)| lines)
        .collect();
    assert_eq!(yours, [&vec!["Keep flags under 256"]], "{prompt}");
    let agents = under
        .iter()
        .find(|(_, lines)| lines.contains(&"A flag above 255 wraps"));
    let (agent, _) = agents.unwrap_or_else(|| panic!("{prompt}"));
    assert!(!agent.is_empty() && agent != "you", "{prompt}");
}

/// The box of a decision the agent takes back as it's written in closes,
/// and says so.
#[test]
fn a_box_of_what_is_taken_back_closes() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    let one = |stake: &str, lines: &str| {
        let proof = format!(r#"{{"path":"src/main.rs","lines":"{lines}"}}"#);
        format!(r#"{{"decision":{{"stake":"{stake}","says":"It's so","proof":[{proof}]}}}}"#) + "\n"
    };
    for said in [one("API", "5"), one("cost", "6")] {
        let heard = Heard::Said(said);
        f.app.event(Event::AgentHeard { id, heard });
    }
    f.settle();
    f.keys("jfKeep it");
    assert_eq!(f.stake(), "API");
    assert_eq!(f.writing().as_deref(), Some("Keep it"));
    let heard = Heard::Said("{\"drop\":\"API\"}\n".to_owned());
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    let status = f.status();
    assert!(status.contains("is gone; nothing decided"), "{status}");
    assert_eq!((f.writing(), f.threads()), (None, 0));
}

/// Of more than the box shows, it says how much more there is.
#[test]
fn a_long_box_says_what_else_it_has() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.keys(&"Say more. ".repeat(80));
    f.has("rows more · ↑ goes there");
    for _ in 0..40 {
        f.press(Key::Up);
    }
    f.has("rows more · ↓ goes there");
    f.lacks("↑ goes there");
}

/// `esc` in the box decides nothing, and the keys are the page's again.
#[test]
fn a_box_let_go_decides_nothing() {
    let mut f = Fixture::judged();
    f.keys("jf");
    f.keys("Not this");
    assert_eq!(f.writing().as_deref(), Some("Not this"));
    f.press(Key::Esc);
    assert_eq!(f.writing(), None);
    assert!(f.status().contains("nothing decided"), "{}", f.status());
    assert_eq!((f.threads(), f.stake()), (0, "Customer data".to_owned()));
    f.has("3 decisions before this can go in");
    f.did_nothing();
    f.keys("a");
    f.has("2 decisions before this can go in");
}

/// The threads in the comments file, each comment under whose name, kept
/// local or not.
fn all_threads(f: &Fixture) -> Vec<Vec<(String, String, bool)>> {
    let comments = f.app.comments.as_ref().expect("there");
    let file = review::read(comments.file()).expect("reads");
    let roots = file.comments.iter().filter(|of| of.in_reply_to.is_none());
    roots
        .map(|root| {
            let thread = comments.thread(&root.id).into_iter();
            let said = thread.map(|of| {
                (
                    review::who(&of.author).into_owned(),
                    of.text.clone(),
                    of.local_only,
                )
            });
            said.collect()
        })
        .collect()
}

/// What each thread in the comments file is for, as its first comment says.
fn purposes(f: &Fixture) -> Vec<Option<review::Purpose>> {
    let comments = f.app.comments.as_ref().expect("there");
    let file = review::read(comments.file()).expect("reads");
    let roots = file.comments.iter().filter(|of| of.in_reply_to.is_none());
    roots.map(|root| root.purpose).collect()
}

/// On your own work `c` opens a box for a comment of yours on the
/// decision's code, kept local, under what the agent said: nothing is
/// fixed, and the decision is left as it was. The box and then the status
/// bar say that it's yours alone, and which key makes it a fix for your
/// agent, and the pane shows it with that key.
#[test]
fn a_comment_on_your_own_work() {
    let mut f = Fixture::judged();
    f.keys("j");
    f.has(" c  comment");
    f.keys("c");
    f.has("what's your comment?");
    f.has("enter keeps it as a comment · f makes it a fix for your agent");
    f.has("esc cancels");
    f.press(Key::Enter);
    assert!(
        f.status().contains("nothing written; nothing kept"),
        "{}",
        f.status()
    );
    assert_eq!((f.writing(), all_threads(&f).len()), (None, 0));
    f.keys("cCheck the old data");
    f.press(Key::Enter);
    assert_eq!(f.writing(), None);
    let status = f.status();
    let says = "comment kept · f makes it a fix for your agent";
    assert!(status.contains(says), "{status}");
    f.has("3 decisions before this can go in");
    assert_eq!(f.stake(), "Customer data");
    f.has("your comment: Check the old data");
    // In short, as all in full don't fit on a row.
    f.has(" f  comment as fix   a  accept   e  edit   c  comment ");
    assert_eq!(
        f.chips()[..4],
        [
            "f make your comment the fix",
            "a accept",
            "e edit your comment",
            "c comment"
        ]
    );
    f.lacks(" f  fix it");
    let [thread] = &all_threads(&f)[..] else {
        panic!("{:?}", all_threads(&f));
    };
    let [(agent, said, true), (you, note, true)] = &thread[..] else {
        panic!("{thread:?}");
    };
    assert_ne!(agent, "you");
    assert!(
        said.starts_with("Starting anew forgets what was there"),
        "{said}"
    );
    assert_eq!((you.as_str(), note.as_str()), ("you", "Check the old data"));
    assert_eq!(purposes(&f), [Some(review::Purpose::Note)]);
    f.did_nothing();
    assert_eq!(f.app.open_threads(), 0, "nothing to hand over");
}

/// `f` on a decision with a comment of yours makes the comment its fix, in
/// the next viewer too: no box opens, the thread is the same with what it's
/// for now a fix, your words as your reply, and it waits to be sent as any
/// fix does, which `S` sends with your words as yours.
#[test]
fn f_makes_your_comment_the_fix() {
    let mut f = Fixture::judged();
    f.keys("jcCheck the old data");
    f.press(Key::Enter);
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":j");
    assert_eq!(f.stake(), "Customer data");
    f.has("your comment: Check the old data");
    f.keys("f");
    assert_eq!(f.writing(), None, "no box");
    let status = f.status();
    let says = "your comment goes to your agent as the fix · S sends";
    assert!(status.contains(says), "{status}");
    assert_eq!(purposes(&f), [Some(review::Purpose::Fix)]);
    let [thread] = &all_threads(&f)[..] else {
        panic!("{:?}", all_threads(&f));
    };
    let [(agent, said, true), (you, note, true)] = &thread[..] else {
        panic!("{thread:?}");
    };
    assert_ne!(agent, "you");
    assert!(said.starts_with("Starting anew forgets"), "{said}");
    assert_eq!((you.as_str(), note.as_str()), ("you", "Check the old data"));
    f.has("2 decisions before this can go in");
    f.has("1 fix to send · S sends now");
    assert_eq!(f.app.open_threads(), 1);
    let root = f.root_of("customer data");
    let prompt = match f.app.root_prompt(&root, None, false) {
        Some(Ok(made)) => made.text,
        other => panic!("{:?}", other.map(|made| made.map(|of| of.text))),
    };
    assert!(prompt.contains("you:\n  Check the old data\n"), "{prompt}");
    f.last_decision();
    assert_eq!(f.stake(), "Customer data");
    f.lacks("your comment:");
    f.has("your fix for your agent: Check the old data");
    f.has("○ to be fixed");
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over");
    assert_eq!(handoff.what.roots(), [root]);
    // Until it's reached, `u` takes the fix back as any other, and it's the
    // comment it was again.
    f.keys("u");
    assert_eq!(purposes(&f), [Some(review::Purpose::Note)]);
    f.has("3 decisions before this can go in");
    f.has("your comment: Check the old data");
    f.lacks("your fix for");
}

/// `A` opens a box for a question to your agent, which answers in a thread
/// on the decision's code: your question under your name, what the agent
/// that read the change said under its own. It reads and edits nothing, and
/// the decision is left as it was, on a review too.
#[test]
fn your_agent_is_asked_about_a_decision() {
    use crate::plugin::agent::{Answer, Cwd, Request};
    for review in [false, true] {
        let mut f = if review {
            Fixture::reviewed()
        } else {
            Fixture::judged()
        };
        f.keys("jj");
        f.click_on(" A  ask");
        f.has("what to ask your agent?");
        f.press(Key::Enter);
        assert!(
            f.status().contains("nothing written; nothing kept"),
            "{}",
            f.status()
        );
        f.keys("AWhy is that a risk?");
        f.press(Key::Enter);
        assert_eq!(f.writing(), None);
        f.has("3 decisions before this can go in");
        assert_eq!(f.stake(), "Existing users");
        assert!(f.status().contains("asking"), "{}", f.status());
        let (asks, _) = f.app.take_agent_work();
        let [(id, Request::Ask { prompt, .. }, cwd)] = asks.as_slice() else {
            panic!("one ask: {asks:?}");
        };
        assert_eq!(*cwd, Cwd::Worktree);
        assert!(prompt.contains("you:\n  Why is that a risk?\n"), "{prompt}");
        assert!(prompt.contains("\n  A flag above 255 wraps"), "{prompt}");
        assert!(prompt.contains("a simpler way"), "{prompt}");
        assert!(prompt.contains("Change no file"), "{prompt}");
        let answer = Answer {
            text: "It wraps silently.".to_owned(),
            suggestion: None,
        };
        let said = AgentSaid::Answered(Ok(answer));
        f.app.event(Event::Agent { id: *id, said });
        f.settle();
        let threads = all_threads(&f);
        let [thread] = &threads[..] else {
            panic!("{threads:?}");
        };
        let texts: Vec<&str> = thread.iter().map(|(_, text, _)| text.as_str()).collect();
        assert_eq!(texts[1..], ["Why is that a risk?", "It wraps silently."]);
        assert!(thread[..2].iter().all(|(.., local)| *local), "{thread:?}");
        assert_eq!(purposes(&f), [Some(review::Purpose::Question)]);
        // Its first comment kept local, none of it posts with a review.
        let comments = f.app.comments.as_ref().expect("there");
        let file = review::read(comments.file()).expect("reads");
        assert_eq!(file.drafts().count(), 0, "{thread:?}");
        assert!(f.status().contains("answered"), "{}", f.status());
        f.has("3 decisions before this can go in");
        // The pane shows what you asked.
        let shown = f.screen();
        let asked =
            |row: &&str| row.contains("your question to ") && row.contains("Why is that a risk?");
        assert!(shown.lines().any(|row| asked(&row)), "{shown}");
        // And in the next viewer.
        if !review {
            let mut f = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, 40));
            let comments = review::local_file(&f.repo).expect("a file");
            f.app.set_comments(comments.expect("in a repository"));
            f.keys(":jj");
            assert_eq!(f.stake(), "Existing users");
            let shown = f.screen();
            assert!(shown.lines().any(|row| asked(&row)), "{shown}");
        }
        assert_eq!(f.app.open_threads(), 0, "nothing to hand over");
    }
}

/// `m` draws the map across the page, over the decisions or the details,
/// and `esc` goes back to that, with what was selected. The keys of what it
/// covers do nothing under it.
#[test]
fn the_map_is_drawn_across_the_page() {
    let mut f = Fixture::judged();
    let decides = |f: &mut Fixture| f.app.overview.as_mut().expect("open").page().decides();
    f.keys("j");
    assert_eq!(f.stake(), "Customer data");
    for details in [false, true] {
        if details {
            f.press(Key::Tab);
            f.app.resize(100, 20);
            f.has("Overview · details · more below");
        }
        f.keys("ma");
        f.lacks("decisions before this can go in");
        f.has("┏");
        // Nothing of the page is under the map, below or not.
        f.lacks("more below");
        f.press(Key::Esc);
        assert_eq!(decides(&mut f), !details);
        assert!(f.app.overview.is_some(), "still open");
    }
    f.press(Key::Tab);
    f.has("3 decisions before this can go in");
    assert_eq!(f.stake(), "Customer data");
    f.keys("m");
    assert!(f.status().contains("esc goes back"), "{}", f.status());
}

/// Your agent asked about a decision reads the code it's on: the working
/// tree where that's checked out, and else a private copy of the change,
/// which the prompt says is all there is to read.
#[test]
fn your_agent_reads_the_code_it_is_asked_about() {
    use crate::plugin::agent::{Cwd, Place, Request};
    let dir = Fixture::of(&["HEAD~5..HEAD"], (120, 40)).dir;
    for (range, copied) in [("HEAD~6..HEAD~1", true), ("HEAD~5..HEAD", false)] {
        let mut f = Fixture::open(std::rc::Rc::clone(&dir), &[range], (120, 40));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.app.set_head_tree(f.repo.head_tree().ok());
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f.keys("jjA");
        f.keys("Why is that a risk?");
        f.press(Key::Enter);
        let (asks, _) = f.app.take_agent_work();
        let [(id, Request::Ask { prompt, .. }, cwd)] = asks.as_slice() else {
            panic!("{range}: one ask: {asks:?} {}", f.status());
        };
        let place = f.app.take_place(*id);
        assert!(prompt.contains("Why is that a risk?"), "{prompt}");
        if copied {
            assert_eq!(*cwd, Cwd::Empty, "{range}");
            assert!(matches!(place, Some(Place::Copy(_))), "{range}: {place:?}");
            assert!(prompt.contains("Read nothing outside"), "{prompt}");
        } else {
            assert_eq!(*cwd, Cwd::Worktree, "{range}");
            assert!(place.is_none(), "{range}: {place:?}");
            assert!(!prompt.contains("Read nothing outside"), "{prompt}");
        }
    }
}

/// A decision whose code is gone from the change no longer applies: it's in
/// a fold at the foot of the list, closed, holds nothing back, and its keys
/// do nothing. `enter`, `l` or a click on the fold opens it, and `enter`, a
/// click or `h` closes it. Selected, one says what it said, and `enter` or
/// a click on its place opens that in the diff.
#[test]
fn what_no_longer_applies_is_a_fold_at_the_foot() {
    let mut f = Fixture::judged();
    // What was on line 5 is gone, and the file is still in the change.
    f.edit(
        "src/main.rs",
        "mod flags;\nmod fresh;\n\nfn main() {}\n\nfn other() {}\n",
    );
    f.has("2 decisions before this can go in");
    f.has("▸ 1 no longer applies: its code changed");
    f.lacks("API");
    assert_eq!(f.listed(), ["Customer data", "Existing users"]);
    // Under the decisions, and the key that has it checked.
    f.keys("jjjj");
    assert_eq!(f.stake(), "");
    let open = |f: &mut Fixture, open: bool| {
        let sign = if open { "▾" } else { "▸" };
        f.has(&format!("{sign} 1 no longer applies"));
        assert_eq!(f.screen().contains("API"), open);
    };
    f.press(Key::Enter);
    open(&mut f, true);
    f.press(Key::Enter);
    open(&mut f, false);
    f.keys("l");
    open(&mut f, true);
    f.keys("h");
    open(&mut f, false);
    f.click_on("1 no longer applies");
    open(&mut f, true);
    f.click_on("1 no longer applies");
    open(&mut f, false);
    f.keys("lj");
    assert_eq!(f.stake(), "");
    f.has("API: Every caller has to pass a number now");
    f.has("It no longer applies: its code changed since it was raised.");
    f.has("▸ src/main.rs:5");
    f.lacks(" a  accept");
    for key in ["a", "f", "c", "A", "F", "u"] {
        f.keys(key);
        let status = f.status();
        assert!(status.contains("it no longer applies"), "{key}: {status}");
        assert_eq!(f.writing(), None, "{key}");
    }
    assert_eq!(f.threads(), 0);
    f.click_on("▸ src/main.rs:5");
    assert!(!f.app.overview_shown());
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 4)));
    f.press(Key::Backspace);
    assert!(f.app.overview_shown());
    f.has("▸ src/main.rs:5");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 4)));
    f.press(Key::Backspace);
    f.keys("ggjaa");
    f.has("Nothing left to decide");
    f.has("1 no longer applies: its code changed");
}

/// What a read said again in other words shows as one: that one says what
/// else it was raised as, and that there was one is only in the details.
#[test]
fn what_was_merged_is_in_the_details() {
    const AGAIN: &str = r#"{"summary":"Flags take a number now.","decisions":[
{"stake":"customer data","says":"Starting anew forgets what was there","proof":[{"path":"src/fresh/mod.rs","lines":"3-5"}]},
{"stake":"API","says":"Every caller has to pass a number now","proof":[{"path":"src/main.rs","lines":"5"}]},
{"stake":"customer data","says":"What people wrote is thrown away","proof":[{"path":"src/fresh/mod.rs","lines":"3-5"}]}]}"#;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.answered(id, AGAIN);
    let line = "1 decision merged into another";
    f.lacks(line);
    assert_eq!(f.listed(), ["Customer data", "API"]);
    f.keys("j");
    assert_eq!(f.stake(), "Customer data");
    f.has("also raised as:");
    f.has("Customer data: Starting anew forgets what was there");
    f.press(Key::Tab);
    f.has(line);
}

/// What the agent took back as it read on isn't listed, and is named in the
/// details.
#[test]
fn what_was_withdrawn_is_in_the_details() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    let said = r#"{"decision":{"stake":"API","says":"Every caller breaks","proof":[{"path":"src/main.rs","lines":"5"}]}}
{"drop":"API"}"#;
    for id in [id, super::summary::twin(id)] {
        let heard = Heard::Said(format!("{said}\n"));
        f.app.event(Event::AgentHeard { id, heard });
    }
    f.answered(
        id,
        DECISIONS
            .replace(r#"{"stake":"API""#, r#"{"stake":"cost""#)
            .as_str(),
    );
    let line = "1 decision withdrawn by the agent";
    f.lacks(line);
    f.press(Key::Tab);
    f.has(line);
    f.has("API: Every caller breaks");
}

/// Quitting while an agent reads is asked about, and what it said until then
/// is kept.
#[test]
fn a_quit_while_an_agent_reads_keeps_what_it_said() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    let said = r#"{"decision":{"stake":"API","says":"It's so","proof":[{"path":"src/main.rs","lines":"5"}]}}"#;
    let heard = Heard::Said(format!("{said}\n"));
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    f.keys("qq");
    let status = f.status();
    let words = "is reading: q again quits and loses the rest ";
    assert!(status.contains(words), "{status}");
    assert_eq!(again(&mut f.app, 'q'), Some(Action::Quit));
    f.app.leave_run();
    f.settle();
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    f.has("1 decision before this can go in");
    f.has("didn't finish");
    // Nothing is asked without one.
    f.keys("q");
    assert_eq!(press(&mut f.app, Key::Char('q')), Some(Action::Quit));
}

/// A run with nothing heard for long says so on any page.
#[test]
fn a_quiet_run_says_so_anywhere() {
    let mut f = Fixture::commented();
    f.keys(":");
    let id = f.ask();
    f.said(id, AgentSaid::Progress("thinking…".to_owned()));
    f.keys("q");
    assert!(f.status().contains("reading: "), "{}", f.status());
    let clock = f.app.read_for.as_mut().expect("it runs");
    clock.heard -= Duration::from_secs(125);
    assert!(f.app.deadline().is_some());
    f.app.event(Event::Tick);
    assert!(f.app.dirty);
    let status = f.status();
    assert!(status.contains("nothing heard for 2m"), "{status}");
}

/// From when the code changes, what was said of it is said to be checked,
/// until all that changed is read again.
#[test]
fn what_was_said_of_the_code_is_checked_as_it_changes() {
    let mut f = Fixture::ready();
    let other = "mod flags;\nmod fresh;\n\nfn main() {}\n";
    f.edited("src/main.rs", other);
    f.has("checking what changed…");
    f.settle();
    f.has("1 file changed since");
    f.edit("src/main.rs", FILES[4].2);
    f.lacks("changed since");
    f.lacks("checking what changed");
}

/// A refresh that comes as what's kept is read leaves it to be read again.
#[test]
fn what_is_kept_shows_whatever_comes_as_its_read() {
    let mut f = Fixture::judged();
    f.press(Key::Tab);
    f.keys("v");
    f.has("2 of 3 left");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    // Without what the overview shows, as the outline has no use for it.
    f.app.show_outline();
    f.settle();
    f.keys(":");
    press(&mut f.app, Key::Char(':'));
    let late = f.work();
    let kept = |event: &Event| matches!(event, Event::Kept { .. });
    assert!(late.iter().any(kept));
    std::fs::write(f.dir.path().join("new.txt"), "new\n").expect("write");
    let update = f.set_rescanned();
    f.app.event(Event::Refreshed(update));
    let next = f.work();
    for event in late.into_iter().chain(next) {
        f.app.event(event);
    }
    f.settle();
    f.has(" HOLD ");
    f.press(Key::Tab);
    f.has("2 of 3 left");
}

/// How prompts are kept was said once it was on screen, and not before.
#[test]
fn the_notice_is_seen_on_screen() {
    let f = Fixture::commented();
    f.prompt("Make flags take a number");
    let mut f = Fixture::open(f.dir, &[], (80, 4));
    f.details();
    f.keys("g");
    f.has("Kept only on this machine");
    f.lacks("stops it");
    assert_eq!(f.told, 0, "not all of it shows");
    f.keys("?");
    f.app.resize(120, 40);
    f.settle();
    assert_eq!(f.told, 0, "help is over it");
    f.press(Key::Esc);
    f.has("Kept only on this machine");
    assert_eq!(f.told, 1);
}

/// The page opens without looking for the agent plugin, which takes a look
/// in every folder of PATH.
#[test]
fn the_page_opens_before_the_agent_is_looked_for() {
    let mut f = Fixture::new();
    f.app.agent_found = false;
    f.app.find_agent = || panic!("not on the thread that draws");
    assert_eq!(press(&mut f.app, Key::Char(':')), None);
    f.app.draw();
    let errands = f.app.take_errands();
    assert!(errands.iter().any(|e| matches!(e, Errand::FindAgent(_))));
    f.lacks("has an agent");
    // There, it's asked who'd read the change.
    f.app.event(Event::AgentLookedFor(true));
    let errands = f.app.take_errands();
    assert!(errands.iter().any(|e| matches!(e, Errand::ListAgents)));
    let agent = Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: Some("runs your own hooks".to_owned()),
        with: None,
    };
    f.app.event(Event::Agents(Ok(vec![agent].into())));
    f.settle();
    f.has("NOT READ YET");
    f.has(" R  has claude explain it and list what to decide");
    f.did_nothing();
}

/// No terminal is too narrow for the page, nor too low, whatever's on it.
#[test]
fn a_tiny_terminal_has_the_page() {
    let mut f = Fixture::judged();
    // The change itself, a decision, its code, and one that's decided.
    for keys in ["", "j", "l", "ha"] {
        f.app.resize(80, 24);
        f.keys(keys);
        for width in 1..20 {
            for height in [1, 2, 3, 5, 24, 60] {
                f.app.resize(width, height);
                f.screen();
                f.keys("J");
            }
        }
    }
}

/// What a decision is about stays where it is as lines come above it, for
/// as long as it takes to read that too.
#[test]
fn a_decision_opens_the_line_its_about() {
    let mut f = Fixture::judged();
    f.keys("jj");
    f.has("src/flags.rs:2");
    f.edit("src/flags.rs", &format!("// Flags.\n\n{}", FILES[1].2));
    f.has("src/flags.rs:4");
    f.edited("src/main.rs", "fn main() { 2; }\n");
    f.has("src/flags.rs:4");
    f.press(Key::Enter);
    let pos = f.app.doc.document.pos;
    let text = f.screen();
    assert!(!f.app.overview_shown(), "{text}");
    assert_eq!(
        f.app.doc.landed(),
        Some((document::Side::New, 3)),
        "{pos:?}"
    );
}

/// `v` marks a place as looked at and unmarks it, which is kept.
#[test]
fn a_place_is_marked_and_stays_so() {
    let mut f = Fixture::new();
    f.details();
    f.has("LOOK AT  3 of 3 left");
    f.keys("v");
    f.has("LOOK AT  2 of 3 left");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.details();
    f.has("LOOK AT  2 of 3 left");
    f.has("✓ fresh");
    f.keys("vv");
    f.has("LOOK AT  all 3 looked at");
    f.keys("v");
    f.has("LOOK AT  1 of 3 left");
    // The code of one changed: it's to be looked at again.
    f.keys("v");
    f.edit("src/flags.rs", "pub fn flags(x: u32) {}\n");
    f.lacks("looked at\n");
    f.lacks("all 3");
}

/// Elsewhere than on a place the key says what it's for.
#[test]
fn only_a_place_can_be_marked() {
    let mut f = Fixture::new();
    f.details();
    f.keys("Gv");
    assert!(
        f.status().contains("only a place to look at"),
        "{}",
        f.status()
    );
}

/// What the user asked an agent for shows, with how that's kept the first
/// time, and only then.
#[test]
fn what_was_asked_for_shows() {
    let f = Fixture::new();
    f.prompt("Make flags take a number");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.details();
    f.has("YOU ASKED");
    f.has("Make flags take a number");
    f.has("Kept only on this machine for 30 days.");
    assert_eq!(f.told, 1);
    // While it's open the page stays as it is.
    f.edit("src/main.rs", "fn main() { 2; }\n");
    f.has("Kept only on this machine");
    f.keys("q");
    f.details();
    f.has("Make flags take a number");
    f.lacks("Kept only on this machine");
    assert_eq!(f.told, 1);
}

/// `E` has the user write what they asked for, which shows and is sent.
#[test]
fn what_was_asked_for_can_be_written() {
    let mut f = Fixture::new();
    f.details();
    f.has("no prompt was kept for these changes: E writes down what you asked for");
    let action = press(&mut f.app, Key::Char('E'));
    assert_eq!(action, Some(Action::EditAsked(String::new())));
    let file = f.dir.path().join(".git/written.md");
    f.wrote("A number for flags\n", &file);
    f.has("A number for flags");
    assert!(!file.exists(), "it's kept elsewhere now");
    f.lacks("Kept only on this machine");
    let action = press(&mut f.app, Key::Char('E'));
    assert_eq!(
        action,
        Some(Action::EditAsked("A number for flags".to_owned()))
    );
}

/// What the user wrote that can't be kept stays in its file, which the
/// status bar names; what was kept before stays too.
#[test]
fn what_was_written_and_isnt_kept_is_named() {
    let mut f = Fixture::new();
    f.details();
    let file = f.dir.path().join(".git/written.md");
    f.wrote("A number for flags", &file);
    for (text, why) in [
        ("x".repeat(70 << 10), "it's 70 KB"),
        ("Another.".to_owned(), "asked.json can't be read"),
    ] {
        if why.starts_with("asked") {
            let kept = f.dir.path().join(".git/dffy/asked.json");
            std::fs::write(kept, "{\"version\":9}").expect("write");
        }
        f.wrote(&text, &file);
        f.app.resize(400, 40);
        let status = f.status();
        let said = format!("what you wrote isn't kept: {why}");
        assert!(status.contains(&said), "{status}");
        let named = format!("it's in {}", file.display());
        assert!(status.contains(&named), "{status}");
        assert_eq!(std::fs::read_to_string(&file).expect("there"), text);
        f.has("A number for flags");
    }
}

/// What there's no room for of what the change is opens whole, in place of
/// the page, and `esc` goes back to that.
#[test]
fn what_the_change_is_opens_whole() {
    let mut f = Fixture::new();
    f.app.resize(80, 12);
    f.details();
    let page = f.app.overview.as_mut().expect("open").page();
    page.set_purpose(Purpose::Said {
        title: "fix: sums".to_owned(),
        body: vec![
            Paragraph::plain("They wrapped. ".repeat(40)),
            Paragraph::Gap,
            Paragraph::plain("The end."),
        ],
    });
    f.app.overview_stale();
    f.settle();
    f.has(" more lines · enter opens them");
    f.keys("g");
    f.press(Key::Enter);
    f.has("Overview · What its authors say");
    f.has("fix: sums");
    assert!(
        f.status().contains("j scrolls · esc back"),
        "{}",
        f.status()
    );
    f.keys("G");
    f.has("The end.");
    f.lacks("LOOK AT");
    f.press(Key::Esc);
    f.has(" more lines · enter opens them");
    assert!(f.app.overview_shown());
}

/// A run's failure on the page leaves the decisions there were.
#[test]
fn a_failed_run_leaves_the_decisions() {
    let mut f = Fixture::judged();
    let id = f.ask();
    f.said(
        id,
        AgentSaid::Answered(Err("claude failed: overloaded".to_owned())),
    );
    f.has("claude failed: overloaded");
    f.has("3 decisions before this can go in");
}
