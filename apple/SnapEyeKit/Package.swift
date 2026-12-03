// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "SnapEyeKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [.library(name: "SnapEyeKit", targets: ["SnapEyeKit"])],
    targets: [
        .target(name: "SnapEyeKit"),
        .testTarget(
            name: "SnapEyeKitTests",
            dependencies: ["SnapEyeKit"],
            resources: [.copy("Fixtures")]
        ),
    ]
)
