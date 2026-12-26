// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "XVPMac",
    platforms: [.macOS(.v15)],
    dependencies: [.package(path: "../../packages/xvp-apple")],
    targets: [
        .executableTarget(
            name: "XVPMac", dependencies: [.product(name: "XVP", package: "xvp-apple")],
            path: "Sources",
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
        .testTarget(
            name: "XVPMacTests", dependencies: ["XVPMac"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        )
    ]
)
