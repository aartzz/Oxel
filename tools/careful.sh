#!/bin/sh
# Runs a heavy command, such as a build, only while this Mac has disk space for it.
# Usage: tools/careful.sh cargo test -p sync
# Exits with 75 below 6 GB of free disk. Builds may run side by side.
# To save power: OXEL_POWER_SAVE=1, or `touch /tmp/oxel-power-save` for every session. Then one
# command runs at a time, on battery with 4 jobs, and none below 25% battery without a charger.
set -eu
if [ "$(uname)" != Darwin ]; then exec "$@"; fi
if [ -e /tmp/oxel-power-save ]; then export OXEL_POWER_SAVE=1; fi
if [ "${OXEL_POWER_SAVE:-0}" = 1 ] && [ -z "${OXEL_CAREFUL:-}" ]; then
  OXEL_CAREFUL=1 exec lockf -k /tmp/oxel-build.lock "$0" "$@"
fi
free=$(df -g /System/Volumes/Data | awk 'END { print $4 }')
if [ "$free" -lt "${MIN_DISK:-6}" ]; then
  echo "careful: only $free GB of disk left. Clear target/debug/incremental in your own worktree, nothing else." >&2
  exit 75
fi
if [ "${OXEL_POWER_SAVE:-0}" = 1 ]; then
  power=$(pmset -g batt)
  percent=$(echo "$power" | sed -n 's/.*[^0-9]\([0-9][0-9]*\)%.*/\1/p' | head -1)
  case $power in
    *"'Battery Power'"*)
      if [ "${percent:-100}" -lt "${MIN_BATTERY:-25}" ]; then
        echo "careful: battery at $percent%. Commit what works, write down what is next, and stop building." >&2
        exit 75
      fi
      export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
      ;;
  esac
fi
echo "careful: $free GB free" >&2
exec "$@"
