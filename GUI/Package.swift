// swift-tools-version: 6.0
import PackageDescription

let rustBackend: [LinkerSetting] = [
  .unsafeFlags([
    "-L", "../backend/target/release", "-ldistinguished_core",
    "-framework", "Security", "-framework", "SystemConfiguration",
  ])
]

let package = Package(
  name: "Distinguished",
  platforms: [.macOS(.v15)],
  products: [.executable(name: "Distinguished", targets: ["Distinguished"])],
  targets: [
    .target(name: "CRustBridge", path: "CRustBridge", publicHeadersPath: "include"),
    .executableTarget(
      name: "Distinguished", dependencies: ["CRustBridge"], path: "Distinguished",
      linkerSettings: rustBackend),
    .testTarget(
      name: "DistinguishedTests", dependencies: ["Distinguished"], path: "Tests/",
      linkerSettings: rustBackend),
  ]
)
