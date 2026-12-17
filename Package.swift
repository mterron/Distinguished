// swift-tools-version: 6.0
import PackageDescription

let rustBackend: [LinkerSetting] = [
    .unsafeFlags(["-L", "backend/target/release", "-ldistinguished_core",
                  "-framework", "Security", "-framework", "SystemConfiguration"])
]

let package = Package(
    name: "Distinguished",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "Distinguished", targets: ["Distinguished"])],
    targets: [
        .target(name: "CRustBridge", path: "GUI/CRustBridge", publicHeadersPath: "include"),
        .executableTarget(name: "Distinguished", dependencies: ["CRustBridge"], path: "GUI/Distinguished",
                          linkerSettings: rustBackend),
        .testTarget(name: "DistinguishedTests", dependencies: ["Distinguished"], path: "GUI/Tests/",
                    linkerSettings: rustBackend),
    ]
)
