// swift-tools-version: 6.1
// golden データ（Swift 6.4.3 で実測した値）を作る小さなパッケージ。使い方は README.md。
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
        // engine/Package.resolved と同じ版に固定する
        .package(url: "https://github.com/apple/swift-algorithms", exact: "1.2.1"),
        .package(url: "https://github.com/ensan-hcl/swift-tokenizers", exact: "0.0.1"),
        // DictionaryBuilder が OrderedCollections を使う。engine/Package.resolved と同じ版
        .package(url: "https://github.com/apple/swift-collections", exact: "1.7.7"),
    ],
    targets: [
        // engine/Sources から copy-sources.ps1 でコピーする（Sources/SwiftUtils・Sources/EfficientNGram は git に入れない）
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
        // DictionaryManagement の Entry と DataStructure（copy-sources.ps1 でコピー。PValue.swift だけ git に入れる）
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
                // heap モード（swift-collections の Heap の実測）
                .product(name: "Collections", package: "swift-collections"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
    ]
)
