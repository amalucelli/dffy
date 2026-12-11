#!/bin/sh
# A check for dffy's tests. Its first argument says what it does, and it
# keeps its files beside itself.
d=$(dirname "$0")
echo "$1" >> "$d/runs"
case "$1" in
  passes)
    echo out
    echo err >&2
    ;;
  fails)
    echo out
    echo why >&2
    exit 3
    ;;
  # Where it runs, and what's on its stdin.
  where)
    pwd
    echo "stdin: $(cat)"
    ;;
  # Whether there's one to ask for a password on.
  terminal)
    if (: < /dev/tty) 2> /dev/null; then echo terminal; else echo no terminal; fi
    ;;
  # Over 128KB, a line at a time, each its number.
  prints) awk 'BEGIN { for (i = 1; i <= 20000; i++) printf "line %d\n", i }' ;;
  # Its own pid and its child's go in `pids` at once. `stubborn` doesn't end
  # when it's asked to. `groups` is as a test runner that gives each test a
  # process group of its own, and ends them when it's asked to end.
  forks | stubborn | groups)
    case "$1" in
      stubborn) trap '' TERM ;;
      groups)
        trap 'kill -KILL $!; exit 1' TERM
        set -m
        ;;
    esac
    sleep 300 &
    echo "$$ $!" > "$d/pids.tmp"
    mv "$d/pids.tmp" "$d/pids"
    wait
    ;;
  # Ends, leaving a child that holds its output open.
  leaves)
    sleep 300 &
    echo "$$ $!" > "$d/pids"
    ;;
  # Ends, leaving a child in a process group of its own, which prints until
  # `done` is there.
  daemon)
    set -m
    while [ ! -e "$d/done" ]; do
      echo from the daemon
      sleep 0.02
    done &
    ;;
  # Writes its third argument to the file its second names.
  writes) echo "$3" > "$2" ;;
  # Goes on until `go` is there.
  waits)
    echo waiting
    while [ ! -e "$d/go" ]; do sleep 0.02; done
    ;;
  killed) kill -TERM $$ ;;
esac
