// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "SnapEyeKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [.library(name: "SnapEyeKit", targets: ["SnapEyeKit"])],
    dependencies: [
        // Shared feedback / rate / other-apps / support rows (public, MIT). Pinned exactly:
        // 1.5.0 is the first release with SnapEye in the suite registry.
        .package(url: "https://github.com/blaineam/MillerKit", exact: "1.5.0"),
    ],
    targets: [
        .target(name: "SnapEyeKit", dependencies: [.product(name: "MillerKit", package: "MillerKit")]),
        .testTarget(
            name: "SnapEyeKitTests",
            dependencies: ["SnapEyeKit"],
            resources: [.copy("Fixtures")]
        ),
    ]
)
