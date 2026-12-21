#!/bin/sh
# Report argv of the Claude Code example (harness-cloud.report): prints the final answer of a cloud
# session, word for word, or the single line `running`. csb runs it from a throwaway git folder
# under runs/ whose origin is the repo of the task, then deletes the folder.
#
# Usage: claude-report.sh <claude binary> <cloud session id>
#
# How it reads the session without a token and without a checkout: `claude --teleport` downloads
# the session and writes the session file before its first call to the model. The model name below
# does not exist, so that call fails (HTTP 404) and nothing is billed. GIT_SSH_COMMAND=false makes
# the fetch of the branch of the session fail, so teleport goes on without a checkout. The command
# therefore exits with an error by design; the script ignores that code and reads the session file
# (`<uuid>.jsonl` under the projects folder of Claude Code), then deletes it and its folder when
# empty.
#
# Exit codes: 0 with the answer or `running`; 2 without a session file (the CLI no longer downloads
# before the model call); 3 when the JSON output gives a cost above zero. csb then opens the outage
# `pawn-report`.
#
# Fallback (the fallback is one edit of this script, no change of csb), if a later CLI checks the
# model name before the download (exit code 2 above): replace
# NO_MODEL with a real small model. Each reading then costs one paid turn, with a large write of the
# prompt cache, and remove the cost check. Keep GIT_SSH_COMMAND=false: without it teleport checks
# out the pushed branch, which can be large even when the objects are borrowed from the clone.
#
# Needs jq. csb itself does not read the session file: another harness ships another script with
# the same contract.
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: claude-report.sh <claude binary> <cloud session id>" >&2
  exit 64
fi
bin=$1
session=$2
NO_MODEL=no-such-model-report-reader
projects="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects"
uuid=$(cat /proc/sys/kernel/random/uuid 2>/dev/null || uuidgen)
uuid=$(printf '%s' "$uuid" | tr 'A-Z' 'a-z')

json=$(GIT_SSH_COMMAND=false GIT_TERMINAL_PROMPT=0 "$bin" -p x --teleport "$session" \
  --model "$NO_MODEL" --session-id "$uuid" --tools "" --safe-mode --strict-mcp-config \
  --disable-slash-commands --output-format json </dev/null 2>/dev/null) || true

file=$(find "$projects" -name "$uuid.jsonl" -type f 2>/dev/null | head -n 1)
cost=$(printf '%s' "$json" | jq -r 'try (.total_cost_usd // 0) catch 0' 2>/dev/null || echo 0)
case "$cost" in
  ''|0|0.0|0.00|null) cost=0 ;;
esac
if [ "$cost" != 0 ]; then
  if [ -n "$file" ]; then rm -f "$file"; fi
  echo "claude-report.sh: the reading cost $cost USD: the model call did not fail as expected" >&2
  exit 3
fi
if [ -z "$file" ]; then
  echo "claude-report.sh: no session file $uuid.jsonl under $projects: the CLI did not download the session" >&2
  exit 2
fi

# The last cloud message that ended a turn, its text blocks joined across the records that share
# its message id; `running` when the session has not ended a turn yet.
answer=$(jq -rs '
  [ .[] | select(.type == "assistant" and .remoteSourced == true) ] as $r
  | ([ $r[] | select(.message.stop_reason == "end_turn") ] | last) as $end
  | if $end == null then ""
    else [ $r[] | select(.message.id == $end.message.id)
           | .message.content[]? | select(.type == "text") | .text ] | join("\n")
    end' "$file") || { rm -f "$file"; exit 4; }
rm -f "$file"
# The projects folder of the throwaway folder of the reading, when teleport left nothing else.
rmdir "$(dirname "$file")" 2>/dev/null || true
if [ -z "$answer" ]; then
  echo running
else
  printf '%s\n' "$answer"
fi
