// swift-tools-version: 6.1
import PackageDescription

let package = Package(
    name: "swift-golden-converter",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(name: "AzooKeyKanaKanjiConverter", path: "../../../.."),
    ],
    targets: [
        .executableTarget(
            name: "ConverterGolden",
            dependencies: [
                .product(name: "KanaKanjiConverterModule", package: "AzooKeyKanaKanjiConverter"),
                .product(name: "SwiftUtils", package: "AzooKeyKanaKanjiConverter"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
        .executableTarget(
            name: "ApiGolden",
            dependencies: [
                .product(name: "KanaKanjiConverterModule", package: "AzooKeyKanaKanjiConverter"),
                .product(name: "SwiftUtils", package: "AzooKeyKanaKanjiConverter"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
        .executableTarget(
            name: "BundleGolden",
            dependencies: [
                .product(name: "KanaKanjiConverterModuleWithDefaultDictionary", package: "AzooKeyKanaKanjiConverter"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
    ]
)
