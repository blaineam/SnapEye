# Releasing SnapEye for Windows

## Cut a release

Releases are cut by the automated pipeline (`design/RELEASE-PIPELINE.md`): merge the "Release X.Y.Z" pull request,
the tag `vX.Y.Z` builds everything into a draft release, and nothing is published until the owner approves the
`release` environment. `VERSION` is the one place the version lives (`scripts/version.sh`); the Store wants the
first release to be `1.0.0` (the MSIX adds a fourth number, `.0`, which the Store reserves).

A dry run (build everything, publish nothing): run the `Release` workflow from the Actions tab (the default inputs).
The Windows files are in the run's `release-candidate` artifact for 30 days.

## What is in a release

- `SnapEye-X.Y.Z-windows-x64.zip` and `-arm64.zip`: portable. A `portable.txt` beside the program
  keeps settings in `SnapEyeData` next to it. `SnapEye.exe --install` installs it for the user.
- `SnapEye-Setup-X.Y.Z.exe`: one file, per user, no administrator prompt (Inno Setup carrying the app's own `--install`).
- `SnapEye-X.Y.Z-windows.msixbundle` (workflow artifact only, `store-windows`): both architectures, **unsigned**, for
  the Microsoft Store, which signs it. It is not attached to the public release because it cannot be
  installed by hand without a certificate.

## Microsoft Store (free)

One-time (done 2026-12-03): the Store name "SnapEye" was taken, so the reserved product name is **SnapEye Studio** (Store ID `9NP76PPPCS87`, https://apps.microsoft.com/detail/9NP76PPPCS87; the reservation must be submitted within three months or it is lost). The package display name in the manifest matches it. The three repository variables below are set from the product identity page. Original instructions: reserve the name in Partner Center, then set three repository variables from the product
identity page (Settings > Secrets and variables > Actions > Variables):

- `SNAPEYE_MSIX_IDENTITY_NAME` (Package/Identity/Name)
- `SNAPEYE_MSIX_PUBLISHER` (Package/Identity/Publisher, the `CN=...` string)
- `SNAPEYE_MSIX_PUBLISHER_DISPLAY` (Package/Properties/PublisherDisplayName)

Until they are set, packages carry a placeholder identity and the Store will reject them. Each
release: upload the `.msixbundle` from the run's artifact in a new submission, fill in the listing,
and submit. The package declares `runFullTrust` (the app is a normal desktop program), microphone
and webcam, and a command-line alias `snapeye-cli`.

Inside the Store package the per-user installer (`--install`) is not needed, and "start with
Windows" through the registry does not apply; a packaged startup task is a later improvement.

## Not covered yet

- Linux packages (deb, rpm, AppImage, Flatpak) and macOS.
- Code signing for the GitHub-release exe (SmartScreen will warn until it builds reputation, or a
  certificate is added).
