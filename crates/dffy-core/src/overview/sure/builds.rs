//! What a change does to what checks the code: the steps that run on it,
//! and the rules linters, type checkers and coverage go by. Both are read
//! a line at a time, as each tool's own format would take a reader.

use std::ops::Range;

use gix::bstr::{BStr, ByteSlice};

use super::reader::Reader;
use super::{Kind, hash};

/// Adds what the side of `reader`, of the file at `path`, says of how the
/// code is checked. Of a file whose text was `old`, that's less than it
/// was only where that had rules.
pub(super) fn read(reader: &mut Reader, path: &BStr, old: &[u8]) {
    let cargo = path.ends_with(b"Cargo.toml");
    let had = !old.is_empty() && (!cargo || old.contains_str("lints"));
    let path = path.to_str_lossy().to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let yaml = [".yml", ".yaml"].iter().any(|end| name.ends_with(end));
    let workflow = yaml
        && (path.contains(".github/workflows/")
            || path.contains(".circleci/")
            || path.contains(".buildkite/")
            || matches!(
                name,
                ".gitlab-ci.yml"
                    | "azure-pipelines.yml"
                    | ".travis.yml"
                    | "bitbucket-pipelines.yml"
            ));
    if workflow {
        if path.contains(".github/workflows/") {
            steps(reader);
        }
        lines(reader, |line| {
            let line = line.trim_start_matches("- ");
            had && matches!(
                line,
                "continue-on-error: true"
                    | "if: false"
                    | "if: ${{ false }}"
                    | "allow_failure: true"
                    | "soft_fail: true"
                    | "continueOnError: true"
                    | "when: never"
            ) || lets_fail(line)
        });
    } else if matches!(
        name,
        "makefile" | "justfile" | "taskfile.yml" | "taskfile.yaml" | "package.json" | "jenkinsfile"
    ) {
        lines(reader, lets_fail);
    }
    if let Some(is) = loosens(&path, name).filter(|_| had) {
        lines_in(reader, Kind::RuleLoosened, is);
    }
}

/// Whether `line` runs a check whose failing stops nothing.
fn lets_fail(line: &str) -> bool {
    const CHECKS: [&str; 18] = [
        "test", "lint", "check", "clippy", "eslint", "pytest", "jest", "vitest", "mypy", "tsc",
        "ruff", "vet", "audit", "fmt", "prettier", "rubocop", "phpstan", "coverage",
    ];
    let ignores = line.contains("|| true") || line.contains("|| :") || line.contains("|| exit 0");
    let words = || line.split(|c: char| !c.is_alphanumeric());
    ignores && words().any(|word| CHECKS.contains(&word))
}

/// Adds each line that `is` a check turned off.
fn lines(reader: &mut Reader, is: impl Fn(&str) -> bool) {
    lines_in(reader, Kind::CheckOff, |_, line| is(line));
}

/// Adds the lines of the change that `is` says are of `kind`, of what
/// section they're in and what they say.
fn lines_in(reader: &mut Reader, kind: Kind, is: impl Fn(&str, &str) -> bool) {
    let mut section = String::new();
    let mut found = Vec::new();
    for at in 0..reader.text.len() {
        let line = reader.text.line(at).to_str_lossy();
        let line = line.trim();
        // A table of TOML's or INI's, or what a list is of.
        if line.starts_with('[') && line.ends_with(']') {
            line.clone_into(&mut section);
        } else if line.ends_with(": [") || line.ends_with("= [") || line.ends_with(':') {
            let kept = section.split('\0').next().unwrap_or_default().to_owned();
            section = format!("{kept}\0{line}");
        } else if line == "]" || line == "]," {
            section.truncate(section.find('\0').unwrap_or(section.len()));
        }
        let comment = ["#", "//", ";"].iter().any(|opens| line.starts_with(opens));
        if !comment && reader.changes(at..at + 1) && is(&section, line) {
            let key = hash(line.trim_end_matches(',').as_bytes());
            found.push((at, key));
        }
    }
    for (at, key) in found {
        reader.put(kind, at..at + 1, key);
    }
}

/// What in the file at `path`, called `name`, lets more pass, if it's of
/// rules.
fn loosens(path: &str, name: &str) -> Option<fn(&str, &str) -> bool> {
    Some(match name {
        "cargo.toml" => |section, line| {
            let lints = section.contains("lints");
            lints && (line.contains("\"allow\"") && line.contains('='))
        },
        "deny.toml" => |_, line| line.ends_with("= \"allow\""),
        "pyproject.toml" | "ruff.toml" | ".ruff.toml" | "setup.cfg" | "mypy.ini" | ".flake8"
        | "tox.ini" | ".pylintrc" => |section, line| {
            let (table, list) = section.split_once('\0').unwrap_or((section, ""));
            let tool = ["ruff", "mypy", "flake8", "pylint", "lint"];
            let of = tool.iter().any(|tool| table.contains(tool));
            let lets = ["ignore_errors", "ignore_missing_imports", "follow_imports"];
            let turned = lets.iter().any(|key| line.starts_with(key))
                && (line.to_lowercase().ends_with("true") || line.ends_with("\"skip\""));
            let listed = (list.starts_with("ignore") || list.starts_with("extend-ignore"))
                && line.starts_with('"');
            of && (turned || listed)
        },
        ".rubocop.yml" => |_, line| line == "Enabled: false",
        ".golangci.yml" | ".golangci.yaml" => {
            |section, line| section.ends_with("\0disable:") && line.starts_with("- ")
        }
        _ if name.starts_with(".eslintrc") || name.starts_with("eslint.config.") => |_, line| {
            let line = line.trim_end_matches(',');
            let rule = line.starts_with(['"', '\'']) || line.contains('-');
            rule && [": \"off\"", ": 'off'", ": 0", ": off"]
                .iter()
                .any(|off| line.ends_with(off))
        },
        _ if name.starts_with("tsconfig") => |_, line| {
            let line = line.trim_end_matches(',');
            let strict = line.starts_with("\"strict") || line.starts_with("\"no");
            (strict && line.ends_with(": false")) || line == "\"skipLibCheck\": true"
        },
        _ if path.ends_with(".cargo/audit.toml") => |_, line| line.starts_with("\"RUSTSEC"),
        _ => return None,
    })
}

/// How low a coverage tool lets it go, as its configuration calls it.
const FLOORS: [&str; 8] = [
    "fail_under",
    "fail-under",
    "minimum_coverage",
    "branches",
    "functions",
    "lines",
    "statements",
    "cov-fail-under",
];

/// Adds where the file at `path` lets coverage go lower than it did.
pub(super) fn compare_floors([old, new]: &mut [Reader; 2], path: &BStr) {
    let mut before = floors(old, path);
    for (key, floor, line) in floors(new, path) {
        let was = before.iter().position(|(of, ..)| *of == key);
        let was = was.map(|at| before.remove(at).1);
        if was.is_some_and(|was| floor < was) {
            new.put(Kind::RuleLoosened, line..line + 1, hash(key.as_bytes()));
        }
    }
}

/// The floors of coverage in the file at `path`, each with its line.
fn floors(reader: &Reader, path: &BStr) -> Vec<(String, f64, usize)> {
    let path = path.to_str_lossy().to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let covers = ["pyproject.toml", ".coveragerc", "setup.cfg", "tox.ini"].contains(&name)
        || ["jest.config", "vitest.config", ".nycrc", "package.json"]
            .iter()
            .any(|start| name.starts_with(start));
    let mut out = Vec::new();
    for at in 0..if covers { reader.text.len() } else { 0 } {
        let line = reader.text.line(at).to_str_lossy();
        let Some((key, value)) = line.split_once([':', '=']) else {
            continue;
        };
        let key = key.trim().trim_matches(['"', '\'']);
        let value = value.trim().trim_end_matches(',').parse();
        if let (true, Ok(value)) = (FLOORS.contains(&key), value) {
            out.push((key.to_owned(), value, at));
        }
    }
    out
}

/// Adds the steps of a workflow that the change takes out of its side, or
/// puts on it: each by what it runs and by what it's called, either of
/// which being there still says it is.
fn steps(reader: &mut Reader) {
    let mut found: Vec<(Range<usize>, Vec<String>)> = Vec::new();
    // How far in the step's dash is.
    let mut open: Option<usize> = None;
    for at in 0..reader.text.len() {
        let line = reader.text.line(at).to_str_lossy();
        let text = line.trim();
        let depth = line.len() - line.trim_start().len();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let item = text.strip_prefix("- ");
        let starts = item.is_some_and(|item| {
            let keys = ["name:", "run:", "uses:", "id:", "if:", "env:", "with:"];
            keys.iter().any(|key| item.starts_with(key))
        });
        if starts && open.is_none_or(|of| depth <= of) {
            open = Some(depth);
            found.push((at..at + 1, Vec::new()));
        } else if open.is_some_and(|of| depth <= of) {
            open = None;
        }
        let (Some(_), Some((lines, says))) = (open, found.last_mut()) else {
            continue;
        };
        lines.end = at + 1;
        let text = item.unwrap_or(text);
        if let Some(uses) = text.strip_prefix("uses:") {
            let uses = uses.split('@').next().unwrap_or_default();
            says.push(uses.trim().to_owned());
        } else if let Some(name) = text.strip_prefix("name:") {
            says.push(name.trim().to_owned());
        } else if !text.contains(": ") || text.starts_with("run:") {
            let run = text.strip_prefix("run:").unwrap_or(text).trim();
            says.extend((run.len() > 3).then(|| run.to_owned()));
        }
    }
    // All of its words are somewhere else if it's only told otherwise.
    for (lines, says) in found {
        if !says.is_empty() && !says.iter().any(|say| is_set_up(say)) {
            let key = hash(says.join("\0").as_bytes());
            reader.put(Kind::StepRemoved, lines, key);
        }
    }
}

/// Whether what a step says is that it only gets ready for others.
fn is_set_up(say: &str) -> bool {
    say.starts_with("actions/")
}
