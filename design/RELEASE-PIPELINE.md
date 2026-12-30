# Automated release pipeline (owner direction, 2026-12-03)

Goal: one automated pipeline, driven by GitHub Actions (and Xcode Cloud where it works), that turns a merge
into a **semver-tagged release** for every platform, including the direct downloads (DMG, exe, APK), with
a **tag as the go-ahead**: nothing is published or submitted to a store until the full gate (design/RELEASE-GATE.md) is
green on the release commit, and a `v*` tag is the owner's approval (the per-release approval clicks were removed on 2026-12-30).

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
4. **Go-ahead** (the pushed `v*` tag itself; the GitHub Environment `release` has no required reviewer, only the v* tag rule and the secrets).
5. **Publish** (automatic once the gate and builds are green): publish the GitHub release, merge the site links (the portfolio
   mirror picks up `docs/` on its next run, and a `repository_dispatch` notify job triggers it immediately), push
   the cask/AUR/Flathub updates.
6. **Store submission** (automatic after publish, through `release-promote`): Microsoft Store (submission API with the reserved
   product `9NP76PPPCS87`), Google Play (API: upload the AAB to the SnapEye Beta closed-testing track first,
   promote to production in the `release-promote` stage), App Store Connect (TestFlight beta group first, then submit for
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
- Dry-run by default: every publish or submit step does nothing unless it runs in the live `release`
  environment on a tag.
- Every step is idempotent and re-runnable; a failed store submission never blocks the GitHub release.
- The pipeline never touches store listings text or screenshots without the owner's separate approval.


---

# As built (release-pipeline worker, 2026-12-03)

Everything below exists in the repository and is tested as far as free CI and a local machine allow. **Nothing
has been tagged, published or submitted.** Dry runs are the default everywhere.

## The files

| What | Where |
|---|---|
| Version source of truth | `VERSION`, written and checked by `scripts/version.sh` (logic in `scripts/release/version.py`) |
| Next version, changelog roll | `scripts/release/next_version.py` |
| Release PR, tag | `.github/workflows/release-pr.yml`, `tag-release.yml` |
| Pipeline | `.github/workflows/release.yml` and the reusable `build-windows.yml`, `release-macos.yml`, `build-apple-stores.yml`, `build-android.yml`, `linux-packages.yml` |
| Store steps | `scripts/release/play.py`, `asc.py`, `msstore.py`; text edits in `downstream.py` |
| Environments | `scripts/release/setup-environments.sh` (already run: `release` and `release-promote` exist) |
| Tests | `scripts/release/tests/` (39 unit tests, `release-tools.yml` in every wave, `scripts/local-ci.sh stage release`) |

## Versioning

`VERSION` holds `X.Y.Z`, `X.Y.Z-beta.N` or `X.Y.Z-rc.N`. `scripts/version.sh set|bump|get|code|core|check` writes or checks 14
consumers: the Cargo workspace version (the MSIX, zips, installer and Linux packages read it), `Cargo.lock`'s workspace
crates, `tauri.conf.json`, the Android `versionName`/`versionCode` defaults, `MARKETING_VERSION` and
`CURRENT_PROJECT_VERSION` in the three `project.yml` files (iOS, macOS, camera extension), the Homebrew cask, the Nix
flake, the AUR `pkgver` (`-` becomes `_`), and the newest AppStream `<release>`. The four Info.plists must use
`$(MARKETING_VERSION)` and `$(CURRENT_PROJECT_VERSION)` (the macOS two were hard-coded `1.0`/`1` and were changed);
`check` fails otherwise. `release-tools.yml` runs `check` and the script tests in every wave and on pull requests that
touch a consumer.

Build numbers: `code` = `major*1,000,000 + minor*10,000 + patch*100 + pre`, where `pre` is the beta N (1..49), 49 plus the
candidate N (1..49) for a release candidate, or 99 for a final, so `1.0.0-beta.2 < 1.0.0-rc.1 < 1.0.0 < 1.0.1`, and it fits Play's 2.1 billion limit. Android uses it directly. Apple builds use
`<code>.<GITHUB_RUN_NUMBER>` (passed on the xcodebuild command line, so a re-run of one version still uploads and
the camera extension matches its app); `MARKETING_VERSION` is always the plain `X.Y.Z`.

**The tag decides where a release goes** (there is no approval click; see the environments below). **Beta tags**
`vX.Y.Z-beta.N` and **release-candidate tags** `vX.Y.Z-rc.N` build everything, publish a GitHub *pre-release* (never
"latest"), and reach only the tester channels (TestFlight, the Play `SnapEye Beta` track). They never touch the site,
Homebrew, the AUR, the Microsoft Store, Play production, App Review or Flathub, nor the Play store page: its text and
pictures are one page for every track, so only a final release sends them. A final `vX.Y.Z` goes to production
everywhere. A candidate sorts below its final version in TestFlight and Play (see build numbers). Both environments accept
any `v*` tag, so no rule change is needed for `-rc.N` tags. The rule itself is shared by every app (`blaineam/ark/release`),
and `release-rule.yml` plays both kinds of tag against these workflows, with every store replaced by a stand-in, on each
change to them. Where each tag may go is listed in `.github/release-channels.yml`.

## Next version and the release PR

Why not release-please: the repository's commits are mostly not Conventional Commits, release-please cannot write
Android version codes, Xcode build numbers, plists, the cask or the PKGBUILD without per-file annotations, and it
is one more third-party action holding a write token. `next_version.py` is ~150 lines, unit-tested against real git
repositories.

Rules: breaking (`!` or a `BREAKING CHANGE:` footer) = major; `feat` = minor; `fix`, `perf`, `revert` and any commit with
no conventional prefix = patch; only `docs`, `chore`, `ci`, `test`, `style`, `build`, `refactor` = no release. Commits
whose subject starts `release:` or `Release` are ignored. No `vX.Y.Z` tag yet: the first release is **1.0.0** (what the
Store wants). Force another version with the `release_as` input of the Release PR workflow (a beta, a major).

`release-pr.yml` runs on every push to `main` (one cheap Linux job), force-pushes branch `release/next` with the
version bump, every consumer and the rolled `CHANGELOG.md` (your hand-written `[Unreleased]` notes become the release
notes, plus the commit list), and opens or updates the PR "Release X.Y.Z". It then starts `release.yml` on that branch
as a dry run (a separate "Release" run on `release/next`, started by dispatch). Merge the PR (squash, subject `release: vX.Y.Z`): `tag-release.yml` sees `VERSION` change, checks the
changelog has the section, creates the tag through the API and starts `release.yml` on it with `dry_run=false`. **It
is off until the repository variable `SNAPEYE_RELEASE_AUTOTAG` is `true`.** The old `windows-v*` trigger is gone
(`release-windows.yml` deleted).

## What a tag does

1. **plan**: checks the tag equals `VERSION` and every consumer matches.
2. **gate**: calls `wave.yml` (every build and test workflow) on the tag. A red wave stops the release.
3. **build and sign**, in parallel, each a reusable workflow you can also run alone from the Actions tab:
   - Windows (`build-windows.yml`): x64 and ARM64 builds; programs signed with Authenticode when the PFX secrets
     exist; portable zips; the unsigned MSIX bundle (Store only, never attached); the single-file per-user
     installer `SnapEye-Setup-X.Y.Z.exe`, which is **Inno Setup 6** (the hosted Windows image already has 6.7.1; a pinned `choco install
     innosetup --version=6.4.3` is the fallback) used as a carrier only: it unpacks the right-architecture program to a temp folder and runs
     the app's own `SnapEye.exe --install` (`--install --quiet` for `/VERYSILENT`), so install logic stays in
     `install.rs` and Settings > Apps uninstalls through the app. Why Inno: free, permissive licence, standard,
     silent switches, and no custom launcher code to maintain. `scripts/ci/windows-installer-smoke.ps1` installs it
     silently on the runner, checks the files and the Apps entry, runs the installed CLI and uninstalls.
   - macOS (`release-macos.yml`): Developer ID DMG `SnapEye-X.Y.Z.dmg`, notarised and stapled when the Developer ID and
     notary secrets exist and the run is live; otherwise an ad hoc `-adhoc` DMG (dry run only, a live run refuses to
     attach it).
   - iOS and Mac App Store (`build-apple-stores.yml`, `scripts/ci/apple-archive.sh`): archive + export on `macos-26`
     with Xcode's **cloud-managed signing** (`-allowProvisioningUpdates` and the App Store Connect API key), so no
     certificates or profiles are stored as secrets. Without the key it archives unsigned (proves it builds).
   - Android (`build-android.yml`): signed APK (release, the direct edition) and AAB (store artifact only, the Google
     Play edition: `-PsnapeyeStore=play`, scanned by `play_edition.py`) from the upload keystore, the
     signature compared with the committed `android/signing-cert.sha256`, version code read back from the APK; debug-signed
     dry run otherwise.
   - Linux (`linux-packages.yml`): deb, rpm, AppImage, tar.gz for x86-64 and arm64, plus a Flatpak bundle
     (`SnapEye.flatpak`, a step added to that workflow). In a live run these come from the gate's own build of the same
     commit (same artifact names); a dry run builds them.
4. **candidate**: assembles the files, fails if any platform is missing, writes `SHA256SUMS` and the notes from the changelog,
   uploads them as the `release-candidate` artifact, and (live) creates the **draft** GitHub release and pushes branch
   `release/site-links-vX.Y.Z` with the prepared site links (not merged).
5. **Stage 1, environment `release`** (no reviewer): `publish` (publishes the draft, merges the site links into `main` with
   `[ci skip]`, dispatches the portfolio mirror), `downstream` (Homebrew cask pull request on the tap, AUR push),
   `testflight` (altool upload of both builds, then `asc.py testflight`), `play-beta` (AAB to the closed track named
   `SnapEye Beta`, as a **draft** release unless the variable `PLAY_RELEASE_STATUS` is `completed`). The Play API names a custom
   track by its name, not by the number in the Play Console address (that gave "Track not found" in the first live run);
   `play.py` checks the name against the edit's own track list before it uploads anything.
6. **Stage 2, environment `release-promote`** (no reviewer; anything that reaches a public store): `ms-store`, `play-production`
   (staged rollout, 20%), `app-store-review` (attach build, submit for review), `flathub` (pull request on the Flathub repo).

Neither environment has a required reviewer (removed on 2026-12-30: a pushed tag is the go-ahead) and both accept deployments only from `v*` tags, so push a version tag only when that version is meant to go to every store, and not while a version is in App Review or waiting on a reply to Apple, unless replacing it is the point. A store job whose
credentials are missing runs in dry-run mode and says so; a failed store job never blocks the GitHub release.

## Dry run

`workflow_dispatch` on `release.yml` from any branch (default `dry_run: true`, optional fake `version`) and the release
PR both run: every platform build, the candidate assembly with all its checks, and a `dry-stages` job that runs every
store script in its dry-run mode (it prints the exact requests) and the cask, PKGBUILD, Flathub and site edits on copies.
No gate, no approval, no publish, no submission; the dry-run jobs never see the environment secrets. Only a run on a
`v*` tag with `dry_run=false` is live.

Local checks: `scripts/local-ci.sh stage release` (version consistency and 39 script tests), `stage workflows`
(actionlint, zizmor).

## Decisions

- **Xcode Cloud: not used.** The owner's notes (2026-10-12) say builds cannot be submitted through Xcode Cloud; a workflow also
  could not be unit-tested or dry-run from this repository. The iOS and Mac App Store archives are built on GitHub
  `macos-26` runners instead (`xcodebuild archive` + cloud signing, upload with `altool` and the API key). If cloud signing
  turns out not to cover something (the camera extension's system-extension entitlement needs a provisioning profile
  and is not enabled yet), build locally with `rocket build SnapEye` and upload from the Mac; the rest of the pipeline is unchanged.
- **Windows installer tool**: Inno Setup as a carrier, above.
- **Store secrets are environment secrets**, so a dry run or a pull request can never read them. Signing secrets (needed
  at build time, before approval) are repository secrets; only maintainers can push tags.
- **Microsoft Store API**: it can create a submission by cloning the last published one, swap the package, upload it and
  commit it. It cannot create a product's *first* submission, set pricing or listing text here, or recover a submission
  a previous call left half-made. Haven's lessons apply: a failed submission must be deleted before the next attempt, the
  portal's own Submit button ignores what the API staged, so never mix them on one draft. SnapEye is free, so Haven's expired-sale
  commit block should not occur. The pipeline stages the package and, only when the variable `MSSTORE_COMMIT` is `true`, commits.
  The **first** submission (and the listing) is made by hand in Partner Center; the reservation expires if not submitted within
  three months of 2026-12-03.
- **Store listing text and screenshots are never touched** by the pipeline.

## Secrets and variables

Set secrets with `gh secret set NAME --repo blaineam/SnapEye` (repository) or `--env release` / `--env release-promote`
(environment). Everything is optional: a missing secret makes that step a dry run, except that a **live** run refuses to
attach unsigned dry-run files to the GitHub release.

| Name | Where | What and how to get it |
|---|---|---|
| `SNAPEYE_SIGN_PFX_BASE64`, `SNAPEYE_SIGN_PFX_PASSWORD` | repository | Windows Authenticode certificate as `base64 -i cert.pfx`. Optional; without it SmartScreen warns |
| `MACOS_DEVELOPER_ID_P12_BASE64`, `MACOS_DEVELOPER_ID_P12_PASSWORD` | repository | "Developer ID Application" certificate exported from Keychain as .p12, base64 |
| `MACOS_DEVELOPER_ID_IDENTITY` | repository | The certificate's common name, e.g. `Developer ID Application: Name (TEAMID)` |
| (notarisation) | - | Uses the App Store Connect key below (`notarytool --key`); no Apple ID or app-specific password is needed |
| `ASC_KEY_P8_BASE64`, `ASC_KEY_ID`, `ASC_ISSUER_ID`, `APPLE_TEAM_ID` | repository (build) and environments `release`, `release-promote` | App Store Connect > Users and Access > Integrations > Team Keys: a key with the App Manager role (needed for cloud signing, upload, TestFlight and review). `.p8` as `base64 -i AuthKey_X.p8` |
| `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | repository | The upload keystore (`android/tools/setup-signing.sh` creates it and `android/signing-cert.sha256`, which must be committed) |
| `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` | environments `release`, `release-promote` | Google Cloud service account with the Play Android Developer API on, invited in Play Console > Users and permissions with release rights for SnapEye Studio. The JSON key's text |
| `MSSTORE_TENANT_ID`, `MSSTORE_CLIENT_ID`, `MSSTORE_CLIENT_SECRET` | environment `release-promote` | Partner Center > Account settings > Tenants: associate an Entra tenant, then Users > Add Azure AD application > Manager role, create a client secret |
| `PORTFOLIO_DISPATCH_TOKEN` | repository | Fine-grained PAT on `blaineam/blaineam.github.io` with Contents read-write (same as Blip and Glint's `notify-portfolio.yml`) |
| `HOMEBREW_TAP_TOKEN` | environment `release` | PAT with pull-request rights on the tap repository |
| `AUR_SSH_PRIVATE_KEY` | environment `release` | The private half of an SSH key whose public half is on the AUR account that maintains `snapeye` |
| `FLATHUB_TOKEN` | environment `release-promote` | PAT able to fork and open pull requests on `flathub/io.github.blaineam.SnapEye` (exists only after Flathub accepts the app) |
| variable `SNAPEYE_MSIX_IDENTITY_NAME`, `_PUBLISHER`, `_PUBLISHER_DISPLAY` | repository | Already set |
| variable `SNAPEYE_RELEASE_AUTOTAG` | repository | `true` lets a merged release PR tag and start the pipeline |
| variable `SNAPEYE_TAP_REPO` | repository | e.g. `blaineam/homebrew-tap` |
| variable `PLAY_RELEASE_STATUS` | repository | `draft` (default, required until Play has reviewed the app once) or `completed` |
| variable `MSSTORE_COMMIT` | repository | `true` to let the pipeline commit the Store submission itself |

One-time settings the owner must make in GitHub: Settings > Actions > General > "Allow GitHub Actions to create and
approve pull requests" (for `release-pr.yml`), and, if `main` is protected, allow the Actions bot to push (the site
links commit) or merge branch `release/site-links-vX.Y.Z` by hand.

## Not exercised yet (and why)

- Nothing has run in GitHub Actions: per-push CI is off, so the coordinator's wave covers `release-tools`; the first
  full dry run is `gh workflow run release.yml` (default inputs) or the first release PR.
- The App Store Connect, Play and Microsoft Store calls are unit-tested against fake servers and print their requests in
  dry-run, but have never met the real services (the App Store Connect record now exists, SnapEye Studio, Apple ID 6842521947, one universal iOS and macOS record, and `asc.py` is pinned to it and refuses any app whose bundle id is not `com.blainemiller.snapeye`; the Microsoft Store product does not exist yet).
- Cloud-managed signing of the Mac App Store pkg and the Apple Distribution export, and `altool` upload, are untested.
- The Inno installer, signing, and the Windows smoke test run only on a Windows runner.

## Draft release and release candidate, tested without publishing

`scripts/release/candidate.py` holds the two steps that make a release candidate: `assemble` (gathers every download, fails
when any platform is missing, refuses ad hoc or debug-signed files when live) and `draft` (creates a DRAFT release with
`--verify-tag`, so it never makes a tag; replaces an earlier *draft* of the same tag; refuses to touch a published release).
`tests/test_candidate.py` runs both against a fake `gh`: each missing platform, unsigned files live and in a dry run, the exact
`gh` calls (draft yes, publish never, prerelease for betas), and the shape of `release.yml` (only `publish` can use
`--draft=false`, behind the `release` environment; every store job is live-only and behind an environment; no job makes a tag).
The same two steps run for real in every dry run, on the files the wave built.

## App Store Connect

`asc.py testflight` adds the processed build to every *internal* TestFlight group of the pinned app (or to groups named with
`--group`, repeatable). The `testflight` job (environment `release`) uploads both archives with `altool`, then calls it;
without the three ASC secrets it only prints what it would do.

## Release notes per store

GitHub gets the changelog section; the stores get their own short texts in `design/store-notes/` (Apple What's New, Play 500 characters, Microsoft Store), checked by `test_store_notes.py` for length, forbidden words and, for Apple, no other platform's name. The runbook for release day is `RELEASE-RUNBOOK.md`.

## Finishing a release whose store jobs failed (`store-finish.yml`)

The tag cannot move once the GitHub release is published, so a failed or skipped store job is finished from `main` instead:

```
gh workflow run store-finish.yml --ref main -f tag=vX.Y.Z -f run_id=<tag run id> -f build=<code.N the build number App Store Connect holds>
```

That plans only. The environments accept deployments only from `v*` tags, so a real run is dispatched from a tag that
`release.yml` ignores, put on the commit that holds the workflow (for example `vX.Y.Z-finish.1`): `--ref vX.Y.Z-finish.1 ... -f apply=true`.

By default it only plans: the `plan` job checks that the tag, the run and the build number agree (the run built the tag's
commit; `code.(run number + 100)` equals `build`), takes the Android bundle from that run's `store-android` artifact and prints
every call each script would make, with no credentials. `-f apply=true` does it for real: `play` (closed track with the nine
listings, no new upload if Play already holds the version code) and `testflight` (the group step only, no upload) wait for the
owner's approval of `release`, then `msstore` (the Store draft, filled; `commit` is off so it is never sent to certification) and `review` (attach the build to the existing version and submit; a version Apple returned is
resubmitted through its returned submission) waits for `release-promote`. `-f steps=tracks` only lists the track names Play
knows. The scripts and the store content (listings, art, App Review notes) come from the dispatched commit (main for a plan); Google Play production, Partner
Center and the Microsoft Store are never touched.

An internal TestFlight group with access to all builds receives every processed build by itself; `asc.py testflight` leaves it
alone (Apple answers 422 "Cannot add internal group to a build" if asked to add one by hand).
