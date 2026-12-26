//! Turning `git diff`-style arguments into the two sides to compare.

use gix::bstr::{BStr, ByteSlice};
use gix::revision::plumbing::Spec;

use super::{Error, Head, ObjectId, Repo, Result, Snapshot, WhichCheckpoint};

/// The two sides of a diff, with revisions resolved to trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffSpec {
    /// Everything not committed: `head` (`HEAD`'s tree, or the empty tree
    /// before the first commit) against the working tree, as `git diff HEAD`,
    /// plus untracked files. Each change carries its
    /// [`Staging`](super::Staging).
    Uncommitted {
        /// A tree id, not a commit's.
        head: ObjectId,
    },
    /// `git diff`: the index against the working tree, plus untracked files
    /// when `untracked` is set (git itself never shows those in a diff).
    IndexToWorktree {
        /// Report untracked, unignored files as [`Status::Untracked`](super::Status::Untracked).
        untracked: bool,
    },
    /// `git diff --cached [<rev>]`.
    TreeToIndex {
        /// The old side's tree.
        tree: ObjectId,
    },
    /// `git diff <rev>`.
    TreeToWorktree {
        /// The old side's tree.
        tree: ObjectId,
    },
    /// `git diff <a> <b>`, `a..b`, `a...b`, and `show`.
    TreeToTree {
        /// The old side's tree; for `a...b`, the merge base's.
        old: ObjectId,
        /// The new side's tree.
        new: ObjectId,
    },
    /// Two files or directories outside git, as the handle from
    /// [`Repo::compare`] holds them; no other handle lists anything for it.
    Paths,
    /// What changed since a checkpoint ([`Repo::take_checkpoint`]): its
    /// tree against the working tree as [`DiffSpec::Uncommitted`] sees it,
    /// untracked files included, staged or not alike. A file untracked
    /// both then and now is compared with its checkpointed content; one
    /// untracked only now is [`Status::Untracked`](super::Status::Untracked).
    /// Nested repositories aren't in a checkpoint and aren't listed.
    Checkpoint {
        /// The checkpoint's tree.
        tree: ObjectId,
    },
}

impl DiffSpec {
    /// The old and new sides as snapshots of the repository, swapped when
    /// `reverse` (`-R`), as [`FileChange::reversed`](super::FileChange::reversed)
    /// swaps a change's. `None` for [`DiffSpec::Paths`], whose sides are
    /// outside git.
    #[must_use]
    pub fn snapshots(&self, reverse: bool) -> Option<[Snapshot; 2]> {
        let mut sides = match *self {
            Self::Uncommitted { head: tree }
            | Self::TreeToWorktree { tree }
            | Self::Checkpoint { tree } => [Snapshot::Tree(tree), Snapshot::Worktree],
            Self::IndexToWorktree { .. } => [Snapshot::Index, Snapshot::Worktree],
            Self::TreeToIndex { tree } => [Snapshot::Tree(tree), Snapshot::Index],
            Self::TreeToTree { old, new } => [Snapshot::Tree(old), Snapshot::Tree(new)],
            Self::Paths => return None,
        };
        if reverse {
            sides.reverse();
        }
        Some(sides)
    }

    /// The diff between two snapshots, and whether its changes are to be
    /// [reversed](super::FileChange::reversed) to run from the first to the
    /// second; `None` when neither way round is one git diffs (two working
    /// trees). A tree against the working tree is [`DiffSpec::Uncommitted`],
    /// untracked files included, as the index against the working tree
    /// includes them: everything that differs between the two.
    #[must_use]
    pub fn between(snapshots: [Snapshot; 2]) -> Option<(Self, bool)> {
        let spec = |[old, new]: [Snapshot; 2]| match (old, new) {
            (Snapshot::Tree(old), Snapshot::Tree(new)) => Some(Self::TreeToTree { old, new }),
            (Snapshot::Tree(tree), Snapshot::Index) => Some(Self::TreeToIndex { tree }),
            (Snapshot::Tree(head), Snapshot::Worktree) => Some(Self::Uncommitted { head }),
            (Snapshot::Index, Snapshot::Worktree) => {
                Some(Self::IndexToWorktree { untracked: true })
            }
            _ => None,
        };
        let [old, new] = snapshots;
        (spec(snapshots).map(|s| (s, false))).or_else(|| spec([new, old]).map(|s| (s, true)))
    }
}

/// `git diff` arguments as typed, kept to resolve them again once refs move.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Revisions {
    /// Revisions or ranges (`a..b`, `a...b`) as typed; [`Repo::resolve`]
    /// says which shapes it takes.
    pub revs: Vec<String>,
    /// `--staged`/`--cached`: the new side is the index.
    pub staged: bool,
    /// The index against the working tree, exactly `git diff` without
    /// arguments; takes no revisions.
    pub unstaged: bool,
    /// `--merge-base`: the old side is the merge base of the revision and
    /// `HEAD` (or of the two revisions).
    pub merge_base: bool,
    /// `--since-checkpoint`: the checkpoint's tree against the working
    /// tree ([`DiffSpec::Checkpoint`]); takes nothing else. Resolved again
    /// on each rescan, so [`WhichCheckpoint::Latest`] follows new ones.
    pub since_checkpoint: Option<WhichCheckpoint>,
}

/// The commits of a diff's two sides, as [`Repo::ends`] finds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ends {
    /// The commit the new side's history has in common with the old one:
    /// the old side's own, unless the two went apart since. `None` before
    /// the first commit.
    pub base: Option<ObjectId>,
    /// The new side's; `None` when that's the index or the working tree.
    pub head: Option<ObjectId>,
}

impl Repo {
    /// The commits that `r` names, where [`Repo::resolve_revisions`] gives
    /// their trees. Since a checkpoint, the base is the checkpoint's own
    /// commit.
    ///
    /// # Errors
    ///
    /// As [`Repo::resolve_revisions`]; also when a side is a tree that's no
    /// commit's, and [`Error::NoMergeBase`] for sides with no commit in
    /// common.
    pub fn ends(&self, r: &Revisions) -> Result<Ends> {
        if let Some(which) = r.since_checkpoint {
            return Ok(Ends {
                base: Some(self.checkpoint(which)?.commit),
                head: None,
            });
        }
        let unsupported = |rev: &str| {
            Err(Error::UnsupportedRevision {
                rev: rev.to_owned(),
                reason: "not a single revision or range",
            })
        };
        let commit = |id| -> Result<_> { Ok(self.git()?.find_object(id)?.peel_to_commit()?) };
        let revs: Vec<&str> = r.revs.iter().map(String::as_str).collect();
        let (old, new) = match revs[..] {
            [] => (None, None),
            [rev] => match self.rev(rev)? {
                Spec::Include(id) => (Some(id), None),
                Spec::Range { from, to } => (Some(from), Some(to)),
                Spec::Merge { theirs, ours } => (Some(theirs), Some(ours)),
                Spec::ExcludeParents(id) => {
                    let head = commit(id)?;
                    return Ok(Ends {
                        base: head.parent_ids().next().map(gix::Id::detach),
                        head: Some(head.id),
                    });
                }
                Spec::Exclude(_) | Spec::IncludeOnlyParents(_) => return unsupported(rev),
            },
            [a, b] => match (self.rev(a)?, self.rev(b)?) {
                (Spec::Include(a), Spec::Include(b)) => (Some(a), Some(b)),
                _ => return unsupported(b),
            },
            [.., last] => return unsupported(last),
        };
        let tip = match (new, self.head()?) {
            (Some(new), _) => Some(new),
            (None, Head::Unborn(_)) => None,
            (None, _) => Some(self.head_commit()?),
        };
        Ok(Ends {
            base: match (old, tip) {
                (Some(old), Some(tip)) => Some(self.merge_base(old, tip)?),
                (Some(one), None) | (None, Some(one)) => Some(commit(one)?.id),
                (None, None) => None,
            },
            head: new
                .map(|id| commit(id).map(|commit| commit.id))
                .transpose()?,
        })
    }

    /// When commit `id` was made, in seconds since 1970: its committer's
    /// time, which a rebase or an amend sets anew.
    ///
    /// # Errors
    ///
    /// When `id` is missing or not a commit; outside git.
    pub fn commit_time(&self, id: ObjectId) -> Result<i64> {
        let commit = self.git()?.find_object(id)?.peel_to_commit()?;
        Ok(commit.time()?.seconds)
    }

    /// [`Repo::resolve`] for arguments kept as [`Revisions`].
    ///
    /// # Errors
    ///
    /// As [`Repo::resolve`]; [`Error::UnsupportedRevision`] for `unstaged`
    /// with revisions, `staged` or `merge_base`.
    pub fn resolve_revisions(&self, r: &Revisions) -> Result<DiffSpec> {
        if let Some(which) = r.since_checkpoint {
            if !r.revs.is_empty() || r.staged || r.unstaged || r.merge_base {
                return Err(Error::UnsupportedRevision {
                    rev: r.revs.first().cloned().unwrap_or_default(),
                    reason: "--since-checkpoint compares a checkpoint with the working tree; \
                             it takes no revisions, --staged, --unstaged or --merge-base",
                });
            }
            return Ok(DiffSpec::Checkpoint {
                tree: self.checkpoint(which)?.tree,
            });
        }
        if r.unstaged {
            return match r.revs.first() {
                None if !r.staged && !r.merge_base => {
                    Ok(DiffSpec::IndexToWorktree { untracked: false })
                }
                rev => Err(Error::UnsupportedRevision {
                    rev: rev.cloned().unwrap_or_default(),
                    reason: "--unstaged compares the index with the working tree; \
                             it takes no revisions, --staged or --merge-base",
                }),
            };
        }
        let revs: Vec<&str> = r.revs.iter().map(String::as_str).collect();
        self.resolve(&revs, r.staged, r.merge_base)
    }

    /// Resolves `git diff` arguments with git's semantics, except that no
    /// arguments mean everything uncommitted rather than the index against
    /// the working tree:
    ///
    /// | revs | `staged` | result |
    /// |---|---|---|
    /// | none | no | [`DiffSpec::Uncommitted`] |
    /// | none | yes | `HEAD` vs index |
    /// | `X` | no | `X` vs worktree |
    /// | `X` | yes | `X` vs index |
    /// | `X Y`, `X..Y` | no | `X` vs `Y` |
    /// | `X...Y` | no | merge-base of `X` and `Y` vs `Y` |
    /// | `X^!` | no | first parent of `X` vs `X` |
    ///
    /// An empty side of a range means `HEAD`. `merge_base` is `--merge-base`:
    /// with one rev the old side becomes the merge base of it and `HEAD`, with
    /// two the merge base of both. An unborn `HEAD` reads as the empty tree.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRevision`] with a suggestion for names that don't
    /// resolve, [`Error::UnsupportedRevision`] for argument shapes git would
    /// reject or that need a combined diff, [`Error::NoMergeBase`].
    pub fn resolve(&self, revs: &[&str], staged: bool, merge_base: bool) -> Result<DiffSpec> {
        let unsupported = |rev: &str, reason| {
            Err(Error::UnsupportedRevision {
                rev: rev.to_owned(),
                reason,
            })
        };
        match revs {
            [] if merge_base => unsupported("", "--merge-base needs a revision"),
            [] if staged => Ok(DiffSpec::TreeToIndex {
                tree: self.head_tree()?,
            }),
            [] => Ok(DiffSpec::Uncommitted {
                head: self.head_tree()?,
            }),
            [rev] => match self.rev(rev)? {
                Spec::Include(id) => {
                    let base = if merge_base {
                        self.merge_base(id, self.head_commit()?)?
                    } else {
                        id
                    };
                    let tree = self.tree_of(base)?;
                    Ok(if staged {
                        DiffSpec::TreeToIndex { tree }
                    } else {
                        DiffSpec::TreeToWorktree { tree }
                    })
                }
                _ if staged || merge_base => unsupported(
                    rev,
                    "ranges can't be combined with --staged or --merge-base",
                ),
                Spec::Range { from, to } => Ok(DiffSpec::TreeToTree {
                    old: self.tree_of(from)?,
                    new: self.tree_of(to)?,
                }),
                Spec::Merge { theirs, ours } => Ok(DiffSpec::TreeToTree {
                    old: self.tree_of(self.merge_base(theirs, ours)?)?,
                    new: self.tree_of(ours)?,
                }),
                Spec::ExcludeParents(id) => self.against_parent(id),
                Spec::Exclude(_) | Spec::IncludeOnlyParents(_) => {
                    unsupported(rev, "not a single revision or range")
                }
            },
            [a, b] if !staged => {
                let (Spec::Include(x), Spec::Include(y)) = (self.rev(a)?, self.rev(b)?) else {
                    return unsupported(b, "two revisions must each name a single commit or tree");
                };
                let old = if merge_base {
                    self.merge_base(x, y)?
                } else {
                    x
                };
                Ok(DiffSpec::TreeToTree {
                    old: self.tree_of(old)?,
                    new: self.tree_of(y)?,
                })
            }
            [_, b] => unsupported(b, "--staged takes at most one revision"),
            [.., last] => unsupported(last, "combined diffs of more than two revisions"),
        }
    }

    /// Resolves `dffy show <rev>`: the commit against its first parent, or
    /// against the empty tree for a root commit. Returns the commit id too, for
    /// the header.
    ///
    /// # Errors
    ///
    /// As [`Repo::resolve`]; also when `rev` isn't a commit.
    pub fn resolve_show(&self, rev: &str) -> Result<(ObjectId, DiffSpec)> {
        match self.rev(rev)? {
            Spec::Include(id) => {
                let commit = self.git()?.find_object(id)?.peel_to_commit()?.id;
                Ok((commit, self.against_parent(commit)?))
            }
            _ => Err(Error::UnsupportedRevision {
                rev: rev.to_owned(),
                reason: "show takes a single revision",
            }),
        }
    }

    /// Whether `rev` names a single object, as `git rev-parse --verify`
    /// would accept it. Always false for paths compared outside git.
    #[must_use]
    pub fn is_revision(&self, rev: &str) -> bool {
        self.git()
            .is_ok_and(|repo| repo.rev_parse_single(BStr::new(rev)).is_ok())
    }

    fn against_parent(&self, id: ObjectId) -> Result<DiffSpec> {
        let commit = self.git()?.find_object(id)?.peel_to_commit()?;
        let old = match commit.parent_ids().next() {
            Some(parent) => self.tree_of(parent.detach())?,
            None => ObjectId::empty_tree(self.git()?.object_hash()),
        };
        Ok(DiffSpec::TreeToTree {
            old,
            new: commit.tree_id()?.detach(),
        })
    }

    fn rev(&self, rev: &str) -> Result<Spec> {
        match self.git()?.rev_parse(rev) {
            Ok(spec) => Ok(spec.detach()),
            Err(source) => Err(Error::UnknownRevision {
                rev: rev.to_owned(),
                suggestion: self.suggest(rev),
                source,
            }),
        }
    }

    fn tree_of(&self, id: ObjectId) -> Result<ObjectId> {
        Ok(self.git()?.find_object(id)?.peel_to_tree()?.id)
    }

    /// `HEAD`'s tree, or the empty tree before the first commit.
    ///
    /// # Errors
    ///
    /// An unreadable `HEAD` or tree; outside git.
    pub fn head_tree(&self) -> Result<ObjectId> {
        Ok(self.git()?.head_tree_id_or_empty()?.detach())
    }

    fn head_commit(&self) -> Result<ObjectId> {
        Ok(self.git()?.head_id()?.detach())
    }

    /// Whether commit `ancestor` is commit `of` or one of its ancestors.
    /// `false` for a commit that isn't in the repository.
    ///
    /// # Errors
    ///
    /// History that can't be read.
    pub fn is_ancestor(&self, ancestor: ObjectId, of: ObjectId) -> Result<bool> {
        let git = self.git()?;
        if !git.has_object(ancestor) || !git.has_object(of) {
            return Ok(false);
        }
        match self.merge_base(ancestor, of) {
            Ok(base) => Ok(base == ancestor),
            Err(Error::NoMergeBase(..)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The commit that `a` and `b` both come from, the nearest.
    ///
    /// # Errors
    ///
    /// [`Error::NoMergeBase`] when they share none; one that isn't a commit
    /// in the repository; history that can't be read.
    pub fn merge_base(&self, a: ObjectId, b: ObjectId) -> Result<ObjectId> {
        let a = self.git()?.find_object(a)?.peel_to_commit()?.id;
        let b = self.git()?.find_object(b)?.peel_to_commit()?.id;
        match self.git()?.merge_base(a, b)? {
            Some(id) => Ok(id.detach()),
            None => Err(Error::NoMergeBase(a, b)),
        }
    }

    /// The ref name closest to the part of `rev` that failed to resolve. Only
    /// names that don't resolve get a suggestion: `HEAD~99` in a short history
    /// fails for another reason.
    fn suggest(&self, rev: &str) -> Option<String> {
        let repo = self.git().ok()?;
        let failing = rev
            .split("...")
            .flat_map(|s| s.split(".."))
            .find(|part| !part.is_empty() && repo.rev_parse_single(BStr::new(part)).is_err())?;
        let name = failing.split(['^', '~', ':']).next()?;
        let name = name.split("@{").next()?;
        if name.is_empty() || repo.rev_parse_single(BStr::new(name)).is_ok() {
            return None;
        }
        let refs = repo.references().ok()?;
        let names: Vec<String> = [refs.local_branches(), refs.tags(), refs.remote_branches()]
            .into_iter()
            .flatten()
            .flatten()
            .flatten()
            .map(|r| r.name().shorten().to_str_lossy().into_owned())
            .collect();
        crate::suggest::closest(name, names.iter().map(String::as_str)).map(str::to_owned)
    }
}
