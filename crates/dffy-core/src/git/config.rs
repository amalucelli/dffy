//! Settings in git's configuration that only the user may choose, as one
//! that names a program to run: whatever a checkout brings is left out.

use std::path::{Path, PathBuf};

use gix::bstr::BString;

use super::{Repo, Result};

/// What [`Repo::trusted_config`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedConfig {
    /// The setting's values, in the order `git config --get-all` lists
    /// them.
    pub values: Vec<BString>,
    /// The files whose values were left out, each once.
    pub left_out: Vec<PathBuf>,
}

impl Repo {
    /// The values of `key`, such as `dffy.check`, that git would use here,
    /// the system's, the user's and the repository's own config together.
    /// A file in a working tree of the repository is left out, however it
    /// came to be included, as a checkout of somebody's branch may change
    /// it, and so is every file that one includes. So is the config of a
    /// repository that another user owns.
    ///
    /// The files are read again on every call: a handle's own copy is from
    /// when it was opened.
    ///
    /// # Errors
    ///
    /// Outside git; an unreadable or malformed config.
    pub fn trusted_config(&self, key: &str) -> Result<TrustedConfig> {
        let opened = self.git()?;
        let options = opened.open_options().clone().open_path_as_is(true);
        let git = gix::open_opts(opened.git_dir(), options)?;
        let git_dirs = [git.git_dir(), git.common_dir()].map(real);
        let mut trees: Vec<PathBuf> = [opened.workdir(), git.main_repo()?.workdir()]
            .into_iter()
            .flatten()
            .map(real)
            .collect();
        for linked in git.worktrees()? {
            trees.push(real(&linked.base()?));
        }
        let in_tree = |path: &Path| {
            let within = |dirs: &[PathBuf]| dirs.iter().any(|dir| path.starts_with(dir));
            within(&trees) && !within(&git_dirs)
        };
        let (name, key) = key.split_once('.').unwrap_or((key, ""));
        let mut found = TrustedConfig::default();
        // How deep the file in a working tree is included that the section
        // is of, or that included what the section is of: what a file
        // includes comes right after the section that does.
        let mut tree = None;
        for section in git.config_snapshot().plumbing().sections() {
            let meta = section.meta();
            let path = meta.path.as_deref().map(real);
            tree = tree.filter(|level| meta.level > *level);
            if path.as_deref().is_some_and(in_tree) {
                tree = tree.or(Some(meta.level));
            }
            let header = section.header();
            if !header.name().eq_ignore_ascii_case(name.as_bytes())
                || header.subsection_name().is_some()
            {
                continue;
            }
            let values = section.values(key);
            if meta.trust == gix::sec::Trust::Full && tree.is_none() {
                found.values.extend(values);
            } else if let Some(path) = path.filter(|path| !found.left_out.contains(path))
                && !values.is_empty()
            {
                found.left_out.push(path);
            }
        }
        Ok(found)
    }
}

/// `path` with no symbolic link in it; as given when it isn't there.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}
