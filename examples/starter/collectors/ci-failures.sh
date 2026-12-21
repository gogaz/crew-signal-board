#!/bin/sh
set -eu
command -v gh >/dev/null 2>&1 || {
  echo "gh not found in the PATH" >&2
  exit 2
}
branch=${1:-}
if [ -z "$branch" ]; then
  head=$(git symbolic-ref --short refs/remotes/origin/HEAD 2>/dev/null) || {
    echo "no origin/HEAD in $(pwd): run git remote set-head origin --auto, or give the branch as the first argument" >&2
    exit 2
  }
  branch=${head#origin/}
fi
runs=$(gh run list --branch "$branch" --status completed --limit 100 \
  --json workflowName,conclusion,url \
  --template '{{range .}}{{.workflowName}}{{"\t"}}{{.conclusion}}{{"\t"}}{{.url}}{{"\n"}}{{end}}')
[ -n "$runs" ] || exit 0
BRANCH=$(printf '%s' "$branch" | sed 's/\\/\\\\/g; s/"/\\"/g')
export BRANCH
printf '%s\n' "$runs" | sed 's/\\/\\\\/g; s/"/\\"/g' | awk -F '\t' '
NF >= 3 {
  w = $1
  if (!(w in seen)) {
    seen[w] = 1
    order[++k] = w
    open[w] = 1
    streak[w] = 0
    url[w] = $3
  }
  if (!open[w]) next
  if ($2 == "failure" || $2 == "timed_out" || $2 == "startup_failure") streak[w]++
  else open[w] = 0
}
END {
  for (i = 1; i <= k; i++) {
    w = order[i]
    if (streak[w] > 0)
      printf "{\"fingerprint\":\"ci-failures:%s\",\"title\":\"%s fails on %s, failed runs in a row: %d\",\"ref_url\":\"%s\",\"count\":%d}\n", w, w, ENVIRON["BRANCH"], streak[w], url[w], streak[w]
  }
}'
