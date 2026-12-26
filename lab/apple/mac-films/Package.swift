// swift-tools-version: 6.2
import PackageDescription

// Another copy of the SDK can take the place of this one, to compare the two.
let sdk = Context.environment["XVP_PACKAGE"] ?? "../../../packages/xvp-apple"

let package = Package(
  name: "MacFilms",
  platforms: [.macOS(.v15)],
  dependencies: [.package(name: "XVP", path: sdk)],
  targets: [
    .executableTarget(
      name: "MacFilms", dependencies: [.product(name: "XVP", package: "XVP")], path: ".")
  ]
)
