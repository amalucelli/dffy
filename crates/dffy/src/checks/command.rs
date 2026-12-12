//! The user's commands, read from the `dffy.check` values of git's config.
//!
//! A value is `<name>: <command>` or the command alone. The command is
//! split into words as a shell does, with no shell run, unless it starts
//! with `!`, as git's own aliases do: `sh` runs the rest then.

use dffy_core::bstr::{BString, ByteSlice as _};

/// A command of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    /// A short word for it, or the command itself without one.
    pub name: String,
    /// As the user wrote it, which is what they're asked about, and what
    /// its results are kept by.
    pub command: String,
    /// The program and its arguments, or why it can't be run.
    pub(super) words: Result<Vec<String>, String>,
}

impl Check {
    /// Why it can't be run as it's written.
    pub(crate) fn problem(&self) -> Option<&str> {
        self.words.as_ref().err().map(String::as_str)
    }

    fn parse(value: &str) -> Self {
        let named = value.split_once(':').filter(|(name, command)| {
            !name.is_empty()
                && (name.chars()).all(|c| c.is_alphanumeric() || "-_".contains(c))
                && (command.is_empty() || command.starts_with(char::is_whitespace))
        });
        let (name, command) = match named {
            Some((name, command)) => (name, command.trim_start()),
            None => (value, value),
        };
        let words = match command.strip_prefix('!') {
            Some(script) if !script.trim().is_empty() => {
                Ok(["/bin/sh", "-c", script].map(str::to_owned).to_vec())
            }
            Some(_) => Ok(Vec::new()),
            None => split(command),
        };
        Self {
            name: name.to_owned(),
            command: command.to_owned(),
            words: words.and_then(|words| match words.first() {
                Some(program) if !program.is_empty() => Ok(words),
                _ => Err("it names no program".to_owned()),
            }),
        }
    }
}

/// The checks that `values` name, in their order. An empty value drops
/// those before it, as for git's own lists, and one command is one check,
/// named and placed by its last value.
pub(super) fn parse(values: &[BString]) -> Vec<Check> {
    let mut checks: Vec<Check> = Vec::new();
    for value in values {
        let value = value.to_str_lossy();
        if value.trim().is_empty() {
            checks.clear();
            continue;
        }
        let check = Check::parse(value.trim());
        checks.retain(|c| c.command != check.command);
        checks.push(check);
    }
    checks
}

/// The words of `command`, as `sh` splits them: at whitespace, but where
/// quotes or a backslash say otherwise. `Err` for what only a shell can do.
fn split(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    // The word being read; quotes alone make an empty one.
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (Some('\''), _) => word.get_or_insert_default().push(c),
            (_, '\\') => {
                let next = chars.next().ok_or("it ends in a backslash")?;
                let word = word.get_or_insert_default();
                // In double quotes a backslash is one, before most.
                if quote.is_some() && !"\"\\$`".contains(next) {
                    word.push('\\');
                }
                word.push(next);
            }
            (None, '|' | '&' | ';' | '<' | '>') | (_, '$' | '`') => {
                return Err(format!(
                    "`{c}` needs a shell: start the command with `!` to run it in one"
                ));
            }
            (None, _) if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("a quote isn't closed".to_owned());
    }
    words.extend(word);
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(values: &[&str]) -> Vec<(String, String, Result<Vec<String>, String>)> {
        let values: Vec<BString> = values.iter().map(|v| BString::from(*v)).collect();
        (parse(&values).into_iter())
            .map(|c| (c.name, c.command, c.words))
            .collect()
    }

    fn one(value: &str) -> (String, String, Result<Vec<String>, String>) {
        parsed(&[value]).remove(0)
    }

    #[test]
    fn a_name_is_a_word_a_colon_and_a_space() {
        let (name, command, run) = one("lint: task lint");
        assert_eq!((&*name, &*command), ("lint", "task lint"));
        assert_eq!(run.expect("words"), ["task", "lint"]);
        for unnamed in [
            "task lint",
            "npm run test:unit",
            "x::y z",
            "cargo test a: b",
        ] {
            let (name, command, run) = one(unnamed);
            assert_eq!((&*name, &*command), (unnamed, unnamed));
            assert!(run.is_ok());
        }
        assert_eq!(one("lint:").2, Err("it names no program".to_owned()));
    }

    #[test]
    fn words_are_split_as_a_shell_does_without_one() {
        for (command, split) in [
            ("  a   b\tc ", &["a", "b", "c"][..]),
            ("a 'b  $c' \"d \\\" \\e\"", &["a", "b  $c", "d \" \\e"]),
            ("a b\\ c d''e ''", &["a", "b c", "de", ""]),
            ("a *.rs ~ #x", &["a", "*.rs", "~", "#x"]),
        ] {
            assert_eq!(one(command).2.expect(command), split, "{command}");
        }
        for (command, why) in [
            ("a && b", "`&` needs a shell"),
            ("a \"$b\"", "`$` needs a shell"),
            ("a 'b", "a quote isn't closed"),
            ("a \\", "it ends in a backslash"),
            ("''", "it names no program"),
            ("x: !", "it names no program"),
        ] {
            let problem = one(command).2.expect_err(command);
            assert!(problem.contains(why), "{command}: {problem}");
        }
    }

    #[test]
    fn a_bang_runs_the_rest_in_a_shell() {
        let (name, command, run) = one("fmt: !cargo fmt --check && task x");
        assert_eq!((&*name, &*command), ("fmt", "!cargo fmt --check && task x"));
        let script = "cargo fmt --check && task x";
        assert_eq!(run.expect("words"), ["/bin/sh", "-c", script]);
    }

    #[test]
    fn an_empty_value_drops_those_before_and_a_command_is_listed_once() {
        let names = |values: &[&str]| -> Vec<String> {
            parsed(values).into_iter().map(|(name, ..)| name).collect()
        };
        assert_eq!(names(&["a", "b", "", "c", "d"]), ["c", "d"]);
        assert_eq!(names(&["a b", "c", "x: a b"]), ["c", "x"]);
    }
}
