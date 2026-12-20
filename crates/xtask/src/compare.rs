//! `cargo xtask compare`: dffy timed against delta, diff-so-fancy,
//! difftastic, hunk and lumen on the kernel's v6.0..v6.1, printed as the
//! tables in `docs/benchmarks.md` and kept, with every run's numbers, in
//! the run's `results.json`. The clone is never modified; the working-tree
//! viewer table needs uncommitted changes in it and is skipped without them.
//!
//! A row of another tool is measured once for what it depends on: its
//! command, the versions of the programs in it, the machine, the clone and
//! its uncommitted changes, the runs asked for and this xtask. A run after
//! finds it in `target/perf/compare` and shows it again, with the date it
//! was measured in the table of reused rows; `--fresh` measures every row.
//! dffy's rows are always measured.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::harness::{self, BUSY, Memory, Run, TIMEOUT};
use crate::results::{Entry, Header, Results, Section};
use crate::{Result, Sandbox, Timing, USAGE, bench_repo, median, output, which};

/// The columns of a table of commands run to completion.
const COMMAND_COLUMNS: [&str; 7] = [
    "Tool",
    "Command",
    "First byte, median (min–max)",
    "Total, median ± σ (min–max)",
    "Own memory",
    "Mapped files",
    "git beside it, own / mapped",
];

/// The columns of a viewer table.
const VIEWER_COLUMNS: [&str; 8] = [
    "Viewer",
    "Command",
    "First byte",
    "First frame",
    "Settled",
    "Own memory",
    "Mapped files",
    "git beside it, own / mapped",
];

const SCENARIOS: [&str; 5] = ["range", "renames", "file", "syntax", "tui"];
const FAIR: &str = "kernel/sched/fair.c";
const TABLE: &str = "drivers/net/wireless/realtek/rtw89/rtw8852c_table.c";
const FILES: [&str; 5] = [FAIR, "kernel/exit.c", "mm/mmap.c", "mm/vmscan.c", TABLE];
/// On the first changed line of the range's first file, .clang-format.
const FIRST_CHANGE: &str = "ping_portaddr_for_each_entry_rcu";

/// Each tool from its variable or else from PATH; `None` is skipped.
struct Tools {
    dffy: Option<String>,
    delta: Option<String>,
    difft: Option<String>,
    dsf: Option<String>,
    /// hunk's native binary rather than its Node launcher, so the
    /// launcher's startup isn't counted.
    hunk: Option<String>,
    lumen: Option<String>,
}

struct Compare {
    sandbox: Sandbox,
    tools: Tools,
    hyperfine: String,
    runs: usize,
    /// For commands that take more than about ten seconds.
    slow_runs: usize,
    mem_runs: usize,
    doc: RefCell<Doc>,
    kept: Kept,
}

/// Where rows of other tools are kept between runs ([`Compare::kept_or`]).
struct Kept {
    dir: PathBuf,
    /// `--fresh`: measure every row, and keep what's measured.
    fresh: bool,
    /// What every row depends on besides its command and programs.
    context: String,
    /// Each tool and what its `--version` says, from [`Compare::header`].
    versions: RefCell<Vec<(String, String)>>,
    /// The rows shown from earlier runs: table, row, when measured.
    reused: RefCell<Vec<[String; 3]>>,
}

/// What a comparison has printed so far, as text and as the tables and
/// numbers that go into `results.json`.
#[derive(Default)]
struct Doc {
    text: String,
    sections: Vec<Section>,
    metrics: Vec<Entry>,
}

pub(crate) fn main(args: &[String]) -> Result<()> {
    let env = |var: &str, default: &str| std::env::var(var).unwrap_or_else(|_| default.to_owned());
    let mut scenarios = env("SCENARIOS", &SCENARIOS.join(","));
    let mut counts = [
        ("RUNS", env("RUNS", "10")),
        ("SLOW_RUNS", env("SLOW_RUNS", "3")),
        ("MEM_RUNS", env("MEM_RUNS", "3")),
    ];
    let mut fresh = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--fresh" => {
                fresh = true;
                continue;
            }
            "--scenarios" => &mut scenarios,
            "--runs" => &mut counts[0].1,
            "--slow-runs" => &mut counts[1].1,
            "--mem-runs" => &mut counts[2].1,
            _ => return Err(USAGE.to_owned()),
        };
        slot.clone_from(args.next().ok_or(USAGE)?);
    }
    let [runs, slow_runs, mem_runs] = counts.map(|(var, n)| {
        n.parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("{var} must be a positive number"))
    });
    let scenarios: Vec<&str> = scenarios
        .split([',', ' '])
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(bad) = scenarios.iter().find(|s| !SCENARIOS.contains(s)) {
        return Err(format!(
            "unknown scenario {bad}; scenarios are {}",
            SCENARIOS.join(", ")
        ));
    }
    let tool =
        |var: &str, default: &str| which(&env(var, default)).map(|p| p.display().to_string());
    let sandbox = Sandbox::new(bench_repo()?, true)?;
    let (runs, slow_runs, mem_runs) = (runs?, slow_runs?, mem_runs?);
    let kept = Kept::new(&sandbox, fresh, [runs, slow_runs, mem_runs])?;
    let compare = Compare {
        sandbox,
        tools: Tools {
            dffy: tool("DFFY", "dffy"),
            delta: tool("DELTA", "delta"),
            difft: tool("DIFFT", "difft"),
            dsf: tool("DIFF_SO_FANCY", "diff-so-fancy"),
            hunk: tool("HUNK", "hunk"),
            lumen: tool("LUMEN", "lumen"),
        },
        hyperfine: tool("HYPERFINE", "hyperfine").ok_or("hyperfine not found")?,
        runs,
        slow_runs,
        mem_runs,
        doc: RefCell::default(),
        kept,
    };
    let dir = crate::results::run_dir()?;
    let header = Header::gather("compare", "", "", &scenarios);
    compare.header(&header)?;
    for (path, rev, side) in FILES
        .iter()
        .flat_map(|f| [(f, "v6.0", "old"), (f, "v6.1", "new")])
    {
        let to = compare.sandbox.path(side).join(path);
        fs::create_dir_all(to.parent().unwrap_or(&to))
            .map_err(|e| format!("{}: {e}", to.display()))?;
        let file = fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        output(
            compare
                .sandbox
                .command("git")
                .args(["show", &format!("{rev}:{path}")])
                .stdout(file),
        )?;
    }
    for scenario in &scenarios {
        match *scenario {
            "range" => compare.range()?,
            "renames" => compare.renames()?,
            "file" => compare.file()?,
            "syntax" => compare.syntax()?,
            _ => compare.tui()?,
        }
    }
    compare.reused();
    let doc = compare.doc.into_inner();
    let results = Results {
        header,
        metrics: doc.metrics,
        sections: doc.sections,
    };
    results.write(&dir, &doc.text)
}

/// Waits until less than a core's worth of the machine was busy over the
/// last second, so a measurement doesn't start while the previous one's
/// processes, or anything else, still load it. The load average would say
/// so too, a minute or more after the machine is quiet. Gives up after five
/// minutes on a machine that stays busy. Only where `/proc/stat` exists.
fn idle() {
    // The busy and total jiffies of every core, from `/proc/stat`'s first line.
    let jiffies = || -> Option<(f64, f64)> {
        let stat = fs::read_to_string("/proc/stat").ok()?;
        let fields: Vec<f64> = (stat.lines().next()?.split_whitespace().skip(1))
            .filter_map(|n| n.parse().ok())
            .collect();
        let idle = fields.get(3)? + fields.get(4)?;
        let total: f64 = fields.iter().take(8).sum();
        Some((total - idle, total))
    };
    let cores = thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let start = Instant::now();
    loop {
        let Some(before) = jiffies() else { return };
        thread::sleep(Duration::from_secs(1));
        let Some(after) = jiffies() else { return };
        let busy = (after.0 - before.0) / (after.1 - before.1).max(1.0);
        #[expect(clippy::cast_precision_loss, reason = "a count of cores")]
        if busy * (cores as f64) < 1.0 {
            return;
        }
        if start.elapsed() >= Duration::from_secs(300) {
            eprintln!("still a core or more busy after 5 minutes; measuring anyway");
            return;
        }
    }
}

/// `12.3ms (11.0–14.2)`: median, min and max of milliseconds.
fn summary(values: &[f64]) -> String {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(0.0, f64::max);
    let med = median(&mut values.to_vec()).unwrap_or_default();
    format!("{med:.1}ms ({min:.1}–{max:.1})")
}

fn stats(t: &Timing) -> String {
    let f = |v: f64| {
        if t.max < 1.0 {
            format!("{:.1}ms", v * 1000.0)
        } else {
            format!("{v:.2}s")
        }
    };
    format!(
        "{} ± {} ({}–{})",
        f(t.median),
        f(t.stddev),
        f(t.min),
        f(t.max)
    )
}

fn mb(kb: f64) -> String {
    if kb < 1_048_576.0 {
        format!("{:.1}MB", kb / 1024.0)
    } else {
        format!("{:.2}GB", kb / 1_048_576.0)
    }
}

/// Three table cells: the tool's own memory, the files it has mapped, and
/// git's own / mapped when git runs beside it; and the tool's own memory in
/// KB. The tool is the program other than git with the most memory of its
/// own.
fn memory_cells(memory: &Memory) -> ([String; 3], Option<f64>) {
    let dash = || "—".to_owned();
    let runs = match memory {
        Memory::Peak(kb) => {
            let own = median(&mut kb.clone());
            return ([own.map_or_else(dash, mb), dash(), dash()], own);
        }
        Memory::Programs(runs) => runs,
    };
    let mut medians: HashMap<&str, (f64, f64)> = HashMap::new();
    for name in runs.iter().flat_map(HashMap::keys) {
        let seen = runs.iter().filter_map(|peaks| peaks.get(name));
        let (mut anon, mut mapped): (Vec<f64>, Vec<f64>) = seen.copied().unzip();
        medians.insert(
            name,
            (
                median(&mut anon).unwrap_or_default(),
                median(&mut mapped).unwrap_or_default(),
            ),
        );
    }
    let tool = medians
        .iter()
        .filter(|(name, _)| **name != "git")
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
        .map(|(name, _)| *name)
        .or_else(|| medians.contains_key("git").then_some("git"));
    let Some(tool) = tool else {
        return ([dash(), dash(), dash()], None);
    };
    let other = match medians.get("git") {
        Some(&(anon, mapped)) if tool != "git" => format!("{} / {}", mb(anon), mb(mapped)),
        _ => dash(),
    };
    let (anon, mapped) = medians[tool];
    ([mb(anon), mb(mapped), other], Some(anon))
}

fn first_line(out: &str) -> &str {
    out.lines().next().unwrap_or_default()
}

impl Compare {
    /// Prints `text` as a line of the output.
    fn say(&self, text: &str) {
        println!("{text}");
        let doc = &mut self.doc.borrow_mut().text;
        doc.push_str(text);
        doc.push('\n');
    }

    /// Starts a table under `## title` and `note`.
    fn section(&self, title: &str, note: &str, columns: &[&str]) {
        let note = if note.is_empty() {
            String::new()
        } else {
            format!("\n{note}\n")
        };
        self.say(&format!(
            "\n## {title}\n{note}\n| {} |\n|{}",
            columns.join(" | "),
            "---|".repeat(columns.len())
        ));
        self.doc.borrow_mut().sections.push(Section {
            title: title.to_owned(),
            note: note.trim().to_owned(),
            columns: columns.iter().map(|&c| c.to_owned()).collect(),
            ..Section::default()
        });
    }

    /// A row of the current table.
    fn cells(&self, cells: Vec<String>) {
        self.say(&format!("| {} |", cells.join(" | ")));
        if let Some(section) = self.doc.borrow_mut().sections.last_mut() {
            section.rows.push(cells);
        }
    }

    /// Text after the current table.
    fn after(&self, text: &str) {
        self.say(&format!("\n{text}"));
        if let Some(section) = self.doc.borrow_mut().sections.last_mut() {
            text.clone_into(&mut section.after);
        }
    }

    /// The values behind a cell of `row` in the current table.
    fn metric(&self, row: &str, measure: &str, unit: &str, runs: Vec<f64>) {
        let mut doc = self.doc.borrow_mut();
        let title = doc
            .sections
            .last()
            .map(|s| s.title.clone())
            .unwrap_or_default();
        doc.metrics.push(Entry {
            name: format!("{title}: {row}, {measure}"),
            unit: unit.to_owned(),
            series: vec![("runs".to_owned(), runs)],
            result: String::new(),
        });
    }

    fn tools(&self) -> impl Iterator<Item = &String> {
        let t = &self.tools;
        [&t.dffy, &t.delta, &t.difft, &t.dsf, &t.hunk, &t.lumen]
            .into_iter()
            .flatten()
    }

    /// A command as the tables show it: tools by name, files relative to
    /// the sandbox, and pipes escaped for markdown.
    fn show(&self, command: &str) -> String {
        let mut s = command.to_owned();
        for tool in self.tools() {
            let name = Path::new(tool)
                .file_name()
                .map_or_else(|| tool.clone(), |n| n.to_string_lossy().into_owned());
            s = s.replace(tool.as_str(), &name);
        }
        s.replace(&format!("{}/", self.sandbox.root.display()), "")
            .replace('|', "\\|")
    }

    /// The first line of a command's stdout, empty when it fails, kept as
    /// `program`'s version for [`Self::kept_or`].
    fn version(&self, program: &str, args: &[&str]) -> String {
        let version = output(self.sandbox.command(program).args(args))
            .map(|(out, _)| first_line(&out).to_owned())
            .unwrap_or_default();
        let mut versions = self.kept.versions.borrow_mut();
        versions.push((program.to_owned(), version.clone()));
        version
    }

    /// The table of the rows shown from earlier runs, when there are any.
    fn reused(&self) {
        let reused = self.kept.reused.take();
        if reused.is_empty() {
            return;
        }
        self.section(
            "Rows reused from earlier runs",
            "Measured then with the same versions, machine, clone, runs and command.",
            &["Table", "Row", "Measured"],
        );
        for row in reused {
            self.cells(row.to_vec());
        }
    }

    /// Measures the row `name` of the current table, for `command`, with
    /// `measure`; or, when it's another tool's and a run before measured it
    /// with the same command, versions of the programs in it and [`Kept`]'s
    /// context, shows that run's cells and numbers and lists it as reused.
    fn kept_or(
        &self,
        name: &str,
        command: &str,
        measure: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if (self.tools.dffy.as_deref()).is_some_and(|dffy| command.contains(dffy)) {
            return measure();
        }
        let title = (self.doc.borrow().sections.last())
            .map(|s| s.title.clone())
            .unwrap_or_default();
        let row = [title.as_str(), name, &self.show(command)];
        let key = crate::digest(&kept_key(
            &self.kept.context,
            row,
            command,
            &self.kept.versions.borrow(),
        ))?;
        let path = self.kept.dir.join(format!("{key}.json"));
        if !self.kept.fresh
            && let Some((rows, metrics, date)) = read_kept(&path)
        {
            for row in rows {
                self.cells(row);
            }
            self.doc.borrow_mut().metrics.extend(metrics);
            self.kept
                .reused
                .borrow_mut()
                .push([title, name.to_owned(), date]);
            return Ok(());
        }
        let (rows, metrics) = {
            let doc = self.doc.borrow();
            (
                doc.sections.last().map_or(0, |s| s.rows.len()),
                doc.metrics.len(),
            )
        };
        measure()?;
        let doc = self.doc.borrow();
        let rows = (doc.sections.last()).map_or(&[][..], |s| &s.rows[rows..]);
        write_kept(&path, rows, &doc.metrics[metrics..])
    }

    /// A command's stdout and stderr together, whatever its exit status.
    fn text(&self, command: &str) -> String {
        self.sandbox
            .command("sh")
            .args(["-c", &format!("{command} 2>&1")])
            .stdin(Stdio::null())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    }

    fn header(&self, header: &Header) -> Result<()> {
        let sandbox = &self.sandbox;
        let (describe, _) = output(
            sandbox
                .command("git")
                .args(["describe", "--always", "v6.1"]),
        )?;
        let (names, _) = output(sandbox.command("git").args([
            "diff",
            "--no-ext-diff",
            "--name-only",
            "v6.0",
            "v6.1",
        ]))?;
        self.say("# dffy comparison benchmark\n");
        self.say(header.markdown().trim_end());
        if let Some(ram) = ram() {
            self.say(&format!("- RAM: {ram}"));
        }
        if let Ok(load) = fs::read_to_string("/proc/loadavg") {
            self.say(&format!(
                "- Load average at start: {}",
                load.split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        self.say(&format!(
            "- Repository: {} ({} files changed in v6.0..v6.1)",
            describe.trim(),
            names.lines().count()
        ));
        self.say(&format!(
            "- Runs: {} ({} for commands over ~10s, {} sampling memory), warm page cache, dffy's disk cache emptied before each run",
            self.runs, self.slow_runs, self.mem_runs
        ));
        if !cfg!(target_os = "linux") {
            self.say(&format!(
                "- Memory: without /proc, own memory is the peak RSS of the whole command from {} {}, mapped files and git's share aren't measured, and the viewer tables have none",
                crate::TIME,
                crate::time_flag()
            ));
        }
        let word = |s: String, n: usize| s.split(' ').nth(n).unwrap_or_default().to_owned();
        let dffy = self
            .tools
            .dffy
            .as_deref()
            .map(|d| word(self.version(d, &["--version"]), 1));
        self.say(&format!(
            "- Versions: dffy {}, {}, {}, hyperfine {}",
            dffy.unwrap_or_default(),
            self.version("git", &["--version"]),
            self.version("diff", &["--version"]),
            word(self.version(&self.hyperfine, &["--version"]), 1),
        ));
        for tool in [&self.tools.delta, &self.tools.difft].into_iter().flatten() {
            self.say(&format!("  {}", self.version(tool, &["--version"])));
        }
        // diff-so-fancy prints its version only when stdin is a terminal.
        if let Some(dsf) = &self.tools.dsf {
            let script = fs::canonicalize(dsf)
                .and_then(fs::read_to_string)
                .unwrap_or_default();
            let version = script
                .lines()
                .find_map(|l| l.strip_prefix("my $VERSION = \"")?.strip_suffix("\";"))
                .unwrap_or_default();
            let mut versions = self.kept.versions.borrow_mut();
            versions.push((dsf.clone(), version.to_owned()));
            self.say(&format!("  diff-so-fancy {version}"));
        }
        if let Some(hunk) = &self.tools.hunk {
            self.say(&format!("  hunk {}", self.version(hunk, &["--version"])));
        }
        if let Some(lumen) = &self.tools.lumen {
            self.say(&format!("  {}", self.version(lumen, &["--version"])));
        }
        Ok(())
    }

    /// hyperfine's wall time for a shell command.
    fn hyperfine(&self, command: &str, warmup: usize, runs: usize, fresh: bool) -> Result<Timing> {
        let json = self.sandbox.path("h.json");
        let mut cmd = self.sandbox.command(&self.hyperfine);
        cmd.args([
            "--shell=sh",
            "--ignore-failure",
            "--style",
            "none",
            "--export-json",
        ])
        .arg(&json)
        .args(["--warmup", &warmup.to_string(), "--runs", &runs.to_string()])
        .stdout(Stdio::null());
        if fresh {
            cmd.args([
                "--prepare",
                &format!("rm -rf {}", crate::quote(self.sandbox.dffy_cache())),
            ]);
        }
        output(cmd.arg(command))?;
        Timing::read(&json)
    }

    /// One table row for `cmd` reading `input`'s output, or `cmd` alone
    /// when `input` is empty: total time from hyperfine, first byte and
    /// memory from the harness.
    fn row(&self, name: &str, runs: usize, input: &str, cmd: &str) -> Result<()> {
        let full = if input.is_empty() {
            cmd.to_owned()
        } else {
            format!("{input} | {cmd}")
        };
        self.kept_or(name, &full, || self.measure_row(name, runs, &full))
    }

    fn measure_row(&self, name: &str, runs: usize, full: &str) -> Result<()> {
        let full = full.to_owned();
        idle();
        let time = self.hyperfine(&full, usize::from(runs == self.runs), runs, true)?;
        idle();
        let first = harness::first_byte(&self.sandbox, runs, &full)?;
        idle();
        let (memory, own) = memory_cells(&harness::memory(
            &self.sandbox,
            self.mem_runs.min(runs),
            &full,
        )?);
        let [own_cell, mapped, git] = memory;
        self.cells(vec![
            name.to_owned(),
            format!("`{}`", self.show(&full)),
            summary(&first),
            stats(&time),
            own_cell,
            mapped,
            git,
        ]);
        self.metric(name, "total", "s", time.times);
        self.metric(name, "first byte", "ms", first);
        self.metric(name, "own memory", "KB", own.into_iter().collect());
        Ok(())
    }

    fn range(&self) -> Result<()> {
        let (t, runs, slow) = (&self.tools, self.runs, self.slow_runs);
        self.section("The whole v6.0..v6.1 range, printed", "", &COMMAND_COLUMNS);
        let git_in = "git diff --no-ext-diff --color=always v6.0 v6.1";
        self.row("git diff (baseline)", runs, "", git_in)?;
        if let Some(dffy) = &t.dffy {
            self.row(
                "dffy, as git's pager",
                runs,
                git_in,
                &format!("{dffy} --paging=never --color=always"),
            )?;
            let range = format!("{dffy} v6.0..v6.1 --paging=never --color=always");
            self.row(
                "dffy, on the repository, no highlighting",
                runs,
                "",
                &format!("{range} --no-highlight"),
            )?;
            self.row("dffy, on the repository, highlighted", slow, "", &range)?;
        }
        if let Some(delta) = &t.delta {
            self.row(
                "delta, no highlighting",
                slow,
                git_in,
                &format!("{delta} --paging=never --syntax-theme=none"),
            )?;
            self.row(
                "delta, highlighted",
                slow,
                git_in,
                &format!("{delta} --paging=never"),
            )?;
        }
        if let Some(dsf) = &t.dsf {
            self.row("diff-so-fancy", slow, git_in, dsf)?;
        }
        if let Some(difft) = &t.difft {
            let runs = std::env::var("DIFFT_RANGE_RUNS")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(1);
            let cmd = format!("DFT_COLOR=always GIT_EXTERNAL_DIFF={difft} git diff v6.0 v6.1");
            self.row("difftastic, as git's external diff", runs, "", &cmd)?;
        }
        Ok(())
    }

    fn renames(&self) -> Result<()> {
        self.section(
            "The range's file list, with rename detection",
            "",
            &COMMAND_COLUMNS,
        );
        let git = "git diff --no-ext-diff --name-status v6.0 v6.1";
        self.row("git diff --name-status", self.runs, "", git)?;
        let Some(dffy) = &self.tools.dffy else {
            return Ok(());
        };
        let cmd = format!("{dffy} --name-status --color=never v6.0..v6.1");
        self.row("dffy --name-status", self.runs, "", &cmd)?;
        let list = |command: &str| -> Result<Vec<u8>> {
            let out = self.sandbox.command("sh").args(["-c", command]).output();
            out.map(|o| o.stdout).map_err(|e| format!("{command}: {e}"))
        };
        let (git, dffy) = (list(git)?, list(&cmd)?);
        if git == dffy {
            let text = String::from_utf8_lossy(&git);
            let renames = text.lines().filter(|l| l.starts_with('R')).count();
            self.after(&format!(
                "Both lists are identical: {} entries, {renames} of them renames.",
                text.lines().count()
            ));
        } else {
            self.after("The lists differ.");
        }
        Ok(())
    }

    fn file(&self) -> Result<()> {
        let (t, runs) = (&self.tools, self.runs);
        let old = self.sandbox.path("old").join(FAIR).display().to_string();
        let new = self.sandbox.path("new").join(FAIR).display().to_string();
        self.section(
            &format!("One large file: {FAIR}, v6.0 to v6.1"),
            "",
            &COMMAND_COLUMNS,
        );
        self.row("GNU diff", runs, "", &format!("diff -u {old} {new}"))?;
        let git = format!("git diff --no-index --color=always {old} {new}");
        self.row("git diff --no-index", runs, "", &git)?;
        if let Some(dffy) = &t.dffy {
            self.row(
                "dffy",
                runs,
                "",
                &format!("{dffy} --paging=never --color=always {old} {new}"),
            )?;
        }
        if let Some(delta) = &t.delta {
            self.row(
                "delta",
                runs,
                "",
                &format!("{delta} --paging=never {old} {new}"),
            )?;
        }
        if let Some(dsf) = &t.dsf {
            self.row("diff-so-fancy", runs, &git, dsf)?;
        }
        if let Some(dffy) = &t.dffy {
            let cmd = format!("{dffy} --syntax --paging=never --color=always {old} {new}");
            self.row("dffy --syntax", runs, "", &cmd)?;
        }
        if let Some(difft) = &t.difft {
            self.row(
                "difftastic",
                runs,
                "",
                &format!("DFT_COLOR=always {difft} {old} {new}"),
            )?;
        }
        Ok(())
    }

    fn syntax(&self) -> Result<()> {
        self.section(
            "Syntax-aware diffs of five large files",
            "",
            &[
                "File (old → new)",
                "Tool",
                "Time, median ± σ (min–max)",
                "Own memory",
                "Mapped files",
                "What it showed",
            ],
        );
        for f in FILES {
            let (old, new) = (
                self.sandbox.path("old").join(f),
                self.sandbox.path("new").join(f),
            );
            let kb = |p: &Path| p.metadata().map_or(0, |m| m.len() / 1024);
            let size = format!("{}KB → {}KB", kb(&old), kb(&new));
            let (old, new) = (old.display(), new.display());
            let memory = |cmd: &str| -> Result<_> {
                Ok(memory_cells(&harness::memory(
                    &self.sandbox,
                    self.mem_runs,
                    cmd,
                )?))
            };
            // A row without git's memory column: no git runs beside these.
            let row = |tool: &str, time: Timing, memory: ([String; 3], Option<f64>), note: &str| {
                let ([own_cell, mapped, _], own) = memory;
                self.cells(vec![
                    format!("{f} ({size})"),
                    tool.to_owned(),
                    stats(&time),
                    own_cell,
                    mapped,
                    note.to_owned(),
                ]);
                let name = format!("{f}, {tool}");
                self.metric(&name, "time", "s", time.times);
                self.metric(&name, "own memory", "KB", own.into_iter().collect());
            };
            if let Some(dffy) = &self.tools.dffy {
                let cmd = format!("{dffy} --syntax --paging=never --color=never {old} {new}");
                idle();
                let time = self.hyperfine(&cmd, 1, self.runs, true)?;
                let memory = memory(&cmd)?;
                self.sandbox.empty_dffy_cache()?;
                // dffy writes a note into the diff when a region or the whole
                // file kept the line diff ("no syntax diff: ...", "syntax diff: ...").
                let text = self.text(&cmd);
                let note = text
                    .lines()
                    .find(|l| l.contains("syntax diff"))
                    .unwrap_or("syntax diff, nothing fell back");
                row("dffy --syntax", time, memory, note);
            }
            if let Some(difft) = &self.tools.difft {
                let cmd = format!("DFT_COLOR=never {difft} {old} {new}");
                self.kept_or(&format!("{f}, difftastic"), &cmd, || {
                    idle();
                    let time = self.hyperfine(&cmd, 1, self.runs, false)?;
                    let memory = memory(&cmd)?;
                    // difftastic names a fallback in its file header, after the language.
                    let text = self.text(&cmd);
                    let header = first_line(&text);
                    let note = header.split_once(" --- ").map_or(header, |(_, note)| note);
                    row("difftastic", time, memory, note);
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    /// One viewer row, run in the pty until `matched` is on screen. A
    /// viewer that doesn't show it in time gets ">60s", and one that shows
    /// `refusal` (if not empty) instead gets "n/a".
    fn pty(
        &self,
        name: &str,
        runs: usize,
        matched: &str,
        refusal: &str,
        argv: &[&str],
    ) -> Result<()> {
        let measure = || self.measure_pty(name, runs, [matched, refusal], argv);
        self.kept_or(name, &argv.join(" "), measure)
    }

    fn measure_pty(
        &self,
        name: &str,
        runs: usize,
        [matched, refusal]: [&str; 2],
        argv: &[&str],
    ) -> Result<()> {
        idle();
        let (results, peaks) = harness::pty(&self.sandbox, runs, argv, matched, refusal)?;
        let times = match results.last() {
            Some(Run::Timeout) => [(); 3].map(|()| format!(">{}s", TIMEOUT.as_secs())),
            Some(Run::Refused) => [
                "n/a".to_owned(),
                format!("n/a (shows \"{refusal}\")"),
                "n/a".to_owned(),
            ],
            _ => {
                let shown: Vec<_> = results
                    .iter()
                    .filter_map(|r| {
                        if let Run::Shown(byte, frame, settled) = r {
                            Some((*byte, *frame, *settled))
                        } else {
                            None
                        }
                    })
                    .collect();
                let bytes: Vec<f64> = shown.iter().map(|r| r.0).collect();
                let frames: Vec<f64> = shown.iter().map(|r| r.1).collect();
                let settled: Option<Vec<f64>> = shown.iter().map(|r| r.2).collect();
                let settled_cell = settled.as_deref().map_or_else(
                    || format!("still drawing {}s later", BUSY.as_secs()),
                    summary,
                );
                let cells = [summary(&bytes), summary(&frames), settled_cell];
                self.metric(name, "first byte", "ms", bytes);
                self.metric(name, "first frame", "ms", frames);
                self.metric(name, "settled", "ms", settled.unwrap_or_default());
                cells
            }
        };
        // A pipeline runs under sh -c; the table shows the pipeline.
        let cmd = argv.join(" ");
        let cmd = cmd.strip_prefix("sh -c ").unwrap_or(&cmd);
        let (memory, own) = memory_cells(&Memory::Programs(peaks));
        self.metric(name, "own memory", "KB", own.into_iter().collect());
        let mut cells = vec![name.to_owned(), format!("`{}`", self.show(cmd))];
        cells.extend(times);
        cells.extend(memory);
        self.cells(cells);
        // hunk starts a session daemon on first use, outside the viewer's session.
        if let Some(hunk) = &self.tools.hunk {
            Command::new("pkill")
                .args(["-f", &format!("{hunk} daemon serve")])
                .status()
                .ok();
        }
        Ok(())
    }

    fn viewers(&self, title: &str, note: &str) {
        self.section(
            &format!("Interactive viewers: {title}"),
            note,
            &VIEWER_COLUMNS,
        );
    }

    /// A viewer row with a reason in place of measurements.
    fn not_applicable(&self, name: &str, reason: &str) {
        let mut cells = vec![name.to_owned(), String::new(), "n/a".to_owned()];
        cells.extend([format!("n/a ({reason})"), "n/a".to_owned()]);
        cells.extend([(); 3].map(|()| String::new()));
        self.cells(cells);
    }

    fn tui(&self) -> Result<()> {
        let (t, runs, slow) = (&self.tools, self.runs, self.slow_runs);
        let first = FIRST_CHANGE;
        self.viewers(
            "v6.0..v6.1, 200×60 pty",
            "First frame: the first changed line of the first file (in .clang-format) is on screen. Settled: the last byte before a second with no output.",
        );
        self.pty(
            "harness floor",
            runs,
            first,
            "",
            &["sh", "-c", &format!("echo {first}; sleep 1.5")],
        )?;
        if let Some(dffy) = &t.dffy {
            self.pty("dffy", runs, first, "", &[dffy, "v6.0..v6.1"])?;
        }
        if let Some(lumen) = &t.lumen {
            self.pty("lumen", slow, first, "", &[lumen, "diff", "v6.0..v6.1"])?;
        }
        if let Some(hunk) = &t.hunk {
            self.pty("hunk", slow, first, "", &[hunk, "diff", "v6.0", "v6.1"])?;
        }

        // The first added line of the first changed file, as each viewer opens there.
        let (diff, _) = output(self.sandbox.command("git").args(["diff", "--no-ext-diff"]))?;
        let edit: Option<String> = diff
            .lines()
            .find_map(|l| {
                l.strip_prefix('+')
                    .filter(|rest| !rest.is_empty() && !rest.starts_with('+'))
            })
            .map(|l| l.chars().take(40).collect());
        if let Some(edit) = edit {
            let (names, _) =
                output(
                    self.sandbox
                        .command("git")
                        .args(["diff", "--no-ext-diff", "--name-only"]),
                )?;
            self.viewers(
                "the working tree, 200×60 pty",
                &format!(
                    "Uncommitted changes to {} files. First frame: the first added line of the first file is on screen.",
                    names.lines().count()
                ),
            );
            if let Some(dffy) = &t.dffy {
                self.pty("dffy", runs, &edit, "", &[dffy])?;
            }
            if let Some(lumen) = &t.lumen {
                self.pty("lumen", runs, &edit, "", &[lumen, "diff"])?;
            }
            if let Some(hunk) = &t.hunk {
                self.pty("hunk", runs, &edit, "", &[hunk, "diff"])?;
            }
        } else {
            self.after("Working tree skipped: the clone has no uncommitted changes.");
        }
        self.large_files()?;
        self.pager()
    }

    fn large_files(&self) -> Result<()> {
        let (t, runs) = (&self.tools, self.runs);
        // hunk 0.25.0 declines rtw8852c_table.c (1.1MB) with this notice.
        let large = "File too large to render automatically.";
        for (path, matched) in [
            (FAIR, "memory-tiers.h"),
            (TABLE, "rtw89_8852c_phy_radioa_regs"),
        ] {
            let old = self.sandbox.path("old").join(path).display().to_string();
            let new = self.sandbox.path("new").join(path).display().to_string();
            self.viewers(
                &format!("one large file, {path}, 200×60 pty"),
                "First frame: the file's first changed line is on screen. Each viewer reads it from the repository with a path filter, and from two extracted files where it can.",
            );
            if let Some(dffy) = &t.dffy {
                self.pty("dffy", runs, matched, "", &[dffy, "v6.0..v6.1", "--", path])?;
                self.pty("dffy, two files", runs, matched, "", &[dffy, &old, &new])?;
            }
            if let Some(lumen) = &t.lumen {
                self.pty(
                    "lumen",
                    runs,
                    matched,
                    "",
                    &[lumen, "diff", "v6.0..v6.1", "--file", path],
                )?;
                self.not_applicable("lumen, two files", "no two-file mode");
            }
            if let Some(hunk) = &t.hunk {
                self.pty(
                    "hunk",
                    runs,
                    matched,
                    large,
                    &[hunk, "diff", "v6.0", "v6.1", "--", path],
                )?;
                self.pty(
                    "hunk, two files",
                    runs,
                    matched,
                    large,
                    &[hunk, "diff", "--files", &old, &new],
                )?;
            }
        }
        Ok(())
    }

    fn pager(&self) -> Result<()> {
        let (t, runs, slow) = (&self.tools, self.runs, self.slow_runs);
        let first = FIRST_CHANGE;
        let git_in = "git diff --no-ext-diff v6.0 v6.1";
        self.viewers(
            "as a pager, v6.0..v6.1, 200×60 pty",
            &format!(
                "The viewer reads the range's patch from `{git_in}` on stdin, with the pty as its terminal. First frame: the first changed line of .clang-format is on screen."
            ),
        );
        if let Some(dffy) = &t.dffy {
            self.pty(
                "dffy",
                runs,
                first,
                "",
                &["sh", "-c", &format!("{git_in} | {dffy}")],
            )?;
        }
        if let Some(hunk) = &t.hunk {
            self.pty(
                "hunk pager",
                slow,
                first,
                "",
                &["sh", "-c", &format!("{git_in} | {hunk} pager")],
            )?;
        }
        if t.lumen.is_some() {
            self.not_applicable("lumen", "not a pager: reads revisions, not a patch");
        }
        Ok(())
    }
}

impl Kept {
    /// With a context of the machine, the clone and its uncommitted changes,
    /// this xtask ([`crate::ab::reuse_key`]), and the `runs` asked for.
    fn new(sandbox: &Sandbox, fresh: bool, runs: [usize; 3]) -> Result<Self> {
        Ok(Self {
            dir: Path::new(crate::ROOT).join("target/perf/compare"),
            fresh,
            context: format!("{}\nruns {runs:?}", crate::ab::reuse_key(sandbox)?),
            versions: RefCell::default(),
            reused: RefCell::default(),
        })
    }
}

/// What a kept row depends on, as text: `context`, its table, name and
/// command as shown, and the versions of those of `versions` whose program
/// is in `command`.
fn kept_key(context: &str, row: [&str; 3], command: &str, versions: &[(String, String)]) -> String {
    let versions: Vec<String> = (versions.iter())
        .filter(|(program, _)| command.contains(program.as_str()))
        .map(|(program, version)| format!("{program}: {version}"))
        .collect();
    format!("{context}\n{}\n{}\n", row.join("\n"), versions.join("\n"))
}

/// Keeps a row's cells and numbers in `path`, measured now.
fn write_kept(path: &Path, rows: &[Vec<String>], metrics: &[Entry]) -> Result<()> {
    let metrics: Vec<serde_json::Value> = (metrics.iter())
        .map(|m| {
            let runs = m.series.first().map(|s| &s.1);
            serde_json::json!({"name": m.name, "unit": m.unit, "runs": runs})
        })
        .collect();
    let text = serde_json::json!({"date": crate::now(), "rows": rows, "metrics": metrics});
    fs::create_dir_all(path.parent().unwrap_or(path))
        .and_then(|()| fs::write(path, text.to_string()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// A row [`Compare::kept_or`] kept in `path`: its cells, its numbers, and
/// when it was measured; none when there's none or it doesn't read.
fn read_kept(path: &Path) -> Option<(Vec<Vec<String>>, Vec<Entry>, String)> {
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    let strings = |v: &serde_json::Value| -> Option<Vec<String>> {
        v.as_array()?
            .iter()
            .map(|s| Some(s.as_str()?.to_owned()))
            .collect()
    };
    let rows = v["rows"]
        .as_array()?
        .iter()
        .map(strings)
        .collect::<Option<_>>()?;
    let metrics = (v["metrics"].as_array()?.iter())
        .map(|m| {
            let runs = m["runs"]
                .as_array()?
                .iter()
                .map(serde_json::Value::as_f64)
                .collect::<Option<_>>()?;
            Some(Entry {
                name: m["name"].as_str()?.to_owned(),
                unit: m["unit"].as_str()?.to_owned(),
                series: vec![("runs".to_owned(), runs)],
                result: String::new(),
            })
        })
        .collect::<Option<_>>()?;
    Some((rows, metrics, v["date"].as_str()?.to_owned()))
}

/// The machine's memory, from `/proc/meminfo` where there is one.
fn ram() -> Option<String> {
    let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
    let kb: f64 = meminfo.lines().find_map(|l| {
        l.strip_prefix("MemTotal:")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })?;
    Some(format!("{:.1}GB", kb / 1_048_576.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row's key holds the versions of the programs in its command and no
    /// others, so a new version of another tool keeps it.
    #[test]
    fn a_kept_row_goes_stale_with_its_programs_versions_only() {
        let versions = |delta: &str| {
            vec![
                ("git".to_owned(), "git version 2.43.0".to_owned()),
                ("/usr/bin/delta".to_owned(), delta.to_owned()),
                ("/usr/bin/hunk".to_owned(), "0.25.0".to_owned()),
            ]
        };
        let command = "git diff v6.0 v6.1 | /usr/bin/delta --paging=never";
        let row = [
            "The range",
            "delta",
            "git diff v6.0 v6.1 | delta --paging=never",
        ];
        let key = |context: &str, delta: &str| kept_key(context, row, command, &versions(delta));
        assert_eq!(
            key("machine", "delta 0.20.1"),
            key("machine", "delta 0.20.1")
        );
        assert_ne!(
            key("machine", "delta 0.20.1"),
            key("machine", "delta 0.21.0")
        );
        assert_ne!(key("machine", "delta 0.20.1"), key("other", "delta 0.20.1"));
        let hunk = |hunk: &str| {
            let mut v = versions("delta 0.20.1");
            v[2].1 = hunk.to_owned();
            kept_key("machine", row, command, &v)
        };
        assert_eq!(hunk("0.25.0"), hunk("0.26.0"));
    }

    #[test]
    fn a_kept_row_reads_back_as_it_was_kept() {
        let path = std::env::temp_dir().join(format!("xtask-kept-{}.json", std::process::id()));
        let rows = vec![vec![
            "delta".to_owned(),
            "`delta`".to_owned(),
            "8.58s".to_owned(),
        ]];
        let metrics = vec![Entry {
            name: "The range: delta, total".to_owned(),
            unit: "s".to_owned(),
            series: vec![("runs".to_owned(), vec![8.5, 8.6])],
            result: String::new(),
        }];
        assert!(read_kept(&path).is_none());
        write_kept(&path, &rows, &metrics).unwrap();
        let (read_rows, read_metrics, date) = read_kept(&path).unwrap();
        fs::remove_file(&path).ok();
        assert_eq!((read_rows, read_metrics), (rows, metrics));
        assert!(date.ends_with("UTC"), "{date}");
    }
}
