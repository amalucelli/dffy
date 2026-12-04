//! `dffy rex`: dffy's actions in the command palette of the Rex terminal.
//! Rex reads one Lua config file, init.lua. `install` writes the actions,
//! [`LUA`], to a file of their own beside it, `plugins/dffy/init.lua`, and
//! adds a block to init.lua, between [`START`] and [`END`], that loads them
//! with this dffy's path, as Rex runs commands with its server's PATH, which
//! may not have dffy, and with the review plugin's command and nouns when
//! one describes itself. That block and `plugins/dffy/init.lua` are all dffy
//! changes.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};

use crate::agents::short;
use crate::cli::RexAction;
use crate::plugin::review::Naming;
use crate::{Ctx, Error};

/// The actions, which `install` writes to `plugins/dffy/init.lua`.
const LUA: &str = include_str!("rex.lua");

const START: &str = "-- >>> dffy >>>";
const END: &str = "-- <<< dffy <<<";

/// Rex's config file and the actions' file beside it.
struct Files {
    init: PathBuf,
    plugin: PathBuf,
}

impl Files {
    /// Where Rex reads its config: `REX_CONFIG`, else `rex/init.lua` in the
    /// config directory.
    fn find() -> Result<Self, Error> {
        let init = match std::env::var_os("REX_CONFIG").filter(|p| !p.is_empty()) {
            // Whole, as Rex reads the block's path from its own directory.
            Some(path) => std::path::absolute(path)
                .map_err(|e| Error::fatal(format!("can't find REX_CONFIG's whole path: {e}")))?,
            None => crate::config::config_dir()
                .ok_or_else(|| {
                    Error::fatal("neither REX_CONFIG nor HOME is set, so Rex's config isn't found")
                })?
                .with_file_name("rex")
                .join("init.lua"),
        };
        let plugin = init.with_file_name("plugins/dffy/init.lua");
        Ok(Self { init, plugin })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// What this dffy writes.
    Current,
    /// Another dffy's, or edited since.
    Outdated,
    Missing,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Outdated => "outdated",
            Self::Missing => "missing",
        }
    }
}

/// What the two files hold now.
struct Found {
    init: Option<String>,
    /// Where dffy's block is in `init`.
    block: Option<Range<usize>>,
    plugin: Option<String>,
}

impl Found {
    fn read(files: &Files) -> Result<Self, Error> {
        let init = read(&files.init)?;
        let block = match &init {
            Some(text) => find_block(text)
                .map_err(|why| Error::fatal(format!("{} {why}", short_path(&files.init))))?,
            None => None,
        };
        let plugin = read(&files.plugin)?;
        Ok(Self {
            init,
            block,
            plugin,
        })
    }

    fn plugin_state(&self) -> State {
        match &self.plugin {
            Some(text) if text == LUA => State::Current,
            Some(_) => State::Outdated,
            None => State::Missing,
        }
    }

    /// Whether init.lua holds `wanted`, the block this dffy writes.
    fn block_state(&self, wanted: &str) -> State {
        match (&self.init, &self.block) {
            (Some(text), Some(at)) if text[at.clone()] == *wanted => State::Current,
            (Some(_), Some(_)) => State::Outdated,
            _ => State::Missing,
        }
    }

    /// init.lua with `wanted` in place of dffy's block, or after the rest.
    fn with_block(&self, wanted: &str) -> String {
        let text = self.init.as_deref().unwrap_or_default();
        match &self.block {
            Some(at) => format!("{}{wanted}{}", &text[..at.start], &text[at.end..]),
            None if text.is_empty() || text.ends_with('\n') => format!("{text}{wanted}"),
            None => format!("{text}\n{wanted}"),
        }
    }

    /// init.lua without dffy's block.
    fn without_block(&self) -> Option<String> {
        let (text, at) = (self.init.as_deref()?, self.block.as_ref()?);
        Some(format!("{}{}", &text[..at.start], &text[at.end..]))
    }

    /// Puts both files back as they were.
    fn restore(&self, files: &Files) {
        // Best effort: this runs on the way out of a failure, which is
        // what gets reported.
        match &self.init {
            Some(text) => std::fs::write(&files.init, text).ok(),
            None => std::fs::remove_file(&files.init).ok(),
        };
        match &self.plugin {
            Some(text) => std::fs::write(&files.plugin, text).ok(),
            None => remove_plugin(&files.plugin).ok(),
        };
    }
}

/// The block this dffy writes. The review plugin is described for it, and
/// one that can't be adds no action.
fn wanted(files: &Files, ctx: &Ctx) -> Result<String, Error> {
    let bin = std::env::current_exe()
        .map_err(|e| Error::fatal(format!("can't find this dffy's path: {e}")))?;
    block(&files.plugin, &bin, ctx.described().map(|d| &d.naming))
}

/// The block that loads `plugin`, running `bin` for dffy, with an action
/// for `review`'s command.
fn block(plugin: &Path, bin: &Path, review: Option<&Naming>) -> Result<String, Error> {
    let mut options = format!("bin = {}", lua_string(utf8(bin)?));
    if let Some(naming) = review {
        let _ = write!(
            options,
            ", review = {{ command = {}, title = {} }}",
            lua_string(&naming.command),
            lua_string(&title(&naming.nouns))
        );
    }
    Ok(format!(
        "{START}\n-- Managed by `dffy rex install`; `dffy rex remove` takes it out.\n\
         dofile({}).setup({{ {options} }})\n{END}\n",
        lua_string(utf8(plugin)?)
    ))
}

fn utf8(path: &Path) -> Result<&str, Error> {
    path.to_str()
        .ok_or_else(|| Error::fatal(format!("{} isn't UTF-8", path.display())))
}

/// `nouns` as a title: `pull requests` as `Pull Requests`.
fn title(nouns: &str) -> String {
    let words: Vec<String> = nouns
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
        .collect();
    words.join(" ")
}

/// `text` as a Lua string literal.
fn lua_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            // Three digits always, so a digit after it isn't read as part
            // of the escape.
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\{:03}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where dffy's block is in `text`: from its first line through its last
/// line's newline.
fn find_block(text: &str) -> Result<Option<Range<usize>>, &'static str> {
    let mut start = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let marker = line.trim_end();
        if start.is_none() && marker == START {
            start = Some(at);
        } else if let Some(start) = start.filter(|_| marker == END) {
            return Ok(Some(start..at + line.len()));
        }
        at += line.len();
    }
    match start {
        Some(_) => Err("has the line that starts dffy's block but not the one that ends it"),
        None => Ok(None),
    }
}

/// `path`'s text, or `None` when there's no file.
fn read(path: &Path) -> Result<Option<String>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::fatal(format!("can't read {}: {e}", path.display()))),
    }
}

/// Writes `text` to `path`. Not a rename: it would turn a linked file, as
/// dotfiles keep them, into one of its own.
fn write(path: &Path, text: &str) -> Result<(), Error> {
    match path.parent() {
        Some(dir) => std::fs::create_dir_all(dir),
        None => Ok(()),
    }
    .and_then(|()| std::fs::write(path, text))
    .map_err(|e| Error::fatal(format!("can't write {}: {e}", path.display())))
}

/// Removes the actions' file, and `plugins/dffy/` and `plugins/` when
/// that leaves them empty.
fn remove_plugin(plugin: &Path) -> io::Result<()> {
    match std::fs::remove_file(plugin) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for dir in plugin.ancestors().skip(1).take(2) {
        std::fs::remove_dir(dir).ok();
    }
    Ok(())
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn short_path(path: &Path) -> String {
    short(path, home().as_deref())
}

/// Runs Rex's CLI with `args`.
fn rex(args: &[&std::ffi::OsStr]) -> io::Result<Output> {
    Command::new(crate::terminal::rex(|name| std::env::var_os(name)))
        .args(args)
        .stdin(Stdio::null())
        .output()
}

/// What a run of `rex` printed, both streams.
fn said(out: &Output) -> String {
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    text.trim_end().to_owned()
}

/// The errors a failed `rex config check --json` found, a line each, or
/// all it printed when that isn't its report.
fn check_errors(out: &Output) -> String {
    let errors: Vec<String> = crate::plugin::json::parse(&out.stdout)
        .ok()
        .and_then(|report| {
            let diagnostics = report.get("diagnostics")?.as_array()?;
            Some(
                diagnostics
                    .iter()
                    .filter(|d| d.get("severity").and_then(|s| s.as_str()) == Some("error"))
                    .filter_map(|d| {
                        let message = d.get("message")?.as_str()?;
                        Some(match d.get("source").and_then(|s| s.as_str()) {
                            Some(source) => format!("{source}: {message}"),
                            None => message.to_owned(),
                        })
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    if errors.is_empty() {
        said(out)
    } else {
        errors.join("\n")
    }
}

/// The line to print when Rex hasn't read the change.
const NOT_FOUND: &str = "rex wasn't found: run rex config reload to load the change";

/// Asks Rex to read its config again; on failure, the lines that say why.
fn reload() -> Result<(), String> {
    match rex(&["config".as_ref(), "reload".as_ref()]) {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!(
            "rex config reload failed, so Rex hasn't loaded the change:\n{}",
            crate::render::escape_lines(&said(&out))
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(NOT_FOUND.to_owned()),
        Err(e) => Err(format!(
            "can't run rex, so Rex hasn't loaded the change: {e}"
        )),
    }
}

/// `dffy rex`.
pub(crate) fn run(action: RexAction, ctx: &Ctx) -> Result<ExitCode, Error> {
    let files = Files::find()?;
    let found = Found::read(&files)?;
    match action {
        RexAction::Status => {
            let wanted = wanted(&files, ctx)?;
            let states = [found.plugin_state(), found.block_state(&wanted)];
            print(&mut io::stdout().lock(), &files, states.map(State::name))?;
            Ok(ExitCode::SUCCESS)
        }
        RexAction::Install => install(&files, &found, &wanted(&files, ctx)?),
        RexAction::Remove => remove(&files, &found),
    }
}

/// Takes out what `found` holds, without asking what install would write,
/// so it works whatever became of this dffy or the review plugin.
fn remove(files: &Files, found: &Found) -> Result<ExitCode, Error> {
    if let Some(text) = found.without_block() {
        write(&files.init, &text)?;
    }
    remove_plugin(&files.plugin)
        .map_err(|e| Error::fatal(format!("can't remove {}: {e}", files.plugin.display())))?;
    let removed = |there: bool| if there { "removed" } else { "missing" };
    let done = [
        removed(found.plugin.is_some()),
        removed(found.block.is_some()),
    ];
    let mut out = io::stdout().lock();
    print(&mut out, files, done)?;
    if done != ["missing"; 2] {
        match reload() {
            Ok(()) => writeln!(out, "reloaded  Rex's config")?,
            Err(why) => writeln!(out, "{why}")?,
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A line for each file: `words`, what it is to it.
fn print(out: &mut impl io::Write, files: &Files, words: [&str; 2]) -> io::Result<()> {
    let [plugin, block] = words;
    writeln!(
        out,
        "{plugin:<9} {}  the actions",
        short_path(&files.plugin)
    )?;
    writeln!(
        out,
        "{block:<9} {}  the block that loads them",
        short_path(&files.init)
    )
}

/// Writes what's missing or outdated, then has `rex config check` read
/// init.lua, putting both files back if it finds an error, and reloads Rex.
fn install(files: &Files, found: &Found, wanted: &str) -> Result<ExitCode, Error> {
    let plugin = match found.plugin_state() {
        State::Current => "current",
        State::Outdated => "updated",
        State::Missing => "created",
    };
    let block = match found.block_state(wanted) {
        State::Current => "current",
        State::Outdated => "updated",
        State::Missing => "added",
    };
    let written = if plugin == "current" {
        Ok(())
    } else {
        write(&files.plugin, LUA)
    }
    .and_then(|()| {
        if block == "current" {
            Ok(())
        } else {
            write(&files.init, &found.with_block(wanted))
        }
    });
    if let Err(e) = written {
        found.restore(files);
        return Err(e);
    }
    let mut out = io::stdout().lock();
    let args = ["config", "check", "--json"].map(AsRef::as_ref);
    match rex(&[&args[..], &[files.init.as_os_str()]].concat()) {
        Ok(check) if check.status.success() => {
            print(&mut out, files, [plugin, block])?;
            match reload() {
                Ok(()) => writeln!(
                    out,
                    "reloaded  Rex's config: search \"Dffy\" in its command palette"
                )?,
                Err(why) => writeln!(out, "{why}")?,
            }
        }
        Ok(check) => {
            found.restore(files);
            return Err(Error::fatal(format!(
                "rex config check failed, so {} and {} are as they were:\n{}",
                short_path(&files.init),
                short_path(&files.plugin),
                check_errors(&check)
            )));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            print(&mut out, files, [plugin, block])?;
            writeln!(out, "{NOT_FOUND}")?;
        }
        Err(e) => {
            found.restore(files);
            return Err(Error::fatal(format!(
                "can't run rex config check, so {} and {} are as they were: {e}",
                short_path(&files.init),
                short_path(&files.plugin)
            )));
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lua reads the paths and the plugin's words back as they are,
    /// whatever they hold.
    #[test]
    fn text_is_quoted_for_lua() {
        let quoted = lua_string("/Users/a \"b\"/c\\d/\n1");
        assert_eq!(quoted, r#""/Users/a \"b\"/c\\d/\0101""#);
    }

    /// A block left without its end line is refused rather than taken to
    /// run to the end of the file.
    #[test]
    fn a_block_is_found_by_its_two_lines() {
        let text = format!("a\n{START}\nb\n{END}\nc\n");
        assert_eq!(find_block(&text), Ok(Some(2..text.len() - 2)));
        assert_eq!(find_block("a\n"), Ok(None));
        assert!(find_block(&format!("{START}\nb\n")).is_err());
    }
}
