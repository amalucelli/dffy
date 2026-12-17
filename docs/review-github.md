# dffy-review-github

`dffy-review-github` is the [review plugin](plugins.md#review-plugins) for GitHub pull requests, and comes with dffy. dffy opens and draws the PR, and the plugin talks to GitHub and git. It's experimental, and may change with the [review protocol](plugin-protocols.md#the-review-protocol-version-1).

## Requirements

You need the [GitHub CLI](https://cli.github.com), `gh`, logged in to the repository's host, and a clone with a remote on GitHub. For example, with Homebrew:

```sh
brew install gh
gh auth login
```

The plugin reaches GitHub only through `gh`, and `dffy doctor` checks that it's installed and logged in. It uses the remote `gh` uses, in this order:

1. The one `gh repo set-default` marked.
2. `upstream`, when it's on a GitHub host, as in a fork's clone.
3. `origin`.

When the rate limit is used up, the error says when it resets.

## Reviewing a PR

For example, to open pull request 7:

```sh
dffy pr 7
```

The code comes only through `git fetch`, as the ref `refs/dffy/pull/<pr>`. A PR prepared before, whose commits are still in the clone, opens before the plugin asks GitHub anything, and its threads download after. If GitHub can't be reached, the code still opens, and the threads stay as they were.

dffy shows the head the PR had when it opened until you press `p`. Where it needs the PR checked out, as to apply a suggestion, it shows `gh pr checkout <pr>`.

The PR's threads, its description, its conversation comments and each submitted review's summary come in as comments.

A thread is placed by its anchor's text, read from the commit it was written on. If GitHub no longer has that commit, the thread becomes a file comment.

A comment GitHub no longer has leaves the file, unless its thread holds your drafts.

### Posting

`P` posts your drafts, replies and resolves into your pending review on GitHub, then applies the event you pick, such as approve. Only your drafts are posted, never an agent's reply you haven't adopted. Comments go against the head dffy shows.

- Each comment is its own request, paced to stay under GitHub's limit, and posting again never sends a comment twice.
- A line comment goes on its lines only when its first and last line fall in one hunk of GitHub's diff of the PR. Otherwise it posts as a file comment that quotes the lines.
- A draft that can't be posted yet stays a draft, with a reason: `lines not in the PR head (unpushed changes?)`, `file not in the PR`, or `its thread isn't posted`.
- A draft GitHub refuses stays a draft too, with the reason in its `post_error`. The review is still submitted.

"Since last review" (`R`) compares with the head of your last post. Until you post from dffy, that's the commit of your last review on GitHub, among the PR's last 20, when the clone has it.

### Watching

While dffy shows a PR and you aren't idle, the plugin asks GitHub's REST API about it every 60 seconds, and at once when you come back. An unchanged answer doesn't count against the rate limit. dffy then says when the PR has new commits or new comments, and `p` updates.

### Checks

While dffy shows the PR's checks and you aren't idle, the plugin reads the check runs and commit statuses of the PR's last commit, and whether it can be merged. It asks:

- Every 20 seconds while a check runs.
- Every 60 seconds otherwise.
- Every 10 minutes once less than a fifth of the rate limit is left.

Each request counts against the rate limit. A check run again is listed once, as it last went.

## Storage

The PR's comments belong to dffy ([comments.md](comments.md#where-the-file-is)). The plugin keeps the PR's session, GitHub's hunks of the PR and its watcher's last answer under `$XDG_DATA_HOME/dffy-review-github/<repository>/<pr>`.

A `comments.json` in a PR's directory is the PR's comments file from before dffy kept them, and the plugin no longer reads it. Import it with `dffy comments --session import <that file>` once the PR is open, then remove it.

## Commands

You run these yourself:

```sh
dffy-review-github prefetch          # fetch the heads of the PRs `list` shows
dffy-review-github prune --days 30   # drop data of merged or closed PRs
```

`prefetch` means opening a PR later waits only for its threads. It prints `{"fetched":[7,9]}`.

`prune` drops what the plugin keeps of PRs GitHub last called merged or closed and that weren't prepared or pulled for `n` days (30 without `--days`), with their `refs/dffy/pull/<pr>`. It prints `{"pruned":[3,5]}`. Their comments are dffy's and stay.

The plugin also prunes on its own, at most once a day.

## Protocol details

- **Events**: `p` pending (`"submits":false`), `c` comment, `a` approve and `r` request changes.
- **Ids** are PR numbers, with no `label`. Sessions name no labels to vote on.
- **`list`** groups by `current_branch`, `review_requested` and `mine`.
- **Fields**: `github_thread`, a thread's id on GitHub, and `github_unplaced` on a thread's first comment.
