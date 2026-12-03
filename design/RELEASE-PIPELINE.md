# Automated release pipeline (owner direction, 2026-12-03)

Goal: one automated pipeline, driven by GitHub Actions (and Xcode Cloud where it works), that turns a merge
into a **semver-tagged release** for every platform, including the direct downloads (DMG, exe, APK), with
**human approval gates** before anything is published or submitted to a store. Nothing is released until the
full gate (design/RELEASE-GATE.md) is green on the release commit and the owner approves.

## Versioning
- One source of truth: a `VERSION` file (semver) at the repository root. A script, `scripts/version.sh`, reads
  it and writes every consumer: Cargo workspace version, Tauri config, MSIX manifest, Android `versionName`
  and a monotonically increasing `versionCode`, iOS and macOS `MARKETING_VERSION` and `CURRENT_PROJECT_VERSION`,
  the Linux packaging files, the cask. A CI test fails if any consumer disagrees with `VERSION`.
- Next version from Conventional Commits (`feat:` minor, `fix:` patch, `!` or `BREAKING CHANGE:` major) with a
  release-PR flow: a bot keeps a "Release X.Y.Z" pull request (changelog + `VERSION` bump) up to date; merging it
  creates the tag `vX.Y.Z` and starts the pipeline. Pre-releases: `vX.Y.Z-beta.N` go to beta tracks only.
- The existing `windows-vX.Y.Z` tag trigger is replaced by the single `vX.Y.Z` tag.

## Stages (all triggered by the tag, each a reusable workflow; dry run on every release PR)
1. **Gate**: re-run the full wave (`wave.yml`) on the release commit; everything must be green.
2. **Build and sign** (artifacts uploaded to a *draft* GitHub release):
   - Windows: x64 and ARM64 portable zips, a single-file installer `SnapEye-Setup-X.Y.Z.exe` (per-user,
     no admin; the same installer logic as `--install`, code-signed when a certificate secret exists),
     the unsigned MSIX bundle for the Store, SHA256SUMS.
   - macOS: Developer ID signed, notarised, stapled DMG in the owner's DMG style (`apple/macOS/scripts/build-dmg.sh`),
     plus the Mac App Store build.
   - iOS/iPadOS: App Store build. macOS and iOS can be built by Xcode Cloud workflows (a "start on tag" workflow
     per platform) or on GitHub macOS runners with `xcodebuild archive` + `rocket`/App Store Connect API upload,
     whichever works (see "Xcode Cloud" below).
   - Android: signed AAB (Play) and signed APK (direct download), both with the upload/release keys from secrets.
   - Linux: `.deb`, `.rpm`, AppImage, Flatpak bundle, AUR `PKGBUILD` bump, Nix flake lock, Homebrew cask bump.
3. **Release candidate** (automatic): draft GitHub release with every asset, the changelog, checksums; the site
   download links prepared (`scripts/set-download-links.py` run on a branch, not yet merged); a summary comment.
4. **Owner approval** (a protected GitHub Environment `release` with the owner as required reviewer).
5. **Publish** (after approval, still automatic): publish the GitHub release, merge the site links (the portfolio
   mirror picks up `docs/` on its next run, and a `repository_dispatch` notify job triggers it immediately), push
   the cask/AUR/Flathub updates.
6. **Store submission** (each behind the same approval): Microsoft Store (submission API with the reserved
   product `9NP76PPPCS87`), Google Play (API: upload the AAB to the SnapEye Beta closed-testing track first,
   promote to production on a second approval), App Store Connect (TestFlight beta group first, then submit for
   review with `rocket`), Mac App Store, Flathub.

## Secrets and variables the pipeline needs (owner sets them; never in the repo)
Windows code signing certificate (optional), Apple: App Store Connect API key (id, issuer, `.p8`), Developer ID
Application certificate + notarytool credentials, Apple Distribution certificate and provisioning profiles (or
match), Android upload keystore and Play API service account JSON, Microsoft Store API (Entra app: tenant,
client id, secret, seller id), a token for the portfolio mirror dispatch. The three `SNAPEYE_MSIX_*` variables
are already set.

## Xcode Cloud
Use it for iOS and macOS App Store builds if it can be made to work (the owner's notes say Xcode Cloud has been
blocked for other apps in 2026: if it still is, build on GitHub macOS runners and upload with the App Store
Connect API). Either way the workflow is started by the `vX.Y.Z` tag and produces a TestFlight build and a DMG.

## Rules
- Dry-run by default: every publish or submit step does nothing unless it runs in the approved `release`
  environment on a tag.
- Every step is idempotent and re-runnable; a failed store submission never blocks the GitHub release.
- The pipeline never touches store listings text or screenshots without the owner's separate approval.
