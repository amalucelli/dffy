use super::support::*;
use crate::plugin::agent::{Agent, Answer, Cwd, Request, Said};
use crate::review::groups::Subject;
use crate::tui::worker;

/// A working tree's changes in the outline: `src/flags.rs` with a
/// declaration changed, a function gone and one new, which `src/main.rs`
/// uses, with a line outside its functions, then a test and a README.
struct Fixture {
    app: App,
    set: ChangeSet,
    repo: Repo,
    dir: std::rc::Rc<tempfile::TempDir>,
}

const FILES: [(&str, &str, &str); 4] = [
    ("README.md", "# demo\n", "# demo\n\nMore.\n"),
    (
        "src/flags.rs",
        "fn flags() {}\nfn gone() {}\n",
        "fn flags(x: u8) {}\npub fn early_flags() {}\n",
    ),
    (
        "src/main.rs",
        "fn main() {}\n",
        "use flags;\n\nfn main() {\n    flags::early_flags();\n}\n",
    ),
    ("tests/api.rs", "fn api() {}\n", "fn api() { 1; }\n"),
];

/// How many changes [`FILES`] are: three, two, one and the README.
const CHANGES: usize = 7;

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("git runs")
        .success();
    assert!(ok, "git {args:?}");
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        git(dir.path(), &["init", "-q", "-b", "main"]);
        for folder in ["src", "tests"] {
            std::fs::create_dir(dir.path().join(folder)).expect("mkdir");
        }
        for (path, old, _) in FILES {
            std::fs::write(dir.path().join(path), old).expect("write");
        }
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "first"]);
        for (path, _, new) in FILES {
            std::fs::write(dir.path().join(path), new).expect("write");
        }
        Self::open(std::rc::Rc::new(dir))
    }

    /// A viewer started in `dir`.
    fn open(dir: std::rc::Rc<tempfile::TempDir>) -> Self {
        let repo = Repo::discover(dir.path()).expect("repo");
        let spec = repo.resolve(&[], false, false).expect("resolves");
        let mut set = ChangeSet::new(repo.clone(), spec, Revisions::default(), &[], false);
        let mut app = App::new(
            &Config::default(),
            Theme::default_theme(),
            "working tree".to_owned(),
            None,
            (120, 24),
            Indicators::Classic,
        );
        app.find_agent = || true;
        app.set_selected(Revisions::default(), Config::default().default_diff);
        app.set_snapshots(spec.snapshots(false));
        app.set_branch(Some("main".to_owned()));
        let comments = review::local_file(&repo).expect("a file");
        app.set_comments(comments.expect("in a repository"));
        set.enumerate(|change| {
            app.event(Event::Enumerated(change));
            ControlFlow::Continue(())
        })
        .expect("enumerates");
        app.event(Event::EnumerationDone(None));
        let mut fixture = Self {
            app,
            set,
            repo,
            dir,
        };
        fixture.settle();
        fixture
    }

    /// Does what the loop and the workers would, until there's no more.
    fn settle(&mut self) {
        let settings = worker::Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        };
        loop {
            self.app.dirty = true;
            self.app.draw();
            let mut events = Vec::new();
            for work in self.app.take_sorting() {
                events.push(match work {
                    Sorting::Kept(then) => {
                        let Some(subject) = self.app.groups_subject(&self.repo, &[]) else {
                            continue;
                        };
                        if then == Then::Listed && self.app.shows_kept(&subject) {
                            continue;
                        }
                        self.kept(subject, then)
                    }
                    Sorting::Read { id, reading, diff } => Event::SortPrepared {
                        id,
                        prepared: reading.prepare(&self.repo, *diff).map(Box::new),
                    },
                    Sorting::Take { id, taking } => Event::SortTaken {
                        id,
                        taken: taking.take().map(Box::new),
                    },
                });
            }
            let pass = self.app.take_outline_pass().into_iter().flatten();
            let sides = self.app.overview_sides();
            let pass = pass.map(|(file, version, change)| Job::Outline {
                file,
                version,
                change,
                sides: sides.clone(),
            });
            let jobs: Vec<Job> = self.app.jobs().into_iter().chain(pass).collect();
            let done = (jobs.into_iter()).filter(|job| {
                matches!(
                    job,
                    Job::Diff { .. } | Job::Outline { .. } | Job::Uses(_) | Job::Sort(_)
                )
            });
            events.extend(
                done.map(|job| Event::Diffed(worker::run(job, Some(&self.repo), &settings))),
            );
            place(&mut self.app);
            if events.is_empty() {
                return;
            }
            for event in events {
                self.app.event(event);
            }
        }
    }

    /// What's kept of `subject`, read for `then`.
    fn kept(&self, subject: Subject, then: Then) -> Event {
        Event::GroupsKept {
            diff: self.app.diffs(),
            kept: Kept::read(&subject, self.app.overview_open()),
            subject,
            then,
        }
    }

    fn key(&mut self, c: char) {
        self.press(Key::Char(c));
    }

    /// From the files to the outline, past the overview.
    fn outline(&mut self) {
        self.key(':');
        self.key(':');
    }

    fn press(&mut self, key: Key) {
        match press(&mut self.app, key) {
            Some(Action::Retarget {
                revisions: Some(revisions),
                ..
            }) => {
                self.list(revisions);
                self.app.event(Event::Retargeted {
                    asked: 1,
                    listed: true,
                });
            }
            Some(Action::Quit) => panic!("quit"),
            _ => {}
        }
        self.settle();
    }

    /// Lists `revisions` from now on.
    fn list(&mut self, revisions: Revisions) {
        self.set.set_revisions(revisions);
        if let Some(update) = self.set.rescan().expect("rescans") {
            self.app.set_snapshots(update.snapshots);
            self.app.event(Event::Refreshed(update));
        }
    }

    /// Asks for a run, to the question and past it. Returns the run.
    fn run(&mut self) -> (u64, String) {
        self.key('`');
        self.confirm()
    }

    /// Answers the question before a run, which nothing else starts.
    fn confirm(&mut self) -> (u64, String) {
        let shown = self.status();
        assert!(shown.contains("sort? enter sends "), "{shown}");
        assert_eq!(self.asks(), []);
        self.press(Key::Enter);
        self.ask()
    }

    fn said(&mut self, id: u64, said: Said) {
        self.app.event(Event::Agent { id, said });
        self.settle();
    }

    /// The runs asked for, as their id and prompt.
    fn asks(&mut self) -> Vec<(u64, String)> {
        let (asks, _) = self.app.take_agent_work();
        (asks.into_iter())
            .map(|(id, request, cwd)| match request {
                Request::Ask {
                    agent: None,
                    prompt,
                    ..
                } => {
                    assert_eq!(cwd, Cwd::Worktree);
                    (id, prompt)
                }
                request => panic!("{request:?}"),
            })
            .collect()
    }

    /// The run asked for.
    fn ask(&mut self) -> (u64, String) {
        let [ask] = self.asks().try_into().expect("one ask");
        ask
    }

    /// Presses the key and has claude answer with `groups`, each a title,
    /// a risk and words its changes are listed by, and `problems`.
    fn sort(&mut self, groups: &[(&str, &str, &[&str])], problems: &str) {
        let (id, prompt) = self.run();
        self.said(id, Said::Asking(claude()));
        self.said(id, answered(&prompt, groups, problems));
    }

    /// [`Fixture::sort`] into two groups, with a change left out.
    fn sorted() -> Self {
        let mut f = Self::new();
        f.sort(
            &[
                (
                    "Read flags early",
                    "high",
                    &["flags", "early_flags", "main"],
                ),
                ("Words", "low", &["README"]),
            ],
            "",
        );
        f.app.message = None;
        f
    }

    /// Edits the file at `path`, as watch mode picks it up.
    fn edit(&mut self, path: &str, text: &str) {
        std::fs::write(self.dir.path().join(path), text).expect("write");
        let update = self.set.refresh(&[path.into()]).expect("refreshes");
        self.app.event(Event::Refreshed(update.expect("a change")));
        self.settle();
    }

    /// The tree's panel, its rows' text.
    fn panel(&mut self) -> Vec<String> {
        (screen(&mut self.app).lines())
            .map(|l| {
                let row: String = l.chars().take(32).collect();
                row.trim_start_matches('│').trim().to_owned()
            })
            .collect()
    }

    /// The panel's rows with something on them, under its title.
    fn rows(&mut self) -> Vec<String> {
        (self.panel().into_iter().skip(1))
            .filter(|row| !row.is_empty() && !row.starts_with('└') && *row != "«")
            .filter(|row| !row.contains("───"))
            .collect()
    }

    fn status(&mut self) -> String {
        status(&mut self.app)
    }

    /// The status bar's message goes.
    fn quiet(&mut self) {
        self.app.message = None;
        self.app.dirty = true;
    }

    /// The diff's columns of the screen.
    fn diff(&mut self) -> String {
        (screen(&mut self.app).lines())
            .map(|l| l.chars().skip(34).collect::<String>().trim_end().to_owned() + "\n")
            .collect()
    }
}

fn claude() -> Agent {
    Agent {
        name: "claude".to_owned(),
        default: true,
        mark: Some("read-only sandbox".to_owned()),
        still: None,
        with: None,
    }
}

/// claude's answer to `prompt`: each of `groups` with the changes the
/// prompt lists by its words.
fn answered(prompt: &str, groups: &[(&str, &str, &[&str])], problems: &str) -> Said {
    let number = |word: &str| {
        let list = prompt.split_once("The changes, each").expect("a list").1;
        let mut file = "";
        for line in list.lines() {
            let Some((number, words)) = line.trim().split_once(' ') else {
                continue;
            };
            match number.parse::<usize>() {
                Ok(n) if words.split([' ', ',']).any(|w| w == word) || file.starts_with(word) => {
                    return n;
                }
                Ok(_) => {}
                Err(_) => file = line,
            }
        }
        panic!("{word} in {prompt}");
    };
    let groups: Vec<String> = (groups.iter())
        .map(|(title, risk, words)| {
            let items: Vec<String> = words.iter().map(|w| number(w).to_string()).collect();
            format!(
                r#"{{"title":"{title}","risk":"{risk}","reason":"Because of {title}.","explanation":"It's **bold**.\n\n- one\n- two","items":[{}]}}"#,
                items.join(",")
            )
        })
        .collect();
    let text = format!(
        r#"{{"groups":[{}],"problems":[{problems}]}}"#,
        groups.join(",")
    );
    Said::Answered(Ok(Answer {
        text,
        suggestion: None,
    }))
}

/// `` ` `` opens the outline and, once the user said so, has the default
/// agent sort it, once; what it's doing is in the status bar, the files
/// staying and the keys working, and the groups it answers with take the
/// files' place. The key then shows either, asking nothing.
#[test]
fn the_key_has_an_agent_sort_the_outline() {
    let mut f = Fixture::new();
    key(&mut f.app, '`');
    assert!(f.panel()[0].starts_with("┌ Outline · 4"), "{:?}", f.panel());
    f.settle();
    let (id, prompt) = f.confirm();
    assert!(
        f.status().contains("sorting: asking… · ctrl+x stops it"),
        "{}",
        f.status()
    );
    f.said(id, Said::Asking(claude()));
    f.said(id, Said::Progress("thinking…".to_owned()));
    let shown = f.status();
    assert!(
        shown.contains("sorting: asking claude… thinking…"),
        "{shown}"
    );
    f.key('j');
    f.key('`');
    let shown = f.status();
    assert!(
        shown.contains("still sorting: asking claude… thinking… · ctrl+x stops it"),
        "{shown}"
    );
    assert!(f.panel()[0].contains("Outline"));
    assert_eq!(f.asks(), []);

    let groups: [(&str, &str, &[&str]); 2] = [
        ("Words", "low", &["README"]),
        ("Read flags early", "high", &["flags", "early_flags"]),
    ];
    f.said(id, answered(&prompt, &groups, ""));
    let shown = f.status();
    assert!(shown.contains("claude sorted 3 of 7 changes"), "{shown}");
    assert!(f.panel()[0].starts_with("┌ Groups · 4"), "{:?}", f.panel());
    assert_eq!(
        f.rows(),
        [
            "claude · just now",
            "▶ high Read flags early (2)",
            "▶ low Words (1)",
            "▶ Not sorted (4)",
        ]
    );
    f.key('`');
    assert!(f.panel()[0].starts_with("┌ Outline · 4"), "{:?}", f.panel());
    let shown = f.status();
    assert!(shown.contains("the files · ` shows the groups"), "{shown}");
    f.key('`');
    assert!(f.panel()[0].starts_with("┌ Groups · 4"), "{:?}", f.panel());
    assert_eq!(f.asks(), []);
}

/// Groups fold and unfold, with their changes as the outline marks them;
/// those in none are last, by file, saying why. Every change is somewhere.
#[test]
fn every_change_is_in_a_group_or_not_sorted() {
    let mut f = Fixture::sorted();
    for c in "Glkl".chars() {
        f.key(c);
    }
    f.key('k');
    f.press(Key::Enter);
    assert_eq!(
        f.rows(),
        [
            "claude · just now",
            "▼ high Read flags early (3)",
            "M flags flags.rs",
            "A early_flags ← 1 use: main",
            "b main main.rs",
            "▼ low Words (1)",
            "M README.md",
            "▼ Not sorted (3)",
            "M src/flags.rs",
            "D gone left out",
            "M src/main.rs",
            "· other lines left out",
            "M tests/api.rs",
            "b api left out",
        ]
    );
    let sorted = f.rows().iter().filter(|row| !row.contains('(')).count();
    // Not counting who sorted them, and the files of those not sorted.
    assert_eq!(sorted - 1 - 3, CHANGES);
}

/// On a group's row the diff shows its first change under a block with what
/// the agent says of it, as on each change in it; the block goes with the
/// groups, and leaves the file's threads and the text box as they were.
#[test]
fn a_group_is_explained_at_the_top_of_its_files() {
    let mut f = Fixture::sorted();
    f.key('g');
    f.key('j');
    insta::assert_snapshot!(f.diff());
    let explained = |f: &mut Fixture| f.diff().contains("claude · high risk");
    f.key('l');
    for _ in 0..3 {
        f.key('j');
        assert!(explained(&mut f), "{}", f.diff());
    }
    assert_eq!(f.app.doc.document.pos.file, 2, "src/main.rs");
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 2)));
    f.key('j');
    let shown = f.diff();
    assert!(
        shown.contains("claude · low risk") && !shown.contains("high risk"),
        "{shown}"
    );
    f.key('j');
    assert!(!f.diff().contains("risk"), "on those not sorted");
    f.key('k');
    f.key('`');
    assert!(!f.diff().contains("risk"), "{}", f.diff());
    f.key('`');
    assert!(f.diff().contains("claude · low risk"), "{}", f.diff());

    // A comment on the file comes under it, and its box.
    f.press(Key::Tab);
    f.key('C');
    typed(&mut f.app, "On the file");
    let shown = f.diff();
    let at = |text: &str| {
        shown
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {shown}"))
    };
    assert!(at("claude · low risk") < at("whole file"));
    f.press(Key::Enter);
    let shown = f.diff();
    let at = |text: &str| {
        shown
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {shown}"))
    };
    assert!(at("claude · low risk") < at("On the file"));
    f.key('M');
    f.key('m');
    assert!(f.app.doc.focused().is_some(), "m goes past the block");
    f.key(':');
    let shown = f.diff();
    assert!(
        !shown.contains("risk") && shown.contains("On the file"),
        "{shown}"
    );
}

/// Groups that come, or come back, put the cursor on one, and the diff
/// shows it as it does when the cursor is moved there: from the top of the
/// file shown when that's in it, else of its first change's. The diff is
/// left alone while it has the keys.
#[test]
fn groups_that_come_show_the_one_the_cursor_is_on() {
    let file = |f: &Fixture| f.app.doc.document.pos.file;
    let groups: [(&str, &str, &[&str]); 2] = [
        ("Read flags early", "high", &["early_flags", "main"]),
        ("Words", "low", &["README"]),
    ];
    for (shown, shows, risk) in [(3, 1, "high"), (2, 2, "high"), (0, 0, "low")] {
        for focused in [true, false] {
            let mut f = Fixture::new();
            for _ in 0..shown {
                f.key('f');
            }
            let (id, prompt) = f.run();
            f.said(id, Said::Asking(claude()));
            if !focused {
                f.press(Key::Tab);
                f.key('j');
            }
            let before = f.app.doc.document.pos;
            f.said(id, answered(&prompt, &groups, ""));
            assert_eq!(f.rows()[1], "▶ high Read flags early (2)");
            if !focused {
                assert_eq!(f.app.doc.document.pos, before);
                continue;
            }
            let explained = |f: &mut Fixture| {
                assert_eq!(file(f), shows);
                let diff = f.diff();
                assert!(diff.contains(&format!("claude · {risk} risk")), "{diff}");
            };
            explained(&mut f);

            let mut f = Fixture::open(f.dir);
            for _ in 0..shown {
                f.key('f');
            }
            f.outline();
            explained(&mut f);
        }
    }
}

/// On a narrow screen the groups are over what's said of them: the status
/// bar says which key shows it, and it stays once they're out of the way.
#[test]
fn a_narrow_screen_says_how_to_read_of_a_group() {
    let mut f = Fixture::sorted();
    f.app.resize(60, 24);
    f.quiet();
    let shown = f.status();
    assert!(shown.contains("tab explains it · low risk"), "{shown}");
    f.press(Key::Tab);
    let shown = screen(&mut f.app);
    assert!(shown.contains("claude · low risk"), "{shown}");
    assert!(!shown.contains("Groups"), "{shown}");
}

/// What's said of a group goes while the groups aren't there: the tree
/// hidden, or the comments in its place.
#[test]
fn a_groups_words_go_with_its_panel() {
    let mut f = Fixture::sorted();
    let explained = |f: &mut Fixture| f.diff().contains("claude · low risk");
    assert!(explained(&mut f));
    f.key('t');
    assert!(!explained(&mut f), "{}", f.diff());
    f.key('t');
    assert!(explained(&mut f));
    f.key('i');
    assert!(!explained(&mut f), "{}", f.diff());
    f.key('i');
    assert!(explained(&mut f), "{}", f.diff());
}

/// The title says how many files are still read, if only one: its changes
/// aren't among the groups' yet.
#[test]
fn the_title_says_how_many_files_are_left_to_read() {
    let mut f = Fixture::sorted();
    f.app.doc.document.reread(1);
    f.app.read_uses();
    let pass = f.app.take_outline_pass().expect("a pass");
    assert_eq!(pass.len(), 1);
    assert!(
        f.panel()[0].starts_with("┌ Groups · reading 1 file "),
        "{:?}",
        f.panel()
    );
    f.app.read_uses();
    f.settle();
    assert!(f.panel()[0].starts_with("┌ Groups · 4"), "{:?}", f.panel());
}

/// A change made since is the one that isn't sorted any more, the cursor
/// staying on it; undone, it's back in its group.
#[test]
fn only_what_changed_leaves_its_group() {
    let mut f = Fixture::sorted();
    f.key('g');
    f.key('j');
    f.key('l');
    f.key('j');
    f.key('j');
    let held = |f: &mut Fixture| f.app.tree.definition().map(|(_, name, ..)| name);
    assert_eq!(held(&mut f).as_deref(), Some("early_flags"));
    let flags = FILES[1].2;
    f.edit(
        "src/flags.rs",
        &flags.replace("early_flags() {}", "early_flags() { 1; }"),
    );
    let rows = f.rows();
    assert_eq!(rows[0], "claude · just now · 1 changed");
    assert_eq!(rows[1], "▼ high Read flags early (2)");
    assert!(
        rows.iter().any(|r| r == "A early_flags changed"),
        "{rows:?}"
    );
    assert_eq!(held(&mut f).as_deref(), Some("early_flags"));
    assert!(!f.diff().contains("risk"));
    f.edit("src/flags.rs", flags);
    assert_eq!(f.rows()[0], "claude · just now");
    assert_eq!(f.rows()[1], "▼ high Read flags early (3)");
    assert_eq!(held(&mut f).as_deref(), Some("early_flags"));
    // A file gone from the diff takes its changes along.
    f.edit("README.md", FILES[0].1);
    assert!(
        !f.rows().iter().any(|r| r.contains("Words")),
        "{:?}",
        f.rows()
    );
    assert_eq!(held(&mut f).as_deref(), Some("early_flags"));
}

/// `ctrl+x` stops a run, in the outline and in the diff, which the status
/// bar says; what it still says is ignored. `esc` in the outline leaves it,
/// as with no run.
#[test]
fn ctrl_x_stops_the_run() {
    for pane in [Pane::Tree, Pane::Diff] {
        let mut f = Fixture::new();
        let (id, prompt) = f.run();
        f.said(id, Said::Asking(claude()));
        if pane == Pane::Diff {
            f.press(Key::Tab);
        }
        let shown = f.status();
        assert!(
            shown.contains("sorting: asking claude… · ctrl+x stops it"),
            "{shown}"
        );
        if pane == Pane::Tree {
            f.press(Key::Esc);
            assert!(f.app.grouping.busy() && f.app.pane == Pane::Diff);
            f.press(Key::Tab);
        }
        ctrl(&mut f.app, 'x');
        assert!(f.status().contains("stopped asking claude"));
        assert_eq!(f.app.take_agent_work(), (vec![], vec![id]));
        f.said(id, answered(&prompt, &[("All", "low", &["main"])], ""));
        assert!(f.panel()[0].contains("Outline"), "{:?}", f.panel());
        assert_eq!(f.app.pane, pane);
    }
}

/// What else the status bar says leaves room for the key that stops a run:
/// a row's uses, a thread's keys, the files shown again in the outline's
/// place, which lets the run go on.
#[test]
fn the_key_that_stops_a_run_is_said_beside_the_rest() {
    let mut f = Fixture::new();
    let (id, _) = f.run();
    f.said(id, Said::Asking(claude()));
    for c in "gjljjj".chars() {
        f.key(c);
    }
    f.app.message = None;
    let shown = f.status();
    assert!(
        shown.contains("sorting · ctrl+x stops it · used by main"),
        "{shown}"
    );
    f.key(':');
    let shown = f.status();
    assert!(
        shown.contains("the files · still sorting: asking claude… · ctrl+x stops it"),
        "{shown}"
    );
    f.app.message = None;
    f.press(Key::Tab);
    f.key('C');
    typed(&mut f.app, "On the file");
    f.press(Key::Enter);
    f.app.message = None;
    f.key('m');
    assert!(f.app.doc.focused().is_some());
    f.app.resize(200, 24);
    let shown = f.status();
    assert!(
        shown.contains("r reply") && shown.contains("sorting: asking claude… · ctrl+x stops it"),
        "{shown}"
    );
    f.press(Key::Esc);
    assert!(f.app.grouping.busy(), "it's out of the thread first");
    f.app.resize(60, 24);
    f.quiet();
    let shown = f.status();
    assert!(shown.contains("ctrl+x stops it · sorting"), "{shown}");
    f.press(Key::Esc);
    assert!(f.app.grouping.busy(), "esc stops no run");
    ctrl(&mut f.app, 'x');
    assert!(!f.app.grouping.busy());
}

/// Nothing is sent before `enter` to the question, which says what goes to
/// whom; any other key keeps it. It's asked to sort them again too.
#[test]
fn a_run_is_asked_about_first() {
    let mut f = Fixture::new();
    let question = "sort? enter sends 4 files' code to your agent (+10 -4) · esc keeps";
    f.key('`');
    let shown = f.status();
    assert!(shown.contains(question), "{shown}");
    f.key('j');
    assert!(f.status().contains("nothing sent"), "{}", f.status());
    f.press(Key::Enter);
    assert!(!f.app.grouping.busy());
    f.key('`');
    f.press(Key::Esc);
    assert!(f.status().contains("nothing sent"), "{}", f.status());
    assert!(!f.app.grouping.busy());
    assert_eq!(f.asks(), []);

    let mut f = Fixture::sorted();
    f.key('g');
    f.press(Key::Enter);
    assert!(f.status().contains("files' code"), "{}", f.status());
    f.press(Key::Esc);
    assert!(!f.app.grouping.busy());

    // An `enter` before the question is on screen isn't its answer, and
    // another key before it comes drops it.
    let mut f = Fixture::new();
    key(&mut f.app, '`');
    f.app.take_sorting();
    let subject = f.app.groups_subject(&f.repo, &[]).expect("a diff");
    let kept = f.kept(subject.clone(), Then::Sort);
    f.app.event(kept);
    press(&mut f.app, Key::Enter);
    f.settle();
    assert!(f.app.confirm.is_none() && !f.app.grouping.busy());
    key(&mut f.app, '`');
    f.app.take_sorting();
    key(&mut f.app, 'j');
    let kept = f.kept(subject, Then::Sort);
    f.app.event(kept);
    let shown = f.status();
    assert!(
        shown.contains("not sorted: other input came before"),
        "{shown}"
    );
    assert!(f.app.confirm.is_none());
}

/// The question is asked again when what it said isn't so once it's
/// answered.
#[test]
fn a_question_out_of_date_is_asked_again() {
    let mut f = Fixture::new();
    f.key('`');
    f.edit("README.md", FILES[0].1);
    f.press(Key::Enter);
    assert!(!f.app.grouping.busy());
    let shown = f.status();
    assert!(shown.contains("enter sends 3 files' code"), "{shown}");
    f.app.entered = None;
    f.confirm();
}

/// While the list is being replaced the key waits for the new one, saying
/// so: the one shown is another diff's. Any other key drops that, and so
/// does a list that couldn't be had, until one is.
#[test]
fn the_key_waits_for_the_list_shown_next() {
    let waits = "still listing the changes to sort";
    let start = || {
        let mut f = Fixture::new();
        f.app.checkpoint = Some(f.repo.take_checkpoint().expect("taken"));
        let next = "fn main() { 7; }\n";
        std::fs::write(f.dir.path().join("src/main.rs"), next).expect("write");
        f.outline();
        let action = press(&mut f.app, Key::Char('\''));
        let Some(Action::Retarget {
            revisions: Some(since),
            ..
        }) = action
        else {
            panic!("lists it")
        };
        key(&mut f.app, '`');
        f.settle();
        let shown = f.status();
        assert!(shown.contains(waits), "{shown}");
        (f, since)
    };
    let came = |listed| Event::Retargeted { asked: 1, listed };

    let (mut f, since) = start();
    f.list(since);
    f.settle();
    assert!(f.app.confirm.is_none(), "{}", f.status());
    f.app.event(came(true));
    f.settle();
    let shown = f.status();
    assert!(shown.contains("enter sends 1 file's code"), "{shown}");
    let (_, prompt) = f.confirm();
    assert!(
        prompt.contains("main") && !prompt.contains("README"),
        "{prompt}"
    );

    let (mut f, since) = start();
    f.key('j');
    assert!(!f.status().contains(waits), "{}", f.status());
    f.list(since);
    f.app.event(came(true));
    f.settle();
    assert!(f.app.confirm.is_none());

    let (mut f, since) = start();
    f.app
        .event(Event::RefreshFailed("no such revision".to_owned()));
    f.app.event(came(false));
    f.settle();
    assert!(f.app.confirm.is_none());
    f.key('`');
    let shown = f.status();
    assert!(shown.contains("couldn't be listed"), "{shown}");
    assert!(f.app.confirm.is_none());
    f.list(since);
    f.settle();
    f.key('`');
    f.confirm();
}

/// As the diff is first listed, too: the key then goes on by itself.
#[test]
fn the_key_waits_for_the_first_list() {
    let mut f = Fixture::new();
    f.app.enumerating = true;
    f.key('`');
    let shown = f.status();
    assert!(shown.contains("any other key drops it"), "{shown}");
    f.app.event(Event::EnumerationDone(None));
    f.settle();
    f.confirm();
}

/// What's kept of a diff shown before isn't shown for the one shown now,
/// and a run is of that one.
#[test]
fn what_was_kept_of_another_diff_is_read_again() {
    let mut f = Fixture::sorted();
    let subject = f.app.groups_subject(&f.repo, &[]).expect("a diff");
    let late = f.kept(subject.clone(), Then::Listed);
    f.app.checkpoint = Some(f.repo.take_checkpoint().expect("taken"));
    f.key('\'');
    assert!(!f.app.shows_kept(&subject));
    f.app.event(late);
    assert!(!f.app.shows_kept(&subject));
    assert!(f.app.grouping.groups().is_none());
}

/// A key that doesn't go there, or the filter, leaves the cursor on the
/// first row only for want of others: `enter` then asks nothing. `k` goes
/// there.
#[test]
fn enter_asks_again_only_on_a_row_gone_to() {
    let mut f = Fixture::sorted();
    let nothing_asked = |f: &mut Fixture| {
        assert_eq!(f.rows(), ["claude · just now"]);
        f.quiet();
        assert!(!f.status().contains("asks again"), "{}", f.status());
        f.press(Key::Enter);
        f.key('j');
        f.press(Key::Enter);
        assert!(f.app.confirm.is_none(), "{}", f.status());
        f.press(Key::Enter);
        assert_eq!(f.asks(), []);
        assert!(!f.app.grouping.busy());
    };
    f.key('/');
    for c in "zzzz".chars() {
        f.key(c);
    }
    f.press(Key::Enter);
    nothing_asked(&mut f);
    f.press(Key::Esc);
    assert!(
        matches!(f.app.tree.item(), Some(Item::Group { .. })),
        "back where it was: {:?}",
        f.app.tree.item()
    );

    for (path, old, _) in FILES {
        f.edit(path, old);
    }
    nothing_asked(&mut f);
    f.key('k');
    f.quiet();
    assert!(f.status().contains("enter asks again"), "{}", f.status());
    f.press(Key::Enter);
    assert!(f.status().contains("no changes to sort"), "{}", f.status());
}

/// A run that fails says why until it's seen, the files staying; the key
/// then asks again.
#[test]
fn a_failed_run_says_why_until_its_seen() {
    let mut f = Fixture::new();
    let (id, _) = f.run();
    f.said(id, Said::Asking(claude()));
    f.said(
        id,
        Said::Answered(Err("claude failed: overloaded".to_owned())),
    );
    // Once the note is gone.
    f.app.message = None;
    assert!(
        f.status().contains("claude failed: overloaded"),
        "{}",
        f.status()
    );
    assert!(f.panel()[0].contains("Outline"));
    f.key('j');
    assert!(!f.status().contains("overloaded"), "{}", f.status());
    f.run();
}

/// Without the agent plugin the key says what's missing, and starts nothing.
#[test]
fn without_the_agent_plugin_the_key_says_so() {
    let mut f = Fixture::new();
    f.app.find_agent = || false;
    f.key('`');
    let shown = f.status();
    assert!(shown.contains("dffy-agent isn't installed"), "{shown}");
    assert!(!f.app.grouping.busy());
    assert_eq!(f.asks(), []);
}

/// `enter` on the row saying who sorted the changes sorts them again, the
/// groups staying until the answer; `l` and a tap there don't.
#[test]
fn enter_on_the_first_row_asks_again() {
    let mut f = Fixture::sorted();
    f.key('g');
    let shown = f.status();
    assert!(
        shown.contains("sorted by claude just now · enter asks again"),
        "{shown}"
    );
    f.key('l');
    f.press(Key::Right);
    let (x, y) = cell_of(&mut f.app, "claude · just now");
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Release { x, y }));
    f.settle();
    assert!(f.app.confirm.is_none(), "only enter");
    f.press(Key::Enter);
    f.app.entered = None;
    let (id, prompt) = f.confirm();
    f.said(id, Said::Asking(claude()));
    assert_eq!(f.rows()[1], "▶ high Read flags early (3)");
    f.said(id, answered(&prompt, &[("All", "medium", &["main"])], ""));
    assert_eq!(f.rows()[1], "▶ medium All (1)");
}

/// The problems found become threads, said in the status bar, which `m`
/// goes to.
#[test]
fn problems_found_become_threads_m_goes_to() {
    let mut f = Fixture::new();
    let problem = |path: &str, line: usize, text: &str| {
        format!(r#"{{"path":"{path}","side":"new","line":{line},"text":"{text}"}}"#)
    };
    let problems = [
        problem("src/main.rs", 4, "Too early."),
        problem("README.md", 3, "Less."),
    ];
    f.sort(&[("All", "low", &["main"])], &problems.join(","));
    let shown = f.status();
    assert!(
        shown.contains("claude sorted 1 of 7 changes · 2 problems found · m goes to them"),
        "{shown}"
    );
    f.key('m');
    let focused = f.app.doc.focused().expect("a thread");
    assert_eq!(focused.comments[0].text, "Too early.");
    assert_eq!(focused.comments[0].author, "claude");
    f.key('m');
    let focused = f.app.doc.focused().expect("a thread");
    assert_eq!(focused.comments[0].text, "Less.");
}

/// The groups kept of the diff come back as the outline opens, on the
/// group of the file shown. That starts no run, nor does anything else but
/// the key: a list read again, the groups kept being gone, a comment that
/// asks an agent coming from elsewhere, or a move through the groups.
#[test]
fn only_the_key_starts_a_run() {
    let f = Fixture::sorted();
    let mut f = Fixture::open(f.dir);
    f.outline();
    assert_eq!(
        f.rows(),
        [
            "claude · just now",
            "▶ high Read flags early (3)",
            "▶ low Words (1)",
            "▶ Not sorted (3)",
        ]
    );
    // Another diff has none of them, and this one again does.
    f.app.checkpoint = Some(f.repo.take_checkpoint().expect("taken"));
    f.key('\'');
    assert!(f.panel()[0].contains("Outline"), "{:?}", f.panel());
    f.key('\'');
    assert!(f.panel()[0].contains("Groups"), "{:?}", f.panel());
    if let Some(update) = f.set.rescan().expect("rescans") {
        f.app.event(Event::Refreshed(update));
        f.settle();
    }
    f.edit("src/main.rs", "fn main() { 2; }\n");
    for c in ['g', 'j', 'l', 'j', 'G', 'l', 'v', 'h', 'u', 'f', 'n', '/'] {
        f.key(c);
    }
    f.press(Key::Esc);
    let file = review::local_file(&f.repo).expect("a file").expect("one");
    std::fs::write(
        &file,
        r#"{"version":1,"comments":[{"id":"x","path":"src/main.rs","text":"@claude sort this","author":"octocat","created":"2026-11-17T09:00:00Z"}]}"#,
    )
    .expect("write");
    f.app.event(Event::Comments);
    f.key(':');
    std::fs::remove_file(f.dir.path().join(".git/dffy/groups.json")).expect("kept there");
    f.outline();
    f.app.grouping = Grouping::default();
    f.key(':');
    f.outline();
    assert!(f.panel()[0].contains("Outline"), "{:?}", f.panel());
    assert_eq!(f.asks(), []);
    assert!(!f.app.grouping.busy());
}

/// The groups are of what the list is taken from: since the latest
/// checkpoint, of that one until another is taken.
#[test]
fn groups_are_of_what_is_listed() {
    let mut f = Fixture::sorted();
    let rescan = |f: &mut Fixture, revisions: Revisions| {
        f.app
            .set_selected(revisions.clone(), Config::default().default_diff);
        f.list(revisions);
        f.settle();
        f.app.groups_subject(&f.repo, &[]).expect("a diff")
    };
    let whole = rescan(&mut f, Revisions::default());
    let since = Revisions {
        since_checkpoint: Some(dffy_core::git::WhichCheckpoint::Latest),
        ..Revisions::default()
    };
    let mut seen = vec![whole.clone()];
    for text in ["fn main() { 1; }\n", "fn main() { 2; }\n"] {
        f.repo.take_checkpoint().expect("taken");
        std::fs::write(f.dir.path().join("src/main.rs"), text).expect("write");
        let subject = rescan(&mut f, since.clone());
        assert!(!seen.contains(&subject));
        assert!(f.app.shows_kept(&subject), "they're read for it");
        assert!(f.panel()[0].contains("Outline"), "{:?}", f.panel());
        seen.push(subject);
    }
    assert_eq!(rescan(&mut f, Revisions::default()), whole);
    assert!(f.panel()[0].contains("Groups"), "{:?}", f.panel());
}

/// The filter keeps the groups' changes by their file, showing them folded
/// or not.
#[test]
fn the_filter_keeps_the_groups_changes_by_file() {
    let mut f = Fixture::sorted();
    f.key('/');
    for c in "main".chars() {
        f.key(c);
    }
    f.press(Key::Enter);
    assert_eq!(
        f.rows(),
        [
            "claude · just now",
            "▼ high Read flags early (3)",
            "b main main.rs",
            "▼ Not sorted (3)",
            "M src/main.rs",
            "· other lines left out",
        ]
    );
    assert_eq!(f.app.doc.document.pos.file, 2, "the first it keeps");
    f.press(Key::Esc);
    // Unfolded for the change selected.
    assert_eq!(
        f.rows()[2..],
        [
            "M flags flags.rs",
            "A early_flags ← 1 use: main",
            "b main main.rs",
            "▶ low Words (1)",
            "▶ Not sorted (3)",
        ]
    );
}

/// The diff's keys move the selection to a row of the file shown: its
/// group's, folded, or its change's.
#[test]
fn the_groups_follow_the_diff() {
    let mut f = Fixture::sorted();
    f.press(Key::Tab);
    f.key('f');
    f.key('F');
    f.key('F');
    assert_eq!(f.app.doc.document.pos.file, 0);
    assert!(f.diff().contains("claude · low risk"), "{}", f.diff());
    f.key('f');
    assert!(f.diff().contains("claude · high risk"), "{}", f.diff());
    f.key('f');
    f.key('f');
    assert_eq!(f.app.doc.document.pos.file, 3);
    assert_eq!(f.app.tree.item(), Some(Item::Dir { open: false }));
    assert!(!f.diff().contains("risk"), "{}", f.diff());
}

/// A suggestion isn't applied for someone else while an agent sorts, as it
/// isn't while one answers, and the terminal hears of the work.
#[test]
fn an_agent_sorting_is_one_running() {
    use crate::control::viewer::{Command, Inbound, Reply};

    let mut f = Fixture::new();
    let (id, _) = f.run();
    f.said(id, Said::Asking(claude()));
    let work = f.app.review_status().and_then(|status| status.message);
    assert_eq!(work.as_deref(), Some("Asking claude"));
    let (reply, answer) = Reply::channel();
    let apply = Command::ApplySuggestion { id: "x".to_owned() };
    f.app.event(Event::Control(Inbound::Command(apply, reply)));
    let refused = answer.recv().expect("an answer");
    assert!(refused.contains("an agent ask is running"), "{refused}");
}

/// An answer that comes while a post runs, whose problems go in the comments
/// file, waits for the post to end.
#[test]
fn groups_that_come_during_a_post_wait_for_it() {
    let mut f = Fixture::new();
    let (id, prompt) = f.run();
    f.press(Key::Tab);
    described(&mut f.app, DESCRIBED);
    f.app
        .start_review("test".to_owned(), session(&f.dir, HEAD, None));
    f.app.reviewing.job = None;
    let run = |action: Option<Action>| match action {
        Some(Action::Review { id, .. }) => id,
        other => panic!("not a request: {other:?}"),
    };
    let check = run(press(&mut f.app, Key::Char('P')));
    said(&mut f.app, check, plugin::review::Said::Done(Ok(())));
    let post = run(press(&mut f.app, Key::Enter));
    assert!(f.app.posting_now());
    let answer = answered(&prompt, &[("All", "low", &["main"])], "");
    f.app.event(Event::Agent { id, said: answer });
    assert!(f.app.grouping.busy(), "held");
    said(&mut f.app, post, plugin::review::Said::Done(Ok(())));
    f.settle();
    assert!(!f.app.grouping.busy());
}

/// The groups kept that can't be read are said and left as they are: what
/// the key asked for then couldn't be kept, so it isn't asked.
#[test]
fn groups_that_cant_be_read_are_said() {
    let f = Fixture::sorted();
    let file = f.dir.path().join(".git/dffy/groups.json");
    std::fs::write(&file, "{\"version\":9}").expect("write");
    let mut f = Fixture::open(f.dir);
    f.key('`');
    let shown = f.status();
    assert!(
        shown.contains("groups.json can't be read (version 9"),
        "{shown}"
    );
    assert_eq!(f.asks(), []);
    assert!(f.panel()[0].contains("Outline"), "{:?}", f.panel());
    let kept = std::fs::read_to_string(&file).expect("reads");
    assert_eq!(kept, "{\"version\":9}");
}

/// An answer is kept off the thread that draws, which shows it once it is;
/// until then the run goes on, and nothing stops it.
#[test]
fn an_answer_is_taken_on_another_thread() {
    let mut f = Fixture::new();
    let (id, prompt) = f.run();
    f.said(id, Said::Asking(claude()));
    let file = f.dir.path().join(".git/dffy/groups.json");
    let said = answered(&prompt, &[("All", "low", &["main"])], "");
    f.app.event(Event::Agent { id, said });
    assert!(!file.exists());
    assert!(f.app.grouping.busy());
    press(&mut f.app, Key::Esc);
    let shown = f.status();
    assert!(shown.contains("keeping claude's answer…"), "{shown}");
    f.settle();
    assert!(file.exists());
    assert!(f.panel()[0].contains("Groups"), "{:?}", f.panel());
}

/// What an agent says may hold anything: it's drawn as text.
#[test]
fn an_agents_words_are_drawn_as_text() {
    let mut f = Fixture::new();
    f.sort(&[("\\u001b[31mred\\nline", "low", &["main"])], "");
    f.key('g');
    f.key('j');
    let grid = f.app.screen.text();
    assert!(!grid.contains('\u{1b}'));
    assert!(f.rows()[1].starts_with("▶ low ^[[31mred"), "{:?}", f.rows());
}
