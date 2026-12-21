#!/bin/sh
# Fake PR watch for the tests (config key pr_watch): appends its arguments to
# $FAKE_CLAUDE_OUT/prs-calls, waits while $FAKE_CLAUDE_OUT/prs-hold exists (20 s at most), then
# prints the fixture $FAKE_CLAUDE_OUT/prs-out (an empty array without it). With
# $FAKE_CLAUDE_OUT/prs-code, it exits with that code and prints nothing.
set -eu
printf '%s\n' "$*" >> "$FAKE_CLAUDE_OUT/prs-calls"
i=0
while [ -e "$FAKE_CLAUDE_OUT/prs-hold" ] && [ "$i" -lt 200 ]; do sleep 0.1; i=$((i + 1)); done
if [ -f "$FAKE_CLAUDE_OUT/prs-code" ]; then
  echo "gh: not logged in" >&2
  exit "$(cat "$FAKE_CLAUDE_OUT/prs-code")"
fi
if [ -f "$FAKE_CLAUDE_OUT/prs-out" ]; then cat "$FAKE_CLAUDE_OUT/prs-out"; else echo '[]'; fi
