// swift-tools-version:5.9
import PackageDescription

// Logic of the macOS app that needs no UI and no screen-recording permission, so it is
// unit-tested on any Mac (and on the hosted CI runner). The app target in project.yml
// links this package. Pieces shared with iOS move to ../SnapEyeKit once it lands.
let package = Package(
    name: "SnapEyeMacCore",
    platforms: [.macOS(.v14)],
    products: [.library(name: "SnapEyeMacCore", targets: ["SnapEyeMacCore"])],
    targets: [
        .target(name: "SnapEyeMacCore"),
        .testTarget(name: "SnapEyeMacCoreTests", dependencies: ["SnapEyeMacCore"],
                    resources: [.copy("Golden")]),
    ]
)
