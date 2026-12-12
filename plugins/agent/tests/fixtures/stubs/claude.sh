#!/bin/sh
# The `claude` on agent.rs's PATH. What it does comes from files a test put
# in $STUB/claude: `version` replaces what --version prints, `logged-out`
# makes `auth status` exit 1, `slow` makes both wait that many seconds
# first, `answer.jsonl` is the stream a run prints, with `rest.jsonl` after
# it once there's no `gate`, and `status` its exit status, and `sleep` makes a run wait in a background
# `sleep` instead, its own pid and the sleep's written to `pids`. The first
# run prints `first.jsonl` in place of all that, when there's one. A run
# writes its arguments to `args`, one a line, so an empty one shows, its
# directory to `cwd`, what $DFFY_ASK is to `ask`, what it read on stdin to
# `stdin`, and a line to `runs`. `--help` lists the recipe's flags but the
# one in `unknown`.
d="$STUB/claude"
if [ "$1" = --help ]; then
  for flag in -p --verbose --output-format --include-partial-messages --tools --disallowedTools --strict-mcp-config \
    --setting-sources --no-session-persistence --permission-mode --add-dir --model --effort; do
    [ "$flag" = "$(cat "$d/unknown" 2>/dev/null)" ] || printf '  %s, --other\n' "$flag"
  done
  exit 0
fi
case "$1" in
  --version|auth)
    if [ -f "$d/slow" ]; then sleep "$(cat "$d/slow")"; fi ;;
esac
case "$1" in
  --version)
    if [ -f "$d/version" ]; then cat "$d/version"; else echo '2.1.329 (Claude Code)'; fi
    exit 0 ;;
  auth)
    [ "$2" = status ] || { echo "claude stub: auth $2" >&2; exit 2; }
    if [ -f "$d/logged-out" ]; then echo '{"loggedIn": false}'; exit 1; fi
    echo '{"loggedIn": true}'; exit 0 ;;
esac
printf '%s\n' "$@" > "$d/args"
pwd > "$d/cwd"
printf '%s\n' "$DFFY_ASK" > "$d/ask"
cat > "$d/stdin"
echo ran >> "$d/runs"
if [ -f "$d/first.jsonl" ] && [ "$(wc -l < "$d/runs")" -eq 1 ]; then
  cat "$d/first.jsonl"
  exit 1
fi
if [ -f "$d/sleep" ]; then
  sleep 30 &
  echo "$$ $!" > "$d/pids"
  wait
  exit 0
fi
cat "$d/answer.jsonl"
if [ -f "$d/rest.jsonl" ]; then
  while [ -f "$d/gate" ]; do sleep 0.02; done
  cat "$d/rest.jsonl"
fi
if [ -f "$d/status" ]; then exit "$(cat "$d/status")"; fi
exit 0
