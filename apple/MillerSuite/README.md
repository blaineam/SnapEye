# MillerSuite (copy)

Sources of the shared MillerSuite package from github.com/blaineam/ark at commit
`5d426d79653c21cfe52cf46d2134ff34ffe3e562`, plus purchase checks that are written for ark and not in it yet: refunded subscriptions
are known as well as refunded lifetimes, a purchase is checked at the date Apple signed it, and Apple's App Store marks are required
in the certificates. They touch `Access`, `AppleTrust`, `CertificateMarker` (new), `JWS`, `StoreKitSource`, `Stores` and `Verifier`;
`PurchaseChecksTests` in SnapEyeKit tests them. Once ark has them, refresh this copy; the script refuses an ark commit without them.

One change, made by the script: `SuiteCatalog.isForeverFree` answers no. In ark it is a guard for another app, which SnapEye never
asks about.

Do not edit here: change it in ark, where its tests run, then refresh this copy with
`apple/scripts/sync-miller-suite.sh <ark commit>`.
