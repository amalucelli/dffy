//! What a copy calls a repository's files. A path in a repository can hold
//! anything, and what's copied may be a stranger's: here it becomes one
//! inside the copy that no file system takes for another's, and that no
//! coding agent or search tool takes for its own configuration.

use std::collections::HashMap;

use dffy_core::bstr::{BStr, ByteSlice as _};

/// The most bytes in a folder's or a file's name, with room for what's
/// added to it, and in a path.
const MAX_NAME: usize = 200;
const MAX_PATH: usize = 600;

/// The most folders a file is in: removing a tree takes an open file for
/// each.
const MAX_DEPTH: usize = 48;

/// The most folders in a copy. Each file of a repository can be at the end
/// of a chain of its own.
const MAX_FOLDERS: usize = 30_000;

/// The names given so far, as paths in the copy.
pub(super) struct Names {
    /// The folders, by where they are in the copy and the repository's name
    /// for them.
    given: HashMap<(String, Vec<u8>), String>,
    /// Every path, as a file system that folds case has it, and the last
    /// number given to one that was taken.
    taken: HashMap<String, usize>,
    /// The folders, each after the one it's in.
    pub(super) folders: Vec<String>,
}

impl Names {
    /// No name given but `roots`, folders that the copy has anyway, each
    /// after the one it's in.
    pub(super) fn new(roots: &[&str]) -> Self {
        Self {
            given: HashMap::new(),
            taken: roots.iter().map(|root| (fold(root), 1)).collect(),
            folders: roots.iter().map(|&root| root.to_owned()).collect(),
        }
    }

    /// Where the file at `path` in the repository goes in the folder `root`
    /// of the copy, its name ending in `suffix`, or why it can't be there.
    /// No two calls give the same.
    pub(super) fn place(
        &mut self,
        root: &str,
        path: &BStr,
        suffix: &str,
    ) -> Result<String, &'static str> {
        let names: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
        if names.iter().any(|name| leads_out(name)) {
            return Err("its path isn't one a file can have");
        }
        if names.len() > MAX_DEPTH
            || path.len() > MAX_PATH
            || names.iter().any(|name| name.len() > MAX_NAME)
        {
            return Err("its path is too long");
        }
        let Some((name, folders)) = names.split_last() else {
            return Err("it has no path");
        };
        let mut at = root.to_owned();
        let mut above: &[u8] = b"";
        for &folder in folders {
            let key = (at.clone(), folder.to_vec());
            at = if let Some(given) = self.given.get(&key) {
                given.clone()
            } else if self.folders.len() >= MAX_FOLDERS {
                return Err("no room for its folder, as there are too many");
            } else {
                let made = self.free(&at, &tame(folder, above, ""), "");
                self.folders.push(made.clone());
                self.given.insert(key, made.clone());
                made
            };
            above = folder;
        }
        Ok(self.free(&at, &tame(name, above, ".txt"), suffix))
    }

    /// `name` and `suffix` in the folder `at`, numbered when that's taken.
    fn free(&mut self, at: &str, name: &str, suffix: &str) -> String {
        let within = |name: &str| match at {
            "" => format!("{name}{suffix}"),
            at => format!("{at}/{name}{suffix}"),
        };
        let first = within(name);
        let key = fold(&first);
        let Some(&last) = self.taken.get(&key) else {
            self.taken.insert(key, 1);
            return first;
        };
        let mut number = last;
        loop {
            number += 1;
            let path = within(&numbered(name, number));
            if !self.taken.contains_key(&fold(&path)) {
                self.taken.insert(fold(&path), 1);
                self.taken.insert(key, number);
                return path;
            }
        }
    }
}

/// `sum.rs` as `sum~2.rs`.
fn numbered(name: &str, number: usize) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem}~{number}.{extension}"),
        _ => format!("{name}~{number}"),
    }
}

/// `path` as every file system that doesn't tell cases apart has it.
fn fold(path: &str) -> String {
    path.to_uppercase().to_lowercase()
}

/// Whether the name leads elsewhere than into the folder it's in, or into
/// what git keeps for itself, however a file system reads it.
fn leads_out(name: &[u8]) -> bool {
    if matches!(name, b"" | b"." | b"..") || name.contains(&0) {
        return true;
    }
    let seen: String = (name.to_str_lossy().chars())
        .filter(|&c| !unseen(c))
        .collect();
    let seen = fold(&seen);
    let seen = seen.trim_end_matches(['.', ' ']);
    seen.is_empty() || seen == ".git" || seen == "git~1"
}

/// Whether `c` shows as nothing, or makes what's around it show as
/// something else.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// `name`, of something in the folder named `above`, as the copy has it:
/// one that would be obeyed is another, ending in `end`.
fn tame(name: &[u8], above: &[u8], end: &str) -> String {
    let seen: String = (name.to_str_lossy().chars())
        .map(|c| if unseen(c) { '_' } else { c })
        .collect();
    if !is_obeyed(&fold(&seen), &fold(&above.to_str_lossy())) {
        return seen;
    }
    let dot = if seen.starts_with('.') { "" } else { "." };
    format!("{OBEYED}{dot}{seen}{end}")
}

/// How the names start of what would be obeyed under its own.
pub(super) const OBEYED: &str = "text-of";

/// Whether a coding agent takes what's named `name` in a folder named
/// `above` for instructions or settings, or a search tool takes it for what
/// to leave out; both in lower case.
fn is_obeyed(name: &str, above: &str) -> bool {
    const NAMES: [&str; 47] = [
        ".agent",
        ".agents",
        ".aider.conf.yml",
        ".amazonq",
        ".amp",
        ".augment",
        ".augment-guidelines",
        ".claude",
        ".claude-plugin",
        ".claude.json",
        ".cline",
        ".clinerules",
        ".codex",
        ".codex-plugin",
        ".continue",
        ".continuerules",
        ".crush",
        ".crush.json",
        ".cursor",
        ".cursorrules",
        ".devin",
        ".factory",
        ".gemini",
        ".goose",
        ".goosehints",
        ".junie",
        ".kilocode",
        ".kiro",
        ".mcp.json",
        ".opencode",
        ".openhands",
        ".pi",
        ".qwen",
        ".roo",
        ".roorules",
        ".rovodev",
        ".rules",
        ".trae",
        ".windsurf",
        ".windsurfrules",
        "copilot-instructions.md",
        "crush.json",
        "opencode.json",
        "opencode.jsonc",
        "skill.md",
        "warp.md",
        "mcp.json",
    ];
    // `CLAUDE.md`, and as some read their own beside it, `CLAUDE.local.md`
    // and `AGENTS.override.md`: any `<stem>.<word>.md` is renamed, as
    // renaming a file that's nothing costs less than missing one.
    let guide = (name.strip_suffix(".md"))
        .map(|stem| stem.split_once('.').map_or(stem, |(stem, _)| stem))
        .is_some_and(|stem| GUIDES.contains(&stem));
    // GitHub Copilot's, in a folder that has others' files too.
    let copilot = above == ".github"
        && [
            "agents",
            "chatmodes",
            "hooks",
            "instructions",
            "prompts",
            "skills",
        ]
        .contains(&name);
    // Beside the names known, any that a tool may yet read the same way:
    // renaming a file that's nothing costs less than missing one.
    let hides = HIDES.contains(&name) || (name.starts_with('.') && name.ends_with("ignore"));
    NAMES.contains(&name)
        || guide
        || copilot
        || hides
        || [".mdc", ".instructions.md", ".prompt.md", ".chatmode.md"]
            .iter()
            .any(|end| name.ends_with(end))
}

/// The stems of the Markdown files of instructions that each coding agent
/// reads by its own name for them, in lower case: more of them than any one
/// reads, as missing one lets a change steer an agent.
const GUIDES: [&str; 12] = [
    "agent",
    "agents",
    "claude",
    "codex",
    "conventions",
    "copilot",
    "crush",
    "gemini",
    "junie",
    "opencode",
    "qwen",
    "replit",
];

/// What each tool that searches files, or an agent, reads for what to leave
/// out, by its own name for it.
const HIDES: [&str; 22] = [
    ".agignore",
    ".aiderignore",
    ".aiexclude",
    ".augmentignore",
    ".clineignore",
    ".codeiumignore",
    ".continueignore",
    ".copilotignore",
    ".cursorignore",
    ".cursorindexingignore",
    ".fdignore",
    ".geminiignore",
    ".gitignore",
    ".hgignore",
    ".ignore",
    ".kiloignore",
    ".kilocodeignore",
    ".qwenignore",
    ".rgignore",
    ".rooignore",
    ".windsurfignore",
    ".codexignore",
];

/// The folders of `path`, the nearest first, up to the repository's own.
pub(super) fn above(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    let folder = |path: &[u8]| path.rfind_byte(b'/').unwrap_or(0);
    let mut at = Some(&path[..folder(path)]);
    std::iter::from_fn(move || {
        let found = at?;
        at = (!found.is_empty()).then(|| &found[..folder(found)]);
        Some(found)
    })
}

/// Whether nothing in `paths` is taken for another by a file system that
/// folds case.
#[cfg(test)]
pub(super) fn distinct<'a>(paths: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = std::collections::HashSet::new();
    paths.into_iter().all(|path| seen.insert(fold(path)))
}
