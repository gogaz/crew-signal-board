#!/bin/sh
set -eu
git rev-parse --is-inside-work-tree >/dev/null 2>&1 || {
  echo "not a git clone: $(pwd)" >&2
  exit 2
}
status=0
found=$(git -c core.quotePath=false grep -c -I -w -E 'TODO|FIXME') || status=$?
[ "$status" -le 1 ] || exit "$status"
[ -n "$found" ] || exit 0
printf '%s\n' "$found" | sed 's/\\/\\\\/g; s/"/\\"/g' | awk '
{
  n = $0
  sub(/.*:/, "", n)
  path = substr($0, 1, length($0) - length(n) - 1)
  printf "{\"fingerprint\":\"todo-comments:%s\",\"title\":\"%s TODO or FIXME in %s\",\"count\":%s}\n", path, n, path, n
}'
