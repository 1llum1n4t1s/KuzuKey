// swift-tools-version: 6.1
import PackageDescription

let swiftSettings: [SwiftSetting] = [
    .enableUpcomingFeature("ExistentialAny"),
    .enableUpcomingFeature("MemberImportVisibility"),
    .enableUpcomingFeature("InternalImportsByDefault"),
]

let package = Package(
    name: "swift-golden",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(url: "https://github.com/apple/swift-algorithms", exact: "1.2.1"),
        .package(url: "https://github.com/ensan-hcl/swift-tokenizers", exact: "0.0.1"),
        .package(url: "https://github.com/apple/swift-collections", exact: "1.7.8"),
    ],
    targets: [
        .target(
            name: "SwiftUtils",
            dependencies: [.product(name: "Algorithms", package: "swift-algorithms")],
            swiftSettings: swiftSettings
        ),
        .target(
            name: "EfficientNGram",
            dependencies: [.product(name: "Transformers", package: "swift-tokenizers")],
            resources: [.copy("tokenizer")],
            swiftSettings: swiftSettings
        ),
        .target(
            name: "DictionaryData",
            dependencies: [
                "SwiftUtils",
                .product(name: "Collections", package: "swift-collections"),
            ],
            swiftSettings: swiftSettings
        ),
        .executableTarget(
            name: "GoldenGen",
            dependencies: [
                "SwiftUtils", "EfficientNGram", "DictionaryData",
                .product(name: "Collections", package: "swift-collections"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
    ]
)
