use super::support::*;
use crate::tui::overview::page::Spot;
use crate::tui::tree::Under;
use crate::tui::worker;

/// A working tree whose changes have something for every section: the
/// declarations of `src/flags.rs` change, `src/main.rs` uses one of them,
/// and `src/fresh/` is new.
pub(super) struct Fixture {
    pub app: App,
    set: ChangeSet,
    pub repo: Repo,
    pub dir: std::rc::Rc<tempfile::TempDir>,
    /// How many times it was to be remembered that the user was told of
    /// their prompts.
    pub told: usize,
}

pub(super) const FILES: [(&str, &str, &str); 6] = [
    ("README.md", "# demo\n", "# demo\n\nMore.\n"),
    (
        "src/flags.rs",
        "pub fn flags() {}\nfn alpha() {}\nfn beta() {}\nfn gamma() {}\nfn delta() {}\n",
        "pub fn flags(x: u8) {}\nfn alpha(x: u8) {}\nfn beta(x: u8) {}\nfn gamma(x: u8) {}\nfn delta(x: u8) {}\n",
    ),
    (
        "src/fresh/mod.rs",
        "",
        "mod more;\n\npub fn start() {\n    more::on();\n}\n",
    ),
    ("src/fresh/more.rs", "", "pub fn on() {}\n"),
    (
        "src/main.rs",
        "mod flags;\n\nfn main() {}\n",
        "mod flags;\nmod fresh;\n\nfn main() {\n    flags::flags(1);\n    fresh::start();\n}\n",
    ),
    ("tests/api.rs", "fn api() {}\n", "fn api() { 1; }\n"),
];

pub(super) fn git(dir: &Path, args: &[&str]) {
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
    /// Of what's uncommitted.
    pub(super) fn new() -> Self {
        Self::of(&[], (120, 40))
    }

    /// Of a diff of `revs`, the changes committed when there are any.
    pub(super) fn of(revs: &[&str], size: (usize, usize)) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        git(dir.path(), &["init", "-q", "-b", "main"]);
        for folder in ["src", "src/fresh", "tests"] {
            std::fs::create_dir(dir.path().join(folder)).expect("mkdir");
        }
        for (path, old, _) in FILES.iter().filter(|(_, old, _)| !old.is_empty()) {
            std::fs::write(dir.path().join(path), old).expect("write");
        }
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "first"]);
        for (path, _, new) in FILES {
            std::fs::write(dir.path().join(path), new).expect("write");
            if !revs.is_empty() {
                git(dir.path(), &["add", "-A"]);
                let message = format!("feat: {path}\n\nIt's\x1b[31m changed.");
                git(dir.path(), &["commit", "-q", "-m", &message]);
            }
        }
        Self::open(std::rc::Rc::new(dir), revs, size)
    }

    /// A viewer of the diff of `revs` started in `dir`.
    pub(super) fn open(
        dir: std::rc::Rc<tempfile::TempDir>,
        revs: &[&str],
        (width, height): (usize, usize),
    ) -> Self {
        let repo = Repo::discover(dir.path()).expect("repo");
        let spec = repo.resolve(revs, false, false).expect("resolves");
        let revisions = Revisions {
            revs: revs.iter().map(|&rev| rev.to_owned()).collect(),
            ..Revisions::default()
        };
        let mut set = ChangeSet::new(repo.clone(), spec, revisions.clone(), &[], false);
        let mut app = App::new(
            &Config::default(),
            Theme::default_theme(),
            "working tree".to_owned(),
            None,
            (width, height),
            Indicators::Classic,
        );
        app.find_agent = || true;
        app.set_state(Some(dir.path().join(".git/state")));
        app.set_selected(revisions, Config::default().default_diff);
        app.set_uncommitted(revs.is_empty().then_some(Uncommitted::Plain));
        app.set_snapshots(spec.snapshots(false));
        app.set_branch(Some("main".to_owned()));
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
            told: 0,
        };
        fixture.settle();
        fixture
    }

    fn settings() -> worker::Settings {
        worker::Settings {
            options: Options::default(),
            highlight: false,
            grammars: crate::grammars(),
            cache: None,
        }
    }

    /// What the loop and the workers would do now.
    pub(super) fn work(&mut self) -> Vec<Event> {
        self.app.dirty = true;
        self.app.draw();
        let mut events: Vec<Event> = (self.app.take_sorting().into_iter())
            .filter_map(|work| self.sorting(work))
            .collect();
        for errand in self.app.take_errands() {
            events.extend(self.errand(errand));
        }
        let counts = self.app.take_count_pass().unwrap_or_default();
        let counts: Vec<_> = (counts.into_iter())
            .map(|(file, version, change)| {
                let stat = self.repo.stat(&change, Whitespace::Exact).expect("counts");
                let counts = Counts {
                    added: stat.added,
                    removed: stat.removed,
                };
                (file, version, counts)
            })
            .collect();
        if !counts.is_empty() {
            events.push(Event::Diffed(Done::Counts { counts }));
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
        let jobs = jobs.into_iter().filter(|job| {
            matches!(
                job,
                Job::Diff { .. }
                    | Job::Outline { .. }
                    | Job::Uses(_)
                    | Job::Sort(_)
                    | Job::Overview(_)
                    | Job::Purpose { .. }
                    | Job::Proof { .. }
            )
        });
        let settings = Self::settings();
        events.extend(jobs.map(|job| Event::Diffed(worker::run(job, Some(&self.repo), &settings))));
        events
    }

    /// What the loop would do of an agent's work.
    fn sorting(&self, work: Sorting) -> Option<Event> {
        Some(match work {
            Sorting::Kept(then) => {
                let subject = self.app.groups_subject(&self.repo, &[])?;
                if then == Then::Listed && self.app.shows_kept(&subject) {
                    return None;
                }
                Event::GroupsKept {
                    diff: self.app.diffs(),
                    kept: Kept::read(&subject, self.app.overview_open()),
                    subject,
                    then,
                }
            }
            Sorting::Read { id, reading, diff } => Event::SortPrepared {
                id,
                prepared: reading.prepare(&self.repo, *diff).map(Box::new),
            },
            Sorting::Take { id, taking } => Event::SortTaken {
                id,
                taken: taking.take().map(Box::new),
            },
        })
    }

    /// What the loop would do for the page.
    fn errand(&mut self, errand: Errand) -> Option<Event> {
        match errand {
            Errand::Relate(of) => Some(Event::Related {
                relation: relation(&self.repo, &of),
                of,
            }),
            Errand::Count(of) => Some(Event::NewerCounted {
                count: new_commits(self.dir.path(), &of),
                of,
            }),
            Errand::Asked { diff, wrote } => Some(Event::Asked {
                diff: diff.diff,
                wrote: wrote.is_some(),
                found: diff.read(&self.repo, wrote.as_ref(), true).map(|found| {
                    FoundAsked {
                        // Whatever's remembered here.
                        told: self.told > 0,
                        ..found
                    }
                }),
            }),
            Errand::Mark(marking) => Some(Event::Marked(marking.keep())),
            Errand::Decide(deciding, diff) => {
                Some(Event::Decided(deciding.keep(&self.repo, &diff)))
            }
            Errand::Told => {
                self.told += 1;
                None
            }
            Errand::FindAgent(find) => Some(Event::AgentLookedFor(find())),
            Errand::ListAgents => None,
        }
    }

    /// Does all of that, until there's no more.
    pub(super) fn settle(&mut self) {
        loop {
            let events = self.work();
            if events.is_empty() {
                return;
            }
            for event in events {
                self.app.event(event);
            }
        }
    }

    pub(super) fn keys(&mut self, keys: &str) {
        for c in keys.chars() {
            self.press(Key::Char(c));
        }
    }

    pub(super) fn press(&mut self, key: Key) {
        assert_eq!(press(&mut self.app, key), None);
        self.settle();
    }

    /// Opens the overview, on its details.
    pub(super) fn details(&mut self) {
        self.keys(":");
        self.press(Key::Tab);
    }

    /// Writes `text` to `path`, which the watch sees.
    pub(super) fn edit(&mut self, path: &str, text: &str) {
        self.edited(path, text);
        self.settle();
    }

    /// [`Fixture::edit`], with nothing of what comes of it done yet.
    pub(super) fn edited(&mut self, path: &str, text: &str) {
        std::fs::write(self.dir.path().join(path), text).expect("write");
        let update = self.set.refresh(&[path.into()]).expect("refreshes");
        self.app.event(Event::Refreshed(update.expect("a change")));
    }

    /// The list, read again.
    pub(super) fn set_rescanned(&mut self) -> Update {
        self.set.rescan().expect("rescans").expect("a change")
    }

    pub(super) fn screen(&mut self) -> String {
        screen(&mut self.app)
    }

    pub(super) fn status(&mut self) -> String {
        status(&mut self.app)
    }

    /// Selects the entry whose row, or box, has `text`.
    fn select(&mut self, text: &str) {
        self.press(Key::Home);
        for _ in 0..20 {
            if self.selected().contains(text) {
                return;
            }
            self.keys("j");
        }
        panic!("{text}:\n{}", self.screen());
    }

    /// The row of the selected entry, or the box's.
    fn selected(&mut self) -> String {
        let shown = self.screen();
        let rows: Vec<&str> = shown.lines().collect();
        if let Some(row) = rows.iter().find(|row| row.contains('❯')) {
            return (*row).to_owned();
        }
        let edge = rows.iter().position(|row| row.contains('┏'));
        edge.map_or(String::new(), |y| {
            let inside = rows[y + 1].split('┃').nth(1);
            inside.unwrap_or_default().to_owned()
        })
    }

    /// The path of the file the diff shows.
    fn path(&self) -> String {
        let document = &self.app.doc.document;
        document.files()[document.pos.file]
            .change()
            .path
            .to_string()
    }

    fn spot(&mut self) -> Option<Spot> {
        (self.app.overview.as_mut())?.page().spot().cloned()
    }
}

/// `y` on the page copies the map as Markdown for a pull request, and says
/// what it copied, or until the files are read, why there's none yet.
#[test]
fn y_copies_the_map() {
    let mut f = Fixture::new();
    key(&mut f.app, ':');
    assert_eq!(press(&mut f.app, Key::Char('y')), None);
    let said = f.status();
    assert!(said.contains("the map comes once"), "{said}");
    f.settle();
    let Some(Action::Copy { text, note }) = press(&mut f.app, Key::Char('y')) else {
        panic!("a copy:\n{}", f.screen());
    };
    let text = String::from_utf8(text).expect("utf-8");
    assert!(text.contains("```mermaid\nflowchart TD\n"), "{text}");
    assert!(text.contains("[\"fresh · +6 · new\"]"), "{text}");
    assert_eq!(note, "copied the map as Markdown: 3 parts, 0 arrows");
}

/// `:` shows the overview over the tree and the diff, then the outline,
/// then the files.
#[test]
fn colon_goes_to_the_overview_the_outline_and_the_files() {
    let mut f = Fixture::new();
    f.details();
    let shown = f.screen();
    for text in [
        "┌─ Overview · details ─",
        "Code +16 -6 in 4 files, 37% of it new · Tests +1 -1 · Docs and other +2",
        "flags ",
        "used in another file",
        "+ (x: u8)",
        "+ fresh",
        "1 of 1 changed definition used in other files",
        "LOOK AT  3 of 3 left",
        "○ fresh         new, 6 lines",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    assert!(!shown.contains("Files ·"), "{shown}");
    let status = f.status();
    assert!(
        status.contains("enter opens · tab decisions · : outline · esc back · space commands"),
        "{status}"
    );
    f.keys(":");
    let shown = f.screen();
    assert!(shown.contains("┌ Outline · 6"), "{shown}");
    assert_eq!(f.app.pane, Pane::Tree);
    f.keys(":");
    assert!(f.screen().contains("┌ Files · 6"));
    assert!(f.app.overview.is_none());
}

/// With the outline gone on to, nothing more is read for the overview, and
/// the files that weren't yet are still the outline's to read.
#[test]
fn the_outline_after_the_overview_is_the_outline_alone() {
    let mut f = Fixture::new();
    assert_eq!(press(&mut f.app, Key::Char(':')), None);
    let files = f.app.take_outline_pass().map(|pass| pass.len());
    assert_eq!((files, f.app.overview_sides().is_some()), (Some(5), true));
    assert_eq!(press(&mut f.app, Key::Char(':')), None);
    let files = f.app.take_outline_pass().map(|pass| pass.len());
    assert_eq!((files, f.app.overview_sides().is_some()), (Some(5), false));
    f.settle();
    let shown = f.screen();
    assert!(shown.contains("┌ Outline · 6"), "{shown}");
}

/// `esc` and `q` in the overview go back to where the user was, and the
/// files are the files again. With something of the list selected, `esc`
/// first selects the change itself.
#[test]
fn esc_and_q_go_back_to_where_the_user_was() {
    for key in [Key::Esc, Key::Char('q'), Key::Backspace] {
        let mut f = Fixture::new();
        // On a folder of the tree.
        f.press(Key::Tab);
        f.keys("gj");
        assert_eq!(f.app.tree.item(), Some(Item::Dir { open: true }));
        let (item, at) = (f.app.tree.item(), f.app.doc.document.pos);
        f.keys(":j");
        f.press(key);
        if key != Key::Char('q') {
            assert!(f.app.overview_shown(), "{key:?}");
            f.press(key);
        }
        assert!(!f.app.overview_shown() && !f.app.tree.outlined());
        assert_eq!(f.app.pane, Pane::Tree, "{key:?}");
        assert_eq!((f.app.tree.item(), f.app.doc.document.pos), (item, at));
        // In the diff, the tree hidden.
        f.keys("t");
        let before = f.screen();
        f.keys(":j");
        f.press(key);
        if key != Key::Char('q') {
            f.press(key);
        }
        assert_eq!(f.app.pane, Pane::Diff);
        assert_eq!(f.screen(), before);
    }
}

/// What the overview opened was looked at: `esc` after that is still back
/// to where the user was.
#[test]
fn esc_goes_back_past_what_the_overview_opened() {
    let mut f = Fixture::new();
    let at = (f.path(), f.app.doc.document.pos);
    f.details();
    f.select("flags");
    f.press(Key::Enter);
    assert_eq!(f.path(), "src/flags.rs");
    f.press(Key::Backspace);
    f.press(Key::Esc);
    f.press(Key::Esc);
    assert_eq!((f.path(), f.app.doc.document.pos), at);
    assert_eq!(f.app.doc.landed(), None);
    assert!(f.screen().contains("┌ Files · 6"));
}

/// All files come back after the overview.
#[test]
fn the_overview_over_all_files_goes_back_to_them() {
    let mut f = Fixture::new();
    f.press(Key::Tab);
    f.keys("a");
    assert!(f.screen().contains("All files"));
    f.keys(":");
    assert!(f.screen().contains("Overview"));
    f.press(Key::Esc);
    assert!(f.screen().contains("All files"));
}

/// `enter` on what could break opens the outline on it, with the diff at
/// its lines, and `backspace` comes back to it.
#[test]
fn enter_on_a_break_opens_the_outline_on_it() {
    let mut f = Fixture::new();
    f.details();
    f.select("❯ flags");
    let spot = f.spot();
    f.press(Key::Enter);
    let shown = f.screen();
    assert!(shown.contains("┌ Outline · 6"), "{shown}");
    assert_eq!(f.app.pane, Pane::Tree);
    assert_eq!(f.path(), "src/flags.rs");
    let at = Under::Change(document::Side::New, (0, 1));
    let file = f.app.doc.document.pos.file;
    assert_eq!(f.app.tree.item(), Some(Item::Under { file, at }));
    assert_eq!(f.app.doc.landed(), Some((document::Side::New, 0)));
    // However the outline's moved in.
    f.keys("jj");
    f.press(Key::Backspace);
    assert!(f.screen().contains("┌─ Overview "));
    assert_eq!(f.spot(), spot);
    assert!(f.selected().contains("❯ flags"), "{}", f.selected());
}

/// From the diff, `backspace` goes back over the jumps since the overview
/// and then to it.
#[test]
fn backspace_goes_over_the_jumps_and_to_the_overview() {
    let mut f = Fixture::new();
    f.details();
    f.select("flags");
    f.press(Key::Enter);
    assert_eq!(f.app.pane, Pane::Tree);
    f.press(Key::Tab);
    assert_eq!(f.app.pane, Pane::Diff);
    // To another file, as a jump.
    let main = f.app.listed_entry("src/main.rs".into()).expect("listed");
    f.app.open(main);
    f.settle();
    f.press(Key::Backspace);
    assert_eq!(f.path(), "src/flags.rs");
    for _ in 0..3 {
        if !f.app.overview_shown() {
            f.press(Key::Backspace);
        }
    }
    assert!(f.app.overview_shown());
}

/// `enter` on a box opens the outline on its files alone, which the title
/// says; `esc` there lifts that, and so does coming back.
#[test]
fn enter_on_a_box_limits_the_outline_to_it() {
    let mut f = Fixture::new();
    f.details();
    f.select("+ fresh");
    f.press(Key::Enter);
    let shown = f.screen();
    assert!(shown.contains("┌ Overview › fresh · 2/6"), "{shown}");
    assert!(!shown.contains("M flags.rs"), "{shown}");
    assert_eq!(f.path(), "src/fresh/mod.rs");
    assert!(f.status().contains("only fresh · esc shows the rest"));
    f.press(Key::Esc);
    let shown = f.screen();
    assert!(shown.contains("┌ Outline · 6"), "{shown}");
    assert!(shown.contains("M flags.rs"), "{shown}");

    f.press(Key::Backspace);
    f.press(Key::Enter);
    assert!(f.screen().contains("Overview › fresh"));
    f.press(Key::Backspace);
    assert!(f.selected().contains("+ fresh"), "{}", f.selected());
    f.keys(":");
    assert!(f.screen().contains("┌ Outline · 6"));
}

/// With an overview to go back to, the status bar's first hint is the key
/// for that, in the outline and in the diff, however narrow the screen is
/// and whatever else it says; over a jump made since, that it goes back.
#[test]
fn the_way_back_to_the_overview_is_always_said() {
    const SIZES: [(usize, usize); 9] = [
        (22, 12),
        (30, 24),
        (40, 12),
        (60, 24),
        (80, 24),
        (99, 40),
        (100, 40),
        (120, 40),
        (200, 60),
    ];
    let says = |f: &mut Fixture, words: &str, pane: Pane| {
        for (width, height) in SIZES {
            f.app.resize(width, height);
            for message in [None, Some("a note that is longer than any such screen")] {
                f.app.message = None;
                if let Some(message) = message {
                    f.app.message(message);
                }
                f.app.dirty = true;
                let status = f.status();
                assert!(
                    status.contains(words),
                    "{width}x{height}, {pane:?}: {status}"
                );
                for later in ["/ search", "/ filter", "tab ", " commands"] {
                    let at = status.find(later).unwrap_or(usize::MAX);
                    assert!(status.find(words) < Some(at), "{status}");
                }
                let noted = width < 30 || message.is_none() || status.contains("a no");
                assert!(noted, "{width}: {status}");
            }
        }
        f.app.resize(120, 40);
        assert_eq!(f.app.pane, pane);
    };
    let mut f = Fixture::new();
    f.details();
    assert!(!f.status().contains("backspace"), "{}", f.status());
    f.select("+ fresh");
    f.press(Key::Enter);
    says(&mut f, "backspace overview", Pane::Tree);
    f.press(Key::Tab);
    says(&mut f, "backspace overview", Pane::Diff);
    f.app.status_bar = StatusBar::Top;
    f.app.dirty = true;
    let shown = f.screen();
    let top = shown.lines().next().unwrap_or_default();
    assert!(top.contains("backspace overview"), "{top}");
    f.app.status_bar = StatusBar::Bottom;

    let main = f.app.listed_entry("src/main.rs".into()).expect("listed");
    f.app.open(main);
    f.settle();
    says(&mut f, "backspace back", Pane::Diff);
    f.press(Key::Tab);
    says(&mut f, "backspace overview", Pane::Tree);
    // Typed, the key is the filter's.
    f.keys("/");
    assert!(!f.status().contains("backspace"), "{}", f.status());
    f.press(Key::Esc);
    f.press(Key::Tab);
    let mut over = 0;
    while f.status().contains("backspace back") {
        f.press(Key::Backspace);
        assert!(!f.app.overview_shown());
        over += 1;
    }
    assert!((1..3).contains(&over), "{over}");
    says(&mut f, "backspace overview", Pane::Diff);
    f.press(Key::Backspace);
    assert!(f.app.overview_shown());
    // There's none to go back to.
    f.keys("q");
    assert!(!f.status().contains("backspace"), "{}", f.status());
}

/// On no screen is there no room for some of it.
#[test]
fn the_way_back_fits_the_smallest_screen() {
    let mut f = Fixture::new();
    f.details();
    f.press(Key::Enter);
    for width in 1..22 {
        f.app.resize(width, 8);
        let status = f.status();
        let says = width < 7 || status.contains("bac");
        assert!(says, "{width}: {status}");
    }
}

/// The title of a part's files is the way there from the overview, whose
/// name goes back to it with a click, and nothing else of it does.
#[test]
fn the_title_of_a_parts_files_goes_back_to_the_overview() {
    for (width, height, y) in [(120, 40, 0), (80, 24, 1)] {
        let mut f = Fixture::of(&[], (width, height));
        f.details();
        f.select("fresh");
        f.press(Key::Enter);
        let shown = f.screen();
        let row = shown.lines().nth(usize::from(y)).unwrap_or_default();
        assert!(row.starts_with("┌ Overview › fresh · 2/6"), "{shown}");
        let click = |f: &mut Fixture, x| {
            f.app.event(Event::Input(Input::Click { x, y }));
            f.settle();
        };
        for x in [1, 10, 14, 24] {
            click(&mut f, x);
            assert!(!f.app.overview_shown(), "{x}");
        }
        f.keys("jj");
        // From the diff too, beside it.
        if width == 120 {
            f.press(Key::Tab);
            assert_eq!(f.app.pane, Pane::Diff);
        }
        click(&mut f, 9);
        assert!(f.app.overview_shown());
        assert!(f.screen().contains("fresh"));
        // Without a part it's the outline's own name.
        f.select("src/flags.rs");
        f.press(Key::Enter);
        click(&mut f, 5);
        assert!(!f.app.overview_shown());
    }
}

/// On the page, a box selected says what `enter` does with it, as the
/// status bar does.
#[test]
fn a_box_says_what_enter_does() {
    let mut f = Fixture::new();
    f.details();
    assert!(f.status().contains("enter opens ·"), "{}", f.status());
    assert!(!f.screen().contains("opens its files"));
    f.select("+ fresh");
    assert!(
        f.status().contains("enter opens its files ·"),
        "{}",
        f.status()
    );
    let shown = f.screen();
    assert!(
        shown.contains("none imports it · enter opens its files"),
        "{shown}"
    );
    f.app.resize(60, 40);
    assert!(
        f.status().contains("enter opens its files"),
        "{}",
        f.status()
    );
}

/// A place to start reading opens on its file, and what there's no room for
/// is the whole outline.
#[test]
fn the_other_entries_open_the_outline_too() {
    let mut f = Fixture::of(&[], (120, 24));
    let uses =
        ["flags", "alpha", "beta", "gamma", "delta"].map(|of| format!("    flags::{of}(1);\n"));
    let main = format!("mod flags;\n\nfn main() {{\n{}}}\n", uses.concat());
    let public = FILES[1].2.replace("\nfn ", "\npub fn ");
    f.edit("src/flags.rs", &public);
    f.edit("src/main.rs", &main);
    f.details();
    f.select("src/flags.rs");
    f.press(Key::Enter);
    assert_eq!(f.path(), "src/flags.rs");
    let file = f.app.doc.document.pos.file;
    assert_eq!(f.app.tree.item(), Some(Item::File(file)));
    assert!(
        f.screen().contains("M flags ← 1 use: main"),
        "{}",
        f.screen()
    );

    f.press(Key::Backspace);
    f.select(" more ");
    f.press(Key::Enter);
    let shown = f.screen();
    assert!(shown.contains("┌ Outline · 6"), "{shown}");
}

/// With an agent's groups kept, an entry opens the files all the same.
#[test]
fn an_entry_opens_the_files_in_place_of_groups() {
    let mut f = Fixture::new();
    f.details();
    f.press(Key::Enter);
    f.app.deal_groups(2);
    f.settle();
    assert!(f.screen().contains("bench · 2026"), "{}", f.screen());
    f.press(Key::Backspace);
    f.select("flags");
    f.press(Key::Enter);
    assert!(f.screen().contains("┌ Outline · 6"), "{}", f.screen());
}

/// A change in the working tree shows in place, the selection where it was.
#[test]
fn a_change_shows_in_place() {
    let mut f = Fixture::new();
    f.details();
    f.select("flags");
    let spot = f.spot();
    f.edit(
        "src/flags.rs",
        &FILES[1].2.replace("flags(x: u8)", "flags(x: u32)"),
    );
    assert!(f.app.overview_shown());
    let shown = f.screen();
    assert!(shown.contains("+ (x: u32)"), "{shown}");
    assert_eq!(f.spot(), spot);

    // What's gone goes, and what's new comes.
    f.edit("src/flags.rs", FILES[1].1);
    f.edit("src/main.rs", "fn main(x: u8) {}\n");
    let shown = f.screen();
    assert!(!shown.contains("+ (x: u32)"), "{shown}");
    assert!(shown.contains("in 3 files"), "{shown}");
    // Left for what it opened too, for coming back.
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    f.edit("src/main.rs", FILES[4].2);
    f.edit("src/flags.rs", FILES[1].2);
    f.press(Key::Backspace);
    f.settle();
    assert!(f.screen().contains("+ (x: u8)"), "{}", f.screen());
}

/// The page says how to have an agent read the change, and what it's for:
/// commits have their messages, escaped, one's whole and several's subjects.
/// Uncommitted changes have nothing that says.
#[test]
fn the_overview_says_what_the_change_is_for() {
    let mut f = Fixture::new();
    f.keys(":");
    let shown = f.screen();
    let invite = "  NOT READ YET     R  has an agent read it";
    assert!(shown.contains(invite), "{shown}");
    assert!(shown.contains("▸ Uncommitted changes"), "{shown}");
    f.press(Key::Esc);
    (f.app.find_agent, f.app.agent_found) = (|| false, false);
    f.keys(":");
    let shown = f.screen();
    assert!(
        shown.contains("  NOT READ YET    no agent can: dffy-agent isn't installed"),
        "{shown}"
    );

    let mut f = Fixture::of(&["HEAD^!"], (120, 40));
    f.keys(":");
    let shown = f.screen();
    assert!(shown.contains("▸ feat: tests/api.rs"), "{shown}");
    f.press(Key::Tab);
    let rows: Vec<String> = f.screen().lines().map(str::to_owned).collect();
    assert!(rows[1].contains("THE AUTHORS SAY"), "{rows:#?}");
    assert!(rows[2].contains("feat: tests/api.rs"), "{rows:#?}");
    assert!(rows[3].contains("It's^[[31m changed."), "{rows:#?}");

    let mut f = Fixture::of(&["HEAD~6..HEAD"], (120, 50));
    f.details();
    let rows: Vec<String> = f.screen().lines().map(str::to_owned).collect();
    let said: Vec<&str> = rows[2..7]
        .iter()
        .map(|r| r.trim_matches(['│', ' ']))
        .collect();
    assert_eq!(
        said,
        [
            "feat: README.md",
            "feat: src/flags.rs",
            "feat: src/fresh/mod.rs",
            "feat: src/fresh/more.rs",
            "feat: src/main.rs",
        ]
    );
}

/// A review says what it's for itself.
#[test]
fn a_reviews_overview_starts_with_its_title_and_description() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, _) = conversing(&dir, (120, 40));
    key(&mut app, ':');
    let shown = screen(&mut app);
    assert!(shown.contains("▸ Spell out five"), "{shown}");
    assert!(!shown.contains("NOT READ YET"), "what's kept isn't read");
    press(&mut app, Key::Tab);
    let shown = screen(&mut app);
    let rows: Vec<&str> = shown.lines().collect();
    assert!(rows[1].contains("THE AUTHORS SAY  review 7"), "{shown}");
    assert!(rows[2].contains("Spell out five"), "{shown}");
    assert!(rows[3].contains("Spells out five."), "{shown}");
    assert!(rows[4].trim_matches(['│', ' ']).is_empty(), "{shown}");
    assert!(rows[5].contains("The count was off by one."), "{shown}");
    // The page of comments isn't one of the files.
    esc(&mut app);
    esc(&mut app);
    assert!(!app.overview_shown());
}

/// The size and the boxes show before any file is read, and how far the
/// reading is.
#[test]
fn it_shows_at_once_and_says_what_is_still_read() {
    let mut f = Fixture::new();
    key(&mut f.app, ':');
    f.app.draw();
    // The list is put together first.
    let jobs = f.app.jobs();
    assert!(jobs.iter().any(|job| matches!(job, Job::Overview(_))));
    let settings = Fixture::settings();
    for job in jobs {
        if let Job::Overview(_) = job {
            let done = worker::run(job, Some(&f.repo), &settings);
            f.app.event(Event::Diffed(done));
        }
    }
    f.app.take_outline_pass();
    f.app.dirty = true;
    let shown = f.screen();
    assert!(shown.contains("Size  +19 -7 in 6 files"), "{shown}");
    assert!(shown.contains("+ fresh"), "{shown}");
    f.app.event(Event::Input(Input::Key(Key::Tab, Mods::NONE)));
    let shown = f.screen();
    for text in [
        "Overview · reading 0 of 6 files ─",
        "Code +16 -6 in 4 files",
        "LOOK AT",
        "COULD BREAK",
        "+ fresh",
    ] {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
    assert!(!shown.contains("of 3 left"), "{shown}");
}

/// The lines are counted for the overview with the tree hidden too.
#[test]
fn the_overview_has_the_lines_counted() {
    let mut f = Fixture::new();
    f.keys("t");
    f.app.count_pass = true;
    assert_eq!(f.app.take_count_pass().map(|files| files.len()), None);
    key(&mut f.app, ':');
    let counted = f.app.take_count_pass().map(|files| files.len());
    assert_eq!(counted, Some(0), "all of them are already");
}

/// Off, and with the outline alone, nothing is read for the overview; and
/// once every file is, what they were read with goes.
#[test]
fn nothing_is_read_for_an_overview_that_is_not_open() {
    let mut f = Fixture::new();
    assert!(f.app.overview_sides().is_none());
    f.app.show_outline();
    f.app.dirty = true;
    f.app.draw();
    let extra = |app: &App| {
        app.jobs().iter().any(|job| {
            matches!(
                job,
                Job::Overview(_) | Job::Purpose { .. } | Job::Outline { sides: Some(_), .. }
            )
        })
    };
    assert!(!extra(&f.app) && f.app.overview_sides().is_none());
    f.keys("::");
    let sides = f.app.overview_sides().expect("the overview is open");
    f.press(Key::Esc);
    assert!(f.app.overview_sides().is_none() && !extra(&f.app));
    // It's let go on a thread of its own.
    for _ in 0..500 {
        if Arc::strong_count(&sides) > 1 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(Arc::strong_count(&sides), 1, "nothing else holds it");
}

/// A file read for the outline as the overview opened is read again: the
/// overview takes more of it.
#[test]
fn a_file_read_for_the_outline_alone_is_read_again() {
    let mut f = Fixture::new();
    key(&mut f.app, ':');
    f.app.draw();
    f.app.take_outline_pass();
    let file = f.app.listed_entry("src/flags.rs".into()).expect("listed");
    let job = Job::Outline {
        file,
        version: f.app.version(file),
        change: f.app.doc.document.files()[file].change().clone(),
        sides: None,
    };
    let done = worker::run(job, Some(&f.repo), &Fixture::settings());
    f.app.event(Event::Diffed(done));
    let again = f.app.take_outline_pass().expect("again");
    assert!(again.iter().any(|(again, ..)| *again == file));
}

/// The help, the command panel and settings work over the page; a key for
/// the diff says it's that, and one that goes elsewhere goes.
#[test]
fn other_keys_work_over_the_overview() {
    let mut f = Fixture::new();
    f.keys(":?");
    assert!(f.screen().contains("keybinds"));
    f.press(Key::Esc);
    assert!(f.app.overview_shown());
    f.keys(" ");
    let shown = f.screen();
    assert!(shown.contains("┌─ Overview ─"), "{shown}");
    assert!(shown.contains("Find file…"), "{shown}");
    f.press(Key::Esc);
    f.keys("B");
    assert!(f.app.overview_shown());
    let before = f.app.doc.document.pos;
    for key in ['U', 'D', 'Y', 'z'] {
        f.keys(&key.to_string());
        assert!(f.app.overview_shown(), "{key}");
        let said = f.status();
        assert!(said.contains("esc goes back"), "{key}: {said}");
    }
    assert_eq!(f.app.doc.document.pos, before);
    f.keys("]");
    assert!(!f.app.overview_shown());
    assert_ne!(f.app.doc.document.pos, before);
    f.keys(":");
    f.keys(":");
    f.keys(":");
    f.keys("o");
    f.keys("main");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    assert_eq!(f.path(), "src/main.rs");
}

/// `ctrl+c` quits from the overview as from anywhere.
#[test]
fn ctrl_c_quits_from_the_overview() {
    let mut f = Fixture::new();
    f.keys(":");
    let quit = Event::Input(Input::Key(Key::Char('c'), Mods::CTRL));
    assert_eq!(f.app.event(quit), Some(Action::Quit));
}

/// A click selects an entry and a second one opens it; the wheel goes
/// between them where the page fits.
#[test]
fn the_mouse_works_on_the_overview() {
    let mut f = Fixture::new();
    f.details();
    let (x, y) = cell_of(&mut f.app, "+ fresh");
    let click = Event::Input(Input::Click { x, y });
    f.app.event(click);
    assert!(f.selected().contains("+ fresh"));
    let wheel = Event::Input(Input::Scroll { delta: -1, x, y });
    f.app.event(wheel);
    assert!(!f.selected().contains("+ fresh"));
    for _ in 0..2 {
        let click = Event::Input(Input::Click { x, y });
        f.app.event(click);
    }
    f.settle();
    assert!(f.screen().contains("Overview › fresh"), "{}", f.screen());
}

/// Nothing to show isn't an error, nor is a change of one file.
#[test]
fn a_small_change_has_a_small_overview() {
    let mut app = app(100, 20);
    key(&mut app, ':');
    let shown = screen(&mut app);
    assert!(shown.contains("Overview"), "{shown}");

    let mut f = Fixture::new();
    for (path, old, _) in FILES {
        if path == "README.md" {
            continue;
        }
        if old.is_empty() {
            std::fs::remove_file(f.dir.path().join(path)).expect("removed");
        } else {
            std::fs::write(f.dir.path().join(path), old).expect("write");
        }
    }
    let update = f.set.rescan().expect("rescans").expect("a change");
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.details();
    let shown = f.screen();
    assert!(shown.contains("Docs and other +2 in 1 file"), "{shown}");
    for heading in ["COULD BREAK", "MAP", "LOOK AT"] {
        assert!(!shown.contains(heading), "{shown}");
    }
    f.press(Key::Enter);
    assert!(f.app.overview_shown(), "there's nothing to open");
    f.keys("q");

    // Code that nothing is read of, its definitions not being known.
    std::fs::write(f.dir.path().join("src/a.css"), "a { b: c }\n").expect("write");
    let update = f.set.rescan().expect("rescans").expect("a change");
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.details();
    let shown = f.screen();
    assert!(shown.contains("○ a  new, 1 line"), "{shown}");
}

/// The control API's `view/open` shows its file, which the overview would
/// be over.
#[test]
fn the_control_api_opens_a_file_past_the_overview() {
    use crate::control::viewer::{Command, Inbound, Reply};
    let mut f = Fixture::new();
    f.keys(":");
    let (reply, _answer) = Reply::channel();
    let command = Command::Open {
        path: "src/main.rs".to_owned(),
        line: None,
        side: document::Side::New,
    };
    f.app
        .event(Event::Control(Inbound::Command(command, reply)));
    f.settle();
    assert!(!f.app.overview_shown());
    assert_eq!(f.path(), "src/main.rs");
}
