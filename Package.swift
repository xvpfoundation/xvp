// swift-tools-version: 6.2
import PackageDescription

// The Apple SDK for apps that add this repository as a package. It takes the finished engine
// from the release. To work on the SDK, open packages/xvp-apple, which takes the one you built.
let package = Package(
    name: "XVP",
    defaultLocalization: "en",
    platforms: [.iOS(.v18), .macOS(.v15), .tvOS(.v18)],
    products: [.library(name: "XVP", targets: ["XVP"])],
    targets: [
        // `cargo xtask apple-pack` writes the address and the checksum.
        .binaryTarget(
            name: "XVPBridge",
            url: "https://github.com/xvpfoundation/xvp/releases/download/v0.3.0/XVPBridge.xcframework.zip",
            checksum: "9825d022c700ea7f33446489feca4b93f93294b50514d2afb7af57c339a8a616"
        ),
        .target(
            name: "XVP", dependencies: ["XVPBridge"], path: "packages/xvp-apple/Sources/XVP",
            resources: [.copy("PrivacyInfo.xcprivacy"), .process("Resources")],
            linkerSettings: [
                .linkedFramework("VideoToolbox"), .linkedFramework("CoreText"),
                .linkedLibrary("c++"), .linkedLibrary("iconv")
            ]
        )
    ]
)
