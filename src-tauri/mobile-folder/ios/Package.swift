// swift-tools-version:5.5
import PackageDescription

let package = Package(
    name: "tauri-plugin-mdict-folder",
    platforms: [.iOS(.v15)],
    products: [.library(name: "tauri-plugin-mdict-folder", type: .static, targets: ["MdictFolder"])],
    dependencies: [.package(name: "Tauri", path: "../.tauri/tauri-api")],
    targets: [.target(name: "MdictFolder", dependencies: [.byName(name: "Tauri")], path: "Sources")]
)
