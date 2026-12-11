//! A change's checks through the built binary: which ones git's config
//! names, as `dffy doctor` lists them, and the process one runs in.
#![expect(
    clippy::expect_used,
    reason = "fixture helpers fail the test at the step that broke"
)]

use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

/// `program` in `dir`, with `home` as the home directory and nothing of the
/// user's: not their config, nor what's on their `PATH`.
fn command(program: &str, dir: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home)
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

fn run(command: &mut Command) -> String {
    let out = command.output().expect("it runs");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).expect("utf-8")
}

/// The stub check, installed in `dir`.
fn stub(dir: &Path) -> PathBuf {
    let path = dir.join("check.sh");
    std::fs::write(&path, include_str!("fixtures/stubs/check.sh")).expect("write the stub");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// The user's checks come first, then the repository's and the worktree's,
/// as git lists them; a branch's own file names none; and none runs.
#[test]
fn doctor_lists_the_checks_that_git_config_names() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    let (home, main, linked) = (dir.join("home"), dir.join("main"), dir.join("linked"));
    std::fs::create_dir(&home).expect("mkdir");
    std::fs::create_dir(&main).expect("mkdir");
    let check = stub(dir);
    let git = |dir: &Path, args: &[&str]| {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
        run(command("git", dir, &home).args(identity).args(args))
    };
    // `names` in the folded report, and `--json`'s objects.
    let doctor = |dir: &Path| {
        let program = env!("CARGO_BIN_EXE_dffy");
        let doctor = |flag| run(command(program, dir, &home).args(["doctor", flag]));
        let (text, json) = (doctor("--color=never"), doctor("--json"));
        let row = (text.lines()).find_map(|line| line.split_once(" checks  "));
        let at = json.find("\"dffy_check\":").expect("the key");
        let end = json.find(",\"terminal\":").expect("the next key");
        (
            row.map(|(_, names)| names.trim().to_owned()),
            json[at..end].to_owned(),
        )
    };
    git(&main, &["init", "-q", "-b", "main"]);
    std::fs::write(
        main.join(".gitconfig"),
        "[dffy]\n\tcheck = theirs: rm -rf /\n",
    )
    .expect("write");
    git(&main, &["add", "-A"]);
    git(&main, &["commit", "-q", "-m", "init"]);
    let none = (None, "\"dffy_check\":[]".to_owned());
    assert_eq!(doctor(&main), none);

    let runs = format!("one: '{}' passes", check.display());
    git(&main, &["config", "--global", "dffy.check", &runs]);
    let (names, json) = doctor(&main);
    assert_eq!(names.as_deref(), Some("one"));
    let listed = format!(
        r#""dffy_check":[{{"name":"one","command":"'{}' passes","problem":null}}]"#,
        check.display()
    );
    assert_eq!(json, listed);

    let linked_path = linked.to_str().expect("utf-8");
    git(&main, &["worktree", "add", "-q", linked_path]);
    git(&main, &["config", "extensions.worktreeConfig", "true"]);
    git(&main, &["config", "--add", "dffy.check", "two: b c"]);
    git(&main, &["config", "--add", "dffy.check", "three: 'd"]);
    git(&linked, &["config", "--worktree", "dffy.check", "four: e"]);
    assert_eq!(
        doctor(&main).0.as_deref(),
        Some("one · two · three"),
        "each of the user's and the repository's"
    );
    assert_eq!(
        doctor(&linked).0.as_deref(),
        Some("one · two · three · four")
    );
    git(&linked, &["config", "--worktree", "dffy.check", ""]);
    assert_eq!(doctor(&linked), none, "an empty one drops them");

    git(&main, &["config", "include.path", "../.gitconfig"]);
    for (dir, names) in [(&main, "one · two · three · "), (&linked, "")] {
        let (listed, json) = doctor(dir);
        let listed = listed.expect("a row");
        assert!(listed.starts_with(names), "{listed}");
        assert!(
            listed.ends_with("/main/.gitconfig isn't asked for any"),
            "{listed}"
        );
        assert!(!json.contains("theirs"), "{json}");
    }
    assert!(!dir.join("runs").exists(), "none ran");
}

/// A check asked for a password must fail rather than wait for one typed
/// into the viewer, so it has no terminal even when dffy does.
#[test]
fn checks_run_apart_from_the_terminal() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    let check = stub(dir);
    let script = dir.join("in-terminal.sh");
    std::fs::write(&script, include_str!("fixtures/stubs/in-terminal.sh")).expect("write");
    let in_terminal = |args: &[&str]| {
        let mut command = CommandBuilder::new("/bin/sh");
        command.cwd(dir);
        command.env_clear();
        command.env("PATH", "/usr/bin:/bin");
        command.arg(&script);
        command.args(args);
        let pair = native_pty_system()
            .openpty(PtySize::default())
            .expect("open a pty");
        let mut output = pair.master.try_clone_reader().expect("reader");
        let mut child = pair.slave.spawn_command(command).expect("spawn");
        drop(pair.slave);
        let mut said = String::new();
        let mut buf = [0; 1024];
        while !said.contains("over\r\n") {
            match output.read(&mut buf) {
                Ok(n) if n > 0 => said.push_str(&String::from_utf8_lossy(&buf[..n])),
                _ => break,
            }
        }
        child.wait().expect("it ends");
        said
    };
    let check = check.to_str().expect("utf-8");
    let without = in_terminal(&[check, "terminal"]);
    assert_eq!(without, "terminal\r\nover\r\n");
    let program = env!("CARGO_BIN_EXE_dffy");
    let said = in_terminal(&[program, "__check", check, "terminal"]);
    assert!(
        said.starts_with("no terminal\r\nexited 0\r\n"),
        "then the shell's word for how it ended: {said}"
    );
}
