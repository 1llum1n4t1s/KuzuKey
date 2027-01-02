// swift-tools-version: 6.1
import Foundation
import PackageDescription

let swiftSettings: [SwiftSetting] = [
    .enableUpcomingFeature("ExistentialAny"),
    .enableUpcomingFeature("MemberImportVisibility"),
    .enableUpcomingFeature("InternalImportsByDefault"),
]

let hasCopiedSources = FileManager.default.fileExists(
    atPath: Context.packageDirectory + "/Sources/SwiftUtils"
)

let copiedTargets: [Target] = [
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
]

let goldenGenDependencies: [Target.Dependency] = hasCopiedSources
    ? ["SwiftUtils", "EfficientNGram", "DictionaryData"]
    : [
        .product(name: "Algorithms", package: "swift-algorithms"),
        .product(name: "Transformers", package: "swift-tokenizers"),
    ]

let package = Package(
    name: "swift-golden",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(url: "https://github.com/apple/swift-algorithms", exact: "1.2.1"),
        .package(url: "https://github.com/ensan-hcl/swift-tokenizers", exact: "0.0.1"),
        .package(url: "https://github.com/apple/swift-collections", exact: "1.7.8"),
    ],
    targets: (hasCopiedSources ? copiedTargets : []) + [
        .executableTarget(
            name: "GoldenGen",
            dependencies: goldenGenDependencies + [
                .product(name: "Collections", package: "swift-collections"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
    ]
)
