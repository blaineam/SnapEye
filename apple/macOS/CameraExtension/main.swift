import CoreMediaIO
import Foundation

// The SnapEye camera extension: a CoreMediaIO system extension that appears as "SnapEye Camera" in
// every app that lists cameras. It shows what SnapEye writes into the shared ring (read through the
// Rust reader in studio-vcam-ffi) and the no-signal card when SnapEye is not feeding it.
let source = SnapEyeProviderSource(clientQueue: nil)
CMIOExtensionProvider.startService(provider: source.provider)
CFRunLoopRun()
