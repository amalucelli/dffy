//! What the user asked their agent for, through the built binary: an
//! agent's hook handing it over, as the Claude Code plugin's does, and the
//! commands that show and delete it.
#![expect(
    clippy::expect_used,
    reason = "fixture helpers fail the test at the step that broke"
)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const HOOKS: &str = include_str!("../../../integrations/claude-code/hooks/hooks.json");

/// A repository, with a home directory beside it that's nothing of the
/// user's.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let f = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        for dir in ["home/.config/dffy", "repo/src", "elsewhere", "none"] {
            std::fs::create_dir_all(f.path(dir)).expect("mkdir");
        }
        let out = f.run("git", "repo", &["init", "-q", "-b", "main"], "");
        assert!(out.status.success(), "{out:?}");
        f
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn file(&self) -> PathBuf {
        self.path("repo/.git/dffy/asked.json")
    }

    /// `program` with `args` in `dir`, given `input`.
    fn run(&self, program: &str, dir: &str, args: &[&str], input: &str) -> Output {
        let mut command = Command::new(program);
        command
            .current_dir(self.path(dir))
            .args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_RUNTIME_DIR", self.path("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("PATH", "/usr/bin:/bin");
        give(command, input)
    }

    fn dffy(&self, dir: &str, args: &[&str], input: &str) -> Output {
        self.run(env!("CARGO_BIN_EXE_dffy"), dir, args, input)
    }

    /// `dffy <args>` in the repository, which prints this.
    #[track_caller]
    fn prints(&self, args: &[&str]) -> String {
        let out = self.dffy("repo", args, "");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("utf-8")
    }

    /// Hands `input` over, which says nothing.
    #[track_caller]
    fn add(&self, dir: &str, input: &str) {
        let out = self.dffy(dir, &["asked", "add", "--as", "claude"], input);
        assert_silent(&out);
    }

    /// The ids `dffy asked` lists, with the line after each.
    fn listed(&self) -> Vec<(String, String)> {
        let listed = self.prints(&["asked"]);
        let lines: Vec<&str> = listed.lines().collect();
        lines
            .windows(2)
            .filter(|pair| pair[0].contains(" claude, "))
            .map(|pair| {
                let (id, _) = pair[0].split_once(' ').expect("an id");
                (id.to_owned(), pair[1].trim().to_owned())
            })
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        self.listed().into_iter().map(|(_, text)| text).collect()
    }
}

fn give(mut command: Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawns");
    let mut stdin = child.stdin.take().expect("stdin");
    let input = input.to_owned();
    // It may end without reading it all.
    let giving = std::thread::spawn(move || stdin.write_all(input.as_bytes()).is_ok());
    let out = child.wait_with_output().expect("ends");
    giving.join().expect("gives");
    out
}

#[track_caller]
fn assert_silent(out: &Output) {
    assert!(out.status.success(), "{out:?}");
    assert_eq!((&out.stdout[..], &out.stderr[..]), (&[][..], &[][..]));
}

/// What Claude Code gives the hook for `prompt`, typed in `cwd`.
fn hook_input(cwd: &Path, prompt: &str) -> String {
    format!(
        r#"{{
  "session_id": "abc123",
  "transcript_path": "/home/ada/.claude/projects/x/00893aaf.jsonl",
  "cwd": "{}",
  "permission_mode": "default",
  "hook_event_name": "UserPromptSubmit",
  "prompt": "{prompt}"
}}"#,
        cwd.display()
    )
}

/// The hook's own line, as the shell runs it, and what it does where dffy
/// isn't there or is one that doesn't know it.
#[test]
fn asked_is_handed_over_by_the_claude_code_plugin() {
    let f = Fixture::new();
    let line = (HOOKS.lines()).find(|line| line.contains("dffy asked add"));
    let (_, command) = line
        .expect("a hook")
        .split_once("\"command\": \"")
        .expect("its command");
    let command = command.split('"').next().expect("it ends");
    let bin = f.path("bin");
    std::fs::create_dir(&bin).expect("mkdir");
    let hook = |input: &str| {
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", command])
            .current_dir(f.path("none"))
            .env_clear()
            .env("HOME", f.path("home"))
            .env("XDG_RUNTIME_DIR", f.path("home"))
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        assert_silent(&give(shell, input));
    };
    let input = hook_input(&f.path("repo/src"), "Add a \\\"--quiet\\\" flag");
    hook(&input);
    std::os::unix::fs::symlink("/usr/bin/false", bin.join("dffy")).expect("link");
    hook(&input);
    assert!(!f.file().exists());
    std::fs::remove_file(bin.join("dffy")).expect("unlink");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_dffy"), bin.join("dffy")).expect("link");
    hook(&input);
    assert_eq!(f.texts(), ["Add a \"--quiet\" flag"]);
}

#[test]
fn asked_lists_what_is_kept_and_deletes_it() {
    let f = Fixture::new();
    let repo = f.path("repo");
    assert_eq!(
        f.prints(&["asked"]),
        "nothing is kept in this working tree\n"
    );
    f.add(
        "none",
        &hook_input(&repo, "Add a flag\\n\\nand \\u001b[1mtest it"),
    );
    f.add("repo/src", "{\"prompt\":\"my token is hunter2\"}");
    let listed = f.prints(&["asked"]);
    let lines: Vec<&str> = listed.lines().collect();
    assert!(lines[0].ends_with("Z, branch main"), "{listed}");
    assert_eq!(
        lines[1..5],
        ["  Add a flag", "  ", "  and ^[[1mtest it", ""]
    );

    let secret = &f.listed()[1];
    assert_eq!(secret.1, "my token is hunter2");
    assert_eq!(f.prints(&["asked", "rm", &secret.0]), "deleted 1\n");
    let file = std::fs::read_to_string(f.file()).expect("kept");
    assert!(!file.contains("hunter2"), "{file}");
    assert_eq!(f.texts(), ["Add a flag"]);
    let out = f.dffy("repo", &["asked", "rm", &secret.0], "");
    assert_eq!(out.status.code(), Some(128));

    std::fs::write(f.file(), "not JSON").expect("write");
    f.add("repo", &hook_input(&repo, "more"));
    let out = f.dffy("repo", &["asked"], "");
    assert_eq!(out.status.code(), Some(128));
    f.prints(&["asked", "rm", "--all"]);
    assert!(!f.file().exists());
    f.prints(&["asked", "rm", "--all"]);
    assert_eq!(f.texts(), Vec::<String>::new());
    let out = f.dffy("none", &["asked"], "");
    assert_eq!(out.status.code(), Some(128), "outside a repository");
}

/// Whatever it's given, the hook is silent and succeeds.
#[test]
fn asked_add_never_fails_a_prompt() {
    let f = Fixture::new();
    let repo = f.path("repo");
    std::fs::write(f.path("home/.config/dffy/config"), "no-such = 1\n").expect("write");
    f.add("none", &hook_input(&f.path("none"), "fix it"));
    f.add("repo", "");
    f.add("repo", "{\"prompt\":");
    f.add("repo", &hook_input(&repo, ""));
    f.add("repo", &hook_input(&repo, "/compact"));
    let too_long = "x".repeat(5 << 20);
    f.add("repo", &hook_input(&repo, &too_long));
    assert!(!f.file().exists());

    let long = format!("Fix this: {}", "x".repeat(3 << 20));
    f.add("repo", &hook_input(&repo, &long));
    let size = std::fs::metadata(f.file()).expect("kept").len();
    assert!((8000..10_000).contains(&size), "{size}");
    // A repository it can't keep anything in.
    let readonly = f.path("elsewhere");
    let out = f.run("git", "elsewhere", &["init", "-q"], "");
    assert!(out.status.success(), "{out:?}");
    std::fs::write(readonly.join(".git/dffy"), "").expect("write");
    f.add("elsewhere", &hook_input(&readonly, "fix it"));
}

#[test]
fn asked_keeps_nothing_when_it_is_off_or_dffy_does_the_asking() {
    let f = Fixture::new();
    let input = hook_input(&f.path("repo"), "fix it");
    let mut command = Command::new(env!("CARGO_BIN_EXE_dffy"));
    command
        .args(["asked", "add", "--as", "claude"])
        .env_clear()
        .env("HOME", f.path("home"))
        .env("DFFY_ASK", "1");
    assert_silent(&give(command, &input));
    assert!(!f.file().exists());

    f.add("repo", &input);
    let config = f.path("home/.config/dffy/config");
    std::fs::write(config, "keep-prompts = false\n").expect("write");
    f.add("repo", &hook_input(&f.path("repo"), "and test it"));
    assert_eq!(f.texts(), ["fix it"]);
    let listed = f.prints(&["asked"]);
    assert!(
        listed.ends_with("\nkeep-prompts is off: no new prompt is kept\n"),
        "{listed}"
    );
}
