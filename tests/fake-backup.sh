#!/bin/sh
# Fake backup command of the tests: `fake-backup.sh <dump> <copy> [arguments…]`.
# Counts its calls in <copy>.calls and writes its argv, separated by null bytes, into
# <copy>.args. Fails (code 1) if <copy>.fail exists, waits 30 s if <copy>.slow exists,
# else copies the dump.
set -eu
dest=$2
echo x >>"$dest.calls"
printf '%s\0' "$@" >"$dest.args"
if [ -e "$dest.fail" ]; then
  echo "first line" >&2
  echo "destination unavailable" >&2
  exit 1
fi
if [ -e "$dest.slow" ]; then
  sleep 30
fi
cp "$1" "$dest"
