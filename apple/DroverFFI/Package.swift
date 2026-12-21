// swift-tools-version: 6.2
// Drover's Rust core for Swift: the XCFramework and UniFFI 0.33 bindings `scripts/build-apple-ffi.sh` generates.
import PackageDescription

let package = Package(
    name: "DroverFFI",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "DroverFFI", targets: ["DroverFFI"])],
    targets: [
        .binaryTarget(name: "DroverFFIRust", path: "DroverFFIRust.xcframework"),
        .target(
            name: "DroverFFI",
            dependencies: ["DroverFFIRust"],
            swiftSettings: [.swiftLanguageMode(.v6)],
            linkerSettings: [
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Foundation"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
        .testTarget(
            name: "DroverFFITests",
            dependencies: ["DroverFFI"],
            swiftSettings: [.swiftLanguageMode(.v6)]
        ),
    ]
)
