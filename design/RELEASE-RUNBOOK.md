# SnapEye 1.0.0 release runbook

Owner decision (2026-12-05): once a wave is fully green, submit to every store and bring the marketing site up to date.
**Nothing here is run until the coordinator says a wave is green.** Everything under "Dry run" can be run at any time
and publishes nothing. Background and the secrets table: `RELEASE-PIPELINE.md`. Gate status: `RELEASE-GATE.md`.

Legend: **auto** = the pipeline does it once approved, **owner** = needs the owner (a credential, a portal click or an
Apple/Google/Microsoft decision), **rocket** = the owner's `_shared/rocket` tool (Apple, Play, Microsoft Store).

## 0. Preconditions (check first, no side effects)

| Check | Command |
|---|---|
| A named wave is fully green, including `release-dry-run` | coordinator tells you the run id |
| One version everywhere | `scripts/version.sh check` and `cat VERSION` (the release PR sets `1.0.0`) |
| Release tests | `python3 -I -m unittest discover -s scripts/release/tests` |
| Workflow lint | `actionlint .github/workflows/*.yml && zizmor --min-severity medium .github` |
| Secrets present | `gh secret list --repo blaineam/SnapEye`, `gh secret list --env release ...`, `gh secret list --env release-promote ...` against the table in `RELEASE-PIPELINE.md` |
| Repo settings | Actions may create pull requests; the bot may push to protected `main`, or the owner merges `release/site-links-v1.0.0` |

## 1. Cut the release (auto, behind approvals)

1. Merge the "Release 1.0.0" pull request that `release-pr.yml` keeps open. It bumps `VERSION` and its 14 consumers
   and rolls `CHANGELOG.md`. The first release is `1.0.0` because the Microsoft Store wants it.
2. The merge tags `v1.0.0` (needs variable `SNAPEYE_RELEASE_AUTOTAG=true`), or run
   `gh workflow run release.yml --ref v1.0.0 -f dry_run=false` after creating the tag by hand.
3. `release.yml` runs the gate, builds and signs every platform, assembles the candidate and creates a **draft** GitHub
   release. Nothing is public yet.
4. Open the draft release, read the notes and the file list (Windows zips and Setup exe, DMG, APK, `.deb`/`.rpm`/AppImage/
   Flatpak, `SHA256SUMS`). Then approve environment **`release`** (owner, one click in Actions). That job publishes the
   draft, merges the site links, tells the portfolio to mirror `docs/`, bumps the Homebrew cask (pull request on the
   tap) and the AUR package, uploads both Apple builds and adds them to TestFlight's internal groups, and sends the
   Play beta.
5. Approve environment **`release-promote`** only when the beta builds look right. That sends the Microsoft Store
   submission, Play production (staged 20%), App Review for iOS and Mac, and the Flathub update.

## 2. Store by store

### Mac App Store and iOS App Store (one universal record, SnapEye Studio, Apple ID 6842521947)

| Step | Who | How |
|---|---|---|
| Copy, URLs, keywords, review notes | rocket | `appstore-metadata.md` (in the owner's checkout, not in git: it holds review contact details). Put `design/store-notes/apple-whats-new.txt` under `## whats_new`, then `rocket meta SnapEye --dry-run`, then `rocket meta SnapEye` |
| Editable drafts | rocket | `rocket draft SnapEye 1.0.0` |
| Build upload and TestFlight | auto | `testflight` job: `altool` upload of the `.ipa` and Mac `.pkg`, then `asc.py testflight` adds them to the internal groups. Owner-only fallback: `rocket build SnapEye` |
| Screenshots | rocket | `rocket shots SnapEye --upload` (Mac, iPhone, iPad sets; Duo and header images per the owner's earlier decision) |
| Export compliance, territories, price | rocket | `rocket compliance SnapEye`, `rocket territories SnapEye` (China excluded, per `appstore-metadata.md`), `rocket price SnapEye free`; each is read-only until `--apply` |
| QA gate and submit | owner | `rocket qa` until green, then `rocket submit SnapEye 1.0.0`. The pipeline's `app-store-review` job (environment `release-promote`) does the same through `asc.py review` if the owner prefers one place |
| Release type | owner | Manual release, so the owner chooses the day after approval |

Rule: no other platform's name in any App Store Connect text (`design/store-notes/apple-whats-new.txt` is tested for it).

### Google Play (SnapEye Studio, package from `android/app/build.gradle.kts`)

| Step | Who | How |
|---|---|---|
| Signed AAB | auto | `build-android.yml` with the upload keystore secrets |
| Beta track | auto | `play-beta` job (`play.py beta`): upload, `SnapEye Beta` track, release notes from `design/store-notes/play-whats-new.txt` |
| First review, listing, data safety, content rating | owner | Play Console; the API cannot create these. Until Play has reviewed once, `PLAY_RELEASE_STATUS` stays `draft` |
| Production | auto, approval | `play-production` job (`play.py promote`), staged rollout 20%, environment `release-promote` |

### Microsoft Store (SnapEye Studio, product 9NP76PPPCS87)

| Step | Who | How |
|---|---|---|
| Product, name, listing, pricing, age rating | owner | Partner Center. The API cannot create a product's first submission, so the **first** submission is entirely by hand: upload `SnapEye-1.0.0-windows.msixbundle` from the run's `store-windows` artifact (it is unsigned on purpose; the Store signs it), paste `design/store-notes/msstore-whats-new.txt`, submit. The name reservation expires three months after 2026-12-03 |
| Later versions | auto | `ms-store` job (`msstore.py submit`, through the Store API: fills the draft in nine languages with the screenshots and the package. It commits only when variable `MSSTORE_COMMIT=true`; otherwise the owner presses Submit in Partner Center (the portal ignores the API-staged copy, so upload there if the stage looks wrong) |

### Flathub

| Step | Who | How |
|---|---|---|
| First submission | owner | Open the new-app pull request on `flathub/flathub` from `packaging/linux/flatpak/io.github.blaineam.SnapEye.yml`; reviewers answer in the pull request. Needs the metainfo's release entry for 1.0.0 (the pipeline already writes it) |
| Updates after acceptance | auto, approval | `flathub` job (environment `release-promote`, secret `FLATHUB_TOKEN`) |

### GitHub release, Homebrew, AUR, Nix, packages

| Step | Who | How |
|---|---|---|
| Release files and notes | auto | draft created by `candidate.py draft`, published in step 1.4 |
| Homebrew | auto | cask bump pull request on `$SNAPEYE_TAP_REPO` (merge it) |
| AUR | auto | `git push` to `aur.archlinux.org/snapeye.git` with `AUR_SSH_PRIVATE_KEY` |
| Nix | auto | the flake in this repository is the package; the tag is enough (`nix run github:blaineam/SnapEye/v1.0.0`) |
| Direct downloads on the site | auto | `downstream.py site` + `set-download-links.py` (branch `release/site-links-v1.0.0` until approval) |

## 3. The site

Branch `site-1.0.0` holds the rewritten pages (features, FAQ, home, download copy). Order on release day:

1. Merge `site-1.0.0` to `main` at the same time as step 1.4. Its copy reads correctly with every row still "Soon", and each row turns live only when its link is filled in.
2. The `release` job fills the direct-download keys (Setup exe, DMG, Linux packages, Flatpak bundle) in `docs/assets/downloads.json`.
3. As each store accepts the app, the owner (or whoever is told) fills its key with the URLs under `_store_urls_when_live`
   in the same file and runs `python3 scripts/set-download-links.py`: `windows-store`, `mac-store`, `ios`, `android`,
   `flatpak`, `linux-aur-nix`. A row stays "Soon" until its store is live; never flip one early.
4. `python3 scripts/check-site.py` must pass; the portfolio mirrors `docs/` on the dispatch or its schedule.

## 4. Dry run of every step (publishes nothing)

| What | Command | Proves |
|---|---|---|
| Whole pipeline, all builds | `gh workflow run release.yml --ref main` (default `dry_run=true`), or the release-dry-run job in a wave | every platform builds, candidate assembles, every store script runs in dry-run |
| Draft and candidate logic | `python3 -I -m unittest discover -s scripts/release/tests -p test_candidate.py` | no platform missing, no publish path, no tag |
| Play | `python3 -I scripts/release/play.py beta --aab app.aab --version-code "$(scripts/version.sh code)" --notes design/store-notes/play-whats-new.txt` | request plan, no network |
| Microsoft Store | `python3 -I scripts/release/msstore.py submit --bundle x.msixbundle --commit` (no `--apply`) | request plan, no network |
| App Store Connect | `python3 -I scripts/release/asc.py testflight --platform ios --build "$(scripts/version.sh code).1"` (no `--apply`) | request plan, no network |
| Apple copy | `rocket meta SnapEye --dry-run` | what would be pushed |
| Apple state | `rocket status SnapEye`, `rocket stores SnapEye`, `rocket compliance SnapEye`, `rocket territories SnapEye`, `rocket price SnapEye` | live state, read-only |
| Notes limits and forbidden words | `python3 -I -m unittest discover -s scripts/release/tests -p test_store_notes.py` | length caps, wording rules |
| Site | `python3 scripts/check-site.py` | links and structure |

## 5. What only the owner can do

- Approve `release` and `release-promote` in Actions.
- Provide the secrets that are missing (`RELEASE-PIPELINE.md`: signing certificates, App Store Connect key, Play service account, Microsoft Store API app, tap token, AUR key, Flathub token, portfolio token).
- The first Microsoft Store submission and listing, the Play listing, data safety and first review, the Flathub pull request, App Review answers.
- Real-device checks that CI cannot do (listed in `RELEASE-GATE.md`: GPU encoders, a headset, real cameras).
- Merge the Homebrew pull request; merge `release/site-links-v1.0.0` if `main` is protected.

## 6. Localization (nine languages)

en-US plus zh-Hans, ja, de-DE, fr-FR, es-ES, ko, pt-BR and it, for every store:

- Apple: `appstore-metadata.<locale>.md` next to the English file in the owner's checkout (name, subtitle, keywords, promotional text, descriptions for Mac and iOS, What's New). `rocket loc status SnapEye` and `rocket loc lint SnapEye` are clean, and `rocket meta SnapEye --dry-run --locale all` passes against App Store Connect (9 of 9). Push with `rocket meta SnapEye --locale all` when told to. Review notes and the review contact stay English-only.
- Google Play: `design/store-notes/play/<locale>/`. Microsoft Store: `design/store-notes/msstore/<locale>/`. Flathub: `xml:lang` in the metainfo.
- Written by Claude, not by native speakers. Have a native speaker skim the marketing text before the first submission.
- Checked by `test_store_notes_i18n.py` (limits, wording rules, app name untranslated).

## 7. App Store Connect leftovers (before the first submit)

| Item | Who | Notes |
|---|---|---|
| App IDs for the extensions | owner (maybe none) | `com.blainemiller.snapeye` (Mac and iOS, one universal record, exists), `com.blainemiller.snapeye.camera` (Mac camera extension) and `com.blainemiller.snapeye.broadcast` (iOS broadcast extension). `xcodebuild -allowProvisioningUpdates` with the App Store Connect key normally registers them and their profiles itself; if the archive reports a missing App ID or capability (App Groups, the camera extension's system extension entitlement), register the identifier in the developer portal by hand with the same capabilities and re-run `apple-stores` |
| Internal TestFlight groups | exist | `asc.py testflight` adds every internal group; none needs creating |
| Screenshots | owner reviews, then rocket | the gallery in `design/screens/store-art/index.html`; real captures replace the provisional Studio renders (see `design/store-art/README.md`); upload with `rocket shots SnapEye --upload` only when a draft 1.0.0 version exists |
| Localized metadata | rocket | `rocket meta SnapEye --locale all` (dry run passes 9 of 9) |
| Age rating, privacy answers, export compliance | owner | answers decided in the owner's notes (age rating: dating No, location No); `rocket compliance SnapEye` reads the binary's encryption answer |
| Build upload | auto | `testflight` job (approval: `release`) or `rocket build SnapEye` |
| Submit | owner or auto | `rocket submit SnapEye 1.0.0`, or the `app-store-review` job (approval: `release-promote`) |
