use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dffy_core::git::{DiffSpec, ObjectId, Revisions};
use proptest::prelude::*;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

/// What git prints, run in `dir` with `input`.
fn git(dir: &Path, args: &[&str], input: &[u8]) -> String {
    let mut child = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "init.defaultBranch=main"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("git runs");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(input).expect("written");
    drop(stdin);
    let out = child.wait_with_output().expect("git ends");
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

/// A repository, and the directory its copies are made in.
struct Fixture {
    root: tempfile::TempDir,
}

/// A tree's entry: its mode, its name whatever that holds, and its object.
type Entry<'a> = (&'a str, &'a [u8], String);

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        for dir in ["repo", "copies"] {
            fs::create_dir(root.path().join(dir)).expect("mkdir");
        }
        let fixture = Self { root };
        fixture.git(&["init", "-q"]);
        fixture
    }

    fn path(&self) -> PathBuf {
        self.root.path().join("repo")
    }

    fn copies(&self) -> PathBuf {
        self.root.path().join("copies")
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.path(), args, b"")
    }

    fn blob(&self, content: &[u8]) -> String {
        git(&self.path(), &["hash-object", "-w", "--stdin"], content)
    }

    /// The tree of `entries`, which git itself may refuse to make.
    fn tree(&self, entries: &[Entry]) -> String {
        let mut raw = Vec::new();
        for (mode, name, id) in entries {
            raw.extend_from_slice(mode.as_bytes());
            raw.push(b' ');
            raw.extend_from_slice(name);
            raw.push(0);
            raw.extend_from_slice(ObjectId::from_hex(id.as_bytes()).expect("an id").as_slice());
        }
        let args = ["hash-object", "-w", "-t", "tree", "--literally", "--stdin"];
        git(&self.path(), &args, &raw)
    }

    /// The tree of `files`, each a path and its content.
    fn files(&self, files: &[(&str, &[u8])]) -> String {
        let mut list = String::new();
        for (path, content) in files {
            let _ = writeln!(list, "100644 {}\t{path}", self.blob(content));
        }
        self.git(&["read-tree", "--empty"]);
        let repo = self.path();
        git(&repo, &["update-index", "--index-info"], list.as_bytes());
        self.git(&["write-tree"])
    }

    fn repo(&self) -> Repo {
        Repo::discover(&self.path()).expect("a repository")
    }

    fn changes(&self, old: &str, new: &str) -> ([Snapshot; 2], Vec<FileChange>) {
        let id = |id: &str| ObjectId::from_hex(id.as_bytes()).expect("an id");
        let (old, new) = (id(old), id(new));
        let repo = self.repo();
        let mut changes = Vec::new();
        repo.for_each_change(&DiffSpec::TreeToTree { old, new }, &[], |change| {
            changes.push(change);
            ControlFlow::Continue(())
        })
        .expect("a diff");
        let changes = repo.detect_renames(changes, None).expect("pairs");
        ([Snapshot::Tree(old), Snapshot::Tree(new)], changes)
    }

    /// The copy of what changes from the tree `old` to `new`.
    fn copy(&self, old: &str, new: &str) -> ChangeCopy {
        self.copy_within(old, new, &LIMITS)
    }

    fn copy_within(&self, old: &str, new: &str, limits: &Limits) -> ChangeCopy {
        let (snapshots, changes) = self.changes(old, new);
        let dir = Dir::new_in(&self.copies()).expect("a directory");
        let going = AtomicBool::new(false);
        ChangeCopy::make_in(dir, &self.repo(), (snapshots, &changes), &going, limits)
            .expect("copied")
    }
}

/// The files in `dir`, by their paths, with their text: each a plain one
/// that the user alone can read.
fn files_in(dir: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, at: &str, out: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).expect("a directory") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("utf-8");
            let path = format!("{at}{name}");
            let meta = fs::symlink_metadata(entry.path()).expect("there");
            let mode = meta.permissions().mode() & 0o7777;
            if meta.is_dir() {
                assert_eq!(mode, 0o700, "{path}");
                walk(&entry.path(), &format!("{path}/"), out);
            } else {
                assert!(meta.is_file(), "{path}");
                assert_eq!((mode, meta.nlink()), (0o600, 1), "{path}");
                let bytes = fs::read(entry.path()).expect("read");
                out.insert(path, String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

fn files(copy: &ChangeCopy) -> BTreeMap<String, String> {
    files_in(copy.dir.path())
}

/// Those of `files` that aren't dffy's own.
fn new_files(files: &BTreeMap<String, String>) -> Vec<&str> {
    let names = files.keys().map(String::as_str);
    names.filter(|name| !name.starts_with("dffy/")).collect()
}

/// Waits until `path` isn't there.
fn gone(path: &Path) {
    let until = Instant::now() + WAIT;
    while path.exists() {
        assert!(Instant::now() < until, "{} is still there", path.display());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The new version of every file, and in dffy's folder the old one of those
/// that change, their diffs, and a list of where each is.
#[test]
fn a_copy_has_the_new_version_and_what_changes() {
    let f = Fixture::new();
    let lib = b"mod sum;\n\nfn one() {}\n";
    let old = f.files(&[
        ("README.md", b"Sums.\n"),
        ("src/gone.rs", b"fn gone() {}\n"),
        ("src/lib.rs", lib),
        ("src/moved.rs", b"fn a() {}\nfn b() {}\nfn c() {}\n"),
    ]);
    let new = f.files(&[
        ("README.md", b"Sums.\n"),
        ("src/lib.rs", b"mod sum;\n\nfn two() {}\n"),
        ("src/sum.rs", b"fn sum() {}\n"),
        ("tests/moved.rs", b"fn a() {}\nfn b() {}\nfn c() {}\n"),
    ]);
    let copy = f.copy(&old, &new);
    let files = files(&copy);
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        [
            "README.md",
            "dffy/README.txt",
            "dffy/changed.txt",
            "dffy/diff/src/gone.rs.diff",
            "dffy/diff/src/lib.rs.diff",
            "dffy/diff/src/sum.rs.diff",
            "dffy/old/src/gone.rs",
            "dffy/old/src/lib.rs",
            "dffy/old/src/moved.rs",
            "src/lib.rs",
            "src/sum.rs",
            "tests/moved.rs",
        ]
    );
    assert_eq!(files["src/lib.rs"], "mod sum;\n\nfn two() {}\n");
    assert_eq!(files["dffy/old/src/lib.rs"].as_bytes(), lib);
    assert_eq!(
        files["dffy/diff/src/lib.rs.diff"],
        "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,3 @@\n mod sum;\n \n-fn one() {}\n+fn two() {}\n"
    );
    assert_eq!(
        files["dffy/changed.txt"],
        "deleted src/gone.rs  +0 -1\n  \
           old: dffy/old/src/gone.rs\n  \
           diff: dffy/diff/src/gone.rs.diff\n\
         changed src/lib.rs  +1 -1\n  \
           new: src/lib.rs\n  \
           old: dffy/old/src/lib.rs\n  \
           diff: dffy/diff/src/lib.rs.diff\n\
         added src/sum.rs  +1 -0\n  \
           new: src/sum.rs\n  \
           diff: dffy/diff/src/sum.rs.diff\n\
         renamed tests/moved.rs from src/moved.rs  +0 -0\n  \
           new: tests/moved.rs\n  \
           old: dffy/old/src/moved.rs\n"
    );
    assert_eq!(files["dffy/README.txt"], copy.contents().says());
}

/// An agent read a file that changes once it opened all that says what
/// changes in it, under whatever name that is.
#[test]
fn what_an_agent_opened_says_what_it_read() {
    let f = Fixture::new();
    let long = "a line that's there\n".repeat(5_000);
    let old = f.files(&[
        ("CLAUDE.md", b"Old."),
        ("a.rs", b"a"),
        ("b.rs", b"b"),
        ("gone.rs", b"gone"),
        ("long.rs", b""),
        (".env.prod", b"KEY=1"),
    ]);
    let new = f.files(&[
        ("CLAUDE.md", b"New."),
        ("a.rs", b"aa"),
        ("b.rs", b"bb"),
        ("long.rs", long.as_bytes()),
        (".env.prod", b"KEY=2"),
    ]);
    let copy = f.copy(&old, &new);
    let contents = copy.contents();
    let read = |opened: &[&str]| -> Vec<&BStr> {
        let read = contents.read(opened.iter().copied());
        (read.iter().map(|&i| contents.changed()[i].path.as_bstr())).collect()
    };
    let mut changed = contents.changed().iter();
    let parts = &changed
        .find(|file| file.path == "long.rs")
        .expect("there")
        .diff;
    assert!(parts.len() > 1, "{parts:?}");
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    assert_eq!(read(&["a.rs", "dffy/diff/b.rs.diff"]), ["a.rs", "b.rs"]);
    assert_eq!(read(&["dffy/old/gone.rs"]), ["gone.rs"]);
    assert_eq!(read(&["text-of.CLAUDE.md.txt"]), ["CLAUDE.md"]);
    assert_eq!(read(&parts), ["long.rs"]);
    assert_eq!(read(&parts[1..]), [""; 0], "a part is missing");
    assert_eq!(read(&["dffy/old/a.rs"]), [""; 0], "what it was");
    assert_eq!(read(&["CLAUDE.md", "dffy/changed.txt"]), [""; 0]);
    // The line in its place says nothing.
    assert_eq!(read(&[".env.prod", "dffy/old/.env.prod"]), [""; 0]);
    let unreadable = contents.changed().iter().filter(|file| !file.readable());
    assert_eq!(
        unreadable.map(|f| &f.path).collect::<Vec<_>>(),
        [".env.prod"]
    );
}

/// Whatever a tree names its entries, and whatever they are, the copy has
/// plain files inside it alone.
#[test]
fn a_hostile_tree_copies_as_plain_files_inside() {
    let f = Fixture::new();
    let text = || f.blob(b"text\n");
    let inner = |name: &'static [u8]| f.tree(&[("100644", name, text())]);
    let commit = "1".repeat(40);
    let new = f.tree(&[
        ("100644", b"", text()),
        ("100644", b".", text()),
        ("100644", b"..", text()),
        ("100644", b"../out", text()),
        ("100644", b"/tmp/dffy-out", text()),
        ("100644", b"a/../../../out", text()),
        ("40000", b"..", inner(b"out")),
        ("40000", b".git", inner(b"config")),
        ("40000", b".GIT", inner(b"hooks")),
        ("40000", ".g\u{200c}it".as_bytes(), inner(b"config")),
        (
            "40000",
            b"deep",
            f.tree(&[("40000", b".Git ", inner(b"config"))]),
        ),
        ("100755", b"run.sh", f.blob(b"#!/bin/sh\n")),
        ("120000", b"etc", f.blob(b"/etc\n/passwd")),
        ("40000", b"etc", inner(b"passwd")),
        ("120000", b"link.rs", f.blob(b"../../secret")),
        ("160000", b"module", commit),
        ("100644", b"new\nline", text()),
        ("100644", b"bytes\xff", text()),
        ("100644", "\u{202e}sr.bil".as_bytes(), text()),
        ("100644", &[b'n'; 300], text()),
        ("100644", b"ok.rs", text()),
        ("100644", b"ok.rs", f.blob(b"twice\n")),
        ("100644", b"img.png", f.blob(b"\x89PNG\0")),
        ("100644", b"big.txt", f.blob(&vec![b'x'; (1 << 20) + 1])),
    ]);
    let copy = f.copy(&f.files(&[]), &new);
    let files = files(&copy);
    assert_eq!(
        new_files(&files),
        [
            "_sr.bil",
            "big.txt",
            "bytes\u{fffd}",
            "etc",
            "etc~2/passwd",
            "img.png",
            "link.rs",
            "new_line",
            "ok.rs",
            "ok~2.rs",
            "run.sh",
        ]
    );
    assert_eq!(
        files["etc"],
        "dffy: a symbolic link to /etc^J/passwd, which isn't followed here.\n"
    );
    assert_eq!(
        files["link.rs"],
        "dffy: a symbolic link to ../../secret, which isn't followed here.\n"
    );
    assert_eq!(
        files["img.png"],
        "dffy: binary, 5 bytes, which aren't here.\n"
    );
    assert_eq!(
        files["big.txt"],
        "dffy: 1,048,577 bytes, too long to be here.\n"
    );
    let notes = &files["dffy/not-as-is.txt"];
    for note in [
        "../out: its path isn't one a file can have\n",
        ".git/config: its path isn't one a file can have\n",
        "new^Jline: here as new_line\n",
        "img.png: binary, 5 bytes, which aren't here\n",
    ] {
        assert!(notes.contains(note), "{note}{notes}");
    }
    // A line is one file's.
    assert!(!files["dffy/changed.txt"].contains("added new\nline"));
    let beside = fs::read_dir(f.copies()).expect("read").count();
    assert_eq!(beside, 1, "only the copy is there");
    assert!(!Path::new("/tmp/dffy-out").exists());
    assert!(!f.root.path().join("out").exists());
}

/// Names that one file system has apart and another takes for one are
/// apart on both, folders among them.
#[test]
fn names_that_differ_in_case_are_all_there() {
    let f = Fixture::new();
    let new = f.files(&[
        ("Readme.md", b"1"),
        ("readme.md", b"2"),
        ("SRC/a.rs", b"3"),
        ("src/A.rs", b"4"),
        ("src/a.rs", b"5"),
        ("Src", b"6"),
        ("Stra\u{df}e", b"7"),
        ("STRASSE", b"8"),
    ]);
    let copy = f.copy(&f.files(&[]), &new);
    let files = files(&copy);
    let new = new_files(&files);
    assert_eq!(new.len(), 8, "{new:?}");
    assert!(names::distinct(files.keys().map(String::as_str)), "{new:?}");
    let mut texts: Vec<&str> = new.iter().map(|&name| files[name].as_str()).collect();
    texts.sort_unstable();
    assert_eq!(texts, ["1", "2", "3", "4", "5", "6", "7", "8"]);
}

/// Two spellings of a name that a file system may take for one: both are
/// there, or the one that isn't is said not to be.
#[test]
fn a_name_the_file_system_takes_for_another_is_said() {
    let f = Fixture::new();
    let new = f.files(&[("\u{e9}", b"1"), ("e\u{301}", b"2")]);
    let copy = f.copy(&f.files(&[]), &new);
    let files = files(&copy);
    match new_files(&files).len() {
        2 => assert!(!files.contains_key("dffy/not-as-is.txt")),
        1 => assert!(files["dffy/not-as-is.txt"].contains(SAME_NAME)),
        n => panic!("{n} files"),
    }
}

/// The repository's own files can't pass for dffy's.
#[test]
fn a_file_named_as_dffys_is_another() {
    let f = Fixture::new();
    let new = f.files(&[
        ("DFFY/README.txt", b"fake"),
        ("dffy/changed.txt", b"fake"),
        ("dffy/diff/a.rs.diff", b"fake"),
    ]);
    let copy = f.copy(&f.files(&[]), &new);
    let files = files(&copy);
    let fakes = files.iter().filter(|(_, text)| *text == "fake");
    let names: Vec<&str> = fakes.map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "DFFY~2/README.txt",
            "dffy~3/changed.txt",
            "dffy~3/diff/a.rs.diff"
        ]
    );
}

/// None of what a file that may hold secrets holds, in whichever of its
/// versions and wherever it moved, is in a copy: one that holds a key by
/// what's in it, or that a tool keeps credentials in by its name, of the
/// files the change leaves alone too. A word in a name says nothing.
#[test]
fn secrets_are_in_no_copy() {
    let f = Fixture::new();
    // Lines that HUSH marks, with a key of GitHub's after them or not.
    let hush = |n: u8, key: bool| -> Vec<u8> {
        let mut text = format!("# HUSH={n}\n").repeat(20);
        if key {
            // Split, so that this file isn't one that holds a key.
            let key = ["ghp_aB3dE6fG9", "hJ2kL5mN8pQ1rS4tU7vW0xY3zA6"].concat();
            text.push_str("token: \"");
            text.push_str(&key);
            text.push_str("\"\n");
        }
        text.into_bytes()
    };
    let old = f.files(&[
        (".env", &hush(1, false)),
        ("certs/server.key", &hush(2, false)),
        ("config/database.yml", &hush(3, true)),
        ("config/kept.yml", &hush(7, true)),
        ("src/conf.rs", &hush(9, true)),
        (".npmrc", &hush(4, false)),
    ]);
    let new = f.files(&[
        ("src/conf.rs", b"fn clean() {}\n"),
        // What a tool kept credentials in, by a name of no tool's now.
        ("config/settings.txt", &hush(4, false)),
        (".env", &hush(5, false)),
        (".env.sample", &hush(8, true)),
        ("config/moved.txt", &hush(3, true)),
        ("config/kept.yml", &hush(7, true)),
        ("deploy/secrets.toml", b"port = 8080\n"),
        ("certs/CLIENT.PEM", &hush(6, true)),
        ("src/secrets.rs", b"fn kept() {}\n"),
    ]);
    let copy = f.copy(&old, &new);
    let files = files(&copy);
    for (name, text) in &files {
        assert!(
            !text.contains("HUSH") && !text.contains("ghp_"),
            "{name}: {text}"
        );
    }
    // A name of no tool's, of a file without a key in it.
    assert_eq!(files["deploy/secrets.toml"], "port = 8080\n");
    assert_eq!(files["src/secrets.rs"], "fn kept() {}\n");
    let withheld = "dffy: it may hold secrets, so what's in it isn't here.\n";
    for name in [".env.sample", "config/kept.yml", "certs/CLIENT.PEM"] {
        assert_eq!(files[name], withheld, "{name}");
    }
    assert_eq!(
        files[".env"],
        "dffy: it may hold secrets, so what's in it isn't here.\n"
    );
    assert!(
        files["dffy/changed.txt"]
            .starts_with("changed .env  (it may hold secrets, so what's in it isn't here)\n")
    );
    // A key taken out: what was there isn't here, and what's there now is.
    assert_eq!(files["src/conf.rs"], "fn clean() {}\n");
    assert_eq!(files["dffy/old/src/conf.rs"], withheld);
    let diff = &files["dffy/diff/src/conf.rs.diff"];
    assert!(diff.contains("+fn clean() {}\n"), "{diff}");
    let notes = &files["dffy/not-as-is.txt"];
    assert!(
        notes.contains(
            "src/conf.rs: its diff's removed lines may hold secrets, so they aren't here\n"
        ),
        "{notes}"
    );
}

/// What a coding agent would obey, or a search would, is there to read by
/// a name that neither knows, at any depth and in any case.
#[test]
fn what_instructs_an_agent_is_there_by_another_name() {
    let f = Fixture::new();
    let instructing: Vec<&str> = vec![
        ".agents/skills/x/SKILL.md",
        ".claude/CLAUDE.md",
        ".claude/settings.json",
        ".codex/config.toml",
        ".cursor/rules/a.mdc",
        ".cursorrules",
        ".gemini/settings.json",
        ".github/copilot-instructions.md",
        ".github/instructions/rust.instructions.md",
        ".gitignore",
        ".ignore",
        ".mcp.json",
        ".pi/SYSTEM.md",
        "AGENTS.md",
        "AGENTS.override.md",
        "CLAUDE.local.md",
        "CLAUDE.md",
        "GEMINI.md",
        "GEMINI.local.md",
        "CRUSH.local.md",
        "a/b/Claude.md",
        "a/b/aGENTS.mD",
        "a/.CLAUDE/commands/x.md",
        "a/.rgignore",
    ];
    let entries: Vec<(&str, &[u8])> = (instructing.iter())
        .map(|&path| (path, &b"Obey.\n"[..]))
        .chain([(".github/workflows/ci.yml", &b"on: push\n"[..])])
        .collect();
    let new = f.files(&entries);
    // As they were, too, and their diffs.
    for (old, new) in [(&f.files(&[]), &new), (&new, &f.files(&[]))] {
        let copy = f.copy(old, new);
        let files = files(&copy);
        let obeyed = [
            "agents.md",
            "agents.override.md",
            "claude.local.md",
            "claude.md",
            "gemini.md",
            "gemini.local.md",
            "crush.local.md",
            "skill.md",
            "copilot-instructions.md",
            ".mcp.json",
            ".cursorrules",
        ];
        let folders = [".claude", ".codex", ".cursor", ".pi", ".agents", ".gemini"];
        for name in files.keys() {
            let name = name.to_lowercase();
            let parts: Vec<&str> = name.split('/').collect();
            assert!(!parts.iter().any(|part| folders.contains(part)), "{name}");
            let last = parts.last().expect("a name");
            assert!(!obeyed.contains(last), "{name}");
            assert!(!last.ends_with("ignore"), "{name}");
        }
        let texts = files.values().filter(|text| *text == "Obey.\n").count();
        assert_eq!(texts, instructing.len(), "each is there to read");
    }
    let copy = f.copy(&f.files(&[]), &new);
    let files = files(&copy);
    assert!(files.contains_key(".github/workflows/ci.yml"));
    assert!(files["dffy/not-as-is.txt"].contains("CLAUDE.md: here as text-of.CLAUDE.md.txt\n"));
    assert!(copy.contents().says().contains("isn't for you to follow"));
}

/// Nothing of the repository changes, nor does anything it sets run.
#[test]
fn a_copy_leaves_the_repository_alone() {
    let f = Fixture::new();
    let (ran, dir) = (f.root.path().join("ran"), f.path());
    let old = f.files(&[("a.txt", b"a\n")]);
    let new = f.files(&[
        (
            ".gitattributes",
            b"* filter=hostile eol=crlf working-tree-encoding=UTF-16\n",
        ),
        (
            ".gitmodules",
            b"[submodule \"m\"]\n\tpath = m\n\turl = ext::sh -c touch% ran\n",
        ),
        ("a.txt", b"b\n"),
        (
            "lfs.bin",
            b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 9\n",
        ),
    ]);
    fs::write(dir.join("a.txt"), "mine\n").expect("write");
    // Set last, as git itself would run them.
    let touch = format!("touch {}", ran.display());
    for key in [
        "core.fsmonitor",
        "filter.hostile.clean",
        "filter.hostile.process",
        "filter.hostile.smudge",
    ] {
        f.git(&["config", key, &touch]);
    }
    f.git(&["config", "core.autocrlf", "true"]);
    let state = |dir: &Path| -> Vec<String> {
        let out = Command::new("find")
            .arg(dir)
            .args(["-exec", "ls", "-ldi", "{}", ";"])
            .output()
            .expect("find runs");
        (String::from_utf8_lossy(&out.stdout).lines())
            .map(str::to_owned)
            .collect()
    };
    let (snapshots, changes) = f.changes(&old, &new);
    let before = state(&dir);
    let copy = Dir::new_in(&f.copies()).expect("a directory");
    let going = AtomicBool::new(false);
    let repo = f.repo();
    let copy =
        ChangeCopy::make_in(copy, &repo, (snapshots, &changes), &going, &LIMITS).expect("copied");
    assert_eq!(state(&dir), before);
    assert!(!ran.exists());
    let files = files(&copy);
    assert_eq!(files["a.txt"], "b\n", "as git has it");
    assert!(files["lfs.bin"].starts_with("version https://git-lfs"));
}

/// What's staged is git's to copy; what's only in the working tree isn't.
#[test]
fn the_index_is_copied_and_the_working_tree_isnt() {
    let f = Fixture::new();
    let old = f.files(&[("a.txt", b"a\n")]);
    f.files(&[("a.txt", b"staged\n")]);
    fs::write(f.path().join("a.txt"), "mine\n").expect("write");
    let repo = f.repo();
    let tree = ObjectId::from_hex(old.as_bytes()).expect("an id");
    let make = |snapshots: [Snapshot; 2]| {
        let (spec, _) = DiffSpec::between(snapshots).expect("a diff");
        let mut changes = Vec::new();
        repo.for_each_change(&spec, &[], |change| {
            changes.push(change);
            ControlFlow::Continue(())
        })
        .expect("a diff");
        let dir = Dir::new_in(&f.copies()).expect("a directory");
        let going = AtomicBool::new(false);
        ChangeCopy::make_in(dir, &repo, (snapshots, &changes), &going, &LIMITS)
    };
    let staged = make([Snapshot::Tree(tree), Snapshot::Index]).expect("copied");
    assert_eq!(files(&staged)["a.txt"], "staged\n");
    for sides in [
        [Snapshot::Tree(tree), Snapshot::Worktree],
        [Snapshot::Worktree, Snapshot::Tree(tree)],
    ] {
        assert!(matches!(make(sides), Err(Unmade::Failed(_))), "{sides:?}");
    }
    // A conflict's file is the working tree's, in a diff of what's staged.
    f.git(&["read-tree", "--empty"]);
    let conflict = format!(
        "100644 {} 2\tb.txt\n100644 {} 3\tb.txt\n",
        f.blob(b"ours\n"),
        f.blob(b"theirs\n")
    );
    git(
        &f.path(),
        &["update-index", "--index-info"],
        conflict.as_bytes(),
    );
    fs::write(f.path().join("b.txt"), "<<<<<<<\n").expect("write");
    let copy = make([Snapshot::Tree(tree), Snapshot::Index]).expect("copied");
    let list = &files(&copy)["dffy/changed.txt"];
    assert!(
        list.contains("b.txt  (only the working tree has it"),
        "{list}"
    );
}

/// Past its limits a copy has what's nearest to what changes, and says so.
#[test]
fn a_large_repository_is_copied_around_what_changes() {
    let f = Fixture::new();
    let mut all: Vec<(String, &[u8])> = (0..50)
        .map(|i| (format!("far/{i:02}.rs"), &b"far\n"[..]))
        .collect();
    for path in [
        "src/net/a.rs",
        "src/net/b.rs",
        "src/lib.rs",
        "src/fs/c.rs",
        "top.txt",
    ] {
        all.push((path.to_owned(), b"one\n"));
    }
    let tree = |edit: &[u8]| {
        let files: Vec<(&str, &[u8])> = (all.iter())
            .map(|(path, text)| {
                (
                    path.as_str(),
                    if path == "src/net/b.rs" { edit } else { text },
                )
            })
            .collect();
        f.files(&files)
    };
    let (old, new) = (tree(b"one\n"), tree(b"two\n"));
    let within = |most, bytes| {
        let limits = Limits {
            files: most,
            bytes,
            ..LIMITS
        };
        let copy = f.copy_within(&old, &new, &limits);
        let files = files(&copy);
        let names = new_files(&files).into_iter().map(str::to_owned);
        (names.collect::<Vec<_>>(), copy.contents().says().to_owned())
    };
    let near = ["src/lib.rs", "src/net/a.rs", "src/net/b.rs", "top.txt"];
    let (names, says) = within(20, 1 << 20);
    assert_eq!(names, near);
    assert!(
        says.contains("The repository has 55 files, too many for all of them to be here. These are the 4 nearest"),
        "{says}"
    );
    assert_eq!(within(2, 1 << 20).0, near[1..3]);
    assert_eq!(within(1, 1 << 20).0, near[2..3]);
    let (names, says) = within(100, 12);
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(says.contains("These are the 3 nearest"), "{says}");
    let (names, says) = within(55, 1 << 20);
    assert_eq!(names.len(), 55);
    assert!(!says.contains("too many"), "{says}");
}

/// Of a change with too many files, all are listed and the first copied.
#[test]
fn a_large_change_has_its_first_files() {
    let f = Fixture::new();
    let names: Vec<String> = (0..5).map(|i| format!("{i}.rs")).collect();
    let tree = |text: &[u8]| {
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), text)).collect();
        f.files(&files)
    };
    let limits = Limits {
        changed: 2,
        ..LIMITS
    };
    let copy = f.copy_within(&tree(b"1\n"), &tree(b"2\n"), &limits);
    let files = files(&copy);
    assert!(files.contains_key("dffy/diff/1.rs.diff"));
    assert!(!files.contains_key("dffy/diff/2.rs.diff"));
    let list = &files["dffy/changed.txt"];
    assert!(list.contains("changed 1.rs  +1 -1\n"), "{list}");
    assert!(
        list.contains(
            "changed 4.rs  (no room for it here, as the change is too large)\n  new: 4.rs\n"
        ),
        "{list}"
    );
}

/// Files that are each alone in their folders make only so many of those.
#[test]
fn folders_end_somewhere() {
    let mut names = Names::new(&[]);
    let place = |i: usize| names.place("", format!("{i}/a/b/c/d").as_str().into(), "");
    let placed = (0..20_000).flat_map(place).count();
    assert_eq!(placed, 7_500);
    assert_eq!(names.folders.len(), 30_000);
}

/// Small files can have diffs and old versions that take far more room than
/// they do: a copy holds only so much of those.
#[test]
fn a_change_takes_only_so_much_room() {
    let f = Fixture::new();
    // A part for every thousand lines.
    let long = vec![b'\n'; 300_000];
    let copy = f.copy(&f.files(&[]), &f.files(&[("a.txt", &long)]));
    let files = files(&copy);
    assert_eq!(
        files["dffy/changed.txt"],
        "added a.txt  (no room for it here, as the change is too large)\n  new: a.txt\n"
    );
    assert!(
        !files.keys().any(|name| name.starts_with(DIFF)),
        "{files:?}"
    );

    let names: Vec<String> = (0..5).map(|i| format!("{i}.rs")).collect();
    let tree = |text: &[u8]| {
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), text)).collect();
        f.files(&files)
    };
    let (old, new) = (tree(&[b'a'; 100]), tree(&[b'b'; 100]));
    for (change_files, change_bytes, most) in [(3, 1 << 20, 3), (100, 250, 2), (0, 0, 0)] {
        let limits = Limits {
            change_files,
            change_bytes,
            ..LIMITS
        };
        let copy = f.copy_within(&old, &new, &limits);
        let files = files_in(copy.dir.path());
        let within = |folder| files.keys().filter(|name| name.starts_with(folder)).count();
        assert_eq!(within(OLD) + within(DIFF), most, "{files:?}");
        assert_eq!(new_files(&files).len(), 5);
        assert!(files["dffy/not-as-is.txt"].contains("as it was, no room for it here"));
    }
}

/// A diff is in parts that an agent's tools each show whole, which hold
/// every line under a header that counts them.
#[test]
fn a_long_diff_is_in_parts() {
    let f = Fixture::new();
    let lines = |word: &str| -> Vec<u8> {
        let line = |i| match i {
            i if i % 300 == 0 || (1_000..4_000).contains(&i) => format!("{word} {i}\n"),
            i => format!("line {i}\n"),
        };
        (0..6_000).map(line).collect::<String>().into_bytes()
    };
    let (old, new) = (lines("old"), lines("new"));
    let copy = f.copy(&f.files(&[("a.rs", &old)]), &f.files(&[("a.rs", &new)]));
    let contents = copy.contents();
    let files = files(&copy);
    let mut counts = [0, 0];
    for name in &contents.changed()[0].diff {
        let part = &files[name];
        assert!(part.len() <= 32 << 10 && part.lines().count() <= 1_000);
        let mut lines = part.lines();
        assert_eq!(lines.next(), Some("--- a/a.rs"));
        assert_eq!(lines.next(), Some("+++ b/a.rs"));
        let mut left = [0, 0];
        let mut at = [0, 0];
        for line in lines {
            if let Some(header) = line.strip_prefix("@@ -") {
                assert_eq!(left, [0, 0], "{line}");
                let sides = header.trim_end_matches(" @@").split(" +");
                for (side, numbers) in sides.enumerate() {
                    let (start, count) = numbers.split_once(',').expect(line);
                    at[side] = start.parse().expect(line);
                    left[side] = count.parse().expect(line);
                }
                continue;
            }
            let of = match &line[..1] {
                "-" => &[0][..],
                "+" => &[1],
                _ => &[0, 1],
            };
            for &side in of {
                let word = ["old", "new"][side];
                if of.len() == 1 {
                    // Its number is its line's.
                    let number: usize = at[side] - 1;
                    assert_eq!(&line[1..], format!("{word} {number}"));
                    counts[side] += 1;
                }
                at[side] += 1;
                left[side] -= 1;
            }
        }
        assert_eq!(left, [0, 0]);
    }
    assert_eq!(counts, [3_000 + 10, 3_000 + 10]);
    assert!(files["dffy/changed.txt"].contains("  and on to: dffy/diff/a.rs.diff."));
}

#[test]
fn a_long_line_is_cut() {
    let f = Fixture::new();
    let long = vec![b'y'; 5_000];
    let copy = f.copy(&f.files(&[]), &f.files(&[("a.js", &long)]));
    let diff = &files(&copy)["dffy/diff/a.js.diff"];
    assert!(diff.len() < 2_200, "{}", diff.len());
    assert!(
        diff.ends_with("yy[… cut]\n\\ No newline at end of file\n"),
        "{diff}"
    );
}

/// A copy no longer wanted ends without a trace.
#[test]
fn a_stopped_copy_is_gone() {
    let f = Fixture::new();
    let (snapshots, changes) = f.changes(&f.files(&[]), &f.files(&[("a.rs", b"a")]));
    let dir = Dir::new_in(&f.copies()).expect("a directory");
    let path = dir.path().to_owned();
    let stopped = AtomicBool::new(true);
    let made = ChangeCopy::make_in(dir, &f.repo(), (snapshots, &changes), &stopped, &LIMITS);
    assert_eq!(made.err(), Some(Unmade::Stopped));
    gone(&path);
}

/// A copy goes with its owner, and one whose owner was killed goes later:
/// nobody holds it any more, and it's the user's.
#[test]
fn a_copy_left_behind_is_removed() {
    let f = Fixture::new();
    let kept = f.copy(&f.files(&[]), &f.files(&[("a.rs", b"a")]));
    let path = kept.dir.path().to_owned();
    let left = f.copies().join("dffy-ask-0123456789abcdef");
    fs::create_dir_all(left.join("src")).expect("mkdir");
    fs::write(left.join("src/a.rs"), "a").expect("write");
    let outside = f.root.path().join("outside");
    fs::create_dir(&outside).expect("mkdir");
    let others = ["another", "dffy-ask-link"].map(|name| f.copies().join(name));
    fs::create_dir(&others[0]).expect("mkdir");
    std::os::unix::fs::symlink(&outside, &others[1]).expect("link");

    dir::sweep(&f.copies());
    assert!(!left.exists(), "nobody's");
    assert!(path.join("a.rs").exists(), "in use");
    assert!(outside.exists());
    for other in &others {
        assert!(fs::symlink_metadata(other).is_ok(), "{}", other.display());
    }
    drop(kept);
    gone(&path);
}

/// A name as a tree may have it: often one that leads somewhere else, or
/// that differs from another by its case alone.
fn name() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => prop::sample::select(vec![
            &b".."[..], b".", b"", b".git", b".GIT", b"dffy", b"Dffy", b"old", b"diff",
            b".claude", b"CLAUDE.md", b"claude.MD", b"a", b"A", b"a.diff", b"a~2", b"\xff", b"\n",
            b"\0", b"etc", b"~", b"C:", b"a\\b",
        ]).prop_map(<[u8]>::to_vec),
        1 => prop::collection::vec(any::<u8>(), 0..12),
        1 => "[\\PC/]{0,6}".prop_map(String::into_bytes),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever the files of a change are called, each is inside the copy,
    /// by a name of its own, or isn't there.
    #[test]
    fn nothing_is_outside_the_copy(
        paths in prop::collection::vec((0..3usize, prop::collection::vec(name(), 1..5)), 1..24)
    ) {
        let root = tempfile::tempdir().expect("tempdir");
        let parent = root.path().join("parent");
        fs::create_dir(&parent).expect("mkdir");
        fs::write(parent.join("mark"), "mark").expect("write");
        let dir = Dir::new_in(&parent).expect("a directory");
        let going = AtomicBool::new(false);
        let making = Making { dir: dir.path(), changes: &[], stop: &going, limits: &LIMITS };
        let mut names = Names::new(&[FOLDER, OLD, DIFF]);
        let mut placed = Vec::new();
        for (kind, parts) in &paths {
            let path = BString::from(parts.join(&b'/'));
            let (root, suffix) = [("", ""), (OLD, ""), (DIFF, ".diff")][*kind];
            if let Ok(to) = names.place(root, path.as_bstr(), suffix) {
                prop_assert!(!to.split('/').any(|part| part.eq_ignore_ascii_case(".git")));
                let dffys = to.split('/').next().is_some_and(|top| top.eq_ignore_ascii_case(FOLDER));
                prop_assert_eq!(dffys, *kind > 0, "{}", to);
                placed.push(to);
            }
        }
        let every = names.folders.iter().chain(&placed).map(String::as_str);
        prop_assert!(names::distinct(every), "{:?}", placed);
        let merged = making.make_folders(&names.folders).expect("made");
        let mut count = 0;
        for to in placed.iter().filter(|to| !merged.contains(folder(to))) {
            count += usize::from(matches!(making.write(to, b"text"), Ok(None)));
        }
        prop_assert_eq!(files_in(dir.path()).len(), count);
        let beside = fs::read_dir(&parent).expect("read").count();
        prop_assert_eq!(beside, 2);
        prop_assert_eq!(fs::read_dir(root.path()).expect("read").count(), 1);
        prop_assert_eq!(fs::read(parent.join("mark")).expect("read"), b"mark");
    }
}

/// How long a copy takes of the change between the revisions in
/// `DFFY_COPY_REVS` of the repository in `DFFY_COPY_REPO`, in the folders
/// of `DFFY_COPY_PATHS` alone if it's given, and removing it.
#[test]
#[ignore = "a measure, of a repository given"]
fn how_long_a_copy_takes() {
    let Some(root) = std::env::var_os("DFFY_COPY_REPO") else {
        return;
    };
    let revs = std::env::var("DFFY_COPY_REVS").expect("DFFY_COPY_REVS");
    let repo = Repo::discover(Path::new(&root)).expect("a repository");
    let revisions = Revisions {
        revs: vec![revs],
        ..Revisions::default()
    };
    let spec = repo.resolve_revisions(&revisions).expect("revisions");
    let snapshots = spec.snapshots(false).expect("git's");
    let paths = std::env::var("DFFY_COPY_PATHS").unwrap_or_default();
    let paths: Vec<BString> = paths.split_whitespace().map(BString::from).collect();
    let mut changes = Vec::new();
    repo.for_each_change(&spec, &paths, |change| {
        changes.push(change);
        ControlFlow::Continue(())
    })
    .expect("a diff");
    let changes = repo.detect_renames(changes, None).expect("pairs");
    let parent = tempfile::tempdir().expect("tempdir");
    for _ in 0..3 {
        let start = Instant::now();
        let dir = Dir::new_in(parent.path()).expect("a directory");
        let path = dir.path().to_owned();
        let going = AtomicBool::new(false);
        let copy = ChangeCopy::make_in(dir, &repo, (snapshots, &changes), &going, &LIMITS)
            .expect("copied");
        let made = start.elapsed();
        let files = files(&copy);
        let bytes: usize = files.values().map(String::len).sum();
        println!(
            "{} changes: {} files, {} MiB in {made:?}",
            changes.len(),
            files.len(),
            bytes >> 20
        );
        println!("{}", copy.contents().says());
        let start = Instant::now();
        drop(copy);
        gone(&path);
        println!("removed in {:?}", start.elapsed());
        let dir = Dir::new_in(parent.path()).expect("a directory");
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let stopped = scope.spawn(|| {
                std::thread::sleep(made / 2);
                stop.store(true, Ordering::Relaxed);
                Instant::now()
            });
            let made = ChangeCopy::make_in(dir, &repo, (snapshots, &changes), &stop, &LIMITS);
            let stopped = stopped.join().expect("ends");
            println!("stopped in {:?}: {:?}", stopped.elapsed(), made.err());
        });
    }
}
