# Releasing SnapEye for Windows

## Cut a release

1. Set `version` in the root `Cargo.toml` (the Store wants the first release to be `1.0.0`; the
   MSIX adds a fourth number, `.0`, which the Store reserves). Update `CHANGELOG.md`. Merge to
   `main` with CI green.
2. Push a tag that matches: `git tag windows-v1.0.0 && git push origin windows-v1.0.0`.
3. `Release (Windows)` builds x64 and ARM64, packages each, bundles the two MSIX files, writes
   `SHA256SUMS`, and publishes a GitHub release with the two portable zips and the checksums.

"Run workflow" on the same workflow does everything except publish, for a dry run. The files are in
the run's `release-files` artifact for 30 days.

## What is in a release

- `SnapEye-X.Y.Z-windows-x64.zip` and `-arm64.zip`: portable. A `portable.txt` beside the program
  keeps settings in `SnapEyeData` next to it. `SnapEye.exe --install` installs it for the user.
- `SnapEye-X.Y.Z-windows.msixbundle` (workflow artifact only): both architectures, **unsigned**, for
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
