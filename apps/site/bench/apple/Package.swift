// swift-tools-version: 6.2
import PackageDescription

let package = Package(
  name: "PlayerBench",
  platforms: [.macOS(.v15)],
  dependencies: [.package(path: "../../../../packages/xvp-apple")],
  targets: [
    .executableTarget(name: "Stock", path: "Stock"),
    .executableTarget(name: "WithXVP", dependencies: [.product(name: "XVP", package: "xvp-apple")],
                      path: "WithXVP", swiftSettings: [.define("WITH_XVP")])
  ]
)
