use std::os::unix::fs::PermissionsExt as _;
use std::process::{Command, Stdio};
use std::sync::mpsc;

use dffy_core::git::{Revisions, WhichCheckpoint};

use super::*;
use crate::review::groups::decisions;

/// A wait that's over long before this, but on a machine under load.
const LONG: Duration = Duration::from_secs(30);

/// A repository with a commit, the stub check beside it, and one dffy's
/// checks.
struct Fixture {
    dir: tempfile::TempDir,
    checks: Checks,
    tell: mpsc::Sender<Said>,
    heard: mpsc::Receiver<Said>,
}

impl Fixture {
    /// With checks that run the stub with each of `given`, named by it.
    fn new(given: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let stub = dir.path().join("check.sh");
        std::fs::write(&stub, include_str!("../../tests/fixtures/stubs/check.sh"))
            .expect("write the stub");
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::create_dir(dir.path().join("repo")).expect("mkdir");
        let (tell, heard) = mpsc::channel();
        let f = Self {
            checks: Checks::new(setup(dir.path())),
            dir,
            tell,
            heard,
        };
        f.git(&["init", "-q", "-b", "main"]);
        f.write("a.txt", "a\n");
        f.write("b.txt", "b\n");
        f.commit();
        f.configure(given);
        f
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn git(&self, args: &[&str]) {
        git(&self.root(), args);
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "a commit"]);
    }

    fn write(&self, path: &str, content: &str) {
        std::fs::write(self.root().join(path), content).expect("write");
    }

    fn repo(&self) -> Repo {
        Repo::discover(&self.root()).expect("repo")
    }

    /// The value of a check that runs the stub with `argument`.
    fn check(&self, argument: &str) -> String {
        let name = argument.split(' ').next().unwrap_or_default();
        let stub = self.dir.path().join("check.sh");
        format!("{name}: '{}' {argument}", stub.display())
    }

    /// Makes the repository's checks the stub's with each of `given`,
    /// whatever the user's own config has.
    fn configure(&self, given: &[&str]) {
        self.git(&["config", "--replace-all", "dffy.check", ""]);
        for argument in given {
            self.git(&["config", "--add", "dffy.check", &self.check(argument)]);
        }
    }

    /// Reads the checks for `dffy <revs>`.
    fn look_at(&mut self, revisions: &Revisions) {
        let repo = self.repo();
        let spec = repo.resolve_revisions(revisions).expect("resolves");
        let sides = spec.snapshots(false);
        let reading = self.checks.reading(&repo, sides).expect("none under way");
        let (failures, again) = self.checks.show(reading.read());
        assert_eq!((&failures[..], again), (&[][..], false));
    }

    /// Reads them for plain `dffy`.
    fn look(&mut self) {
        self.look_at(&Revisions::default());
    }

    /// Leave to run them, which the user gives if asked.
    fn go(&self) -> Result<Go, String> {
        self.checks.ready().map(|ready| match ready {
            Ready::Go(go) => go,
            Ready::Ask(ask) => ask.yes(),
        })
    }

    fn start(&mut self) {
        // Why there's none to run them in is said here, not by the run's
        // thread while the test waits for it.
        crate::navigator::built_program();
        self.look();
        let go = self.go().expect("they can run");
        let tell = self.tell.clone();
        (self.checks.start(go, &self.repo(), move |said| {
            tell.send(said).ok();
        }))
        .expect("starts");
    }

    /// Takes what the run says until `until` does: what's said of it.
    fn hear(&mut self, until: impl Fn(&Said) -> bool) -> Option<String> {
        loop {
            let said = self.heard.recv_timeout(LONG).expect("the run goes on");
            let last = until(&said);
            let words = self.checks.said(said);
            if last {
                return words;
            }
        }
    }

    /// Runs them to their end: what's said of it, read again after.
    fn run(&mut self) -> String {
        self.start();
        let said = self.hear(|said| matches!(said, Said::Over(_)));
        self.look();
        said.expect("something to say")
    }

    /// `passes passed`, for each check listed.
    fn states(&self) -> Vec<String> {
        (self.checks.listed().iter())
            .map(|check| {
                let name = &check.name;
                match self.checks.state(check) {
                    State::NotRun => format!("{name} hasn't run"),
                    State::Waiting => format!("{name} waits"),
                    State::Running(_, line) => format!("{name} runs: {line}"),
                    State::Ran(ran) => format!("{name} {}", ran.outcome.words()),
                    State::Old(ran) => format!("{name} {} before", ran.outcome.words()),
                    State::Unsure(ran) => format!("{name} {}, maybe", ran.outcome.words()),
                }
            })
            .collect()
    }

    /// Why they don't say that the code passes them.
    fn doubts(&self) -> Vec<String> {
        decisions::doubts(&decisions::Check::all(&self.checks))
    }

    fn ours(&self) -> Ours {
        Ours::of(&self.repo(), Some(&self.dir.path().join("state")))
    }

    fn ran(&self, name: &str) -> Ran {
        let check = (self.checks.listed().iter()).find(|check| check.name == name);
        match self.checks.state(check.expect("listed")) {
            State::Ran(ran) | State::Old(ran) => ran.clone(),
            state => panic!("{name}: {state:?}"),
        }
    }

    /// Another dffy, on the same repository.
    fn another(&mut self) {
        self.checks = Checks::new(setup(self.dir.path()));
        self.look();
    }

    /// The stub's pid and its child's, once it has written them.
    fn pids(&self) -> Vec<String> {
        let waited = Instant::now();
        loop {
            let pids = std::fs::read_to_string(self.dir.path().join("pids")).unwrap_or_default();
            if !pids.is_empty() {
                return pids.split_whitespace().map(str::to_owned).collect();
            }
            assert!(waited.elapsed() < LONG, "the stub never started");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Runs checks in the dffy built with the tests, with none of the user's
/// environment.
fn setup(dir: &Path) -> Setup {
    let home = dir.to_owned();
    Setup {
        launch: Arc::new(move || {
            let mut command = Command::new(crate::navigator::built_program());
            (command.arg(COMMAND).env_clear())
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &home);
            Ok(command)
        }),
        state: Some(dir.join("state")),
    }
}

/// Keeps that the checks of the repository at `dir` passed on the code it
/// has, as a run of them does.
pub(crate) fn pass_in(dir: &Path, state: &Path) {
    let repo = Repo::discover(dir).expect("repo");
    let ours = Ours::of(&repo, Some(state));
    for check in Configured::read(&repo).expect("reads").checks {
        let ran = Ran {
            command: check.command,
            outcome: Outcome::Passed,
            took: Duration::from_secs(1),
            at: review::timestamp(SystemTime::now()),
            output: Output::default(),
            code: Code::of(&repo, Snapshot::Worktree).ok(),
        };
        kept::keep(&repo, &ours, &ran).expect("kept");
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs([
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@t"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@t"),
        ])
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

/// Whether the processes `pids` are gone, not just orphaned, within a
/// while: signal 0 checks for one.
fn gone(pids: &[String]) -> bool {
    let alive = |pid: &String| {
        Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    };
    let waited = Instant::now();
    while pids.iter().any(alive) {
        if waited.elapsed() > LONG {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn checks_run_one_after_another_and_say_what_they_came_to() {
    let mut f = Fixture::new(&["passes", "fails", "killed"]);
    f.git(&["config", "--add", "dffy.check", "gone: no-such-program x"]);
    f.git(&["config", "--add", "dffy.check", "there: ./no-such-file"]);
    f.git(&["config", "--add", "dffy.check", "shell: a && b"]);
    f.look();
    assert_eq!(f.states()[0], "passes hasn't run");
    let said = f.run();
    let failed = [
        "fails failed with status 3",
        "killed was killed by signal 15",
        "gone couldn't start: no-such-program isn't on PATH",
        "there couldn't start: ./no-such-file isn't there",
        "shell couldn't start: `&` needs a shell: start the command with `!` to run it in one",
    ];
    assert_eq!(said, failed.join(", "));
    assert_eq!(f.states()[0], "passes passed");
    assert_eq!(f.states()[1..], failed);
    assert_eq!(f.doubts(), ["fails, killed, gone and 2 more failed"]);
    let output = |text: &str| Output {
        text: text.to_owned(),
        cut: false,
    };
    assert_eq!(f.ran("passes").output, output("out\nerr\n"));
    assert_eq!(f.ran("fails").output, output("out\nwhy\n"));
}

#[test]
fn checks_that_all_pass_leave_no_doubt() {
    let mut f = Fixture::new(&["passes"]);
    assert!(!f.checks.known(), "they aren't read yet");
    f.look();
    assert!(f.checks.known());
    assert_eq!(f.doubts(), ["passes didn't run"]);
    assert_eq!(f.run(), "passes passed");
    assert_eq!(f.doubts(), [""; 0]);
    f.configure(&[]);
    f.look();
    assert_eq!(f.doubts(), ["nothing was checked"]);
    assert!(f.go().expect_err("none").starts_with("none set up: "));
}

/// From when the code may be other code until it's read again, what a check
/// came to isn't said of it, whatever comes of a reading from before.
#[test]
fn what_checks_came_to_isnt_known_while_the_code_is_read() {
    let mut f = Fixture::new(&["passes", "fails"]);
    f.run();
    let read = ["passes passed", "fails failed with status 3"];
    assert_eq!(f.states(), read);
    f.checks.unsettle();
    let unsure = ["passes passed, maybe", "fails failed with status 3, maybe"];
    assert_eq!(
        (f.states(), f.checks.known()),
        (unsure.map(str::to_owned).to_vec(), false)
    );
    assert!(f.doubts()[0].contains("passes"), "{:?}", f.doubts());
    let (repo, sides) = (f.repo(), Some([Snapshot::Index, Snapshot::Worktree]));
    let reading = f.checks.reading(&repo, sides).expect("none under way");
    assert_eq!(f.states(), unsure);
    f.write("a.txt", "edited\n");
    assert!(f.checks.reading(&repo, sides).is_none(), "one is out");
    let (_, again) = f.checks.show(reading.read());
    assert!(again && !f.checks.known());
    assert_eq!(f.states(), unsure);
    f.look();
    assert_eq!(f.states()[0], "passes passed before");
}

/// Results that came with a repository aren't believed, as in a copy of one
/// with its git directory.
#[test]
fn checks_of_a_copied_repository_arent_believed() {
    let mut f = Fixture::new(&["passes"]);
    f.run();
    assert_eq!(f.states(), ["passes passed"]);
    let copy = f.dir.path().join("copy");
    let status = Command::new("cp")
        .arg("-R")
        .args([f.root(), copy.clone()])
        .status();
    assert!(status.expect("cp runs").success());
    let repo = Repo::discover(&copy).expect("repo");
    f.checks = Checks::new(setup(f.dir.path()));
    let sides = Some([Snapshot::Index, Snapshot::Worktree]);
    let reading = f.checks.reading(&repo, sides).expect("none under way");
    f.checks.show(reading.read());
    assert_eq!(f.states(), ["passes hasn't run"]);
    f.another();
    assert_eq!(f.states(), ["passes passed"], "the user's own");
    let state = f.dir.path().join("state/made.json");
    std::fs::remove_file(state).expect("rm");
    f.another();
    assert_eq!(f.states(), ["passes hasn't run"]);
}

/// A check that's stopped says what it came to before.
#[test]
fn a_stopped_check_leaves_the_result_before_it() {
    let mut f = Fixture::new(&["waits"]);
    let go = f.dir.path().join("go");
    std::fs::write(&go, "").expect("write");
    f.run();
    std::fs::remove_file(&go).expect("rm");
    f.start();
    f.hear(|said| matches!(said, Said::Wrote));
    f.checks.stop();
    let said = f.hear(|said| matches!(said, Said::Over(_)));
    assert_eq!(said.as_deref(), Some("waits was stopped"));
    f.look();
    assert_eq!(f.states(), ["waits passed"]);
    f.write("a.txt", "edited\n");
    f.look();
    assert_eq!(f.states(), ["waits passed before"]);
}

/// What a check leaves running prints nothing as the next one's.
#[test]
fn what_a_check_leaves_says_nothing_for_the_next() {
    let mut f = Fixture::new(&["daemon", "waits"]);
    f.start();
    f.hear(|said| matches!(said, Said::Started(1, _)));
    f.hear(|said| matches!(said, Said::Wrote));
    for _ in 0..20 {
        assert_eq!(f.states()[1], "waits runs: waiting");
        std::thread::sleep(Duration::from_millis(20));
    }
    for file in ["go", "done"] {
        std::fs::write(f.dir.path().join(file), "").expect("write");
    }
    f.hear(|said| matches!(said, Said::Over(_)));
}

#[test]
fn checks_run_in_the_root_with_no_stdin() {
    let mut f = Fixture::new(&["where"]);
    f.run();
    let root = f.root().canonicalize().expect("exists");
    let expected = format!("{}\nstdin: \n", root.display());
    assert_eq!(f.ran("where").output.text, expected);
}

#[test]
fn the_end_of_what_checks_print_is_kept() {
    let mut f = Fixture::new(&["prints"]);
    f.run();
    let Output { text, cut } = f.ran("prints").output;
    assert!(cut && text.len() <= run::KEPT, "{}", text.len());
    assert!(text.len() > run::KEPT - 20, "{}", text.len());
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.last(), Some(&"line 20000"));
    let first = 20_000 - lines.len() + 1;
    assert_eq!(lines[0], format!("line {first}"), "no line is cut");
}

#[test]
fn stopped_checks_end_with_what_they_started_and_those_after_dont_run() {
    let mut f = Fixture::new(&["forks", "passes"]);
    f.start();
    f.hear(|said| matches!(said, Said::Started(0, _)));
    assert_eq!(f.states(), ["forks runs: ", "passes waits"]);
    let pids = f.pids();
    f.checks.stop();
    let said = f.hear(|said| matches!(said, Said::Over(_)));
    assert_eq!(said.as_deref(), Some("forks was stopped"));
    assert!(gone(&pids), "{pids:?}");
    f.look();
    assert_eq!(f.states(), ["forks was stopped", "passes hasn't run"]);
    f.another();
    assert_eq!(f.states()[0], "forks hasn't run", "that isn't kept");
}

#[test]
fn stopped_checks_are_asked_to_end_and_then_made_to() {
    for how in ["groups", "stubborn"] {
        let mut f = Fixture::new(&[how]);
        f.start();
        let pids = f.pids();
        f.checks.stop();
        let said = f.hear(|said| matches!(said, Said::Over(_)));
        assert_eq!(said, Some(format!("{how} was stopped")));
        assert!(gone(&pids), "{how}: {pids:?}");
    }
}

/// What can't be read isn't none.
#[test]
fn checks_that_cant_be_read_say_so() {
    let mut f = Fixture::new(&["passes"]);
    let repo = f.repo();
    std::fs::write(f.root().join(".git/config"), "[dffy\n").expect("write");
    let sides = Some([Snapshot::Index, Snapshot::Worktree]);
    let reading = f.checks.reading(&repo, sides).expect("none under way");
    let (failures, _) = f.checks.show(reading.read());
    let [why] = &failures[..] else {
        panic!("{failures:?}");
    };
    assert!(
        why.starts_with("can't read git's config for dffy.check: "),
        "{why}"
    );
    assert_eq!(f.go().expect_err("no telling"), *why);
}

#[test]
fn checks_end_with_the_dffy_that_runs_them() {
    let mut f = Fixture::new(&["forks"]);
    f.start();
    let pids = f.pids();
    f.checks = Checks::new(setup(f.dir.path()));
    assert!(gone(&pids), "dropped: {pids:?}");

    std::fs::remove_file(f.dir.path().join("pids")).expect("rm");
    let mut command = (f.checks.setup.launch)().expect("a command");
    let mut child = (command.arg(f.dir.path().join("check.sh")).arg("forks"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawns");
    let pids = f.pids();
    // As when dffy is killed outright.
    drop(child.stdin.take());
    assert!(gone(&pids), "crashed: {pids:?}");
    child.wait().expect("reaped");
}

#[test]
fn what_checks_leave_running_ends_with_them() {
    let mut f = Fixture::new(&["leaves"]);
    assert_eq!(f.run(), "leaves passed");
    assert!(gone(&f.pids()));
}

#[test]
fn checks_say_the_last_line_printed_as_they_run() {
    let mut f = Fixture::new(&["waits"]);
    f.start();
    f.hear(|said| matches!(said, Said::Wrote));
    assert_eq!(f.states(), ["waits runs: waiting"]);
    assert!(f.go().is_err(), "they're running");
    std::fs::write(f.dir.path().join("go"), "").expect("write");
    f.hear(|said| matches!(said, Said::Over(_)));
}

/// A result is of the files as they are, however git has them, from one
/// dffy to the next.
#[test]
fn checks_hold_for_the_code_they_ran_on() {
    let mut f = Fixture::new(&["passes"]);
    f.write("a.txt", "edited\n");
    f.write("new.txt", "new\n");
    f.run();
    let after = |f: &mut Fixture, what: &dyn Fn(&Fixture)| {
        what(f);
        f.another();
        f.states().remove(0)
    };
    assert_eq!(after(&mut f, &|_| ()), "passes passed");
    assert_eq!(after(&mut f, &|f| f.git(&["add", "-A"])), "passes passed");
    assert_eq!(after(&mut f, &|f| f.commit()), "passes passed");
    for (path, edit, undo) in [
        ("a.txt", "another\n", "edited\n"),
        // The same size, which only its content tells.
        ("a.txt", "edit3d\n", "edited\n"),
        ("b.txt", "bb\n", "b\n"),
    ] {
        let edited = after(&mut f, &|f| f.write(path, edit));
        assert_eq!(edited, "passes passed before", "{path} {edit}");
        assert_eq!(f.doubts(), ["passes didn't run since the code changed"]);
        assert_eq!(after(&mut f, &|f| f.write(path, undo)), "passes passed");
    }
    let remove = |path: &'static str| {
        move |f: &Fixture| std::fs::remove_file(f.root().join(path)).expect("rm")
    };
    let chmod = |f: &Fixture, mode| {
        std::fs::set_permissions(
            f.root().join("a.txt"),
            std::fs::Permissions::from_mode(mode),
        )
        .expect("chmod");
    };
    let old = "passes passed before";
    assert_eq!(after(&mut f, &|f| f.write("x.txt", "x\n")), old);
    assert_eq!(after(&mut f, &remove("x.txt")), "passes passed");
    assert_eq!(after(&mut f, &|f| chmod(f, 0o755)), old);
    assert_eq!(after(&mut f, &|f| chmod(f, 0o644)), "passes passed");
    assert_eq!(after(&mut f, &remove("b.txt")), old);
}

#[test]
fn checks_that_ran_as_the_code_changed_hold_for_none_of_it() {
    let mut f = Fixture::new(&["writes a.txt changed", "passes"]);
    assert_eq!(f.run(), "2 checks passed");
    assert_eq!(f.states(), ["writes passed before", "passes passed"]);
    // It writes what's there already.
    f.run();
    assert_eq!(f.states(), ["writes passed", "passes passed"]);
}

#[test]
fn checks_run_only_where_the_working_tree_is_the_new_side() {
    let mut f = Fixture::new(&["passes"]);
    f.write("a.txt", "second\n");
    f.commit();
    let revs = |revs: &[&str]| Revisions {
        revs: revs.iter().map(|r| (*r).to_owned()).collect(),
        ..Revisions::default()
    };
    let staged = Revisions {
        staged: true,
        ..Revisions::default()
    };
    let why = |f: &mut Fixture, revisions: &Revisions| {
        f.look_at(revisions);
        f.go().err()
    };
    let head = revs(&["HEAD~1..HEAD"]);
    assert_eq!(why(&mut f, &head), None);
    assert_eq!(why(&mut f, &staged), None);
    let elsewhere = "the code this diff shows isn't checked out";
    let before = revs(&["HEAD..HEAD~1"]);
    assert_eq!(why(&mut f, &before).as_deref(), Some(elsewhere));

    // What HEAD came to holds for a range ending in it, checked out or not.
    f.run();
    f.look_at(&head);
    assert_eq!(f.states(), ["passes passed"]);
    f.look_at(&before);
    assert_eq!(f.states(), ["passes passed before"]);
    f.git(&["checkout", "-q", "--detach", "HEAD~1"]);
    f.look_at(&revs(&["HEAD..main"]));
    assert_eq!(f.states(), ["passes passed"]);
    f.git(&["checkout", "-q", "main"]);

    f.write("new.txt", "new\n");
    let changed = |how| Some(format!("the working tree has changes {how}: new.txt"));
    assert_eq!(why(&mut f, &head), changed("this diff doesn't show"));
    assert_eq!(why(&mut f, &staged), changed("that aren't staged"));
    for path in ["c", "d", "e"] {
        f.write(path, "");
    }
    let many = why(&mut f, &head).expect("a reason");
    assert!(many.ends_with(": c, d, e and more"), "{many}");
    f.repo().take_checkpoint().expect("checkpoint");
    let checkpoint = Revisions {
        since_checkpoint: Some(WhichCheckpoint::Latest),
        ..Revisions::default()
    };
    for revisions in [revs(&["HEAD~1"]), checkpoint, Revisions::default()] {
        assert_eq!(why(&mut f, &revisions), None, "{revisions:?}");
    }

    let (repo, setup) = (f.repo(), setup(f.dir.path()));
    let look = Reading {
        repo,
        sides: None,
        setup,
    };
    assert!(look.read().root.is_err());
}

/// What's checked out may change between the look and the key.
#[test]
fn checks_look_again_before_they_run() {
    let mut f = Fixture::new(&["passes"]);
    let revisions = Revisions {
        revs: vec!["HEAD".to_owned(), "HEAD".to_owned()],
        ..Revisions::default()
    };
    f.look_at(&revisions);
    let go = f.go().expect("they can run");
    f.write("a.txt", "edited\n");
    let tell = f.tell.clone();
    (f.checks.start(go, &f.repo(), move |said| {
        tell.send(said).ok();
    }))
    .expect("starts");
    let said = f.hear(|said| matches!(said, Said::Over(_)));
    let why = "the checks didn't run: the working tree has changes this diff doesn't show: a.txt";
    assert_eq!(said.as_deref(), Some(why));
    assert!(!f.checks.busy());
    assert!(!f.dir.path().join("runs").exists());
}

#[test]
fn checks_are_asked_about_when_they_or_the_repository_are_new() {
    let mut f = Fixture::new(&["passes"]);
    let asked = |f: &mut Fixture| {
        f.look();
        match f.checks.ready().expect("they can run") {
            Ready::Go(_) => None,
            Ready::Ask(ask) => {
                assert!(ask.root().ends_with("repo"), "{:?}", ask.root());
                let names = ask.checks().iter().map(|check| check.name.clone());
                Some(names.collect::<Vec<_>>())
            }
        }
    };
    let passes = Some(vec!["passes".to_owned()]);
    assert_eq!(asked(&mut f), passes);
    assert_eq!(asked(&mut f), passes, "they haven't said yes");
    f.run();
    assert_eq!(asked(&mut f), None);
    f.another();
    assert_eq!(asked(&mut f), None);
    f.configure(&["passes", "fails"]);
    assert!(asked(&mut f).is_some_and(|names| names.len() == 2));
    f.configure(&["passes"]);
    assert_eq!(asked(&mut f), None);
    // A copy, git directory and all.
    let copy = f.dir.path().join("copy");
    std::fs::create_dir(&copy).expect("mkdir");
    std::fs::rename(f.root(), copy.join("repo")).expect("mv");
    let repo = Repo::discover(&copy.join("repo")).expect("repo");
    let sides = Some([Snapshot::Index, Snapshot::Worktree]);
    let reading = f.checks.reading(&repo, sides).expect("none under way");
    f.checks.show(reading.read());
    assert!(matches!(f.checks.ready(), Ok(Ready::Ask(_))));
}

#[test]
fn checks_of_two_dffys_run_one_at_a_time_and_both_keep_theirs() {
    let mut f = Fixture::new(&["waits", "passes"]);
    f.start();
    f.hear(|said| matches!(said, Said::Wrote));
    let ours = std::mem::replace(&mut f.checks, Checks::new(setup(f.dir.path())));
    let (tell, heard) = mpsc::channel();
    let theirs = std::mem::replace(&mut f.heard, heard);
    let tell = std::mem::replace(&mut f.tell, tell);
    f.start();
    let said = f.hear(|said| matches!(said, Said::Over(_)));
    let why = "the checks didn't run: another dffy is running the checks here";
    assert_eq!(said.as_deref(), Some(why));

    std::fs::write(f.dir.path().join("go"), "").expect("write");
    while !matches!(theirs.recv_timeout(LONG), Ok(Said::Over(Ok(())))) {}
    drop((ours, tell));
    f.look();
    assert_eq!(f.states(), ["waits passed", "passes passed"]);

    // Writers at once, each with a result of its own.
    let (repo, ours) = (f.repo(), f.ours());
    let results: Vec<Ran> = (0..8)
        .map(|i| Ran {
            command: format!("check {i}"),
            ..f.ran("passes")
        })
        .collect();
    std::thread::scope(|scope| {
        for ran in &results {
            let (repo, ours) = (repo.clone(), &ours);
            scope.spawn(move || kept::keep(&repo, ours, ran).expect("kept"));
        }
    });
    let kept = kept::results(&repo, &ours).expect("read");
    assert_eq!(kept.len(), 10);
    assert!(results.iter().all(|ran| kept.contains(ran)));
}

#[test]
fn checks_kept_round_trip_and_a_file_not_theirs_is_left_alone() {
    let f = Fixture::new(&[]);
    let (repo, ours) = (f.repo(), f.ours());
    let keep = |ran: &Ran| kept::keep(&repo, &ours, ran);
    let results = || kept::results(&repo, &ours);
    let ran = |command: &str, outcome| Ran {
        command: command.to_owned(),
        outcome,
        took: Duration::from_millis(1_234),
        at: "2026-01-01T00:00:00Z".to_owned(),
        output: Output {
            text: "a \"quoted\" \u{1b}[31mline\n".to_owned(),
            cut: true,
        },
        code: Code::of(&repo, Snapshot::Worktree).ok(),
    };
    let mut all = vec![
        ran("a", Outcome::Passed),
        ran("b", Outcome::Failed(2)),
        ran("c", Outcome::Killed(9)),
        ran("d", Outcome::CouldntStart("why".to_owned())),
    ];
    all[2].code = None;
    for ran in &all {
        keep(ran).expect("kept");
    }
    assert_eq!(results(), Ok(all.clone()));
    // The same command on the same code, and on other code.
    let (again, other) = (
        ran("a", Outcome::Failed(1)),
        Ran {
            code: None,
            ..ran("b", Outcome::Passed)
        },
    );
    keep(&again).expect("kept");
    keep(&other).expect("kept");
    all.remove(0);
    all.extend([again, other]);
    assert_eq!(results(), Ok(all));

    let file = f.root().join(".git/dffy/checks.json");
    std::fs::write(&file, r#"{"version":2}"#).expect("write");
    let why = keep(&ran("a", Outcome::Passed)).expect_err("refused");
    assert!(
        why.contains("version 2; this dffy reads version 1"),
        "{why}"
    );
    assert_eq!(results(), Err(why));
    let left = std::fs::read_to_string(&file).expect("read");
    assert_eq!(left, r#"{"version":2}"#);
}
