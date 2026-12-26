// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "XVPMac",
    platforms: [.macOS("14.4")],
    dependencies: [.package(path: "../xvp-apple")],
    targets: [
        .executableTarget(
            name: "XVPMac", dependencies: [.product(name: "XVP", package: "xvp-apple")],
            path: "Sources"
        ),
        .testTarget(name: "XVPMacTests", dependencies: ["XVPMac"])
    ]
)
