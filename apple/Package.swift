// swift-tools-version: 6.2
// Drover's thin SwiftUI shell: `@Observable` models and Liquid Glass views over Rust `DroverFFI`.
import PackageDescription

let strict: [SwiftSetting] = [.swiftLanguageMode(.v6)]

let package = Package(
    name: "Drover",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "DroverUI", targets: ["DroverUI"])],
    dependencies: [.package(path: "DroverFFI")],
    targets: [
        .target(
            name: "DroverUI",
            dependencies: [.product(name: "DroverFFI", package: "DroverFFI")],
            swiftSettings: strict
        ),
        .testTarget(
            name: "DroverUITests",
            dependencies: ["DroverUI"],
            swiftSettings: strict
        ),
    ]
)
