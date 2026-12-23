#!/bin/sh
# Runs a heavy command, such as a build, only while this Mac has room for it. For sessions that
# work while nobody is watching.
# Usage: tools/careful.sh cargo test -p sync
# One such command runs at a time, whichever worktree it is in. On battery it gets 4 jobs.
# Exits with 75 below 25% battery without a charger, or below 6 GB of free disk.
set -eu
if [ "$(uname)" != Darwin ]; then exec "$@"; fi
if [ -z "${OXEL_CAREFUL:-}" ]; then
  OXEL_CAREFUL=1 exec lockf -k /tmp/oxel-build.lock "$0" "$@"
fi
power=$(pmset -g batt)
percent=$(echo "$power" | sed -n 's/.*[^0-9]\([0-9][0-9]*\)%.*/\1/p' | head -1)
free=$(df -g /System/Volumes/Data | awk 'END { print $4 }')
if [ "$free" -lt "${MIN_DISK:-6}" ]; then
  echo "careful: only $free GB of disk left. Clear target/debug/incremental in your own worktree, nothing else." >&2
  exit 75
fi
case $power in
  *"'Battery Power'"*)
    if [ "${percent:-100}" -lt "${MIN_BATTERY:-25}" ]; then
      echo "careful: battery at $percent%. Commit what works, write down what is next, and stop building." >&2
      exit 75
    fi
    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
    ;;
esac
echo "careful: battery ${percent:-?}%, $free GB free" >&2
exec "$@"
