// SnapEye QA: Rust format/lint/tests, the browser client's test suites (Playwright, one engine here, CI runs three),
// Swift package tests, Android unit tests, and a Hank browser smoke of the installable web client.
export default {
  name: 'SnapEye',
  suites: {
    fmt: { type: 'cmd', cmd: 'cargo', args: ['fmt', '--all', '--', '--check'], description: 'rustfmt', tags: ['regression'] },
    clippy: { type: 'cmd', cmd: 'cargo', args: ['clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings'], lease: 'build', description: 'clippy with warnings as errors', tags: ['regression'] },
    engine: { type: 'cargo', cwd: '.', args: ['--no-fail-fast', '--locked', '-p', 'studio-core', '-p', 'studio-auto', '-p', 'studio-audio', '-p', 'studio-color'], lease: 'build', description: "Studio's engine crates", tags: ['regression'] },
    core: { type: 'cargo', cwd: '.', args: ['--no-fail-fast', '--locked', '-p', 'snapeye-core', '-p', 'snapeye-output', '-p', 'snapeye-remote'], lease: 'build', description: 'capture core, output and remote crates', tags: ['regression'] },
    'web-unit': { type: 'cmd', cmd: 'npm', args: ['test'], cwd: 'web-tests', description: 'browser client unit tests incl. shared phone-code vectors', tags: ['regression'] },
    'web-e2e': { type: 'cmd', cmd: 'npm', args: ['run', 'e2e'], cwd: 'web-tests', lease: 'web', description: 'screenshot, recording, phone camera over WebRTC (Chromium)', tags: ['regression'] },
    'web-studio': { type: 'cmd', cmd: 'npm', args: ['run', 'studio'], cwd: 'web-tests', lease: 'web', description: 'Studio page against its fake engine and the real wire format (Chromium)', tags: ['regression'] },
    'web-i18n': { type: 'cmd', cmd: 'npm', args: ['run', 'i18n'], cwd: 'web-tests', lease: 'web', description: 'translation tables, Studio and app i18n guards, Apple l10n check', tags: ['regression'] },
    'web-pwa': { type: 'cmd', cmd: 'npm', args: ['run', 'pwa'], cwd: 'web-tests', lease: 'web', description: 'manifest, installability, service worker, offline', tags: ['regression'] },
    'web-a11y': { type: 'cmd', cmd: 'npm', args: ['run', 'a11y'], cwd: 'web-tests', lease: 'web', description: 'axe-core, keyboard flow, focus, reduced motion', tags: ['regression'] },
    'web-mobile': { type: 'cmd', cmd: 'npm', args: ['run', 'mobile'], cwd: 'web-tests', lease: 'web', description: 'phone layouts at 320, 390 and 768 px', tags: ['regression'] },
    'hank-web': {
      tags: ['regression'], type: 'hank', flow: 'qa/web.flow.json', out: 'soren-artifacts/hank-web', lease: 'web',
      description: 'the installable web client opened in Chrome through Hank, screenshot kept',
      serve: { static: 'docs' },
    },
    'swift-kit': { type: 'cmd', cmd: 'swift', args: ['test'], cwd: 'apple/SnapEyeKit', lease: 'build', description: 'SnapEyeKit package tests', tags: ['regression'] },
    'mac-app': { type: 'cmd', cmd: 'scripts/fast/mac-ci.sh', args: ['both'], lease: 'build', description: 'native Mac app unit and UI suites (fake capture) in a 3-CPU Tart guest, not on the host Mac', tags: ['ci-like'] },
    'ios-ci': { type: 'cmd', cmd: 'scripts/fast/ios-ci.sh', args: ['both'], lease: 'build', description: 'iOS unit and UI suites in a 3-CPU Tart guest, like the GitHub macOS runner', tags: ['ci-like'] },
    android: { type: 'gradle', cwd: 'android', unit: 'testDebugUnitTest', lease: 'build', description: 'Android unit tests', tags: ['regression'] },
  },
  release: { requireGreen: ['fmt', 'clippy', 'engine', 'core', 'web-unit', 'web-e2e', 'web-studio', 'web-i18n', 'web-pwa', 'web-a11y', 'web-mobile', 'hank-web', 'swift-kit'] },
};
