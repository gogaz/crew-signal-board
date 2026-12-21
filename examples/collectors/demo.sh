#!/bin/sh
# Demonstration collector: one signal per .txt file of the given folder that contains "TODO".
# Contract (docs/COLLECTORS.md): one JSON line per signal on standard output, code 0 if the
# collect is complete. Messages go to standard error.
set -eu
dir=${1:?usage: demo.sh <folder>}
[ -d "$dir" ] || { echo "folder not found: $dir" >&2; exit 2; }
for f in "$dir"/*.txt; do
  [ -f "$f" ] || continue
  n=$(grep -c TODO "$f" || true)
  [ "$n" -gt 0 ] || continue
  name=$(basename "$f" .txt)
  printf '{"fingerprint":"demo:%s","title":"%s TODO in %s.txt","family":"demo","count":%s}\n' \
    "$name" "$n" "$name" "$n"
done
