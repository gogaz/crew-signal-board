#!/bin/sh
# Fake claude for the tests: writes argv, stdin, folder, CSB_AGENT and CSB_SESSION to $FAKE_CLAUDE_OUT/<n>.json,
# and the full argv, separated by null bytes, to <n>.json.args.
# Like the real CLI, `--cloud` refuses an output that is not a terminal.
# While $FAKE_CLAUDE_OUT/hold exists (20 s at most), it does not return: a "running" session.
# If $FAKE_CLAUDE_OUT/stdout exists, it writes it to its output instead of "fake claude done" (collect agent).
# If $FAKE_CLAUDE_OUT/act is executable, it runs it before it returns (an agent that calls csb).
# If $FAKE_CLAUDE_OUT/exit exists, it exits with the code that this file holds.
# With --teleport (the report script): copies $FAKE_CLAUDE_OUT/session.jsonl, when it exists, to
# ${CLAUDE_CONFIG_DIR}/projects/fake/<--session-id>.jsonl, prints a JSON result whose cost is the
# content of $FAKE_CLAUDE_OUT/cost (0 by default), and exits with code 1, like the failed model call.
# `auth status`: exit 0, or exit 1 with "Not logged in" while $FAKE_CLAUDE_OUT/logged-out exists;
# it sleeps 60 s first while $FAKE_CLAUDE_OUT/login-hangs exists. Nothing is recorded.
# While $FAKE_CLAUDE_OUT/logged-out exists, any other call records its argv, then fails at start
# like the real CLI with an expired login (exit 1).
set -eu
if [ "${1:-}" = auth ] && [ "${2:-}" = status ]; then
  # A csb command run without $FAKE_CLAUDE_OUT (the CLI of a test) is logged in.
  flags=${FAKE_CLAUDE_OUT:-/nonexistent}
  if [ -e "$flags/login-hangs" ]; then sleep 60; fi
  if [ -e "$flags/logged-out" ]; then
    echo '{'
    echo '  "loggedIn": false'
    echo '}'
    echo 'Not logged in' >&2
    exit 1
  fi
  echo '{"loggedIn": true}'
  exit 0
fi
cloud=''
teleport=''
sid=''
prev=''
for a in "$@"; do
  if [ "$a" = "--cloud" ]; then cloud=1; fi
  if [ "$a" = "--teleport" ]; then teleport=1; fi
  if [ "$prev" = "--session-id" ]; then sid=$a; fi
  prev=$a
done
if [ -n "$cloud" ] && ! [ -t 1 ]; then
  echo "Error: --cloud requires an interactive terminal." >&2
  exit 1
fi
out="$FAKE_CLAUDE_OUT/$(date +%s%N)-$$.json"
# Under a terminal, nobody writes to the input: do not wait for it.
if [ -t 0 ]; then stdin=''; else stdin=$(cat); fi
tty=false
if [ -t 1 ]; then tty=true; fi
{
  printf '{"cwd":"%s","agent":"%s","session":"%s","tty":%s,"argv":[' "$(pwd)" "${CSB_AGENT:-}" "${CSB_SESSION:-}" "$tty"
  sep=''
  for a in "$@"; do printf '%s"%s"' "$sep" "$(printf '%s' "$a" | head -c 200 | tr -d '"\\\n' )"; sep=','; done
  printf '],"stdin_bytes":%s}\n' "$(printf '%s' "$stdin" | wc -c)"
} > "$out.tmp"
printf '%s' "$stdin" > "$out.stdin"
for a in "$@"; do printf '%s\0' "$a"; done > "$out.args"
mv "$out.tmp" "$out"
if [ -e "$FAKE_CLAUDE_OUT/logged-out" ]; then
  echo "Failed to authenticate: this login reached its time limit and cannot be renewed." >&2
  exit 1
fi
if [ -n "$teleport" ]; then
  if [ -f "$FAKE_CLAUDE_OUT/session.jsonl" ]; then
    mkdir -p "$CLAUDE_CONFIG_DIR/projects/fake"
    cp "$FAKE_CLAUDE_OUT/session.jsonl" "$CLAUDE_CONFIG_DIR/projects/fake/$sid.jsonl"
  fi
  cost=0
  if [ -f "$FAKE_CLAUDE_OUT/cost" ]; then cost=$(cat "$FAKE_CLAUDE_OUT/cost"); fi
  printf '{"type":"result","is_error":true,"total_cost_usd":%s}\n' "$cost"
  exit 1
fi
if [ -n "$cloud" ]; then
  # Output of a real terminal: colors, terminal link (OSC 8) and carriage returns around the link.
  printf '\033[?25l\033[1mCreated cloud session:\033[0m session_01FAKE\r\n'
  printf 'View: \033]8;;https://claude.ai/code/session_01FAKE?from=cli&m=0\033\\\033[4mhttps://claude.ai/code/session_01FAKE?from=cli&m=0\033[0m\033]8;;\033\\\r\n'
fi
i=0
while [ -e "$FAKE_CLAUDE_OUT/hold" ] && [ "$i" -lt 200 ]; do sleep 0.1; i=$((i + 1)); done
if [ -f "$FAKE_CLAUDE_OUT/stdout" ]; then cat "$FAKE_CLAUDE_OUT/stdout"; else echo "fake claude done"; fi
if [ -x "$FAKE_CLAUDE_OUT/act" ]; then "$FAKE_CLAUDE_OUT/act"; fi
if [ -f "$FAKE_CLAUDE_OUT/exit" ]; then exit "$(cat "$FAKE_CLAUDE_OUT/exit")"; fi
