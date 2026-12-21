#!/bin/sh
# Fake report argv for the tests (harness-cloud.report): appends its arguments and its folder to
# $FAKE_CLAUDE_OUT/report-calls (one line per call: folder, then the arguments separated by tabs),
# and the list of the files of its folder, without .git, to $FAKE_CLAUDE_OUT/report-files.
# It prints $FAKE_CLAUDE_OUT/report-answer, or `running` without that file. With
# $FAKE_CLAUDE_OUT/report-code, it exits with that code and prints nothing on its output.
set -eu
{
  printf '%s' "$(pwd)"
  for a in "$@"; do printf '\t%s' "$a"; done
  printf '\n'
} >> "$FAKE_CLAUDE_OUT/report-calls"
# Like teleport with a pushed branch: a checked-out file in the folder, gone after the reading.
echo checkout > checked-out.txt
ls -A | grep -v '^\.git$' >> "$FAKE_CLAUDE_OUT/report-files" || true
if [ -f "$FAKE_CLAUDE_OUT/report-code" ]; then
  echo "not logged in" >&2
  exit "$(cat "$FAKE_CLAUDE_OUT/report-code")"
fi
if [ -f "$FAKE_CLAUDE_OUT/report-answer" ]; then
  cat "$FAKE_CLAUDE_OUT/report-answer"
else
  echo running
fi
