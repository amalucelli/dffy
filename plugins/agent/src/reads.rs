//! Which files an agent read during an ask, as its CLI reports its tools'
//! calls. A file counts once a call that shows its lines gave them: nothing
//! is said of one that was only searched or listed, or that a command may
//! have read, so there may be more.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path};

/// The most files an ask's answer names.
const MAX_FILES: usize = 50_000;

/// What an ask's agent read so far.
#[derive(Default)]
pub(crate) struct Reads {
    /// The files that calls not answered yet are to show, by the call's id.
    called: HashMap<String, String>,
    /// As the agent named them.
    shown: HashSet<String>,
}

impl Reads {
    /// The agent called its reading tool on `path`.
    pub(crate) fn called(&mut self, id: &str, path: &str) {
        self.called.insert(id.to_owned(), path.to_owned());
    }

    /// Call `id` was answered, with the file's lines unless it `failed`.
    pub(crate) fn answered(&mut self, id: &str, failed: bool) {
        if let Some(path) = self.called.remove(id).filter(|_| !failed) {
            self.show(path);
        }
    }

    /// The agent ran `command`, which succeeded.
    pub(crate) fn ran(&mut self, command: &str) {
        for path in printed(command) {
            self.show(path);
        }
    }

    fn show(&mut self, path: String) {
        if self.shown.len() < MAX_FILES {
            self.shown.insert(path);
        }
    }

    /// The files read that are in `dir`, where the agent ran, as paths in
    /// it, and those in the directory `beside`, by their whole paths there:
    /// each once, however the agent named it, and one behind a link by where
    /// that leads.
    pub(crate) fn files(&self, dir: &Path, beside: Option<&Path>) -> BTreeSet<String> {
        let Ok(dir) = dir.canonicalize() else {
            return BTreeSet::new();
        };
        let beside = beside.and_then(|of| Some((of, of.canonicalize().ok()?)));
        let file = |path: &String| {
            let path = dir.join(path).canonicalize().ok()?;
            path.is_file().then_some(())?;
            if let Ok(inside) = path.strip_prefix(&dir) {
                return Some(inside.to_str()?.to_owned());
            }
            let (named, whole) = beside.as_ref()?;
            let inside = path.strip_prefix(whole).ok()?;
            Some(named.join(inside).to_str()?.to_owned())
        };
        self.shown.iter().filter_map(file).collect()
    }
}

/// `path` as the agent's `read` tool takes it: some name a file `@<path>`.
pub(crate) fn without_at(path: &str) -> &str {
    path.strip_prefix('@').unwrap_or(path)
}

enum Token {
    Word(String),
    /// `|`.
    Pipe,
    /// `&&`, `;` or a line break.
    Then,
}

/// The files whose lines `command` printed, as it names them, given that it
/// succeeded: those of `cat`, `sed -n 1,9p`, `head`, `tail` and `nl`, alone
/// or piped from one to the next. None of a command that does anything else
/// the shell may do: it can't be told what that read.
fn printed(command: &str) -> Vec<String> {
    let script = match words(command).as_deref() {
        // As Codex reports every command, run by the user's shell.
        Some([shell, flag, script]) if is_shell(shell) && matches!(&**flag, "-c" | "-lc") => {
            script.clone()
        }
        _ => command.to_owned(),
    };
    let Some(tokens) = tokens(&script) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for statement in tokens.split(|t| matches!(t, Token::Then)) {
        if statement.is_empty() {
            continue;
        }
        let mut stages = (statement.split(|t| matches!(t, Token::Pipe))).map(|stage| {
            let word = |t: &Token| match t {
                Token::Word(word) => Some(word.clone()),
                Token::Pipe | Token::Then => None,
            };
            stage.iter().filter_map(word).collect::<Vec<String>>()
        });
        let first = stages.next().unwrap_or_default();
        match prints(&first) {
            Some(named) => {
                // What another program makes of the lines isn't the lines.
                if stages.all(|stage| prints(&stage).is_some_and(|files| files.is_empty())) {
                    files.extend(named);
                }
            }
            // Something else may change the directory or end the script.
            None if !looks(&first) => return Vec::new(),
            None => {}
        }
    }
    files
}

fn is_shell(program: &str) -> bool {
    let name = Path::new(program).components().next_back();
    matches!(name, Some(Component::Normal(name))
        if ["sh", "bash", "zsh", "dash"].iter().any(|shell| name == *shell))
}

/// Whether the command of `words` only looks for files or says something,
/// and changes nothing for the ones after it.
fn looks(words: &[String]) -> bool {
    let name = words.first().map_or("", String::as_str);
    ["echo", "find", "git", "grep", "ls", "pwd", "rg", "wc"].contains(&name)
}

/// The files whose lines the command of `words` prints, none when it prints
/// its input's; `None` when it isn't known to print lines.
fn prints(words: &[String]) -> Option<Vec<String>> {
    let (program, args) = words.split_first()?;
    let takes_value: &[&str] = match program.as_str() {
        "cat" => &[],
        "head" | "tail" => &["-n", "-c"],
        "nl" => &["-b", "-d", "-f", "-h", "-i", "-l", "-n", "-s", "-v", "-w"],
        "sed" => {
            let [quiet, script, files @ ..] = args else {
                return None;
            };
            return (quiet == "-n" && is_range(script)).then(|| files.to_vec());
        }
        _ => return None,
    };
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if takes_value.contains(&arg.as_str()) {
            args.next()?;
        } else if !arg.starts_with('-') {
            files.push(arg.clone());
        }
    }
    Some(files)
}

/// Whether `script` has sed print lines by their numbers: `1,9p`.
fn is_range(script: &str) -> bool {
    script.strip_suffix('p').is_some_and(|range| {
        let (first, last) = range.split_once(',').unwrap_or((range, range));
        let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        number(first) && (number(last) || last == "$")
    })
}

/// The words of `text` when it's one command of nothing else.
fn words(text: &str) -> Option<Vec<String>> {
    let word = |token| match token {
        Token::Word(word) => Some(word),
        Token::Pipe | Token::Then => None,
    };
    tokens(text)?.into_iter().map(word).collect()
}

/// `text` as a shell reads it; `None` when it holds what stands for
/// something else there, or what makes more than a list of pipelines.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let end = match c {
            ' ' | '\t' => None,
            '\n' | ';' => Some(Token::Then),
            '&' => {
                chars.next_if_eq(&'&')?;
                Some(Token::Then)
            }
            '|' => {
                if chars.peek() == Some(&'|') {
                    return None;
                }
                Some(Token::Pipe)
            }
            '\'' => {
                quoted(&mut chars, word.get_or_insert_default())?;
                continue;
            }
            '"' => {
                double_quoted(&mut chars, word.get_or_insert_default())?;
                continue;
            }
            '\\' => {
                word.get_or_insert_default().push(chars.next()?);
                continue;
            }
            '$' | '`' | '(' | ')' | '{' | '}' | '<' | '>' | '*' | '?' | '[' | ']' | '~' | '#'
            | '!' => return None,
            c => {
                word.get_or_insert_default().push(c);
                continue;
            }
        };
        out.extend(word.take().map(Token::Word));
        out.extend(end);
    }
    out.extend(word.map(Token::Word));
    Some(out)
}

/// The rest of a word in single quotes.
fn quoted(chars: &mut impl Iterator<Item = char>, word: &mut String) -> Option<()> {
    loop {
        match chars.next()? {
            '\'' => return Some(()),
            c => word.push(c),
        }
    }
}

/// The rest of a word in double quotes; `None` when it holds what the shell
/// puts something else for.
fn double_quoted(chars: &mut impl Iterator<Item = char>, word: &mut String) -> Option<()> {
    loop {
        match chars.next()? {
            '"' => return Some(()),
            '$' | '`' => return None,
            '\\' => match chars.next()? {
                c @ ('$' | '`' | '"' | '\\') => word.push(c),
                '\n' => {}
                c => word.extend(['\\', c]),
            },
            c => word.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_printed_the_files_it_names_and_nothing_else() {
        for (command, files) in [
            ("cat a.rs", &["a.rs"][..]),
            ("/bin/zsh -lc 'cat -n a.rs src/b.rs'", &["a.rs", "src/b.rs"]),
            (r#"bash -lc "sed -n '1,\$p' 'a b.rs'""#, &["a b.rs"]),
            // In two, as the checker of spelling has it for a word.
            (
                concat!("bash -lc 'nl -b", "a a.rs | sed -n 5,9p'"),
                &["a.rs"],
            ),
            ("nl -b a a.rs", &["a.rs"]),
            ("head -n 20 a.rs; tail -5 b.rs", &["a.rs", "b.rs"]),
            ("ls src && rg -n sum src && cat a.rs", &["a.rs"]),
            ("cat a\\ b.rs", &["a b.rs"]),
            // Only its count of lines, or the lines that match.
            ("cat a.rs | wc -l", &[]),
            ("cat a.rs | grep sum", &[]),
            ("rg -n sum a.rs", &[]),
            ("sed -n '/sum/p' a.rs", &[]),
            ("sed 's/a/b/' a.rs", &[]),
            // Where the files are, or whether it ran, isn't known.
            ("cd src && cat a.rs", &[]),
            ("cat a.rs || true", &[]),
            ("exit 0; cat a.rs", &[]),
            ("if false; then cat a.rs; fi", &[]),
            ("cat src/*.rs", &[]),
            ("cat $(ls)", &[]),
            ("bash -lc \"cat $HOME/a.rs\"", &[]),
            ("cat a.rs > b.rs", &[]),
            ("cat a.rs &", &[]),
            ("cat 'a.rs", &[]),
        ] {
            assert_eq!(printed(command), files, "{command}");
        }
    }
}
