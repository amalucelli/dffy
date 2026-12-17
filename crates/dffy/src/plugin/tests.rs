use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

#[test]
fn settings_map_extensions_to_names() {
    let renderers = Renderers::parse(" md:markdown .CSV:csv-2 ").expect("valid");
    assert_eq!(renderers.for_path(b"docs/README.md"), Some("markdown"));
    assert_eq!(renderers.for_path(b"data.Csv"), Some("csv-2"));
    assert_eq!(renderers.for_path(b"Makefile"), None);
    assert_eq!(renderers.for_path(b"dir.md/file"), None);
    assert_eq!(renderers.for_path(b".md"), None);
    assert_eq!(renderers.to_string(), "md:markdown csv:csv-2");
    assert!(Renderers::parse("").expect("empty").is_empty());
    for bad in [
        "markdown",
        "md:",
        ":markdown",
        "md:../evil",
        "md:Mark",
        "m/d:x",
    ] {
        assert!(Renderers::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn requests_carry_every_field_and_null_sides() {
    let request = Request {
        path: "a \"b\".md",
        old: None,
        new: Some("# hi\n"),
        width: 80,
        light: true,
    };
    let value = json::parse(request.encode().as_bytes()).expect("valid JSON");
    assert_eq!(
        value.get("version").and_then(Value::as_usize),
        Some(PROTOCOL)
    );
    assert_eq!(
        value.get("path").and_then(Value::as_str),
        Some("a \"b\".md")
    );
    assert_eq!(value.get("old"), Some(&Value::Null));
    assert_eq!(value.get("new").and_then(Value::as_str), Some("# hi\n"));
    assert_eq!(value.get("width").and_then(Value::as_usize), Some(80));
    assert_eq!(
        value.get("background").and_then(Value::as_str),
        Some("light")
    );
}

#[test]
fn answers_decode_into_blocks_with_styles() {
    let answer = br#"{"version": 1, "old": null, "new": [
        {"kind": "heading", "source": [0, 1], "lines": [[{"text": "Title", "style": ["heading"], "level": 1}]]},
        {"kind": "paragraph", "source": [2, 4], "lines": [["plain ", {"text": "bold", "style": ["bold", "future"]}, {"text": " k", "style": ["syntax-keyword"]}]]},
        {"kind": "code", "source": [4, 6], "language": "rust", "lines": [["fn main() {}"]]}
    ]}"#;
    let [old, new] = decode(answer, [None, Some(6)]).expect("valid");
    assert_eq!(old, Side::default());
    assert_eq!(new.blocks.len(), 3);
    let heading = &new.blocks[0].lines[0];
    assert_eq!(
        heading.paint,
        [Paint {
            start: 0,
            end: 5,
            syntax: Some(Syntax::Keyword),
            attributes: Attributes::BOLD | Attributes::UNDERLINE
        }]
    );
    let paragraph = &new.blocks[1];
    assert_eq!(paragraph.source, 2..4);
    assert_eq!(paragraph.lines[0].text, "plain bold k");
    assert_eq!(
        paragraph.lines[0].paint,
        [
            Paint {
                start: 6,
                end: 10,
                syntax: None,
                attributes: Attributes::BOLD
            },
            Paint {
                start: 10,
                end: 12,
                syntax: Some(Syntax::Keyword),
                attributes: Attributes::NONE
            }
        ]
    );
    assert_eq!(new.blocks[2].language.as_deref(), Some("rust"));
}

#[test]
fn answers_that_dont_fit_the_request_are_refused() {
    let cases: [(&[u8], &str); 8] = [
        (br#"{"version": 2, "new": []}"#, "speaks protocol 2"),
        (
            br#"{"version": 1, "old": [], "new": null}"#,
            "no blocks for new",
        ),
        (br#"{"new": []}"#, "no version"),
        (br#"{"version": 1, "error": "boom"}"#, "said: boom"),
        (b"[1]", "not a JSON object"),
        (
            br#"{"version": 1, "new": [{"kind": "p", "source": [0, 9], "lines": []}]}"#,
            "outside the side's 3 lines",
        ),
        (
            br#"{"version": 1, "new": [{"kind": "p", "source": [0, 1], "lines": [["a\nb"]]}]}"#,
            "line break",
        ),
        (b"not json", "bad answer"),
    ];
    for (answer, expected) in cases {
        let error = decode(answer, [None, Some(3)])
            .expect_err("refused")
            .to_string();
        assert!(error.contains(expected), "{error} lacks {expected}");
    }
}

/// The test renderer in `dir`, doing what its `name` says (see the
/// script), with [`ANSWER`] beside it.
fn script(dir: &Path, name: &str) -> Program {
    let path = dir.join(format!("{PREFIX}{name}"));
    std::fs::write(
        &path,
        include_str!("../../tests/fixtures/stubs/renderer.sh"),
    )
    .expect("write script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::write(dir.join("answer.json"), ANSWER).expect("write answer");
    Program {
        name: name.to_owned(),
        path,
        stamp: (0, 0),
    }
}

/// The test review plugin, installed in `dir` as `name`.
fn install_review(dir: &Path, name: &str) {
    let path = dir.join(format!("{REVIEW_PREFIX}{name}"));
    std::fs::write(
        &path,
        include_str!("../../tests/fixtures/stubs/review-plugin.sh"),
    )
    .expect("write plugin");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// `auto` takes the only review plugin on PATH. The same one in two
/// directories is one, and with two there's none to take.
#[test]
fn auto_takes_the_only_review_plugin_on_path() {
    let (first, second) = (tempfile::tempdir(), tempfile::tempdir());
    let (first, second) = (first.expect("tempdir"), second.expect("tempdir"));
    install_review(first.path(), "one");
    install_review(second.path(), "one");
    let dirs = [first.path().to_owned(), second.path().to_owned()];
    assert_eq!(
        Review::Auto.resolve_in(None, &dirs, None),
        Some("one".to_owned())
    );
    install_review(second.path(), "two");
    assert_eq!(Review::Auto.resolve_in(None, &dirs, None), None);
    assert_eq!(installed(REVIEW_PREFIX, &dirs, None, false), ["one", "two"]);
}

/// The folder released beside dffy comes before PATH, so a copy of the
/// plugin left on PATH isn't the one that runs. PATH's relative entries
/// are skipped.
#[test]
fn the_folder_beside_dffy_comes_before_path() {
    let (bundled, bin) = (tempfile::tempdir(), tempfile::tempdir());
    let (bundled, bin) = (bundled.expect("tempdir"), bin.expect("tempdir"));
    install_review(bundled.path(), "one");
    install_review(bin.path(), "one");
    install_review(bin.path(), "two");
    let path = std::env::join_paths([Path::new("rel"), bin.path()]).expect("PATH");
    let dirs = places_in(Some(bundled.path()), &path);
    assert_eq!(dirs, [bundled.path(), bin.path()]);
    let found = find_in(REVIEW_PREFIX, "one", &dirs).expect("found");
    assert_eq!(found.path, bundled.path().join("dffy-review-one"));
    assert_eq!(installed(REVIEW_PREFIX, &dirs, None, false), ["one", "two"]);
}

/// Under `auto`, a review plugin the user installed wins over one that
/// came with dffy, which `review = <name>` still picks. A copy on PATH of a
/// plugin that came with dffy is that plugin, not one of the user's, and
/// two of the user's are none.
#[test]
fn auto_takes_your_review_plugin_over_a_built_in_one() {
    let (bundled, bin) = (tempfile::tempdir(), tempfile::tempdir());
    let (bundled, bin) = (bundled.expect("tempdir"), bin.expect("tempdir"));
    install_review(bundled.path(), "builtin");
    install_review(bin.path(), "builtin");
    let dirs = places_in(Some(bundled.path()), bin.path().as_os_str());
    let pick = || pick_review(Some(bundled.path()), &dirs, None, false);
    let only = Picked::One {
        name: "builtin".to_owned(),
        over: Vec::new(),
    };
    assert_eq!(pick(), only);
    install_review(bin.path(), "mine");
    let mine = Picked::One {
        name: "mine".to_owned(),
        over: vec!["builtin".to_owned()],
    };
    assert_eq!(pick(), mine);
    let resolved = Review::Auto.resolve_in(Some(bundled.path()), &dirs, None);
    assert_eq!(resolved.as_deref(), Some("mine"));
    let named = Review::Named("builtin".to_owned());
    assert_eq!(
        named
            .resolve_in(Some(bundled.path()), &dirs, None)
            .as_deref(),
        Some("builtin")
    );
    install_review(bin.path(), "other");
    assert_eq!(
        pick(),
        Picked::Several(vec!["mine".to_owned(), "other".to_owned()])
    );
}

/// The folder is found beside the file a link to dffy leads to, as
/// Homebrew links its `bin/dffy` to the binary it unpacked.
#[test]
fn the_folder_is_beside_the_binary_a_link_leads_to() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (real, links) = (dir.path().join("real"), dir.path().join("bin"));
    std::fs::create_dir_all(real.join(FOLDER)).expect("mkdir");
    std::fs::create_dir(&links).expect("mkdir");
    std::fs::write(real.join("dffy"), "").expect("write");
    std::os::unix::fs::symlink(real.join("dffy"), links.join("dffy")).expect("link");
    let real = real.canonicalize().expect("canonical");
    assert_eq!(beside(&links.join("dffy")), Some(real.join(FOLDER)));
    std::fs::remove_dir(real.join(FOLDER)).expect("rmdir");
    assert_eq!(beside(&links.join("dffy")), None);
}

/// `plugins` lists names, each once; empty is unset, which allows every
/// plugin.
#[test]
fn the_plugins_setting_lists_the_only_names_allowed() {
    let allowed = Allowed::parse(" markdown agent markdown ").expect("valid");
    assert!(allowed.allows("markdown") && allowed.allows("agent"));
    assert!(!allowed.allows("github"));
    assert_eq!(allowed.to_string(), "markdown agent");
    let unset = Allowed::parse("").expect("empty");
    assert_eq!(unset.names(), None);
    assert!(unset.allows("github"));
    assert!(Allowed::parse("../evil").is_err());
}

/// What's on PATH is cached under each directory's modification time:
/// adding a program changes it, so the program is seen, and one added
/// while it stays the same isn't.
#[test]
fn installed_plugins_are_cached_until_their_directory_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("mkdir");
    let cache = Cache::new(dir.path().join("cache"), 1 << 20);
    let modified_at = |secs| {
        let time = UNIX_EPOCH + Duration::from_secs(secs);
        (std::fs::File::open(&bin).and_then(|d| d.set_modified(time))).expect("set the time");
    };
    let dirs = [bin.clone()];
    let installed = || installed(REVIEW_PREFIX, &dirs, Some(&cache), false);
    install_review(&bin, "one");
    modified_at(1_000);
    assert_eq!(installed(), ["one"]);
    install_review(&bin, "two");
    assert_eq!(installed(), ["one", "two"]);
    modified_at(1_000);
    assert_eq!(installed(), ["one"], "from the cache");
}

const REQUEST: Request<'static> = Request {
    path: "a.md",
    old: Some("a\n"),
    new: Some("b\n"),
    width: 40,
    light: false,
};

const ANSWER: &str = r#"{"version":1,"old":[{"kind":"p","source":[0,1],"lines":[["a"]]}],"new":[{"kind":"p","source":[0,1],"lines":[["b"]]}]}"#;

#[test]
fn a_renderer_runs_and_its_answer_is_cached() {
    let dir = tempfile::tempdir().expect("tempdir");
    let program = script(dir.path(), "answers");
    let cache = Cache::new(dir.path().join("cache"), 1 << 20);
    for _ in 0..2 {
        let [old, new] =
            render(&program, &REQUEST, [1, 1], Some(&cache), || false).expect("rendered");
        assert_eq!(old.blocks[0].lines[0].text, "a");
        assert_eq!(new.blocks[0].lines[0].text, "b");
    }
    let input = std::fs::read_to_string(dir.path().join("request")).expect("request");
    assert_eq!(input, REQUEST.encode());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("runs")).expect("runs"),
        "run\n",
        "the second render came from the cache"
    );
}

#[test]
fn failures_say_what_happened() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cases = [
        ("crash", "exited with status 3"),
        ("garbage", "bad answer"),
        ("says", "said: no tables"),
        ("unread", ""),
    ];
    for (name, expected) in cases {
        let program = script(dir.path(), name);
        match render(&program, &REQUEST, [1, 1], None, || false) {
            Ok(_) => assert!(expected.is_empty(), "{name} rendered"),
            Err(e) => assert!(
                !expected.is_empty() && e.to_string().contains(expected),
                "{name}: {e}"
            ),
        }
    }
}

#[test]
fn a_slow_renderer_is_killed_with_its_children() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid = dir.path().join("pid");
    let program = script(dir.path(), "hangs");
    let started = Instant::now();
    let result = render(&program, &REQUEST, [1, 1], None, || false);
    assert_eq!(result, Err(Failure::Timeout));
    // Well short of the sleep: a loaded machine may be slow to kill.
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(gone(&pid), "the renderer's child outlived it");

    let stop = AtomicBool::new(false);
    let result = render(&program, &REQUEST, [1, 1], None, || {
        stop.swap(true, Ordering::Relaxed)
    });
    assert_eq!(result, Err(Failure::Cancelled));
}

/// Whether the process whose id is in `pid_file` is gone, not just
/// orphaned, within 2s: signal 0 checks for it, which init reaps a moment
/// after the kill.
fn gone(pid_file: &Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).expect("pid");
    let alive = || {
        Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    };
    let waited = Instant::now();
    while alive() && waited.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(20));
    }
    !alive()
}

/// A renderer that answers and exits leaves nothing running behind it.
#[test]
fn what_a_renderer_started_is_killed_once_it_exits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid = dir.path().join("pid");
    let program = script(dir.path(), "helper");
    render(&program, &REQUEST, [1, 1], None, || false).expect("rendered");
    assert!(gone(&pid), "the renderer's helper outlived it");
}

/// `"error": null` is no error.
#[test]
fn a_null_error_is_no_error() {
    let answer = br#"{"version": 1, "error": null, "old": null, "new": []}"#;
    assert!(decode(answer, [None, Some(1)]).is_ok());
}
