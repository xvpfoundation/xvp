// swift-tools-version: 6.2
import PackageDescription

func finderExtension(_ name: String) -> Target {
    .executableTarget(
        name: name, dependencies: ["FinderMedia", .product(name: "XVP", package: "xvp-apple")],
        path: "Extensions/" + name, exclude: ["Info.plist"],
        swiftSettings: [.unsafeFlags(["-application-extension"])],
        linkerSettings: [.unsafeFlags(["-Xlinker", "-e", "-Xlinker", "_NSExtensionMain", "-Xlinker", "-application_extension"])]
    )
}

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
        .target(
            name: "FinderMedia", dependencies: [.product(name: "XVP", package: "xvp-apple")],
            path: "Extensions/FinderMedia", swiftSettings: [.unsafeFlags(["-application-extension"])]
        ),
        finderExtension("FilmPreview"),
        finderExtension("FilmThumbnail"),
        .testTarget(
            name: "XVPMacTests", dependencies: ["MacUI", "FinderMedia"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        )
    ]
)
