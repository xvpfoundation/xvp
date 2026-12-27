// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "XVP",
    defaultLocalization: "en",
    platforms: [.iOS(.v18), .macOS(.v15), .tvOS(.v18)],
    products: [.library(name: "XVP", targets: ["XVP"])],
    targets: [
        .binaryTarget(name: "XVPBridge", path: "XVPBridge.xcframework"),
        .target(
            name: "XVP", dependencies: ["XVPBridge"],
            resources: [.copy("PrivacyInfo.xcprivacy"), .process("Resources")],
            linkerSettings: [
                .linkedFramework("VideoToolbox"), .linkedFramework("CoreText"),
                .linkedLibrary("c++"), .linkedLibrary("iconv")
            ]
        ),
        .testTarget(name: "XVPTests", dependencies: ["XVP"], resources: [.process("Fixtures")])
    ]
)
