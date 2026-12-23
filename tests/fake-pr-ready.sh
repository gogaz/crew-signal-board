#!/bin/sh
# Fake "Ready for review" command of the tests (config key pr_ready): appends its folder and its
# arguments to $FAKE_CLAUDE_OUT/ready-calls. While $FAKE_CLAUDE_OUT/ready-fail exists, it prints two
# lines of error and exits with code 1. It never reaches a forge.
set -eu
printf '%s %s\n' "$PWD" "$*" >> "$FAKE_CLAUDE_OUT/ready-calls"
if [ -e "$FAKE_CLAUDE_OUT/ready-fail" ]; then
  echo "first line" >&2
  echo "not logged in <img src=x onerror='window.__pwned = 92'>" >&2
  exit 1
fi
