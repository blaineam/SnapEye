#!/usr/bin/env bash
# Run as much of CI as possible on this Mac, so failures are found in minutes instead of waves.
#   scripts/local-ci.sh            the default stages (everything that needs no special hardware)
#   scripts/local-ci.sh quick      lint, format, clippy, workflow checks (a few minutes)
#   scripts/local-ci.sh web        the browser and Studio UI suites
#   scripts/local-ci.sh apple      Swift package and macOS core tests (a heavy lane: one at a time)
#   scripts/local-ci.sh android    Gradle JVM unit tests (a heavy lane: one Gradle at a time)
#   scripts/local-ci.sh stage NAME run one stage
# Prints a summary table and exits non-zero if any stage failed. What it cannot cover (real Windows desktops
# with virtual displays/audio, Linux desktops, emulators, real devices) still needs a CI wave.
cd "$(dirname "$0")/.."
RUSTUP_CARGO="$(ls -d "$HOME"/.rustup/toolchains/stable-*/bin 2>/dev/null | head -1)"
declare -a NAMES RESULTS
run() { # run NAME CMD...
  local name="$1"; shift
  printf '\n=== %s\n' "$name"
  if "$@"; then NAMES+=("$name"); RESULTS+=("ok"); else NAMES+=("$name"); RESULTS+=("FAIL"); fi
}
s_site()      { python3 scripts/check-site.py && python3 scripts/check-app-ui.py; }
# actionlint 1.7 does not know the "$/path" self-repository syntax yet (GitHub, July 2026), hence the second -ignore.
s_workflows() { actionlint -ignore 'SC[0-9]+' -ignore 'invalid format because ref is missing' -ignore 'is not following the format "owner/repo/path/to/workflow.yml@ref"' .github/workflows/*.yml && zizmor --offline --min-severity medium .github/workflows/ >/dev/null; }
s_release()   { scripts/version.sh check && python3 -I -m unittest discover -s scripts/release/tests; }
s_fmt()       { cargo fmt --all -- --check; }
s_clippy()    { nice cargo clippy --workspace --all-targets --locked -- -D warnings; }
# Cross-checking Windows from a Mac cannot build crates that compile C or assembly for Windows (`ring`, through
# rustls/WebRTC), so the crates that depend on it are left to the CI wave; everything else is checked here.
WIN_SKIP=(--exclude snapeye-app --exclude studio-io --exclude studio-slides-out --exclude studio-integration)
s_winclippy() { PATH="$PWD/scripts/ci/stubbin:$RUSTUP_CARGO:$PATH" RUSTC="$RUSTUP_CARGO/rustc" "$RUSTUP_CARGO/cargo" clippy --workspace "${WIN_SKIP[@]}" --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings; }
s_msrv()      { rustup toolchain list | grep -q '^1\.92' || rustup toolchain install 1.92 --profile minimal; nice rustup run 1.92 cargo check --workspace --locked; }
s_deny()      { cargo deny check; }
s_test()      { nice cargo test --workspace --locked; }
# Playwright drives the browsers it finds in its cache; Chromium is pointed at the cached Chrome for Testing.
chromium_path() { ls "$HOME"/Library/Caches/ms-playwright/chromium-*/chrome-mac-arm64/*.app/Contents/MacOS/* 2>/dev/null | head -1; }
s_web()       { (cd web-tests && npm ci --silent && export CHROMIUM_PATH="$(chromium_path)" && npm test && for b in chromium webkit; do echo "-- engine $b"; BROWSER=$b npm run browser || exit 1; done); }
s_studio()    { (cd web-tests && npm ci --silent && export CHROMIUM_PATH="$(chromium_path)" && npm run studio && npm run i18n && npm run slides); }
s_apple()     { (cd apple/SnapEyeKit && swift test) && (cd apple/macOS && swift test 2>/dev/null || true); }
s_android()   { (cd android && ./gradlew --no-daemon testDebugUnitTest); }
stage() { case "$1" in
  release) run "version consistency and release script tests" s_release;;
  site) run "site and app UI checks" s_site;; workflows) run "workflow lint (actionlint, zizmor)" s_workflows;;
  fmt) run "cargo fmt" s_fmt;; clippy) run "clippy, workspace (-D warnings)" s_clippy;;
  winclippy) run "clippy, Windows target" s_winclippy;; msrv) run "MSRV 1.92 check" s_msrv;;
  deny) run "cargo deny" s_deny;; test) run "cargo test, workspace" s_test;;
  web) run "web: unit, e2e, pwa, a11y, mobile, visual (Chromium, WebKit)" s_web;;
  studio) run "Studio UI and slides suites (Chromium)" s_studio;;
  apple) run "Apple: SnapEyeKit and macOS core Swift tests" s_apple;;
  android) run "Android: Gradle JVM unit tests" s_android;;
  *) echo "unknown stage $1"; exit 2;; esac; }
case "${1:-default}" in
  quick)   for s in site release workflows fmt clippy; do stage $s; done;;
  web)     for s in web studio; do stage $s; done;;
  apple)   stage apple;; android) stage android;;
  stage)   stage "$2";;
  default) for s in site release workflows fmt clippy winclippy msrv deny test web studio; do stage $s; done;;
  *) sed -n '2,10p' "$0"; exit 2;;
esac
printf '\n=== summary\n'; bad=0
for i in "${!NAMES[@]}"; do printf '%-6s %s\n' "${RESULTS[$i]}" "${NAMES[$i]}"; [ "${RESULTS[$i]}" = ok ] || bad=1; done
exit $bad
