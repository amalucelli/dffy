//! What the overview's page has one decide by, and what its keys start.

use std::time::SystemTime;

use super::overview::{FILES, Fixture, git};
use super::review::plugin_run;
use super::support::*;
use crate::control::viewer::{Command, Inbound, Reply};
use crate::plugin::agent::{Agent, Ready, Said as AgentSaid};
use crate::tui::overview::Purpose;

/// Answers with three things to decide.
const DECISIONS: &str = r#"{"summary":"Flags take a number now. It may wrap.","decisions":[
{"stake":"customer data","says":"Starting anew forgets what was there","wrong":"what people wrote is gone.","undo":false,"needs":"fix","proof":[{"path":"src/fresh/mod.rs","lines":"3-5","note":"It turns more on."}]},
{"stake":"existing users","says":"A flag above 255 wraps","wrong":"someone turns on what they didn't ask for.","proof":[{"path":"src/flags.rs","lines":"2"}]},
{"stake":"API","says":"Every caller has to pass a number now","wrong":"other code doesn't build.","proof":[{"path":"src/main.rs","lines":"5"}]}]}"#;

impl Fixture {
    /// Of what's uncommitted, with a comments file and these checks.
    fn with_checks(checks: &[&str]) -> Self {
        let f = Self::new();
        for check in checks {
            git(f.dir.path(), &["config", "--add", "dffy.check", check]);
        }
        let mut f = Self::open(f.dir, &[], (120, 40));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f
    }

    /// The page, the change read by an agent.
    fn judged(checks: &[&str]) -> Self {
        let mut f = Self::with_checks(checks);
        f.keys(":");
        let id = f.ask();
        f.answered(id, DECISIONS);
        f
    }

    /// The decision that's selected, by what's at stake.
    fn stake(&mut self) -> String {
        let page = self.app.overview.as_mut().expect("open").page();
        page.decision().map_or(String::new(), |of| of.stake.clone())
    }

    /// What's at stake, down the list, with what was decided.
    fn listed(&mut self) -> Vec<String> {
        let page = self.app.overview.as_mut().expect("open").page();
        let decisions = page.said().decisions.iter();
        let says = |of: &crate::tui::overview::page::board::Decision| match &of.made {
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

    fn command(&mut self, command: Command) {
        let (reply, _answer) = Reply::channel();
        let command = Event::Control(Inbound::Command(command, reply));
        assert_eq!(self.app.event(command), None);
        self.settle();
    }

    /// The viewer was asked to run nothing and to send nothing.
    fn did_nothing(&mut self) {
        assert_eq!(self.ran, 0, "a check");
        let (asks, stops) = self.app.take_agent_work();
        assert!(asks.is_empty() && stops.is_empty(), "{asks:?} {stops:?}");
        assert!(self.app.take_handoff().is_none());
        assert!(self.app.confirm.is_none() && !self.app.grouping.busy());
    }
}

/// Nothing runs a check or asks an agent but the keys for that: not the page
/// opening, or again with a verdict kept, a refresh, another diff, the
/// mouse, the moves in it, or the control API.
#[test]
fn only_their_keys_run_a_check_or_an_agent() {
    let f = Fixture::judged(&["test: true", "lint: make lint"]);
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":");
    f.has("3 decisions before this can go in");
    f.did_nothing();
    f.keys("q:jjkGgv");
    f.did_nothing();
    // Every key of the decisions, to none left.
    f.keys("jaJKcfx");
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

/// `r` runs the checks once the user agreed to these: before that the page
/// lists them, and only `enter` runs them.
#[test]
fn the_first_run_of_the_checks_is_asked_about() {
    let mut f = Fixture::with_checks(&["test: make test && make -C sub", "make lint"]);
    // The question turns to the details, which have them.
    f.keys(":r");
    f.has("make test && make -C sub");
    f.press(Key::Esc);
    f.has("r runs them");
    for no in [Key::Esc, Key::Char('r'), Key::Char('y'), Key::Char('v')] {
        f.keys("r");
        f.has("run these 2 checks? enter runs · esc doesn't");
        f.has("make test && make -C sub");
        f.has("make lint");
        f.press(no);
        f.has("nothing run");
        f.did_nothing();
        assert!(f.app.overview_shown());
    }
    f.keys("r");
    f.press(Key::Enter);
    assert_eq!(f.ran, 1);
    // One typed before the question showed isn't its answer.
    key(&mut f.app, 'r');
    f.app
        .event(Event::Input(Input::Key(Key::Enter, Mods::NONE)));
    f.settle();
    assert_eq!(f.ran, 1);
}

/// Without any set up the page says how to, and the key does.
#[test]
fn without_checks_the_page_says_how_to_have_some() {
    let mut f = Fixture::new();
    f.keys(":");
    f.has("whether it works: no checks set up · see");
    f.has("docs/checks.md");
    f.press(Key::Esc);
    f.details();
    let how = "none set up: git config --add dffy.check 'test: …' adds one";
    f.has(how);
    f.keys("r");
    assert!(f.status().contains(how), "{}", f.status());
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
/// the change, what goes with it, and how long it takes; and names the
/// agent once the plugin has.
#[test]
fn the_question_names_who_reads_the_change() {
    let f = Fixture::with_checks(&["test: true"]);
    f.prompt("Make flags take a number");
    let mut f = Fixture::open(f.dir, &[], (80, 24));
    f.keys(":R");
    // What's sent first, and how long it takes as the width lets it.
    f.has("enter: sends 6 files twice to an agent, your checks and prompts · a few");
    let agent = Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: Some("runs your own hooks".to_owned()),
        with: None,
    };
    f.app.event(Event::Agents(Ok(vec![agent].into())));
    // One typed before that showed isn't its answer.
    f.press(Key::Enter);
    f.has("nothing sent");
    f.app.entered = None;
    f.keys("R");
    f.has("enter: sends 6 files twice to claude, your checks and prompts · a few");
    f.press(Key::Enter);
    let [(_, prompt), _] = f.asks().try_into().expect("two reads");
    assert!(prompt.contains("Make flags take a number"), "{prompt}");
    assert!(prompt.contains("test"), "{prompt}");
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
    f.has("sends 5 files twice to claude, runs your own hooks");
    let mut f = Fixture::judged(&[]);
    f.app.event(Event::Agents(Ok(vec![agent()].into())));
    f.keys("R");
    f.has("sends the change's ");
    f.lacks("runs your own hooks");
}

/// What a run took is in the details, and in the question before the next
/// one, which also says what of the config the agent is run with.
#[test]
fn a_run_that_was_says_what_it_took() {
    use crate::plugin::agent::{Heard, Used};
    let used = |cost| Used {
        turns: Some(61),
        tokens: Some(421_100),
        cost,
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
    for (cost, words, last) in [
        (
            Some(420_000),
            "122 turns · $0.84 · first decision after 38s",
            "last time: 2m 10s, $0.84",
        ),
        (
            Some(1_234_567),
            "122 turns · $2.47 · ",
            "last time: 2m 10s, $2.47",
        ),
        (
            Some(900),
            "122 turns · under $0.01 · ",
            "2m 10s, under $0.01",
        ),
        (
            None,
            "122 turns · 842,200 tokens · ",
            "last time: 2m 10s · up to",
        ),
    ] {
        let mut f = Fixture::with_checks(&[]);
        f.keys(":");
        let id = f.ask();
        for id in [id, super::summary::twin(id)] {
            let heard = Heard::Used(used(cost));
            f.app.event(Event::AgentHeard { id, heard });
        }
        f.app
            .grouping
            .ran_for(id, [130, 38].map(Duration::from_secs));
        f.answered(id, DECISIONS);
        f.press(Key::Tab);
        f.has("took 2m 10s · 2 agents · ");
        f.has(words);
        let ready = Ready {
            agents: vec![agent.clone()],
            outdated: None,
        };
        f.app.event(Event::Agents(Ok(ready)));
        f.keys("R");
        f.has("enter: sends 6 files twice to claude · sonnet · low · ");
        f.has(last);
        // Where not all of it has room, what's sent goes first.
        git(f.dir.path(), &["config", "dffy.check", "test: true"]);
        let mut f = Fixture::open(f.dir, &[], (120, 40));
        f.keys(":");
        let agents = vec![Agent {
            name: "an-agent-with-a-long-name".to_owned(),
            ..agent.clone()
        }];
        f.app.event(Event::Agents(Ok(agents.into())));
        f.keys("R");
        f.has(" · sonnet · low, your checks · last time: 2m 10s");
    }
}

/// A plugin that can't do what this dffy asks of one is named on the page,
/// whatever it answered.
#[test]
fn an_old_plugin_is_named() {
    let mut f = Fixture::judged(&[]);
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
    let mut f = Fixture::judged(&[]);
    for text in [
        " HOLD ",
        "3 decisions before this can go in",
        "▸ Flags take a number now.",
        "Customer data",
        "the 3 things to decide, one key on each",
    ] {
        f.has(text);
    }
    f.lacks("has an agent");
    assert_eq!(f.stake(), "");
    f.keys("j");
    f.has("If it goes in as is: what people wrote is gone. It can't be");
    f.keys("j");
    assert_eq!(f.stake(), "Existing users");
    for text in [
        "src/flags.rs:2",
        "  2 +│ fn alpha(x: u8) {}",
        "If it goes in as is: someone turns on what they didn't ask for.",
        " a  accept",
        " f  say what to change",
    ] {
        f.has(text);
    }
    f.lacks("ask the author");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 1)));
    f.press(Key::Backspace);
    assert!(f.app.overview_shown());
    assert_eq!(f.stake(), "Existing users");
}

/// `a` accepts, which counts at once, and goes to the next one left; it
/// sinks, and the key again or `u` takes it back. It's so in the next
/// viewer too, until its code changes.
#[test]
fn a_decision_is_accepted_and_taken_back() {
    let mut f = Fixture::judged(&[]);
    assert_eq!(f.listed(), ["Customer data", "Existing users", "API"]);
    f.keys("ja");
    f.has("2 decisions before this can go in");
    assert_eq!(f.stake(), "Existing users");
    assert_eq!(
        f.listed(),
        ["Existing users", "API", "Customer data ✓ accepted"]
    );
    f.keys("G");
    assert_eq!(f.stake(), "Customer data");
    f.has(" u  undo");
    f.keys("a");
    f.has("3 decisions before this can go in");
    assert_eq!(f.stake(), "Customer data");
    f.keys("a");
    f.keys("Gu");
    f.has("3 decisions before this can go in");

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

/// `f` leaves a thread to fix it, which nothing is handed yet, and takes it
/// back.
#[test]
fn a_decision_is_to_be_fixed() {
    let mut f = Fixture::judged(&[]);
    f.keys("jf");
    f.press(Key::Enter);
    f.has("2 decisions before this can go in");
    assert!(f.app.take_handoff().is_none());
    let threads = |f: &Fixture| f.app.comments.as_ref().expect("there").counts().0;
    assert_eq!(threads(&f), 1);
    f.keys("G");
    f.has("● to be fixed");
    f.keys("f");
    f.has("3 decisions before this can go in");
    assert_eq!(threads(&f), 0);
    assert_eq!(f.stake(), "Customer data");
    f.keys("f");
    f.press(Key::Enter);
    f.keys("Gu");
    f.has("3 decisions before this can go in");
    assert_eq!(threads(&f), 0);
}

/// Your own work has no author to ask, and without an agent nothing can be
/// handed one: the keys say why.
#[test]
fn a_key_that_cant_says_why() {
    let mut f = Fixture::judged(&[]);
    f.keys("jc");
    let status = f.status();
    assert!(status.contains("there's no author to ask"), "{status}");
    (f.app.find_agent, f.app.agent_found) = (|| false, false);
    f.keys("f");
    let status = f.status();
    assert!(status.contains("no agent can fix it"), "{status}");
    f.lacks(" f  fix it");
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
    let mut f = Fixture::judged(&["test: make test"]);
    f.keys("jaaa");
    f.has("it's ready: test didn't run");
    f.has("run your checks");

    let mut f = Fixture::judged(&[]);
    f.keys("jaaa");
    f.lacks("run your checks");
    assert_eq!(f.stake(), "");
    f.has(" YOUR CALL ");
    f.has("Nothing left to decide");
    f.has("dffy can't say that it's ready: nothing was checked");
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
    f.keys("jf");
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
    let mut f = Fixture::judged(&[]);
    f.lacks("to send");
    f.keys("jf");
    f.press(Key::Enter);
    f.has("1 fix to send · S sends now");
    f.keys("G");
    assert_eq!(f.stake(), "Customer data");
    f.has("● to be fixed · S sends it now");
    f.lacks("goes to your agent");
    f.app.resize(160, 40);
    f.has("● to be fixed · goes to your agent once you're done here · S sends it now");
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
    let mut f = Fixture::judged(&[]);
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
    f.keys("G");
    f.sent_to_claude();
    f.keys("u");
    let status = f.status();
    assert!(status.contains("it was sent to claude already"), "{status}");
    f.sent_to_claude();
    assert_eq!(f.threads(), 2);

    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":G");
    f.sent_to_claude();
    f.lacks("to send");
}

/// Fixes reaching an agent once the page is closed are sent all the same,
/// in the next viewer too.
#[test]
fn a_fix_is_sent_with_the_page_closed() {
    let mut f = Fixture::judged(&[]);
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("S");
    let handoff = f.app.take_handoff().expect("handed over");
    f.press(Key::Esc);
    assert!(f.app.overview.is_none(), "closed");
    f.reached(handoff.what.roots());
    f.keys(":G");
    f.sent_to_claude();
    f.lacks("to send");

    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.keys(":G");
    f.sent_to_claude();
}

/// `h` in the diff sends every open thread of yours, which counts for the
/// fixes among them: those with your words. One of the agent's words alone
/// isn't yours, so it isn't sent.
#[test]
fn sending_your_open_threads_sends_your_fixes() {
    let mut f = Fixture::judged(&[]);
    f.keys("jf");
    f.press(Key::Enter);
    f.keys("fKeep flags under 256");
    f.press(Key::Enter);
    let (agents, yours) = (f.root_of("customer data"), f.root_of("existing users"));
    f.press(Key::Esc);
    f.keys("h");
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    let roots = handoff.what.roots();
    assert_eq!(roots, [yours], "not {agents}");
    f.reached(roots);
    f.keys(":");
    f.has("1 fix to send · S sends now");
    f.keys("G");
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
    let mut f = Fixture::with_checks(&[]);
    f.keys(":");
    let id = f.ask();
    let said = r#"{"decision":{"stake":"API","says":"It's so","proof":[{"path":"src/main.rs","lines":"5"}]}}"#;
    let heard = Heard::Said(format!("{said}\n"));
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    f.has(" READING    1 decision so far · ");
    f.press(Key::Esc);
    f.settle();
    assert_eq!(f.listed(), ["API"]);
    f.has("1 decision before this can go in");
    f.has("the agent didn't finish · R has an agent read it");
    f.keys("ja");
    f.has("didn't finish reading it.");
}

/// The details are a key away, and so is the way back.
#[test]
fn the_details_are_a_key_away() {
    let mut f = Fixture::judged(&[]);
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
    let f = Fixture::with_checks(&["test: make test"]);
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
        "Checks        not run · r runs them",
        "1 table changed",
        "Dependencies  2 files",
        "Size          +22 -7 in 9 files",
        "whether it works: r runs your checks",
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
    f.keys("jj");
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
    let mut f = Fixture::with_checks(&[]);
    f.keys(":");
    let id = f.ask();
    f.said(id, AgentSaid::Progress("thinking…".to_owned()));
    f.has("an agent is reading the change · 0s");
    f.has("thinking…");
    assert!(f.app.deadline().is_some());
    let clock = f.app.read_for.as_mut().expect("it runs");
    clock.started -= Duration::from_secs(192);
    clock.heard -= Duration::from_secs(125);
    f.app.event(Event::Tick);
    f.has("an agent is reading the change · 3m 12s");
    f.has("nothing heard for 2m · esc stops it");
    f.said(id, AgentSaid::Progress("reading…".to_owned()));
    f.lacks("nothing heard");
    f.has("reading…");
}

/// What an agent raises shows as it reads, at the foot, with nothing moved
/// that's selected; what dffy is sure of gives way once none of it is, and
/// it's all in order at the end.
#[test]
fn decisions_come_as_the_agent_reads() {
    use crate::plugin::agent::Heard;
    let decision = |stake: &str, lines: &str| {
        format!(
            r#"{{"decision":{{"stake":"{stake}","says":"It's so","proof":[{{"path":"src/main.rs","lines":"{lines}"}}]}}}}"#
        ) + "\n"
    };
    let (api, data) = (decision("API", "5"), decision("customer data", "6"));
    let f = Fixture::with_checks(&[]);
    std::fs::write(f.dir.path().join("go.mod"), "module m\n").expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys(":");
    f.keys("j");
    let fact = "▸ Dependencies  1 file  go.mod";
    f.has(fact);
    let id = f.ask();
    let hear = |f: &mut Fixture, words: &str| {
        let heard = Heard::Said(words.to_owned());
        f.app.event(Event::AgentHeard { id, heard });
        f.settle();
    };
    f.has(fact);
    hear(&mut f, &api);
    f.has("1 decision so far");
    assert_eq!(f.listed(), ["API"]);
    f.has(fact);
    f.keys("g");
    f.lacks("go.mod");
    f.keys("ja");
    hear(&mut f, &data);
    assert_eq!(f.listed(), ["API ✓ accepted", "Customer data"]);
    f.keys("jj");
    assert_eq!(f.stake(), "Customer data");
    f.answered(id, "{\"done\":true}");
    f.has("1 decision before this can go in");
    assert_eq!(f.listed(), ["Customer data", "API ✓ accepted"]);
    assert_eq!(f.stake(), "Customer data");
}

/// Answers that there's nothing to decide.
const READY: &str = r#"{"summary":"Flags take a number now.","decisions":[]}"#;

impl Fixture {
    /// The page, nothing to decide on it, and with a check that passed.
    fn ready() -> Self {
        let mut f = Self::with_checks(&["test: make test"]);
        checks::pass_in(f.dir.path(), &f.dir.path().join(".git/state"));
        f.keys(":");
        let id = f.ask();
        f.answered(id, READY);
        f.has("Nothing left to decide");
        f.has("checks ✓ passed");
        f
    }
}

/// It's ready once nothing's left, the checks pass and an agent read all of
/// the code, what it wasn't sent too, and else what wasn't read is said at
/// the top and on the map.
#[test]
fn it_is_ready_once_all_of_it_was_read() {
    use crate::plugin::agent::Heard;
    for all in [true, false] {
        let f = Fixture::with_checks(&["test: make test"]);
        let more = f.dir.path().join("src/fresh/more.rs");
        let wide = format!("pub fn on() {{}}\n// {}\n", "x".repeat(3000));
        std::fs::write(more, wide).expect("write");
        let mut f = Fixture::open(f.dir, &[], (120, 40));
        checks::pass_in(f.dir.path(), &f.dir.path().join(".git/state"));
        f.keys(":");
        let id = f.ask();
        let files = all.then(|| "src/fresh/more.rs".to_owned());
        for id in [id, super::summary::twin(id)] {
            let heard = Heard::Read(Some(files.iter().cloned().collect()));
            f.app.event(Event::AgentHeard { id, heard });
        }
        f.answered(id, READY);
        f.has("Nothing left to decide");
        if all {
            f.has(" READY ");
            f.has("4 files given · 1 opened");
            f.lacks("not read");
            f.app.resize(160, 40);
            f.has("4 files given · 1 opened · 1 doc left out");
        } else {
            f.has(" YOUR CALL ");
            f.has("didn't see the agent open 1");
            f.has("1 file not read");
            f.app.resize(160, 40);
            f.has("4 files given · 0 opened · 1 unread · 1 doc left out");
        }
    }
}

/// On a review `c` makes a decision a question to its author, which is
/// posted once nothing's left.
#[test]
fn a_decision_is_asked_of_the_author() {
    let mut f = Fixture::with_checks(&[]);
    let dir = std::rc::Rc::clone(&f.dir);
    let prepare = (f.app).start_review("test".to_owned(), session(&dir, HEAD, None));
    said(&mut f.app, prepare, Said::Done(Ok(())));
    described(&mut f.app, DESCRIBED);
    f.settle();
    f.keys(":");
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.keys("jj");
    f.has(" c  ask the author");
    let drafts = |f: &Fixture| f.app.comments.as_ref().expect("there").counts().0;
    f.keys("c");
    f.press(Key::Enter);
    f.has("2 decisions before this can go in");
    assert_eq!(drafts(&f), 1);
    f.keys("G");
    f.has("? asked");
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
        let mut f = Self::with_checks(&[]);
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
    fn threads(&self) -> usize {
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
    use crate::plugin::review::{CheckState, HostCheck, HostChecks, Merge, Push, Unmerged};
    let reason = |words: &str, review| Unmerged {
        words: words.to_owned(),
        review,
    };
    for (more, ready) in [(None, true), (Some("it's a draft"), false)] {
        let mut f = Fixture::with_checks(&[]);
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
    f.app.resize(80, 24);
    f.lacks(asks);
    f.keys("c");
    let question = format!("{asks} If it isn't: someone turns on what they didn't ask for.");
    assert_eq!(f.writing(), Some(question));
    f.has("what to ask the author?");
    f.has(asks);
    f.press(Key::Esc);
    assert_eq!((f.threads(), f.writing()), (0, None));
    f.keys("c");
    f.ctrl('u');
    f.press(Key::Enter);
    assert!(f.status().contains("nothing to ask"), "{}", f.status());
    assert_eq!((f.threads(), f.writing().as_deref()), (0, Some("")));
    f.keys("Up to 255, or more?");
    f.press(Key::Enter);
    assert_eq!(f.threads(), 1);
    let asked = ("you".to_owned(), "Up to 255, or more?".to_owned());
    assert_eq!(f.thread_of("existing users"), asked);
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
            "goes to the first thing to decide",
        ),
        (one("API", "It deletes all", "5"), "that changed just now"),
    ] {
        let mut f = Fixture::with_checks(&[]);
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
        press(&mut f.app, Key::Char('a'));
        f.settle();
        assert!(f.status().contains(status), "{}", f.status());
        assert!(f.listed().iter().all(|of| !of.contains("accepted")));
    }
}

/// While what was decided is being kept, nothing's said to be left, nor
/// that it's ready.
#[test]
fn what_is_being_kept_isnt_left() {
    let mut f = Fixture::judged(&[]);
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
    let mut f = Fixture::judged(&[]);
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
    let threads: Vec<&str> = kept.comments.iter().map(|of| of.text.as_str()).collect();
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
        let says = f.screen().contains(" f  say what to change");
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

    fn ctrl(&mut self, c: char) {
        self.app
            .event(Event::Input(Input::Key(Key::Char(c), Mods::CTRL)));
        self.settle();
    }
}

/// `f` opens a box to say what to change, empty as the agent says no more
/// than what the decision does: what's written goes first in the thread,
/// before what the agent said. Only you can say what to do of a decision
/// that needs you, so empty it does nothing; of one the agent says to fix,
/// it leaves the agent's words alone.
#[test]
fn what_you_say_to_fix_goes_first() {
    let mut f = Fixture::judged(&[]);
    f.keys("jjf");
    assert_eq!(f.stake(), "Existing users");
    assert_eq!(f.writing().as_deref(), Some(""));
    f.has("what should change?");
    f.has("enter makes the thread · esc cancels");
    f.lacks(" a  accept");
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains("only you can say what to do"), "{status}");
    assert_eq!((f.threads(), f.writing().as_deref()), (0, Some("")));
    f.keys("Keep flags under 256");
    // Where it has no room beside the list, it's over it.
    f.app.resize(80, 24);
    f.has("Keep flags under 256▏");
    f.lacks("API");
    f.app.resize(120, 40);
    f.press(Key::Enter);
    assert_eq!(f.writing(), None);
    f.has("2 decisions before this can go in");
    // Under the user's name, as what they say is what to do.
    let said = "Keep flags under 256\n\nA flag above 255 wraps\n\n\
                If it goes in as is: someone turns on what they didn't ask for.";
    assert_eq!(
        f.thread_of("existing users"),
        ("you".to_owned(), said.to_owned())
    );
    assert!(f.app.take_handoff().is_none());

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

/// The box of a decision the agent takes back as it's written in closes,
/// and says so.
#[test]
fn a_box_of_what_is_taken_back_closes() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::with_checks(&[]);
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
    let mut f = Fixture::judged(&[]);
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
    let mut f = Fixture::judged(&[]);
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

/// Quitting while an agent reads is asked about, and what it said until then
/// is kept.
#[test]
fn a_quit_while_an_agent_reads_keeps_what_it_said() {
    use crate::plugin::agent::Heard;
    let mut f = Fixture::with_checks(&[]);
    f.keys(":");
    let id = f.ask();
    let said = r#"{"decision":{"stake":"API","says":"It's so","proof":[{"path":"src/main.rs","lines":"5"}]}}"#;
    let heard = Heard::Said(format!("{said}\n"));
    f.app.event(Event::AgentHeard { id, heard });
    f.settle();
    f.keys("qq");
    let status = f.status();
    let words = "still reading: q again quits, and keeps what it said so far";
    assert!(status.contains(words), "{status}");
    assert_eq!(press(&mut f.app, Key::Char('q')), Some(Action::Quit));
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
    let mut f = Fixture::with_checks(&[]);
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
    f.lacks("checks ✓ passed");
    f.settle();
    f.has("1 file changed since");
    f.edit("src/main.rs", FILES[4].2);
    f.lacks("changed since");
    f.has("checks ✓ passed");
}

/// With the page left for what it opened, nothing is read for it: that's
/// for when it shows again.
#[test]
fn the_page_left_reads_nothing_of_the_checks() {
    let mut f = Fixture::ready();
    f.press(Key::Tab);
    f.press(Key::Enter);
    assert!(!f.app.overview_shown() && f.app.overview_open());
    f.edited("src/main.rs", "fn main() { 2; }\n");
    let update = f.set_rescanned();
    f.app.event(Event::Refreshed(update));
    let errands = f.app.take_errands();
    assert!(errands.is_empty(), "{}", errands.len());
    f.settle();
    f.press(Key::Backspace);
    f.has("test not run since the code changed");
}

/// A refresh that comes as what's kept is read leaves it to be read again.
#[test]
fn what_is_kept_shows_whatever_comes_as_its_read() {
    let mut f = Fixture::judged(&[]);
    f.press(Key::Tab);
    f.keys("v");
    f.has("2 of 3 left");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    // The groups are read, as the outline shows those alone.
    f.app.show_outline();
    f.settle();
    f.keys(":");
    press(&mut f.app, Key::Char(':'));
    let late = f.work();
    let kept = |event: &Event| matches!(event, Event::GroupsKept { .. });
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

/// With more checks than fit, what scrolls shows the rest of them, and
/// `enter` runs them once the last was on screen.
#[test]
fn every_check_is_shown_before_they_run() {
    let many: Vec<String> = (0..90).map(|i| format!("c{i}: make c{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let mut f = Fixture::with_checks(&many);
    f.keys(":r");
    f.lacks("make c89");
    for _ in 0..2 {
        f.press(Key::Enter);
        assert_eq!(f.ran, 0);
        let status = f.status();
        assert!(status.contains("scroll to the last of them"), "{status}");
    }
    f.keys("jjk");
    f.press(Key::PageDown);
    let wheel = |delta| Event::Input(Input::Scroll { delta, x: 5, y: 5 });
    f.app.event(wheel(1));
    f.settle();
    f.lacks("nothing run");
    f.has("make c50");
    f.lacks("make c89");
    f.press(Key::Enter);
    assert_eq!(f.ran, 0);
    for _ in 0..3 {
        f.press(Key::PageDown);
    }
    f.press(Key::PageUp);
    f.has("make c50");
    f.press(Key::Enter);
    assert_eq!(f.ran, 1);
    // Any other key is no, whatever shows.
    f.keys("rG");
    f.press(Key::Esc);
    f.has("nothing run");
    assert_eq!(f.ran, 1);
}

/// How prompts are kept was said once it was on screen, and not before.
#[test]
fn the_notice_is_seen_on_screen() {
    let f = Fixture::with_checks(&["a: a", "b: b"]);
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
    f.has("NOT READ YET     R  has claude read it");
    f.did_nothing();
}

/// No terminal is too narrow for the page, nor too low, whatever's on it.
#[test]
fn a_tiny_terminal_has_the_page() {
    let mut f = Fixture::judged(&["test: true", "lint: make lint"]);
    // The change itself, a decision, its code, one that's decided, and the
    // question whether to run the checks.
    for keys in ["", "j", "l", "ha", "r"] {
        f.app.resize(80, 24);
        f.keys(keys);
        for width in 1..20 {
            for height in [1, 2, 3, 5, 24, 60] {
                f.app.resize(width, height);
                f.screen();
                if keys != "r" {
                    f.keys("J");
                }
            }
        }
    }
}

/// What a decision is about stays where it is as lines come above it, for
/// as long as it takes to read that too.
#[test]
fn a_decision_opens_the_line_its_about() {
    let mut f = Fixture::judged(&[]);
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
        body: vec!["They wrapped. ".repeat(40), "The end.".to_owned()],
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
    let mut f = Fixture::judged(&[]);
    let id = f.ask();
    f.said(
        id,
        AgentSaid::Answered(Err("claude failed: overloaded".to_owned())),
    );
    f.has("claude failed: overloaded");
    f.has("3 decisions before this can go in");
}
