#!/usr/bin/env bash
# Runs a cargo test command with a watchdog, so a test that hangs or eats the machine is named in
# the log (and stopped) instead of killing the runner with no log left:
#
#   scripts/ci/cargo-watch.sh cargo test -p studio-video -- --test-threads=1 --nocapture
#
# Every STUDIO_TEST_REPORT seconds (default 30) it prints the test that is running and for how
# long, the machine's load and memory, and the five biggest processes (resident MB, cpu %). When
# one test has run for more than STUDIO_TEST_LIMIT seconds (default 300) it prints the same, kills
# the run (and any gst-launch child) and exits 124, naming the test. The command must print
# "test <name> ..." before each test runs (`--nocapture --test-threads=1` does).
set -u
limit="${STUDIO_TEST_LIMIT:-300}"
every="${STUDIO_TEST_REPORT:-30}"
dir="$(mktemp -d)"
log="$dir/log"
: >"$log"

# The test running now: the last "test <name> ..." line, unless a result ("ok", "FAILED",
# "ignored") has been printed since (with --nocapture the result lands on a later line).
running() {
  awk '
    /^test [^ ]+ \.\.\. / { cur = $2; done = 0 }
    /(^| )(ok|FAILED|ignored)$/ { done = 1 }
    END { if (!done) print cur }
  ' "$log"
}

report() {
  echo "[watch] $(date -u +%H:%M:%SZ) test running: $1 (for $2 s)"
  uptime | sed 's/^/[watch] /'
  if command -v vm_stat >/dev/null 2>&1; then
    vm_stat | grep -E 'Pages (free|active|wired down|occupied by compressor)' | sed 's/^/[watch] /'
  elif [ -r /proc/meminfo ]; then
    grep -E 'MemAvailable|MemTotal' /proc/meminfo | sed 's/^/[watch] /'
  fi
  ps -Ao rss=,pcpu=,comm= 2>/dev/null | sort -rn | head -5 |
    awk '{printf "[watch]   %6.0f MB  %5s%% cpu  %s\n", $1/1024, $2, $3}'
}

# Kill a process and everything below it (cargo, the test binary, its gst-launch children).
killtree() {
  local c
  for c in $(pgrep -P "$1" 2>/dev/null); do killtree "$c"; done
  kill -KILL "$1" 2>/dev/null
}

"$@" > >(tee "$log") 2>&1 &
cmd=$!

cur=""; since=$SECONDS; next=$((SECONDS + every)); killed=""
while kill -0 "$cmd" 2>/dev/null; do
  sleep 1
  now="$(running)"
  if [ "$now" != "$cur" ]; then cur="$now"; since=$SECONDS; fi
  [ -n "$cur" ] || since=$SECONDS
  held=$((SECONDS - since))
  if [ "$SECONDS" -ge "$next" ]; then
    next=$((SECONDS + every))
    report "${cur:-none}" "$held"
  fi
  if [ -n "$cur" ] && [ "$held" -gt "$limit" ]; then
    echo "[watch] FAILED: the test '$cur' has run for more than ${limit} s; stopping the run"
    report "$cur" "$held"
    killed="$cur"
    killtree "$cmd"
    break
  fi
done
wait "$cmd" 2>/dev/null
code=$?
if [ -n "$killed" ]; then
  echo "[watch] stopped: $killed ran past ${limit} s"
  exit 124
fi
exit "$code"
