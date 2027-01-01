# Paid Studio: what needs the plan, who has it, how every platform proves it

Owner decisions (2026-12-13):

- **Studio is playable by anyone but useless for real use without the plan.** Without it,
  everything works (cameras, scenes, titles, overlays, slides, switching, the autopilot, the
  mixer, the preview) **except recording and going live.** Plain SnapEye capture (screenshots,
  screen recording with sound, the phone-as-camera companion) stays free and never calls the
  licensing service. The earlier "one camera free" limit is dropped.
- **Four ways to have the plan:** a standalone subscription (monthly $4.99 or yearly $39.99, the
  yearly with a 7-day free trial), a standalone lifetime purchase (price not set; plan id
  `snapeye-studio-lifetime`), or an active **Miller Suite** or **Miller Ultimate** subscription,
  which both include Studio. Suite and Ultimate stay subscription-only. A lifetime buyer keeps
  Studio for ever.

The engine side is `crates/studio-host/src/entitlement.rs` and is built. This note is the one spec
the web, Apple, Android and desktop work follows.

## 1. What needs the plan

| Free preview (everything else) | Needs the plan |
|---|---|
| Every camera and source, scenes and layouts, titles, overlays, the brand bug, slides inside the app, the rundown and cues, captions, autopilot, the mixer, the program preview, saving and opening projects, editing and exporting recordings already made | **Recording**: starting a recording of the program and of each camera |
| | **Going live**: streaming (RTMP and the like), SRT, NDI, the virtual camera, the virtual microphone, slides sent to another screen, and on the Mac the program monitor window and the program or slides on another display |

**Slides to another screen is an output**, so it is on the plan's side: a second display, a cast
device or a browser page puts the slide in front of an audience, which is going live in the sense
that matters. The slide rail and the preview inside the app are free. (If the owner wants second
displays free, remove the `pres_output` line in `gate`; it is one line.)

**The Mac's own outputs** (owner decision 2026-12-18: "those should all be paid") are the virtual
camera, the virtual microphone, the program monitor window and the Audience or Presenter picture on
another display. The Mac app runs them itself rather than through a press, so before starting one
it asks the same gate through `snapeye_studio_refusal(h, id, arg)` (`StudioState::refuse_start`):
`vcam_on`, `vmic_on`, `monitor_on` with `true`, and `pres_output` with `{"on": true}`. A refusal
opens the paywall like any other; `snapeye_studio_vcam_start` and `snapeye_studio_mic_start`
also return `-2` when refused, so no caller can start them unpaid. Moving a running one (another
sound device, the monitor sent to another display, Audience changed to Presenter on a display that
is on) is not a start and is never refused. On iPhone and iPad the native presenter's "Present"
asks `pres_output` the same way when another screen is connected (presenting on the device's own
screen stays free).

### The gated press list (final, the engine's `entitlement::gate`)

| Press | Refused when | `feature` |
|---|---|---|
| `record` | no recording is under way or being prepared (pressing it during one is stop or cancel, never refused) | `recording` |
| `stream_start` | always | `live` |
| `stream_ndi` | `arg.on` is not `false` | `live` |
| `vcam_on` | `arg` is not `false` (a bare toggle counts as a start) | `live` |
| `vmic_on` | `arg` is not `false` | `live` |
| `monitor_on` | `arg` is not `false` (the Mac's program monitor window; asked by the host, not pressed) | `live` |
| `pres_output` | `arg.on == true` (the flat shape `{id, on}` the page sends) | `live` |

Everything else is free, including setting up a destination (`stream_dest_save`, `stream_key`,
`stream_select`, `stream_backup`), `stream_stop`, and turning any output off. Clients that turn the
virtual camera or microphone off must send an explicit `false`.

The recording door is checked a second time where the files are opened (`Rig::press_record`), so no
other route reaches a file writer. Per-camera (ISO) recording is part of `record`, so it needs
nothing of its own.

### Exactly what a refused press answers

```json
{"ok": false, "error": "Recording and going live need SnapEye Studio. You can try everything else.",
 "code": "paid_feature", "feature": "recording", "plan": "free"}
```

One English sentence for every refusal on every platform (`entitlement::REASON`). Interfaces
translate it by `code` and choose the button by `plan`: `free` is "Try free for 7 days" or
"Subscribe", `expired` is "Renew", and a "Restore purchases" link sits beside either. `feature`
(`recording` or `live`) says which button to mark.

### The state item (so a lock is drawn before anything is pressed)

```json
{"kind": "entitlement", "id": "entitlement", "plan": "free", "paid": false,
 "locked": ["recording", "live"], "enforced": true}
// with a grant it also carries "source" and, unless it is a lifetime, "expires_at" (unix seconds)
```

The item is kept small because it rides in every state answer (the poll has a byte budget). The
sentence is the refusal's `error` / `entitlement::REASON`, not in the item; the grace period is 7 days.
`locked` is empty when the plan works (`trial`, `active`, `grace`).

### The UI states (every platform, the same)

- **Plans button (Apple, App Store builds).** In the Studio top bar left of the states and Help (on a
  phone on its side, in the glass chip in the picture's corner), id `StudioPlansButton`. A gem with
  no word (VoiceOver: "Plans"), drawn in code on a 48 by 48 grid (`StudioGem`). No plan held: a white
  cut gem with a sparkle on a tile in the bar's own colours (the secondary button's surface and line
  with the soft accent over it). The gem wiggles for under a second about 4 s after the Studio appears
  and then every 40 s (`StudioPlansWiggle`), never with Reduce Motion and never while live, recording or
  about to be. Any plan held (a trial or one shared by another app too): no more wiggle, and the same
  gem as a small grey outline, same place, opening the plan sheet. On a narrow bar it makes way for
  the Live and Recording states. It never counts and never counts down. The press area is 44 pt for a
  finger. It takes the place of the "Free preview" mark below, because both open the same sheet.
- **Free preview (everywhere else).** A small, always visible "Free preview" mark in the Studio header. The Record
  and Go Live buttons are drawn **enabled and labelled with a lock**, never hidden or greyed
  without a reason; pressing one opens the paywall (not an error banner). Virtual camera,
  virtual microphone, NDI and "send slides to a screen" show the same lock and the same paywall,
  and so do the Mac's program monitor window and displays (with "Part of the Studio plan." beside
  them).
- **Paywall.** The sentence above, what the plan costs (from the store product, never typed into
  the app), the optional-support line (below), **Subscribe** and **Restore purchases**, and
  "Keep trying everything else" which closes it. For `expired`, **Renew** replaces **Subscribe**.
- **Plan item in settings.** The plan name, `source` ("App Store", "Licence", "Miller Suite"),
  the date it ends (or "never" for lifetime), Manage and Restore.
- **While recording or live when the plan lapses.** The recording or stream is **not cut**: only
  starting a new one is refused. The paywall appears when it ends.
- **Never destroyed.** Being locked deletes, hides or blocks nothing already made: recordings,
  saved projects (all open and edit fully), edit lists, exports and titles stay. Only starting a
  new recording or going live is off.

## 2. The entitlement model

Plans: `free`, `trial`, `active`, `grace`, `expired`. `trial`, `active` and `grace` run everything;
`free` and `expired` get the free preview.

The engine does not know *which* purchase made someone entitled. The host hands it a **grant**:

```json
{"plan": "active", "expires_at": 1767225600, "source": "storekit"}
```

`plan` is `active` or `trial` (or `free` / `null` for none); `expires_at` is Unix seconds, or
`null` for a period that never ends (**lifetime**); `source` is free text for the settings page
(`storekit`, `licence`, `suite`). Standalone, lifetime, Suite and Ultimate all arrive as this one
shape.

- Before `expires_at` the plan is `trial` or `active`; for 7 days after it, `grace`; then
  `expired`. A grant with no `expires_at` is `active` for ever.
- **Offline:** the host keeps the last grant it proved and gives it to the engine at launch, so no
  network is needed to start. The 7-day grace (`GRACE_DAYS`) covers a trip or a store outage and
  matches the licence verifier's offline grace, so a platform passes the licence's `exp` as
  `expires_at` and **adds no second grace of its own**.
- **No account for the free preview.** Nothing in it calls StoreKit or the licensing service.

### The gate is off until the app speaks

An engine whose app has never called `set_entitlement` (even with `None`) refuses nothing and
draws no locks, so the command line, headless tests and any build not yet wired behave as before.
**Every shipping app must call it at launch**, with the stored grant or `null` for none; from then
on the gate is on. The state item says so with `"enforced": true`.

### Who can set it

Only the embedding app: Rust `StudioState::set_entitlement(Option<Grant>)`, C
`snapeye_studio_set_entitlement(h, json)` (additive, in `studio_host.h`). The wire protocol
(`handle`, `snapeye_studio_dispatch`, the phone remote, the page) has no operation that sets a
plan, so a remote client can only be refused. The honest limit: the code is open (section 4), so a
rebuilt app can grant itself a plan. The gate keeps every client of a genuine build honest and
puts the check in one place. It is not copy protection and is not meant to be.

## 3. How each platform proves it, and which purchases count

All platforms call `set_entitlement` at launch with the last proven grant and again on every
change (purchase, renewal, restore, lapse). They take the **best** of every proof they have.

| Platform | Proof | Grant |
|---|---|---|
| iPhone, iPad, Mac App Store | StoreKit 2 `Transaction.currentEntitlements` and `.updates`: the SnapEye products below **and** the Miller Suite products through the shared `MillerSuite` package | `expires_at` = the transaction's `expirationDate` (`null` for the lifetime non-consumable); `trial` when `offerType == .introductory` |
| Mac direct download, Windows, Linux, Android | The licensing service: a signed licence `SNP1.<claims>.<sig>` verified **offline** against the pinned Ed25519 keys in `Licensing/clients/endpoints.json` (`clients/swift`, `kotlin`, `ts`), refreshed in the background. A Suite or Ultimate licence carries `studio` through the plan's `includes: {snapeye: [studio]}` | the licence's `exp` (`0` = never, so lifetime) |
| Android on Google Play | None. The Play edition is free, sells nothing and names no plan, price or purchase in the app or on Play (owner decision, December 2026) | never one |

**Android today:** the app has no Studio of its own and no paid feature of its own (the engine is not linked, see
`RELEASING-ANDROID.md`), so neither edition has the licensing verifier above. The direct APK's Remote shows the plan of
the computer it is paired with; the Play edition says only that the computer didn't start a refused press. If Studio
comes to Android, its paid part goes into the direct APK alone, unlocked with a licence.

**Product ids** (already in `Licensing/catalog.json`, `catalog.live.json`; the catalog product is
`snapeye`, prefix `SNP1`, feature `studio`, apps `snapeye-ios`, `snapeye-mac`, `snapeye-android`,
`snapeye-windows`, `snapeye-linux`):

| Purchase | Licensing plan id | Apple product id |
|---|---|---|
| Standalone monthly | `snapeye-studio-monthly` | `com.blainemiller.snapeye.studio.monthly` |
| Standalone yearly (7-day free trial) | `snapeye-studio-yearly` | `com.blainemiller.snapeye.studio.yearly` |
| Standalone lifetime (price not set) | `snapeye-studio-lifetime` | `com.blainemiller.snapeye.studio.lifetime` |
| Miller Suite monthly / yearly | `suite-monthly`, `suite-yearly` | `com.blainemiller.snapeye.suite.suite.monthly` / `.yearly` |
| Miller Ultimate monthly / yearly | `ultimate-monthly`, `ultimate-yearly` | `com.blainemiller.snapeye.suite.ultimate.monthly` / `.yearly` |

The Suite and Ultimate rows reuse the shared `MillerSuite` mechanism rather than a parallel one.
StoreKit entitlements are per bundle id, so Suite coverage in SnapEye is carried by the Suite
package and worker exactly as for the other apps.

**Sharing between the apps** (iPhone, iPad, Mac App Store; `SharedPlans.swift`). A Suite or Ultimate plan bought in another app opens
Studio here, and one bought here opens the others. The MillerSuite package keeps Apple's signed record of the purchase in the shared
keychain group (`com.blainemiller.suite`) and in the person's private iCloud database (`iCloud.com.blainemiller.suite`), and checks
the signature against Apple's root certificate on every read. `StudioPlanStore` asks the App Store and the keychain first, then
passes purchases on and reads iCloud in the background; the better of the two plans becomes the grant (`source: "suite"` for a
shared one). It looks again when the app comes to the front. Purchases count only from the apps in `SharedPlans.sellers`: an app
that joins the bundles needs its icon in `apple/Paywall/Bundle icons.xcassets` and its bundle id there. A plan for games only does not
open Studio. The three standalone Studio purchases are not shared: they are SnapEye's own.
The record has to carry Apple's App Store certificate marks and is checked at the date Apple signed it, so it outlives the
certificate. When Apple refunds a plan, the app that sold it passes Apple's signed word on the next time it is opened, and the other
apps let go of that one paid period (or of the lifetime purchase). No answer from the App Store changes nothing.

**The App Store paywall** (iPhone, iPad, Mac App Store) is the shared picture screen from the `MillerSuite` package, copied into
`apple/MillerSuite` with `apple/scripts/sync-miller-suite.sh`. It sells all seven products above. `StudioPlanStore` does the buying
and `StudioShowcaseStore` hands its products to the screen; pictures are in `apple/Paywall`, words in `PaywallContent.swift`. The
download Mac build keeps the plain list, because its plans come from the licensing service and not from the App Store. The bundle
pictures read the private Suite registry, which the build embeds when it is given one (`apple/scripts/embed-suite-registry.sh`).

**Restore purchases** is in every build's paywall and plan settings (StoreKit `AppStore.sync()`;
licensing: re-read the account's licence). A purchase on one store is linked to the others through
the service's `/v1/link/apple` and `/v1/claim`, so an iPhone subscriber can unlock Windows.

**The environment switch.** `licensed.wemiller.com` is up. Clients read `active` in
`Licensing/clients/endpoints.json` (`test` or `live`); it can stay `live` once the live catalog
carries SnapEye, which it does. Only a debug build honours the `LICENSING_ENV` override for testing.

### What must gain SnapEye (work for the owner and other sessions; this note edits none of it)

1. **`_shared/MillerSuite` `SuiteCatalog.suiteUtilities`** (public repo, bundle ids only, no
   prices): add `"com.blainemiller.snapeye": .utility`, and the macOS bundle id if it differs.
2. **App Store Connect, Miller Suite and Miller Ultimate groups** (`_shared/rocket/scripts/
   miller-suite.mjs`): create SnapEye's own Suite and Ultimate subscription products
   `com.blainemiller.snapeye.suite.<tier>.<period>` (four products), exactly as for the other
   apps, in addition to SnapEye's standalone group (`monthly`, `yearly` with a 7-day introductory
   free offer, and the lifetime non-consumable).
3. **`Licensing/catalog.json` and `catalog.live.json`:** SnapEye's plans and the Suite/Ultimate
   `includes: {snapeye: [studio]}` are already there. The lifetime plan carries a placeholder price
   from an earlier note; the owner has not set one, so treat it as unset and set it when decided.
   Microsoft Store product ids for the same plans are not yet in the catalog (Google Play has none).
4. **Microsoft Store:** the matching in-app products and subscriptions.

### Paid-feature wording (App Store guideline 2.3.2)

Every paywall, store listing and settings page labels what is paid and says, in the nine
languages, the shared line from `Licensing/i18n/optional-support.json` (render it with
`node scripts/gen-i18n.ts SnapEye <outDir>`): the purchase is **optional**, it funds new features
and fixes for new operating system releases, and one person makes all of it. Capture and the free
preview say so too. Remove "free, no in-app purchases" from every listing (the drafts in
`appstore-metadata*.md` and the store notes still carry it).

## 4. The licence question (decided 2026-12-13: option A; `LICENSE` is unchanged)

Facts: the repository is AGPL-3.0-or-later and the owner is its only copyright holder (1,293 of
1,293 human commits). v1.0.0 is already published under the AGPL with Studio free; those 1.0.0
sources and builds stay free and AGPL for ever and cannot be recalled. The gate is small and in
open code, so it is removable by anyone who builds from source.

- **A. Keep the AGPL, sell the official builds and the convenience (DECIDED by the owner).** The gate and
  the engine stay open. People pay for the signed, notarized, store-delivered builds, updates,
  support and the licence service. Anyone may build from source and remove the gate, as the AGPL
  allows, and a fork must stay open too. Cost: no real enforcement, and the listing can no longer
  say "free" without "capture is free" (the README should say how the paid builds relate to the
  source). Best fit with the open identity and "no accounts, nothing sent to us" for the free
  preview. Nothing in the code changes.
- **B. Dual-license the Studio crates.** As sole copyright holder the owner may release Studio
  (`crates/studio-*`) from the next version under a commercial or source-available licence beside
  the AGPL that forbids removing the gate. Real protection. Cost: the repo is no longer AGPL-only,
  contributors would need a CLA, the 1.0.0 code stays AGPL for ever, and `LICENSE`, the README,
  the store copy and the AGPL-only dependency check all change.
- **C. Open core.** Capture and the apps stay AGPL; the paid Studio crates move to a private
  repository built into the official apps only. Strongest protection and the largest change (CI,
  and the public Flathub, AUR and Homebrew builds would ship without Studio).

Decision: **A**, with the gate as built. B and C stay recorded here only as what was considered.

## 5. Decisions (2026-12-13; no open questions)

1. **Slides to another screen, cast or browser stay gated** (`pres_output` with `{id, on: true}`):
   they put the program in front of an audience. The slide rail and in-app preview stay free.
2. **Licence: option A**, keep AGPL-3.0-or-later, `LICENSE` unchanged (section 4).
3. **Lifetime price** is not set. The apps show the store's own price string and never type a
   number, so nothing in the apps changes when it is set.
4. **Captions, autopilot and director** are free because they were not listed.

## 6. Work for each platform (each owner; none started)

- **Apple (iOS, iPadOS, Mac):** a StoreKit 2 manager (SnapEye products plus the `MillerSuite`
  package) that feeds `snapeye_studio_set_entitlement`; the native panels draw the lock and the
  free-preview mark from the `entitlement` item and open the paywall on Record, Go Live, virtual
  camera and slide outputs; Restore; ASC products (section 3).
- **Windows, Linux, direct Mac, web Studio:** the licensing client (verify offline, refresh,
  restore) feeding the engine; the page reads the `entitlement` item and the refusal's `feature`
  for the same lock and paywall.
- **Android:** nothing to sell while the app has no Studio (section 3). No Play Billing; a paid Studio would come in the
  direct APK with the licensing verifier.
- **Store listings and site:** paid-feature labelling, price strings from the stores, the optional
  line, nine languages, in-app products, the pricing page, no "no in-app purchases" copy.
- **Tests (each platform):** locked state shown and Record and Go Live marked; the refusal
  translated; a grant unlocks; a lapse locks again without cutting a recording in progress;
  projects stay openable; restore works; offline launch uses the stored grant; a lifetime grant
  never lapses.

## 7. Windows, Linux and the direct Mac: how the licence reaches the engine (built)

`crates/snapeye-licence` is the one implementation (Rust, no UI): `verify` (the SNP1 format, strict
base64url, Ed25519 through `ring`, the revocation list; the Licensing repository's shared vectors
run in its tests), `grant` (licence to `{plan, expires_at, source: "licence"}`), `store` (one small
file beside the settings: licence, newest revocation list, install id, a checkout waiting),
`http` (HTTPS only, the computer's own trusted roots) and `service::Manager`.

- **At launch** the app builds the manager, which reads the stored licence, verifies it offline and
  calls `set_entitlement` straight away, with `None` when there is nothing; the gate is on from that
  moment. No network is needed.
- **Grant:** the licence's `exp` is the grant's `expires_at` (`0` becomes `null`, never) and no
  second grace is added; the engine's 7 days are the licence verifier's offline grace. A licence
  past its grace still maps to a grant with its past date, so the page says Renew. A licence for
  another app, without the `studio` feature, forged, or revoked gives no plan. Nothing is ever
  deleted when a plan lapses.
- **Background:** only someone with a stored licence or a purchase waiting is ever contacted (plain
  capture and the free preview make no call). Every 30 minutes: the signed revocation list, a
  refresh when under 7 days of the licence's 14 remain, and the claim of a waiting checkout. A
  failed call changes nothing.
- **Buying:** `POST /v1/checkout` for `snapeye` and the chosen plan, open the returned Stripe page
  (the address must be on `checkout.stripe.com`), remember the session, poll `POST /v1/claim`
  until the payment lands (a Checkout session is good for 7 days). Prices and the trial come from
  `GET /v1/plans/snapeye`; only the yearly plan carries `free_trial_days`.
- **Restoring:** a pasted `SNP1.` key is verified offline and kept; any other text is sent as a
  sign-in code (`/v1/claim {code, app, install_id}`); `cs_...` is a Checkout session; empty re-checks
  what is stored. Manage opens the site's FAQ (the service's billing portal is for backends only).
- **The page:** `ui/studio/plan-host.js` sets `window.snapeyePlan` only inside the app's own window
  (never in a phone or browser remote, which can only be refused); `plan.js` shows one button per
  plan with the service's price, the trial on the yearly plan only, and a key or code field.
- **Tests:** the crate's tests (vectors, grant mapping read back through the engine's own
  `Grant::from_json` and `plan_at`, refresh, lapse, revocation, restore, checkout, offline launch)
  run in CI; `SNAPEYE_TEST_PLAN=active|trial|expired|free` stands in for a licence in the scripted
  Windows runs that record from Studio, in debug builds only (`scripts/ci/no-test-plan.sh` checks
  the packaged programs).
- **Outside the page:** the Windows tray's virtual camera asks the same gate (`vcam_on`) before it
  starts; a refusal opens Studio with its paywall. A key bound to a gated press is gated as that press.
- **The direct Mac:** `studio-host-ffi` exposes the crate on the macOS slice only
  (`snapeye_licence_new|start|plans|checkout|claim_pending|restore|manage_url|free`, JSON in and out,
  blocking calls never on the main thread). `DirectStudioPlan` (app id `snapeye-mac`, store
  `~/Library/Application Support/SnapEye/studio-plan.json`) conforms to `StudioPlanProviding` and is
  injected by `StudioController` for the download build; the App Store build keeps StoreKit. The
  shared paywall has no text field, so Restore reads a licence key (or code-shaped text) from the
  clipboard and sends nothing else. Return URLs are the same two wemiller.com pages as elsewhere.
- **Lifetime:** `exp` 0 means never: active offline for good, no refresh is attempted, and only a
  signed revocation takes it away (tests: `a_never_expiring_licence_*`, `a_revoked_never_expiring_*`).
