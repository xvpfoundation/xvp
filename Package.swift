// swift-tools-version: 6.2
import PackageDescription

// The Apple SDK for apps that add this repository as a package. It takes the finished engine
// from the release. To work on the SDK, open packages/xvp-apple, which takes the one you built.
let package = Package(
    name: "XVP",
    platforms: [.iOS(.v18), .macOS(.v15), .tvOS(.v18)],
    products: [.library(name: "XVP", targets: ["XVP"])],
    targets: [
        // `cargo xtask apple-pack` writes the address and the checksum.
        .binaryTarget(
            name: "XVPBridge",
            url: "https://github.com/xvpfoundation/xvp/releases/download/v0.1.0/XVPBridge.xcframework.zip",
            checksum: "fb1a00ca1955bddee8de77a596cc58a16476f0b5a22b64be2451d70c65e62049"
        ),
        .target(
            name: "XVP", dependencies: ["XVPBridge"], path: "packages/xvp-apple/Sources/XVP",
            resources: [.copy("PrivacyInfo.xcprivacy")],
            linkerSettings: [
                .linkedFramework("VideoToolbox"), .linkedFramework("CoreText"),
                .linkedLibrary("c++"), .linkedLibrary("iconv")
            ]
        )
    ]
)
