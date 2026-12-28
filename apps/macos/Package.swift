// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "XVPMac",
    defaultLocalization: "en",
    platforms: [.macOS(.v15)],
    dependencies: [.package(path: "../../packages/xvp-apple")],
    targets: [
        .executableTarget(name: "XVPMac", dependencies: ["MacUI"], path: "Launcher"),
        .target(
            name: "MacUI", dependencies: [.product(name: "XVP", package: "xvp-apple")],
            path: "Sources",
            resources: [.process("Resources")],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
        .testTarget(
            name: "XVPMacTests", dependencies: ["MacUI"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        )
    ]
)
