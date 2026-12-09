# Security Audit

- **Last audit:** 2026-12-09 (AI-assisted, Claude, iterative loop)
- **Audited commit:** 815de7f368e702d3e250aa2c1953a3d9c0aa205d
- **Result:** clean with accepted risks (owner decision on Chromecast cast server below)
- **Method:** see AUDIT-PROMPT.md template (checklist + fix-until-clean loop)

## Findings fixed
| # | Severity | Area | Summary | Fix commit |
|---|----------|------|---------|------------|
| 1 | Medium | Supply chain | serde_json 1.0.154 had RUSTSEC-2026-0650 (stack overflow parsing untrusted JSON), -0649, -0659; the remote parses phone-supplied JSON. Bumped to 1.0.157. Also moved off yanked serde 1.0.229 to 1.0.230. | 815de7f368e702d3e250aa2c1953a3d9c0aa205d |
| 2 | Low | Memory/robustness | `percent_decode` in the browser output server sliced a `str` at a byte offset and could panic on a multi-byte character after `%` (request thread only, after no auth). Now uses checked slicing; unit test added. | 815de7f368e702d3e250aa2c1953a3d9c0aa205d |

## Accepted risks (do not re-raise)
- Cast server (`BrowserServer::start_for_cast`) is plain HTTP on the LAN, slide pictures only, behind a 96-bit random token. A Chromecast cannot pin the computer's key, so it cannot use the encrypted remote. The browser page and WebSocket are loopback-only with Host checks and a token.
- Test fixtures flagged by gitleaks (cast-device-test-key.pem, ws_browser.rs token, StreamKeyKeychainTests key, windows-app.ps1 test token) are dummy values, not live secrets.
- Unmaintained-crate warnings from cargo audit (chrono, paste, ttf-parser, zbus family) have no advisory with a vulnerability.
- zizmor reports 3 low "self-repository" notes in ms-store/store workflows; not exploitable.

## Owner action required
- None blocking. Optional: decide whether to keep Chromecast casting given the plain-HTTP LAN frame server (see accepted risk).
- Branch protection is the owner's call (not changed).

## History
| Date | Commit | Passes | Result |
|------|--------|--------|--------|
| 2026-12-09 | 815de7f368e702d3e250aa2c1953a3d9c0aa205d | 2 | clean with accepted risks |
