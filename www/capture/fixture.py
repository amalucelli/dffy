"""Builds limiter, the made-up project the site's mocks show, as a git repository.

The files are under fixture/: main/ is the first commit, feature/ the
sliding-window branch's final state, work/ an agent's uncommitted edit on
top of it and turn/ what the agent adds in its next turn. plans/ is a larger
change on main, uncommitted, plans-walkthrough.json what explains it and
plans-turn/ a later edit to it and plans-fix/ a fix of a problem in it. Authors, emails and dates are fixed, so
every build has the same commit ids and the captured screens don't change
from one run to the next.
"""

import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Literal

FILES = Path(__file__).resolve().parent / "fixture"

BRANCH = "sliding-window"

# What's checked out: BRANCH, BRANCH with work/ uncommitted, or main with
# plans/ uncommitted.
Tree = Literal["branch", "work", "plans"]

# (message, date, paths copied from feature/), applied on BRANCH in order.
COMMITS = [
    (
        "Count requests in a sliding window\n\n"
        "A fixed window lets a client send twice its limit across a reset.\n"
        "Counting the part of the previous window that still overlaps stops that.",
        "2026-11-03T09:12:00+00:00",
        [
            "limit/limiter.go",
            "limit/limiter_test.go",
            "store/memstore.go",
            "client/src/client.ts",
            "client/src/client.test.ts",
        ],
    ),
    (
        "Report usage to the metrics service",
        "2026-11-03T14:40:00+00:00",
        ["report/report.go", "server/http.go", "cmd/limiter/main.go", "cli/src/main.rs", "README.md"],
    ),
]

# Renamed in the first commit, before feature/'s copy is written over it.
RENAMES = {"store/memory.go": "store/memstore.go"}


def git_env(date: str) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(
        GIT_CONFIG_GLOBAL=os.devnull,
        GIT_CONFIG_NOSYSTEM="1",
        GIT_AUTHOR_NAME="Ana Lima",
        GIT_AUTHOR_EMAIL="ana@example.com",
        GIT_AUTHOR_DATE=date,
        GIT_COMMITTER_NAME="Ana Lima",
        GIT_COMMITTER_EMAIL="ana@example.com",
        GIT_COMMITTER_DATE=date,
    )
    return env


def git(repo: Path, *args: str, date: str = "2026-11-02T10:00:00+00:00") -> str:
    done = subprocess.run(
        ["git", "-C", str(repo), *args],
        env=git_env(date),
        check=True,
        capture_output=True,
        text=True,
    )
    return done.stdout.strip()


def copy(src: Path, repo: Path, paths: list[str] | None = None) -> None:
    for path in paths or [str(p.relative_to(src)) for p in src.rglob("*") if p.is_file()]:
        dest = repo / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src / path, dest)


def build(repo: Path, tree: Tree = "branch") -> None:
    """Builds the repository at repo, which must not exist."""
    repo.mkdir(parents=True)
    git(repo, "init", "-q", "-b", "main")
    copy(FILES / "main", repo)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "Limit requests per client")
    if tree == "plans":
        copy(FILES / "plans", repo)
        return
    git(repo, "checkout", "-q", "-b", BRANCH)
    for i, (message, date, paths) in enumerate(COMMITS):
        if i == 0:
            for old, new in RENAMES.items():
                git(repo, "mv", old, new)
        copy(FILES / "feature", repo, paths)
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", message, date=date)
    if tree == "work":
        copy(FILES / "work", repo)


def agent_turn(repo: Path) -> None:
    copy(FILES / "turn", repo)


def plans_turn(repo: Path) -> None:
    copy(FILES / "plans-turn", repo)


def plans_fix(repo: Path) -> None:
    copy(FILES / "plans-fix", repo)


if __name__ == "__main__":
    match sys.argv[1:]:
        case [path, ("branch" | "work" | "plans") as tree]:
            build(Path(path), tree)
        case _:
            sys.exit("usage: fixture.py <new directory> branch|work|plans")
