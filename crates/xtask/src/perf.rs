//! `cargo xtask perf`: the checkout measured A/B against a commit, the
//! baseline, which defaults to `HEAD~1`.
//!
//! Both sides are sets kept in `target/perf/sets/`, each under a key of
//! what it's built from ([`build_inputs`]): a baseline is built from a
//! temporary git worktree of its commit, into `target/perf/build`, only
//! when no set has its sources, and so is the checkout, into
//! `target/aligned`; the checkout's set is the next baseline's once its
//! sources are committed. A run removes everything in `target/perf` but
//! the sets, the baselines' build, the results in `runs/` and the layout
//! bands in `layout.tsv` when it ends, failed, interrupted or not, and
//! again when the next run starts. There's no per-baseline calibration:
//! allocations get no noise band, and timings are held to the layout bands,
//! shared by every baseline, which `--full` measures again when missing or
//! older than [`LAYOUT_MAX_AGE_DAYS`], and for a group they have no band
//! of, such as a new one, alone. A run measures the groups the files it
//! changes from the baseline can affect ([`AFFECTS`]); `--only` names them
//! instead, and `--full` takes every one.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ab::{self, GROUPS, TIMINGS_ONLY};
use crate::results::short;
use crate::{ROOT, Result};

const USAGE: &str = "usage: cargo xtask perf [--quick | --full] [--rev REV] [--rounds N] [--only GROUP,...] [--allow-missing-baseline]";

/// The layouts `--full` builds to measure layout bands.
const LAYOUTS: usize = 4;

/// How old `target/perf/layout.tsv` may get before `--full` measures the
/// layout bands again.
const LAYOUT_MAX_AGE_DAYS: u64 = 30;

/// What a run leaves in `target/perf`.
const KEPT: [&str; 4] = ["build", "layout.tsv", "runs", "sets"];

/// The sets kept, the most recently used; a set is about 300MB.
const SETS_KEPT: usize = 4;

/// The groups the dffy crate's code runs in, and that of the crates only
/// it uses.
const DFFY: &[&str] = &["frame", "pty", "count", "print", "pager", "comments"];

/// Which groups a file can change the results of, by where it is: the first
/// row whose path starts the file's says, and a file no row has can change
/// any group. The rows follow the crates and their targets: each group's
/// program, then the crates it's built from.
///
/// To add a group, or a program to one:
/// 1. Give the program's source its own row, before its crate's.
/// 2. Add the group to the rows of the crates the program is built from.
/// 3. The test that every group has a program here lists it.
pub(crate) const AFFECTS: &[(&str, &[&str])] = &[
    ("crates/dffy-core/benches/engine.rs", &["engine"]),
    ("crates/dffy-core/benches/counted/", &["frame", "engine"]),
    ("crates/dffy-core/examples/first_paint.rs", &["paint"]),
    ("crates/dffy-core/examples/", &[]),
    ("crates/dffy-core/tests/", &[]),
    ("crates/dffy-core/proptest-regressions/", &[]),
    ("crates/dffy-core/", &GROUPS),
    ("crates/dffy/benches/frame.rs", &["frame"]),
    ("crates/dffy/examples/first_frame.rs", &["pty"]),
    ("crates/dffy/examples/count_pass.rs", &["count"]),
    ("crates/dffy/examples/", &[]),
    ("crates/dffy/tests/", &[]),
    ("crates/dffy/proptest-regressions/", &[]),
    ("crates/dffy/", DFFY),
    ("crates/dffy-graph/", DFFY),
    // The comments group's fixture; the rest of xtask is how every group
    // is measured.
    ("crates/xtask/src/comments.rs", &["comments"]),
    ("crates/xtask/", &GROUPS),
    ("Cargo.toml", &GROUPS),
    ("Cargo.lock", &GROUPS),
    ("rust-toolchain.toml", &GROUPS),
    (".cargo/", &GROUPS),
    ("plugins/", &[]),
    ("docs/", &[]),
    ("www/", &[]),
    ("integrations/", &[]),
    ("assets/", &[]),
    ("dist/", &[]),
    ("README.md", &[]),
    ("CHANGELOG.md", &[]),
    ("AGENTS.md", &[]),
    ("CLAUDE.md", &[]),
    ("LICENSE", &[]),
    ("llms.txt", &[]),
    ("install.sh", &[]),
    ("Taskfile.yml", &[]),
    ("_typos.toml", &[]),
    ("clippy.toml", &[]),
    ("deny.toml", &[]),
    ("rustfmt.toml", &[]),
    ("taplo.toml", &[]),
];

/// The groups `path` can change, as [`AFFECTS`] says.
fn affects(path: &str) -> &'static [&'static str] {
    AFFECTS
        .iter()
        .find(|(prefix, _)| path.starts_with(prefix))
        .map_or(&GROUPS, |(_, groups)| groups)
}

/// The groups `changed` can affect, in [`GROUPS`]' order, each with the
/// first file that does.
fn affected(changed: &[String]) -> Vec<(&'static str, &str)> {
    GROUPS
        .iter()
        .filter_map(|&g| {
            Some((
                g,
                changed.iter().find(|f| affects(f).contains(&g))?.as_str(),
            ))
        })
        .collect()
}

/// Whether `path` is built into a set: a file of the crates a set's
/// programs are made from, or of the workspace's build settings.
fn builds(path: &str) -> bool {
    !path.starts_with("crates/xtask/") && !affects(path).is_empty()
}

pub(crate) fn main(args: &[String]) -> Result<bool> {
    let mut tier = "normal";
    let mut rev = None;
    let mut rounds = None;
    let mut only: Option<Vec<String>> = None;
    let mut allow_missing_baseline = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => tier = "quick",
            "--full" => tier = "full",
            "--rounds" => rounds = Some(ab::rounds_arg(args.next())?),
            "--only" => only = Some(ab::only_arg(args.next())?),
            "--allow-missing-baseline" => allow_missing_baseline = true,
            "--rev" => {
                rev = Some(
                    args.next()
                        .ok_or("--rev takes a commit, branch or tag")?
                        .as_str(),
                );
            }
            _ => return Err(USAGE.to_owned()),
        }
    }
    if tier == "quick" {
        ab::quick_supported()?;
        if only.is_some() {
            return Err(
                "--quick measures the groups the change can affect; drop --only".to_owned(),
            );
        }
    }
    // A change gets 6 rounds, all of which a timing must be slower in;
    // a release, with --full, 10, of which 9.
    let rounds = rounds.unwrap_or(match tier {
        "quick" => 3,
        "full" => 10,
        _ => 6,
    });
    let default = rev.is_none();
    let rev = rev.unwrap_or("HEAD~1");
    let commit = git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{rev}^{{commit}}"),
    ])
    .map_err(|_| format!("{rev}: not a commit in this repository"))?;
    let commit = commit.trim();
    eprintln!(
        "baseline: {rev}, commit {}{}",
        short(commit),
        if default {
            " (the default; --rev <rev> picks another)"
        } else {
            ""
        }
    );

    let mut groups = GROUPS.to_vec();
    if let Some(only) = &only {
        groups.retain(|g| only.iter().any(|o| o == g));
    } else if tier != "full" {
        let changed = changed_files(commit)?;
        let picked = affected(&changed);
        if picked.is_empty() {
            println!(
                "Nothing to measure: none of the {} files changed from {} can change what the groups measure; --only or --full runs them anyway.",
                changed.len(),
                short(commit)
            );
            return Ok(true);
        }
        for (group, file) in &picked {
            eprintln!("{group}: {file} can change it");
        }
        groups.retain(|g| picked.iter().any(|(p, _)| p == g));
    }
    if tier == "quick" {
        for group in TIMINGS_ONLY.iter().filter(|g| groups.contains(g)) {
            eprintln!("quick: {group} has only timings, skipped");
        }
        groups.retain(|g| !TIMINGS_ONLY.contains(g));
    }
    if groups.is_empty() {
        println!("Nothing to measure: --only left no group for this tier.");
        return Ok(true);
    }

    let perf = perf_dir();
    // What a run killed before its cleanup left, such as one whose signal
    // reached only xtask; a leftover worktree would also stop the checkout.
    // A Ctrl-C at the terminal kills the running child too, and the error
    // brings this run to its own cleanup below.
    clean_up(&perf);
    let result = measure(
        &perf,
        commit,
        (tier, rounds, &groups),
        allow_missing_baseline,
    );
    clean_up(&perf);
    result
}

/// The files the checkout changes from `commit`, uncommitted and untracked
/// ones included, a renamed file by both its paths.
fn changed_files(commit: &str) -> Result<Vec<String>> {
    let diff = git(&["diff", "--name-only", "--no-renames", commit])?;
    let untracked = git(&["ls-files", "--others", "--exclude-standard"])?;
    Ok(diff
        .lines()
        .chain(untracked.lines())
        .map(str::to_owned)
        .collect())
}

/// The checkout against `commit`, both sets kept under `perf`;
/// `allow_missing_baseline` as [`ab::run`] takes it.
fn measure(
    perf: &Path,
    commit: &str,
    (tier, rounds, groups): (&str, usize, &[&str]),
    allow_missing_baseline: bool,
) -> Result<bool> {
    let worktree = perf.join("worktree");
    let checked_out = || -> Result<()> {
        if !worktree.exists() {
            let path = worktree.display().to_string();
            git(&["worktree", "add", "--detach", "--quiet", &path, commit])?;
        }
        Ok(())
    };
    let base = set(perf, Some((commit, &worktree)), &checked_out)?;
    let candidate = set(perf, None, &checked_out)?;
    let layout = perf.join("layout.tsv");
    let age = age_in_days(&layout);
    let stale = age.is_none_or(|days| days > LAYOUT_MAX_AGE_DAYS);
    let mut calibrate = Vec::new();
    if tier == "full" {
        let lacking: Vec<&str> = (groups.iter().filter_map(|g| ab::needs(g)))
            .filter(|need| !(need.has)(&base.join("dffy"), perf))
            .map(|need| {
                eprintln!(
                    "warning: the baseline's dffy can't {}, so the {} group gets no layout bands from {}",
                    need.what,
                    need.group,
                    short(commit)
                );
                need.group
            })
            .collect();
        calibrate = calibrated(groups, &ab::read_bands(&layout), stale, &lacking);
    }
    if stale && !calibrate.is_empty() {
        let why = age.map_or_else(
            || "there are none".to_owned(),
            |days| format!("they're {days} days old"),
        );
        eprintln!(
            "calibrating: measuring layout bands on {}, since {why}: {LAYOUTS} builds with shuffled code layouts and {} comparisons with the first, about {} times as long as the comparison",
            short(commit),
            LAYOUTS - 1,
            LAYOUTS - 1
        );
        checked_out()?;
        ab::measure_layouts(&base, LAYOUTS, rounds, &calibrate, Some(&worktree), &layout)?;
    } else if !calibrate.is_empty() {
        eprintln!(
            "calibrating: measuring layout bands of {} on {}, since {} has none for them",
            calibrate.join(", "),
            short(commit),
            layout.display()
        );
        // The other groups' bands keep their age.
        let modified = layout.metadata().and_then(|m| m.modified());
        checked_out()?;
        ab::measure_layouts(&base, LAYOUTS, rounds, &calibrate, Some(&worktree), &layout)?;
        if let Ok(time) = modified
            && let Err(e) = fs::File::options()
                .write(true)
                .open(&layout)
                .and_then(|f| f.set_modified(time))
        {
            eprintln!("warning: {}: {e}", layout.display());
        }
    } else if tier != "quick" {
        let measured = fs::read_to_string(&layout).unwrap_or_default();
        match measured.lines().next().and_then(|l| l.strip_prefix("# ")) {
            Some(header) => eprintln!("layout bands: {} ({header})", layout.display()),
            None => eprintln!("layout bands: none; task dffy:perf:full measures them"),
        }
    }
    // The layouts' sets are built for their bands alone.
    let layouts = base.join("layouts");
    if layouts.exists() {
        remove(&[layouts]);
    }
    ab::run(
        (&base, Some(&candidate)),
        rounds,
        groups,
        tier,
        &layout,
        (&[], allow_missing_baseline),
    )
}

/// The set built from `commit`, checked out in its worktree by
/// `checked_out`, or else from the checkout: the one in `perf/sets` with
/// the same [`build_inputs`], or else one built now, which the next run
/// finds there.
fn set(
    perf: &Path,
    commit: Option<(&str, &Path)>,
    checked_out: &dyn Fn() -> Result<()>,
) -> Result<PathBuf> {
    let what = commit.map_or_else(
        || "the checkout".to_owned(),
        |(c, _)| format!("baseline {}", short(c)),
    );
    let inputs = build_inputs(commit.map(|(c, _)| c))?;
    let key = crate::digest(&inputs)?;
    let sets = perf.join("sets");
    let set = sets.join(&key);
    if ab::baseline(&set).is_ok() && set.join("KEY").is_file() {
        eprintln!(
            "{what}: the set built from the same sources, {}",
            set.display()
        );
        // A set's age is when it was last used, and its commit the one
        // it's used as.
        let rev = commit.map(|(c, _)| format!("{c}\n"));
        fs::write(set.join("KEY"), &inputs)
            .and_then(|()| rev.map_or(Ok(()), |rev| fs::write(set.join("REV"), rev)))
            .map_err(|e| format!("{}: {e}", set.display()))?;
        return Ok(set);
    }
    let partial = sets.join(format!("{key}.partial"));
    if partial.exists() {
        remove(std::slice::from_ref(&partial));
    }
    let worktree = match commit {
        Some((_, worktree)) => {
            checked_out()?;
            Some(worktree)
        }
        None => None,
    };
    eprintln!("{what}: building its set into {}", set.display());
    ab::snapshot(&partial, None, worktree)?;
    fs::write(partial.join("KEY"), &inputs)
        .and_then(|()| fs::rename(&partial, &set))
        .map_err(|e| format!("{}: {e}", set.display()))?;
    prune_sets(&sets);
    Ok(set)
}

/// What a set is built from, as text: the toolchain, the builds' commands
/// and flags, and the blob id of each file [`builds`] takes, with its
/// path. A commit and a checkout with the same files have the same text.
fn build_inputs(commit: Option<&str>) -> Result<String> {
    let roots = [
        "crates",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo",
    ];
    // Each file as `path id`.
    let mut files: Vec<String> = if let Some(commit) = commit {
        let tree = git(&[&["ls-tree", "-r", "--full-tree", commit, "--"][..], &roots].concat())?;
        (tree.lines())
            .filter_map(|l| {
                let (meta, path) = l.split_once('\t')?;
                let id = meta.split(' ').nth(2)?;
                builds(path).then(|| format!("{path} {id}"))
            })
            .collect()
    } else {
        let listed = git(&[&["ls-files", "-co", "--exclude-standard", "--"][..], &roots].concat())?;
        let paths: Vec<&str> = (listed.lines())
            .filter(|p| builds(p) && Path::new(ROOT).join(p).is_file())
            .collect();
        let mut cmd = Command::new("git");
        cmd.args(["hash-object", "--stdin-paths"]).current_dir(ROOT);
        let ids = crate::output_with(&mut cmd, &paths.join("\n"))?;
        (paths.iter().zip(ids.lines()))
            .map(|(p, id)| format!("{p} {id}"))
            .collect()
    };
    files.sort();
    files.dedup();
    let rustc = crate::output(Command::new("rustc").arg("-vV").current_dir(ROOT))?.0;
    let flags: Vec<String> = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"]
        .iter()
        .map(|v| format!("{v}={}", std::env::var(v).unwrap_or_default()))
        .collect();
    Ok(format!(
        "{rustc}{}\n{:?}\n{:?}\n{}\n",
        flags.join("\n"),
        ab::BUILDS,
        ab::ALIGNMENT,
        files.join("\n")
    ))
}

/// Removes all but the [`SETS_KEPT`] sets of `sets` used last.
fn prune_sets(sets: &Path) {
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(sets)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            Some((
                e.path().join("KEY").metadata().ok()?.modified().ok()?,
                e.path(),
            ))
        })
        .collect();
    kept.sort();
    let old: Vec<PathBuf> = kept
        .into_iter()
        .rev()
        .skip(SETS_KEPT)
        .map(|(_, p)| p)
        .collect();
    if !old.is_empty() {
        eprintln!(
            "sets: removing the {} used longest ago, about {}",
            old.len(),
            human(remove(&old))
        );
    }
}

/// The groups `--full` measures layout bands of: every group when the bands
/// are `stale`, else those `bands` has none of; never those whose needs
/// the baseline's dffy `lacks` ([`ab::Needs`]).
fn calibrated<'a>(
    groups: &[&'a str],
    bands: &HashMap<String, f64>,
    stale: bool,
    lacks: &[&str],
) -> Vec<&'a str> {
    groups
        .iter()
        .copied()
        .filter(|g| !lacks.contains(g))
        // Every metric's name starts with its group's.
        .filter(|g| stale || !bands.keys().any(|m| m.starts_with(g)))
        .collect()
}

/// Days since `path` was last written; none when it doesn't exist.
fn age_in_days(path: &Path) -> Option<u64> {
    let modified = path.metadata().ok()?.modified().ok()?;
    let age = modified.elapsed().unwrap_or_default();
    Some(age.as_secs() / 86_400)
}

/// `git args` in the checkout, its stdout.
fn git(args: &[&str]) -> Result<String> {
    crate::output(Command::new("git").args(args).current_dir(ROOT)).map(|(out, _)| out)
}

fn perf_dir() -> PathBuf {
    fs::canonicalize(ROOT)
        .unwrap_or_else(|_| ROOT.into())
        .join("target/perf")
}

/// Removes everything in `perf` but [`KEPT`], drops git's record of the
/// removed worktree, and says what went and how much space that freed.
fn clean_up(perf: &Path) {
    let paths = removable(perf);
    if paths.is_empty() {
        return;
    }
    let freed = remove(&paths);
    if let Err(e) = git(&["worktree", "prune"]) {
        eprintln!("warning: {e}");
    }
    let names: Vec<String> = paths
        .iter()
        .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .collect();
    eprintln!(
        "cleanup: removed {} from {}, about {}; results stay in {}",
        names.join(", "),
        perf.display(),
        human(freed),
        perf.join("runs").display()
    );
}

/// The entries of `perf` a run removes, sorted.
fn removable(perf: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(perf)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !KEPT.iter().any(|k| e.file_name() == *k))
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}

/// Removes `paths`, files or directories, warning about any it can't, and
/// returns the bytes of the files that went, hard links counted each time.
fn remove(paths: &[PathBuf]) -> u64 {
    let mut freed = 0;
    for path in paths {
        let size = size(path);
        let removed = if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        match removed {
            Ok(()) => freed += size,
            Err(e) => eprintln!("warning: {}: {e}", path.display()),
        }
    }
    freed
}

fn size(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| size(&e.path()))
            .sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn human(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{}.{} GB", bytes / 1_000_000_000, bytes / 100_000_000 % 10)
    } else {
        format!("{} MB", bytes.div_ceil(1_000_000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty directory under the system's temporary directory, removed
    /// on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("xtask-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_run_leaves_only_its_sets_builds_results_and_the_layout_bands() {
        let perf = Scratch::new("cleanup");
        let p = &perf.0;
        for dir in [
            "build/release/deps",
            "worktree/src",
            "baseline/layouts/0",
            "runs/2026-11-16-1200",
            "sets/0123",
        ] {
            fs::create_dir_all(p.join(dir)).unwrap();
        }
        fs::write(p.join("build/release/deps/dffy"), vec![0; 3000]).unwrap();
        fs::write(p.join("worktree/src/a.rs"), vec![0; 3000]).unwrap();
        fs::write(p.join("baseline/dffy"), vec![0; 2000]).unwrap();
        fs::write(p.join("baseline/layouts/0/dffy"), vec![0; 1000]).unwrap();
        fs::write(p.join("baseline.partial"), vec![0; 500]).unwrap();
        fs::write(p.join("runs/2026-11-16-1200/results.json"), "{}").unwrap();
        fs::write(p.join("sets/0123/dffy"), "").unwrap();
        fs::write(p.join("layout.tsv"), "# header\n").unwrap();

        let paths = removable(p);
        assert_eq!(
            paths,
            ["baseline", "baseline.partial", "worktree"].map(|n| p.join(n))
        );
        assert_eq!(remove(&paths), 6500);
        let mut left: Vec<_> = fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, KEPT.map(std::ffi::OsString::from));
        assert!(p.join("runs/2026-11-16-1200/results.json").is_file());
    }

    /// Every group has its program in the table, a change to one program
    /// picks its group alone, one to a crate every group built from it, and
    /// docs, tests or the website none; a file the table doesn't know picks
    /// every group.
    #[test]
    fn a_change_picks_the_groups_its_files_can_affect() {
        let picked = |files: &[&str]| -> Vec<&str> {
            let files: Vec<String> = files.iter().map(|&f| f.to_owned()).collect();
            affected(&files).into_iter().map(|(g, _)| g).collect()
        };
        for (_, groups) in AFFECTS {
            assert!(groups.iter().all(|g| GROUPS.contains(g)), "{groups:?}");
        }
        let programs = [
            ("crates/dffy/benches/frame.rs", "frame"),
            ("crates/dffy-core/benches/engine.rs", "engine"),
            ("crates/dffy/examples/first_frame.rs", "pty"),
            ("crates/dffy/examples/count_pass.rs", "count"),
            ("crates/dffy-core/examples/first_paint.rs", "paint"),
            ("crates/xtask/src/comments.rs", "comments"),
        ];
        for (file, group) in programs {
            assert_eq!(picked(&[file]), [group], "{file}");
        }
        // print and pager are dffy itself.
        let dffy = picked(&["crates/dffy/src/print.rs"]);
        assert_eq!(
            dffy,
            ["frame", "pty", "count", "print", "pager", "comments"]
        );
        for group in GROUPS {
            assert!(
                programs.iter().any(|(_, g)| *g == group) || dffy.contains(&group),
                "{group} has no program in AFFECTS"
            );
        }
        assert_eq!(picked(&["crates/dffy-core/src/diff.rs"]), GROUPS);
        assert_eq!(picked(&["Cargo.lock"]), GROUPS);
        let none: [&str; 0] = [];
        let unaffected = [
            "docs/benchmarks.md",
            "www/src/pages/index.astro",
            "crates/dffy/tests/cli.rs",
            "crates/dffy-core/tests/navigate.rs",
            "CHANGELOG.md",
            "plugins/agent/src/main.rs",
        ];
        assert_eq!(picked(&unaffected), none);
        assert_eq!(picked(&["somewhere/new.rs"]), GROUPS);
    }

    /// A set is built from the crates its programs come from and the
    /// workspace's build settings, not xtask, tests or docs.
    #[test]
    fn a_set_is_built_from_its_crates_and_the_build_settings() {
        for built in [
            "crates/dffy/src/main.rs",
            "crates/dffy/build.rs",
            "crates/dffy/benches/frame.rs",
            "crates/dffy-core/benches/counted/mod.rs",
            "crates/dffy-graph/src/lib.rs",
            "Cargo.lock",
            ".cargo/config.toml",
        ] {
            assert!(builds(built), "{built}");
        }
        for not in [
            "crates/xtask/src/ab.rs",
            "crates/dffy/tests/cli.rs",
            "crates/dffy-core/examples/hit_rate.rs",
            "docs/design.md",
        ] {
            assert!(!builds(not), "{not}");
        }
    }

    /// The checkout's set and its baseline's have the same key when they're
    /// built from the same files, and another when one of those changes.
    #[test]
    fn a_sets_key_is_its_sources() {
        let head = git(&["rev-parse", "HEAD"]).unwrap();
        let committed = build_inputs(Some(head.trim())).unwrap();
        let checkout = build_inputs(None).unwrap();
        let changed = git(&["diff", "--name-only", "HEAD"]).unwrap();
        let untracked = git(&["ls-files", "--others", "--exclude-standard"]).unwrap();
        let clean = !changed.lines().chain(untracked.lines()).any(builds);
        assert_eq!(committed == checkout, clean);
        assert!(
            committed.contains("crates/dffy/src/main.rs "),
            "{committed}"
        );
        assert!(!committed.contains("crates/xtask/"), "{committed}");
    }

    #[test]
    fn full_calibrates_the_groups_without_bands_and_only_those_the_baseline_can_run() {
        // A metric of each group, named as the group names it.
        let names = [
            "frame/full_frame/table",
            "engine/line_diff/fair.c",
            "pty/first frame",
            "count_pass",
            "paint/range first_1",
            "print/range",
            "pager/range",
            "comments/settled",
        ];
        let bands = |names: &[&str]| names.iter().map(|&n| (n.to_owned(), 0.02)).collect();
        let all = bands(&names);
        let none: [&str; 0] = [];
        let lacks = ["comments"];
        assert_eq!(calibrated(&GROUPS, &all, false, &[]), none);
        let before_comments = bands(&names[..7]);
        assert_eq!(
            calibrated(&GROUPS, &before_comments, false, &[]),
            ["comments"]
        );
        assert_eq!(calibrated(&GROUPS, &before_comments, false, &lacks), none);
        assert_eq!(calibrated(&GROUPS, &all, true, &[]), GROUPS);
        assert_eq!(calibrated(&GROUPS, &all, true, &lacks), GROUPS[..7]);
    }

    #[test]
    fn layout_bands_age_from_their_last_write() {
        let scratch = Scratch::new("layout");
        let path = scratch.0.join("layout.tsv");
        assert_eq!(age_in_days(&path), None);
        fs::write(&path, "# header\n").unwrap();
        assert_eq!(age_in_days(&path), Some(0));
        let month = std::time::Duration::from_secs(31 * 86_400);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - month)
            .unwrap();
        assert!(age_in_days(&path).is_some_and(|days| days > LAYOUT_MAX_AGE_DAYS));
    }
}
