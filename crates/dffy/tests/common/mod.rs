//! What the binary's end-to-end tests share: an environment with nothing of
//! the user's. dffy runs what it finds on PATH, and an agent found there
//! costs its user money.
#![allow(
    dead_code,
    clippy::expect_used,
    reason = "each test binary has a copy, and uses some of it"
)]

use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

/// Where the tools are that the tests' programs may run, and no others.
pub(crate) const TOOLS: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/tools");

/// A home directory with nothing in it.
pub(crate) const HOME: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/home");

const NAMES: [&str; 30] = [
    "awk", "basename", "cat", "chmod", "cp", "cut", "dirname", "env", "false", "git", "grep",
    "head", "id", "kill", "ls", "mkdir", "mktemp", "mv", "ps", "rm", "sed", "seq", "sh", "sleep",
    "sort", "tail", "touch", "tr", "uname", "yes",
];

/// [`TOOLS`] and [`HOME`], there.
pub(crate) fn prepare() {
    for dir in [TOOLS, HOME] {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    for name in NAMES {
        let mut found = ["/usr/bin", "/bin"].map(|dir| Path::new(dir).join(name));
        found.sort_by_key(|path| !path.exists());
        // Another test may have made it meanwhile.
        symlink(&found[0], Path::new(TOOLS).join(name)).ok();
    }
}

/// dffy, with nothing of the user's environment.
pub(crate) fn dffy() -> Command {
    dffy_at(Path::new(env!("CARGO_BIN_EXE_dffy")))
}

/// [`dffy`], run as `program`, a link to it or a copy.
pub(crate) fn dffy_at(program: &Path) -> Command {
    prepare();
    let mut command = Command::new(program);
    command.env_clear().env("PATH", TOOLS).env("HOME", HOME);
    command
}
