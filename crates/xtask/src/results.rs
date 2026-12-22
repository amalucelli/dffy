//! A run's results, the same for every command that measures: a directory
//! under `target/perf/runs` with `results.json`, `summary.md` and each
//! program's raw output. `cargo xtask report <run-dir>` prints a run's
//! tables as markdown from its `results.json`.
//!
//! `results.json` holds a `header` (what was measured, on what), `metrics`
//! (per metric its unit, its values as named series and its verdict) and
//! `sections` (the tables of a `compare` run, cell by cell).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::{ROOT, Result, date, median, now};

/// What a run measured, and on what.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Header {
    /// `perf` or `compare`.
    pub(crate) kind: String,
    /// For `perf`: `quick`, `normal`, `full` or `noise`; empty for `compare`.
    pub(crate) tier: String,
    /// The checkout's commit, and whether it had uncommitted changes.
    pub(crate) candidate: String,
    pub(crate) dirty: bool,
    /// The baseline's commit; empty without one.
    pub(crate) baseline: String,
    pub(crate) date: String,
    pub(crate) cpu: String,
    pub(crate) cores: usize,
    pub(crate) os: String,
    pub(crate) rustc: String,
    pub(crate) groups: Vec<String>,
    /// The run's length in seconds, once it's over.
    pub(crate) took: Option<f64>,
}

/// One metric: per series (`A` and `B` per round for an A/B run, `runs`
/// for a comparison) its values, and its verdict, empty without one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    /// `ns`, `B`, `count`, `instructions`, `ms`, `s` or `KB`.
    pub(crate) unit: String,
    pub(crate) series: Vec<(String, Vec<f64>)>,
    pub(crate) result: String,
}

/// A markdown table as `report` prints it: a `## title`, a note under it,
/// the rows, and text after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) title: String,
    pub(crate) note: String,
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<String>>,
    pub(crate) after: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Results {
    pub(crate) header: Header,
    pub(crate) metrics: Vec<Entry>,
    pub(crate) sections: Vec<Section>,
}

/// `git args` in the checkout, its trimmed stdout, empty when it fails.
fn git(args: &[&str]) -> String {
    crate::output(Command::new("git").args(args).current_dir(ROOT))
        .map(|(out, _)| out.trim().to_owned())
        .unwrap_or_default()
}

impl Header {
    /// The header of a run of `kind` and `tier` on this machine and
    /// checkout, against the baseline at `baseline`.
    pub(crate) fn gather(kind: &str, tier: &str, baseline: &str, groups: &[&str]) -> Self {
        let (cpu, cores, os) = machine();
        let rustc = crate::output(Command::new("rustc").arg("--version").current_dir(ROOT))
            .map(|(out, _)| out.trim().to_owned())
            .unwrap_or_default();
        Self {
            kind: kind.to_owned(),
            tier: tier.to_owned(),
            candidate: git(&["rev-parse", "HEAD"]),
            dirty: !git(&["status", "--porcelain"]).is_empty(),
            baseline: baseline.to_owned(),
            date: now(),
            cpu,
            cores,
            os,
            rustc,
            groups: groups.iter().map(|&g| g.to_owned()).collect(),
            took: None,
        }
    }

    /// The header as markdown list items.
    pub(crate) fn markdown(&self) -> String {
        let mut out = String::new();
        let dirty = if self.dirty {
            ", with uncommitted changes"
        } else {
            ""
        };
        let _ = writeln!(out, "- Candidate: {}{dirty}", short(&self.candidate));
        if !self.baseline.is_empty() {
            let _ = writeln!(out, "- Baseline: {}", short(&self.baseline));
        }
        if !self.tier.is_empty() {
            let _ = writeln!(
                out,
                "- Tier: {}; groups: {}",
                self.tier,
                self.groups.join(", ")
            );
        }
        let _ = writeln!(
            out,
            "- Machine: {}, {} cores, {}",
            self.cpu, self.cores, self.os
        );
        let _ = writeln!(out, "- {}; {}", self.rustc, self.date);
        out
    }

    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "tier": self.tier,
            "candidate": { "commit": self.candidate, "dirty": self.dirty },
            "baseline": self.baseline,
            "date": self.date,
            "cpu": self.cpu,
            "cores": self.cores,
            "os": self.os,
            "rustc": self.rustc,
            "groups": self.groups,
            "took": self.took,
        })
    }

    fn from_json(v: &Value) -> Result<Self> {
        let text = |key: &str| -> Result<String> {
            v[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("results.json: header has no {key}"))
        };
        Ok(Self {
            kind: text("kind")?,
            tier: text("tier")?,
            candidate: v["candidate"]["commit"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            dirty: v["candidate"]["dirty"].as_bool().unwrap_or_default(),
            baseline: text("baseline")?,
            date: text("date")?,
            cpu: text("cpu")?,
            cores: v["cores"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default(),
            os: text("os")?,
            rustc: text("rustc")?,
            groups: strings(&v["groups"]),
            took: v["took"].as_f64(),
        })
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect()
}

impl Results {
    pub(crate) fn to_json(&self) -> Value {
        let metrics: Vec<Value> = self
            .metrics
            .iter()
            .map(|m| {
                let series: serde_json::Map<String, Value> = m
                    .series
                    .iter()
                    .map(|(name, values)| (name.clone(), json!(values)))
                    .collect();
                json!({
                    "name": m.name,
                    "unit": m.unit,
                    "values": series,
                    "result": m.result,
                })
            })
            .collect();
        let sections: Vec<Value> = self
            .sections
            .iter()
            .map(|s| {
                json!({
                    "title": s.title,
                    "note": s.note,
                    "columns": s.columns,
                    "rows": s.rows,
                    "after": s.after,
                })
            })
            .collect();
        json!({
            "header": self.header.to_json(),
            "metrics": metrics,
            "sections": sections,
        })
    }

    pub(crate) fn from_json(v: &Value) -> Result<Self> {
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let metrics = v["metrics"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| Entry {
                name: text(m, "name"),
                unit: text(m, "unit"),
                // serde_json keeps an object's keys sorted, so A comes
                // before B.
                series: m["values"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(name, values)| {
                        let values = values
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_f64)
                            .collect();
                        (name.clone(), values)
                    })
                    .collect(),
                result: text(m, "result"),
            })
            .collect();
        let sections = v["sections"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| Section {
                title: text(s, "title"),
                note: text(s, "note"),
                columns: strings(&s["columns"]),
                rows: s["rows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(strings)
                    .collect(),
                after: text(s, "after"),
            })
            .collect();
        Ok(Self {
            header: Header::from_json(&v["header"])?,
            metrics,
            sections,
        })
    }

    /// Writes `results.json`, and `summary` as `summary.md`, into `dir`.
    pub(crate) fn write(&self, dir: &Path, summary: &str) -> Result<()> {
        let json = serde_json::to_string_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        for (name, text) in [("results.json", json.as_str()), ("summary.md", summary)] {
            let path = dir.join(name);
            fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        eprintln!("results: {}", dir.display());
        Ok(())
    }

    pub(crate) fn read(dir: &Path) -> Result<Self> {
        let path = dir.join("results.json");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&v)
    }
}

/// A new, empty directory for a run's results under `target/perf/runs`,
/// named after the local time.
pub(crate) fn run_dir() -> Result<PathBuf> {
    let runs = Path::new(ROOT).join("target/perf/runs");
    let stamp = date(&["+%Y%m%d-%H%M%S"]);
    let mut dir = runs.join(&stamp);
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = runs.join(format!("{stamp}-{n}"));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(fs::canonicalize(&dir).unwrap_or(dir))
}

/// The first 12 characters of a commit.
pub(crate) fn short(commit: &str) -> String {
    commit.chars().take(12).collect()
}

/// The CPU's model, the cores available, and the OS.
pub(crate) fn machine() -> (String, usize, String) {
    let cores = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    let run = |program: &str, args: &[&str]| {
        crate::output(Command::new(program).args(args))
            .map(|(out, _)| out.trim().to_owned())
            .unwrap_or_default()
    };
    let uname = run("uname", &["-sr"]);
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let cpu = cpuinfo
        .lines()
        .find_map(|l| Some(l.strip_prefix("model name")?.split_once(':')?.1.trim()))
        .map_or_else(
            || run("sysctl", &["-n", "machdep.cpu.brand_string"]),
            str::to_owned,
        );
    let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let os = release
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME=\"")?.strip_suffix('"'))
        .map_or_else(
            || {
                let mac = run("sw_vers", &["-productVersion"]);
                if mac.is_empty() {
                    uname.clone()
                } else {
                    format!("macOS {mac}, {uname}")
                }
            },
            |os| format!("{os}, {uname}"),
        );
    (cpu, cores, os)
}

/// `v` in `unit`: four significant digits in the largest unit under the
/// value for times and bytes, a count to one decimal, none when whole, an
/// instruction count in scientific notation.
pub(crate) fn show(v: f64, unit: &str) -> String {
    let scales: &[(f64, &str)] = match unit {
        "ns" => &[(1e9, "s"), (1e6, "ms"), (1e3, "µs"), (1.0, "ns")],
        "B" => &[(1e9, "GB"), (1e6, "MB"), (1e3, "KB"), (1.0, "B")],
        "instructions" => return format!("{v:.3e}"),
        "ms" | "s" | "KB" => return format!("{v:.1}{unit}"),
        _ => {
            let shown = format!("{v:.1}");
            return shown.strip_suffix(".0").unwrap_or(&shown).to_owned();
        }
    };
    if v.abs() < 1e-9 {
        return "0".to_owned();
    }
    let (scale, suffix) = scales
        .iter()
        .find(|(s, _)| v.abs() >= *s)
        .copied()
        .unwrap_or((1.0, scales[3].1));
    let x = v / scale;
    let digits = if x.abs() >= 100.0 {
        1
    } else if x.abs() >= 10.0 {
        2
    } else {
        3
    };
    format!("{x:.digits$} {suffix}")
}

/// A section as a markdown table under its title and note.
fn section_markdown(s: &Section) -> String {
    let mut out = format!("## {}\n\n", s.title);
    if !s.note.is_empty() {
        let _ = write!(out, "{}\n\n", s.note);
    }
    let _ = writeln!(out, "| {} |", s.columns.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(s.columns.len()));
    for row in &s.rows {
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
    if !s.after.is_empty() {
        let _ = write!(out, "\n{}\n", s.after);
    }
    out
}

/// The doc-ready markdown of a run: a comparison's tables as
/// `docs/benchmarks.md` has them, or an A/B run's metrics before and after.
pub(crate) fn report(results: &Results) -> String {
    if !results.sections.is_empty() {
        let tables: Vec<String> = results.sections.iter().map(section_markdown).collect();
        return tables.join("\n");
    }
    let h = &results.header;
    let dirty = if h.dirty { ", uncommitted changes" } else { "" };
    let mut out = format!(
        "| Metric | Before ({}) | After ({}{dirty}) | Change | Result |\n|---|---|---|---|---|\n",
        short(&h.baseline),
        short(&h.candidate),
    );
    for m in &results.metrics {
        let side = |name: &str| {
            m.series
                .iter()
                .find(|(n, _)| n == name)
                .and_then(|(_, v)| median(&mut v.clone()))
        };
        let (before, after) = (side("A"), side("B"));
        let cell = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| show(v, &m.unit));
        let change = match (before, after) {
            (Some(a), Some(b)) if a > 0.0 => format!("{:+.1}%", (b - a) / a * 100.0),
            _ => "—".to_owned(),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {change} | {} |",
            m.name,
            cell(before),
            cell(after),
            m.result
        );
    }
    out
}

/// What a benchmark measures, for how its timing gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Something a user does and waits for, to what it shows: a frame after
    /// a key, a view opened, a first screen, a search, a printout. Its
    /// timing fails the run when it's slower.
    Action,
    /// One step of what the actions named here do, which they time too:
    /// its timing is reported and never fails the run. A block whose step
    /// no action benchmark times names none, and gates as an action does.
    Block(&'static [&'static str]),
}

use Kind::{Action, Block};

/// What part of dffy a metric measures, what it measures in plain words,
/// and whether it's a whole action or a building block, by the start of its
/// name: a row a divan benchmark or a group, whose case and measure follow
/// the words. A divan benchmark without a row, or a block naming something
/// that isn't an action, fails a test.
///
/// To add a benchmark: give it a row, before any row whose name starts its
/// own; a block names the actions whose timing includes its work.
pub(crate) const PARTS: &[(&str, &str, &str, Kind)] = &[
    (
        "pty/",
        STARTUP,
        "The viewer's first frame in a terminal",
        Action,
    ),
    (
        "paint/",
        STARTUP,
        "Finding the first and the last change",
        Action,
    ),
    (
        "engine/range_first_50_paths",
        STARTUP,
        "Finding the range's first 50 changes",
        Block(&["paint/", "pty/"]),
    ),
    (
        "engine/range_all_paths",
        STARTUP,
        "Finding every change of the range",
        Block(&["paint/", "pty/"]),
    ),
    (
        "engine/worktree_",
        STARTUP,
        "Finding the working tree's changes",
        Block(&["paint/"]),
    ),
    (
        "frame/full_frame",
        DRAWING,
        "Drawing a whole screen",
        Action,
    ),
    (
        "frame/scroll_by_one",
        DRAWING,
        "Scrolling by one line",
        Action,
    ),
    (
        "frame/wrapped_line_scroll_by_one",
        DRAWING,
        "Scrolling inside a long wrapped line",
        Action,
    ),
    (
        "frame/wrapped_line_page",
        DRAWING,
        "Paging inside a long wrapped line",
        Action,
    ),
    (
        "frame/full_text_frame",
        DRAWING,
        "Drawing a file's full text",
        Action,
    ),
    (
        "frame/full_text_scroll_by_one",
        DRAWING,
        "Scrolling a file's full text",
        Action,
    ),
    (
        "frame/file_view_frame",
        DRAWING,
        "Drawing a file in file view",
        Action,
    ),
    (
        "frame/file_view_scroll_by_one",
        DRAWING,
        "Scrolling in file view",
        Action,
    ),
    (
        "frame/file_view_toggle",
        DRAWING,
        "Turning file view on and off",
        Action,
    ),
    ("frame/prepare_file", DRAWING, "Opening a file", Action),
    // The scope job runs on a worker after the parse; no frame waits on it.
    (
        "frame/scopes",
        DRAWING,
        "Finding a highlighted file's definitions",
        Block(&[]),
    ),
    (
        "engine/side_rows",
        DRAWING,
        "Laying out one side of a file",
        Block(&["frame/file_view_toggle"]),
    ),
    (
        "engine/next_change",
        DRAWING,
        "Moving to the next change",
        Block(&["frame/outline_next_change", "frame/groups_next_change"]),
    ),
    (
        "engine/scroll_rows",
        DRAWING,
        "Scrolling a file's rows",
        Block(&["frame/scroll_by_one"]),
    ),
    (
        "engine/choose_places",
        DRAWING,
        "Choosing places in a file",
        Block(&["frame/groups_frame"]),
    ),
    (
        "frame/search_keystroke",
        SEARCH,
        "Typing in the diff search",
        Action,
    ),
    (
        "frame/search_next_match",
        SEARCH,
        "Going to the next match",
        Action,
    ),
    // The worker's scan, which the keystroke's frame doesn't wait on.
    (
        "frame/search_scan",
        SEARCH,
        "Scanning a large file for matches",
        Block(&[]),
    ),
    (
        "frame/picker_keystroke",
        SEARCH,
        "Typing in the file picker",
        Action,
    ),
    (
        "frame/picker_open_close",
        SEARCH,
        "Opening and closing the file picker",
        Action,
    ),
    // A worker's score, and a keystroke's score without its frame.
    (
        "frame/picker_score",
        SEARCH,
        "Scoring the file picker's other files",
        Block(&[]),
    ),
    (
        "frame/picker_narrow",
        SEARCH,
        "Narrowing the file picker",
        Block(&[]),
    ),
    (
        "frame/tree_count_pass",
        COUNTS,
        "The file tree's line counts in the viewer",
        Action,
    ),
    ("frame/tree_", TREE, "The file tree", Action),
    (
        "engine/list_paths",
        TREE,
        "Listing every file of a version",
        Block(&["frame/picker_open_close"]),
    ),
    (
        "frame/outline_pass",
        TREE,
        "Handing the outline's files to read",
        Block(&["frame/outline_on"]),
    ),
    ("frame/outline_", TREE, "The change outline", Action),
    // Read by workers; the outline's frames take them as read.
    ("engine/file_outline", TREE, "A file's outline", Block(&[])),
    (
        "engine/file_mentions",
        TREE,
        "The names a file's changes use",
        Block(&[]),
    ),
    ("frame/overview_", OVERVIEW, "The overview", Action),
    (
        "frame/groups_",
        WALKTHROUGH,
        "A walkthrough's pages",
        Action,
    ),
    ("frame/peek_", DEFINITION, "Peeking at a definition", Action),
    (
        "engine/lookup_warm",
        DEFINITION,
        "Looking a name up in a built index",
        Block(&["frame/peek_"]),
    ),
    (
        "engine/references_kernel",
        DEFINITION,
        "Searching for a name's uses",
        Action,
    ),
    (
        "engine/extract_definitions",
        DEFINITION,
        "Reading a file's definitions",
        Block(&["frame/peek_"]),
    ),
    (
        "comments/",
        COMMENTS,
        "The viewer with review threads",
        Action,
    ),
    ("print/", PRINTING, "Printing", Action),
    ("pager/", PAGER, "The pager", Action),
    ("count_pass", COUNTS, "The file tree's line counts", Action),
    (
        "engine/dffy_histogram",
        ENGINE,
        "The line diff",
        Block(&["print/"]),
    ),
    // Another crate's, for comparison: no dffy action runs it.
    (
        "engine/imara_histogram",
        ENGINE,
        "imara-diff's line diff, for comparison",
        Block(&[]),
    ),
    (
        "engine/dffy_file_diff_with_intraline",
        ENGINE,
        "A file's diff with changed words",
        Block(&["print/"]),
    ),
];

/// Whether `metric`'s timing fails the run when it's slower: every metric's
/// but a building block's that an action covers ([`Kind::Block`]).
pub(crate) fn gates(metric: &str) -> bool {
    !matches!(row(metric).map(|r| r.3), Some(Block(covers)) if !covers.is_empty())
}

/// `metric`'s row of [`PARTS`].
fn row(metric: &str) -> Option<&'static (&'static str, &'static str, &'static str, Kind)> {
    PARTS.iter().find(|(p, ..)| metric.starts_with(p))
}

const STARTUP: &str = "Startup and first screen";
const DRAWING: &str = "Drawing and scrolling";
const SEARCH: &str = "Search";
const TREE: &str = "File tree and outline";
const OVERVIEW: &str = "Overview";
const WALKTHROUGH: &str = "Walkthrough pages";
const DEFINITION: &str = "Go to definition";
const COMMENTS: &str = "Comments";
const PRINTING: &str = "Printing";
const PAGER: &str = "Pager";
const COUNTS: &str = "Line counts";
const ENGINE: &str = "Diff engine";

/// A metric's part and plain name: `Scrolling by one line: table
/// (instructions)`. A metric no row has keeps its own name, in no part.
fn plain(name: &str) -> (&'static str, String) {
    let measures = [
        (" instructions", " (instructions)"),
        (" alloc count", " (allocations)"),
        (" alloc bytes", " (bytes allocated)"),
        (" peak RSS", " (peak memory)"),
    ];
    let (bench, measure) = (measures.iter())
        .find_map(|(suffix, words)| Some((name.strip_suffix(suffix)?, *words)))
        .unwrap_or((name, ""));
    let Some(&(prefix, part, words, _)) = row(bench) else {
        return ("", name.to_owned());
    };
    let case = (bench[prefix.len()..].trim_start_matches(['/', '_'])).replace(['/', '_'], " ");
    let case = if case.is_empty() {
        String::new()
    } else {
        format!(": {case}")
    };
    (part, format!("{words}{case}{measure}"))
}

/// A metric's change, in Criterion's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The gate failed it.
    Regressed,
    /// It passes the gate's rule the other way.
    Improved,
    /// Its rounds differ consistently, by less than the threshold.
    WithinNoise,
    NoChange,
}

impl Verdict {
    fn words(self) -> &'static str {
        match self {
            Self::Regressed => "regressed",
            Self::Improved => "improved",
            Self::WithinNoise => "within noise",
            Self::NoChange => "no change",
        }
    }
}

/// One metric's change: its verdict, A's and B's medians, and the median
/// ratio's 95% interval and middle, as fractions of change.
struct Change<'a> {
    entry: &'a Entry,
    verdict: Verdict,
    medians: Option<(f64, f64)>,
    interval: Option<[f64; 3]>,
    /// The rounds B moved the verdict's way in, and the rounds.
    rounds: (usize, usize),
    /// A building block's timing, which doesn't fail the run.
    block: bool,
}

/// The values of series `side` of `m`.
fn series<'a>(m: &'a Entry, side: &str) -> &'a [f64] {
    (m.series.iter().find(|(n, _)| n == side)).map_or(&[], |(_, v)| v.as_slice())
}

/// `m`'s change: regressed when the gate failed it; improved when B passes
/// the gate's rule the other way (a timing faster in enough rounds for the
/// sign test and by more than 1%, a count under 0.5% below with every
/// round below, allocations below by more than the floor); within noise
/// when B's rounds are all on one side of A's by less than that; else no
/// change.
fn change(m: &Entry) -> Change<'_> {
    let (a, b) = (series(m, "A"), series(m, "B"));
    let medians = median(&mut a.to_vec()).zip(median(&mut b.to_vec()));
    let pairs = a.len().min(b.len());
    let lower = a.iter().zip(b).filter(|(a, b)| b < a).count();
    let higher = a.iter().zip(b).filter(|(a, b)| b > a).count();
    let lowest = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let verdict = match medians {
        _ if m.result.starts_with("FAIL") || m.result.starts_with("SLOWER") => Verdict::Regressed,
        None => Verdict::NoChange,
        Some((ma, mb)) => {
            let timed = m.unit == "ns" || m.name.ends_with(" peak RSS");
            let separate = |up: bool| {
                if timed {
                    let (tail, outcomes) =
                        crate::ab::sign_test(if up { higher } else { lower }, pairs);
                    pairs > 0 && tail * 20 < outcomes
                } else if up {
                    lowest(b) > highest(a)
                } else {
                    highest(b) < lowest(a)
                }
            };
            let beyond = if timed {
                mb < ma * 0.99
            } else if m.unit == "instructions" {
                mb < ma * 0.995
            } else {
                ma - mb > crate::ab::alloc_floor(&m.name, ma)
            };
            // Only a failure gets more rounds: one round of a count that
            // moves from run to run isn't an improvement.
            let confirmed = timed || pairs > 1;
            if separate(false) && beyond && confirmed {
                Verdict::Improved
            } else if separate(false) || separate(true) {
                Verdict::WithinNoise
            } else {
                Verdict::NoChange
            }
        }
    };
    let rounds = match verdict {
        Verdict::Improved => (lower, pairs),
        _ => (higher, pairs),
    };
    let timed = m.unit == "ns" || m.name.ends_with(" peak RSS");
    Change {
        entry: m,
        verdict,
        medians,
        interval: interval(&m.name, a, b),
        rounds,
        block: timed && !gates(&m.name) && !m.result.contains("instructions"),
    }
}

/// The 95% interval and middle of B's median over A's, less 1, from 10,000
/// resamples of each side's rounds, as Criterion takes its change's; the
/// ratio itself for one round a side. The resamples are seeded by `name`,
/// so a report reads the same every time.
fn interval(name: &str, a: &[f64], b: &[f64]) -> Option<[f64; 3]> {
    let (ma, mb) = (median(&mut a.to_vec())?, median(&mut b.to_vec())?);
    if ma <= 0.0 {
        return None;
    }
    if a.len() < 2 || b.len() < 2 {
        let r = mb / ma - 1.0;
        return Some([r, r, r]);
    }
    // xorshift64*, seeded by the name: no dependency for a resample.
    let mut state = name.bytes().fold(0x9E37_79B9_7F4A_7C15_u64, |h, c| {
        (h ^ u64::from(c)).wrapping_mul(0x100_0000_01B3)
    }) | 1;
    let mut pick = |len: usize| {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let n = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        usize::try_from(n % len as u64).unwrap_or_default()
    };
    let mut ratios: Vec<f64> = (0..10_000)
        .filter_map(|_| {
            let mut ra: Vec<f64> = (0..a.len()).map(|_| a[pick(a.len())]).collect();
            let mut rb: Vec<f64> = (0..b.len()).map(|_| b[pick(b.len())]).collect();
            let (ma, mb) = (median(&mut ra)?, median(&mut rb)?);
            (ma > 0.0).then(|| mb / ma - 1.0)
        })
        .collect();
    if ratios.is_empty() {
        return None;
    }
    ratios.sort_by(f64::total_cmp);
    let at = |permille: usize| ratios[(ratios.len() - 1) * permille / 1000];
    Some([at(25), mb / ma - 1.0, at(975)])
}

/// `[-0.4% +1.2% +2.8%]`.
fn interval_words(interval: Option<[f64; 3]>) -> String {
    interval.map_or_else(
        || "—".to_owned(),
        |[lo, mid, hi]| {
            format!(
                "[{:+.1}% {:+.1}% {:+.1}%]",
                lo * 100.0,
                mid * 100.0,
                hi * 100.0
            )
        },
    )
}

/// The opening of an A/B run's summary, as rustc-perf's comparison page
/// has it: a line of verdict, the regressions and improvements counted,
/// each with its mean and range of change, then the significant rows,
/// worst first, each as Criterion shows a change. `took` is the run's
/// length in seconds, when it's known.
pub(crate) fn overview(results: &Results, took: Option<f64>) -> String {
    let changes: Vec<Change> = results.metrics.iter().map(change).collect();
    let count = |v: Verdict, block: bool| {
        (changes.iter())
            .filter(|c| c.verdict == v && c.block == block)
            .count()
    };
    let failed = (changes.iter())
        .filter(|c| !c.block && c.entry.result.starts_with("FAIL"))
        .count();
    let rounds = (results.metrics.iter())
        .flat_map(|m| m.series.iter().map(|(_, v)| v.len()))
        .max()
        .unwrap_or_default();
    let took = took.map_or_else(String::new, |s| format!(" · {:.0} min", s / 60.0));
    let quiet = changes.len()
        - [Verdict::Regressed, Verdict::Improved]
            .iter()
            .map(|&v| count(v, false) + count(v, true))
            .sum::<usize>();
    let mut out = format!(
        "**{}** · {} tier · up to {rounds} rounds{took} · {} regressions and {} improvements, and in building blocks {} and {}; {quiet} of {} metrics within noise or with no change\n\n",
        if failed == 0 { "PASSED" } else { "FAILED" },
        results.header.tier,
        count(Verdict::Regressed, false),
        count(Verdict::Improved, false),
        count(Verdict::Regressed, true),
        count(Verdict::Improved, true),
        results.metrics.len(),
    );
    // rustc-perf's primary benchmarks are whole actions here, its secondary
    // ones building blocks.
    out += "| | mean | range | count |\n|---|---|---|---|\n";
    let mid = |c: &Change| c.interval.map(|[_, m, _]| m);
    for (title, verdicts) in [
        ("Regressions", &[Verdict::Regressed][..]),
        ("Improvements", &[Verdict::Improved]),
        ("All", &[Verdict::Regressed, Verdict::Improved]),
    ] {
        for (kind, block) in [("primary", false), ("secondary", true)] {
            let values: Vec<f64> = (changes.iter())
                .filter(|c| verdicts.contains(&c.verdict) && c.block == block)
                .filter_map(mid)
                .collect();
            let _ = writeln!(out, "| {title} ({kind}) | {} |", spread(&values));
        }
    }
    out += "\nPrimary: whole actions, whose regressions fail the run. Secondary: the timings of building blocks, steps of those actions, which don't.\n";
    for (title, block) in [("Whole actions", false), ("Building blocks", true)] {
        let mut significant: Vec<&Change> = (changes.iter())
            .filter(|c| c.block == block)
            .filter(|c| matches!(c.verdict, Verdict::Regressed | Verdict::Improved))
            .collect();
        if significant.is_empty() {
            continue;
        }
        // Regressions first, each kind by the size of its change.
        significant.sort_by(|x, y| {
            let size = |c: &Change| mid(c).map_or(f64::INFINITY, f64::abs);
            (x.verdict != Verdict::Regressed)
                .cmp(&(y.verdict != Verdict::Regressed))
                .then(size(y).total_cmp(&size(x)))
        });
        let _ = write!(
            out,
            "\n### {title}\n\n| Part | Benchmark | A | B | Added | Change | Verdict | Rounds |\n|---|---|---|---|---|---|---|---|\n"
        );
        for c in significant {
            let (part, name) = plain(&c.entry.name);
            let unit = &c.entry.unit;
            let cell = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| show(v, unit));
            let added = c.medians.map_or_else(
                || "—".to_owned(),
                |(a, b)| {
                    let sign = if b >= a { "+" } else { "-" };
                    format!("{sign}{}", show((b - a).abs(), unit))
                },
            );
            let _ = writeln!(
                out,
                "| {part} | {name} | {} | {} | {added} | {} | {} | {}/{} |",
                cell(c.medians.map(|m| m.0)),
                cell(c.medians.map(|m| m.1)),
                interval_words(c.interval),
                c.verdict.words(),
                c.rounds.0,
                c.rounds.1
            );
        }
    }
    let _ = writeln!(
        out,
        "\n{quiet} metrics within noise or with no change aren't listed here."
    );
    out
}

/// A row of the summary's table: the mean, range and count of `values`,
/// changes as fractions.
fn spread(values: &[f64]) -> String {
    if values.is_empty() {
        return "— | — | 0".to_owned();
    }
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    #[expect(clippy::cast_precision_loss, reason = "a few hundred metrics")]
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    format!(
        "{:+.1}% | [{:+.1}%, {:+.1}%] | {}",
        mean * 100.0,
        lo * 100.0,
        hi * 100.0,
        values.len()
    )
}

pub(crate) fn main(args: &[String]) -> Result<()> {
    let [dir] = args else {
        return Err("usage: cargo xtask report <run-dir>".to_owned());
    };
    let results = Results::read(&crate::expand_tilde(dir))?;
    if results.sections.is_empty() {
        println!("{}", overview(&results, results.header.took));
    }
    print!("{}", report(&results));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(kind: &str) -> Header {
        Header {
            kind: kind.to_owned(),
            tier: if kind == "perf" { "full" } else { "" }.to_owned(),
            candidate: "4071802c6a1e0e2d9f0b".to_owned(),
            dirty: true,
            baseline: if kind == "perf" {
                "9fcc921ff8270000aaaa"
            } else {
                ""
            }
            .to_owned(),
            date: "2026-11-16 10:00 UTC".to_owned(),
            cpu: "AMD EPYC 9554P".to_owned(),
            cores: 4,
            os: "Ubuntu 24.04.5 LTS, Linux 6.12.115".to_owned(),
            rustc: "rustc 1.100.0".to_owned(),
            groups: vec!["frame".to_owned(), "print".to_owned()],
            took: Some(3600.0),
        }
    }

    fn perf_run() -> Results {
        Results {
            header: header("perf"),
            metrics: vec![
                Entry {
                    name: "print/range".to_owned(),
                    unit: "ns".to_owned(),
                    series: vec![
                        ("A".to_owned(), vec![17.2e9, 17.0e9, 17.1e9]),
                        ("B".to_owned(), vec![16.4e9, 16.2e9, 16.3e9]),
                    ],
                    result: "PASS".to_owned(),
                },
                Entry {
                    name: "frame/tree_frame alloc count".to_owned(),
                    unit: "count".to_owned(),
                    series: vec![
                        ("A".to_owned(), vec![469.0; 3]),
                        ("B".to_owned(), vec![470.0; 3]),
                    ],
                    result: "FAIL".to_owned(),
                },
            ],
            sections: Vec::new(),
        }
    }

    /// Every divan benchmark, and every other group's metrics, has a part
    /// and a plain name: a new benchmark without a row in [`PARTS`] fails.
    #[test]
    fn every_benchmark_has_a_part_and_a_plain_name() {
        let suites = [
            ("frame", include_str!("../../dffy/benches/frame.rs")),
            ("engine", include_str!("../../dffy-core/benches/engine.rs")),
        ];
        let mut benches = Vec::new();
        for (suite, source) in suites {
            let mut lines = source.lines();
            while let Some(line) = lines.next() {
                if !line.starts_with("#[divan::bench") {
                    continue;
                }
                let f = lines.find(|l| l.starts_with("fn ")).expect("a bench's fn");
                let name = f["fn ".len()..].split('(').next().expect("a name");
                benches.push(format!("{suite}/{name}"));
            }
        }
        assert!(benches.len() > 50, "{benches:?}");
        let others = [
            "pty/first frame",
            "paint/range first_1",
            "count_pass",
            "print/range no-highlight peak RSS",
            "pager/range",
            "comments/large next thread",
        ];
        for name in benches.iter().map(String::as_str).chain(others) {
            assert!(!plain(name).0.is_empty(), "{name} has no row in PARTS");
        }
        assert_eq!(
            plain("frame/full_text_scroll_by_one/table instructions"),
            (
                "Drawing and scrolling",
                "Scrolling a file's full text: table (instructions)".to_owned()
            )
        );
    }

    fn entry(name: &str, unit: &str, a: &[f64], b: &[f64], result: &str) -> Entry {
        Entry {
            name: name.to_owned(),
            unit: unit.to_owned(),
            series: vec![("A".to_owned(), a.to_vec()), ("B".to_owned(), b.to_vec())],
            result: result.to_owned(),
        }
    }

    /// The overview counts regressions and improvements apart, lists them
    /// worst first in Criterion's words, and leaves out what's within noise.
    #[test]
    fn the_overview_lists_regressions_then_improvements_and_hides_the_noise() {
        let a = [100.0, 101.0, 99.0, 100.0, 100.5];
        let mut run = perf_run();
        run.metrics = vec![
            entry(
                "frame/full_frame/table",
                "ns",
                &a,
                &[110.0, 111.0, 109.0, 110.0, 110.5],
                "FAIL",
            ),
            entry(
                "frame/scroll_by_one/table",
                "ns",
                &a,
                &[103.0, 104.0, 102.0, 103.0, 103.5],
                "FAIL",
            ),
            entry(
                "engine/side_rows/new",
                "ns",
                &a,
                &[90.0, 91.0, 89.0, 90.0, 90.5],
                "PASS",
            ),
            entry(
                "print/range",
                "ns",
                &a,
                &[100.5, 101.5, 99.5, 100.5, 101.0],
                "PASS",
            ),
            entry(
                "pager/range",
                "ns",
                &a,
                &[100.0, 100.0, 100.0, 100.0, 100.0],
                "PASS",
            ),
        ];
        let out = overview(&run, Some(600.0));
        assert!(
            out.starts_with("**FAILED** · full tier · up to 5 rounds · 10 min · 2 regressions and 0 improvements, and in building blocks 0 and 1; 2 of 5"),
            "{out}"
        );
        assert!(
            out.contains("| Regressions (primary) | +6.5% | [+3.0%, +10.0%] | 2 |"),
            "{out}"
        );
        assert!(
            out.contains("| Improvements (secondary) | -10.0% | [-10.0%, -10.0%] | 1 |"),
            "{out}"
        );
        let rows: Vec<&str> = out
            .lines()
            .filter(|l| l.contains("regressed") || l.contains("improved"))
            .collect();
        assert_eq!(rows.len(), 3, "{out}");
        assert!(
            rows[0].contains("Drawing a whole screen: table | 100.0 ns | 110.0 ns | +10.00 ns"),
            "{}",
            rows[0]
        );
        assert!(
            rows[1].contains("Scrolling by one line: table"),
            "{}",
            rows[1]
        );
        assert!(
            rows[2].contains("| -10.00 ns |") && rows[2].contains("| improved |"),
            "{}",
            rows[2]
        );
        let blocks = out.find("### Building blocks").expect("a section");
        assert!(
            out.find("Laying out one side")
                .is_some_and(|at| at > blocks),
            "{out}"
        );
        assert!(!out.contains("Printing"), "{out}");
        assert!(
            out.contains("2 metrics within noise or with no change aren't listed"),
            "{out}"
        );
    }

    /// A building block's slower timing is listed apart and doesn't fail
    /// the run; an action's does, however small.
    #[test]
    fn a_building_blocks_timing_never_fails_the_run() {
        let a = [100.0, 101.0, 99.0, 100.0, 100.5];
        let slower = [103.0, 104.0, 102.0, 103.0, 103.5];
        let mut run = perf_run();
        run.metrics = vec![entry(
            "engine/dffy_histogram/median",
            "ns",
            &a,
            &slower,
            "FAIL",
        )];
        let out = overview(&run, None);
        assert!(out.starts_with("**PASSED**"), "{out}");
        assert!(out.contains("| Regressions (secondary) | +3.0%"), "{out}");
        assert!(gates("frame/scroll_by_one/table"));
        assert!(!gates("engine/dffy_histogram/median"));
        // One no action covers gates.
        assert!(gates("frame/search_scan/0"));
    }

    /// A building block names the whole actions whose timing includes its
    /// step, each an action of the table that's measured.
    #[test]
    fn every_building_block_names_actions_that_are_benchmarks() {
        let measured = |name: &str| {
            let suite = name.split('/').next().unwrap_or_default();
            let source = match suite {
                "frame" => include_str!("../../dffy/benches/frame.rs"),
                "engine" => include_str!("../../dffy-core/benches/engine.rs"),
                _ => {
                    return ["pty", "paint", "count_pass", "print", "pager", "comments"]
                        .contains(&suite);
                }
            };
            let bench = &name[suite.len() + 1..];
            source
                .lines()
                .any(|l| l.starts_with(&format!("fn {bench}")))
        };
        let mut uncovered = Vec::new();
        for &(prefix, _, _, kind) in PARTS {
            let Block(covers) = kind else { continue };
            if covers.is_empty() {
                uncovered.push(prefix);
            }
            for cover in covers {
                assert!(
                    matches!(row(cover).map(|r| r.3), Some(Action)),
                    "{prefix}: {cover} isn't an action"
                );
                assert!(measured(cover), "{prefix}: {cover} isn't a benchmark");
            }
        }
        // These gate as actions until a whole action times their step.
        assert_eq!(
            uncovered,
            [
                "frame/scopes",
                "frame/search_scan",
                "frame/picker_score",
                "frame/picker_narrow",
                "engine/file_outline",
                "engine/file_mentions",
                "engine/imara_histogram"
            ]
        );
    }

    #[test]
    fn results_json_round_trips() {
        let mut compare = perf_run();
        compare.header = header("compare");
        compare.metrics[0].series = vec![("runs".to_owned(), vec![12.5, 13.0])];
        compare.sections = vec![Section {
            title: "The range's file list, with rename detection".to_owned(),
            note: String::new(),
            columns: vec!["Tool".to_owned(), "Command".to_owned()],
            rows: vec![vec!["dffy".to_owned(), "`dffy --name-status`".to_owned()]],
            after: "Both lists are identical.".to_owned(),
        }];
        for run in [perf_run(), compare] {
            let text = serde_json::to_string(&run.to_json()).unwrap();
            let back = Results::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
            assert_eq!(back, run);
        }
    }

    #[test]
    fn report_of_an_ab_run_is_a_before_and_after_table() {
        assert_eq!(
            report(&perf_run()),
            "\
| Metric | Before (9fcc921ff827) | After (4071802c6a1e, uncommitted changes) | Change | Result |
|---|---|---|---|---|
| print/range | 17.10 s | 16.30 s | -4.7% | PASS |
| frame/tree_frame alloc count | 469 | 470 | +0.2% | FAIL |
"
        );
    }

    /// A count's median of rounds, or a difference of two, has one decimal
    /// at most, and none when it's whole.
    #[test]
    fn a_count_shows_at_most_one_decimal() {
        assert_eq!(show(115.3 - 97.34, "count"), "18");
        assert_eq!(show(153.4 - 133.0, "count"), "20.4");
        assert_eq!(show(13279.0, "count"), "13279");
    }

    #[test]
    fn report_of_a_comparison_is_its_tables() {
        let mut run = perf_run();
        run.header = header("compare");
        run.sections = vec![
            Section {
                title: "One large file".to_owned(),
                note: String::new(),
                columns: vec!["Tool".to_owned(), "Total".to_owned()],
                rows: vec![vec!["GNU diff".to_owned(), "9.1ms".to_owned()]],
                after: String::new(),
            },
            Section {
                title: "Interactive viewers: as a pager".to_owned(),
                note: "The viewer reads the patch on stdin.".to_owned(),
                columns: vec!["Viewer".to_owned(), "First frame".to_owned()],
                rows: vec![vec!["dffy".to_owned(), "216.7ms (198.1–231.0)".to_owned()]],
                after: "Both first frames wait for git.".to_owned(),
            },
        ];
        assert_eq!(
            report(&run),
            "\
## One large file

| Tool | Total |
|---|---|
| GNU diff | 9.1ms |

## Interactive viewers: as a pager

The viewer reads the patch on stdin.

| Viewer | First frame |
|---|---|
| dffy | 216.7ms (198.1–231.0) |

Both first frames wait for git.
"
        );
    }
}
