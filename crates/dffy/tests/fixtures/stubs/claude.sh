#!/bin/sh
# The `claude` dffy-agent finds on the viewer's PATH. What it does comes
# from files a test put in $STUB: `answer.jsonl` is the stream a run prints
# and `status` its exit status, `logged-out` makes `auth status` exit 1,
# and `sleep` makes a run wait in a background `sleep` instead, its own pid
# and the sleep's written to `pids`. `said.jsonl` is what a run prints
# first, the rest only once there's a file `go`. A run writes its arguments
# to `args`, one a line, so an empty one shows, adds them as one line to
# `all-args`, and writes what it read on stdin to `stdin`.
d="$STUB"
case "$1" in
  --version)
    echo '2.1.329 (Claude Code)'
    exit 0 ;;
  auth)
    if [ -f "$d/logged-out" ]; then echo '{"loggedIn": false}'; exit 1; fi
    echo '{"loggedIn": true}'
    exit 0 ;;
esac
printf '%s\n' "$@" > "$d/args"
printf '%s\n' "$*" >> "$d/all-args"
cat > "$d/stdin"
if [ -f "$d/sleep" ]; then
  sleep 30 &
  echo "$$ $!" > "$d/pids"
  wait
  exit 0
fi
if [ -f "$d/said.jsonl" ]; then
  cat "$d/said.jsonl"
  tries=0
  while [ ! -f "$d/go" ] && [ "$tries" -lt 300 ]; do
    sleep 0.1
    tries=$((tries + 1))
  done
fi
cat "$d/answer.jsonl"
if [ -f "$d/status" ]; then exit "$(cat "$d/status")"; fi
exit 0
