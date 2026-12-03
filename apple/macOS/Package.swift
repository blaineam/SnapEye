// swift-tools-version:5.9
import Foundation
import PackageDescription

// Logic of the macOS app that needs no UI and no screen-recording permission, so it is
// unit-tested on any Mac (and on the hosted CI runner). The app target in project.yml
// links this package. Pieces shared with iOS move to ../SnapEyeKit once it lands.
//
// The microphone clean-up is Rust (crates/snapeye-micclean-ffi). When its static library has been
// built (scripts/build-clean-lib.sh) the package links it and defines HAVE_SNAPEYE_CLEAN; without
// it everything still builds and the clean-up reports that it is not available.
let here = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let libDir = here.appendingPathComponent("../../target/aarch64-apple-darwin/release").standardized.path
let haveClean = FileManager.default.fileExists(atPath: libDir + "/libsnapeye_micclean_ffi.a")

var targets: [Target] = [
    .target(name: "SnapEyeMacCore",
            dependencies: haveClean ? ["CSnapEyeClean"] : [],
            swiftSettings: haveClean ? [.define("HAVE_SNAPEYE_CLEAN")] : []),
    .testTarget(name: "SnapEyeMacCoreTests", dependencies: ["SnapEyeMacCore"],
                resources: [.copy("Golden")]),
]
if haveClean {
    targets.append(.target(name: "CSnapEyeClean",
                           linkerSettings: [.unsafeFlags(["-L", libDir]), .linkedLibrary("snapeye_micclean_ffi")]))
}

let package = Package(
    name: "SnapEyeMacCore",
    platforms: [.macOS(.v14)],
    products: [.library(name: "SnapEyeMacCore", targets: ["SnapEyeMacCore"])],
    targets: targets
)
