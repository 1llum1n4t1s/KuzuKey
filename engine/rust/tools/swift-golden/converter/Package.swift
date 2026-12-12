// swift-tools-version: 6.1
// ConversionAlgorithms（Kana2Kanji と Core の各 Processing）の golden を、engine の本物のソースで作る小さなパッケージ。
// internal な `Kana2Kanji` を呼ぶので `@testable import` が要る（run.ps1 が `-Xswiftc -enable-testing` を付ける）。
// 親の swift-golden とは別パッケージにして、既存モードの挙動（ターゲット名・依存）を変えない。
// `ApiGolden` は ConverterAPI（KanaKanjiConverter・TemplateData など）の golden 用の別ターゲット。
import PackageDescription

let package = Package(
    name: "swift-golden-converter",
    platforms: [.macOS(.v13)],
    dependencies: [
        // engine/Package.swift（Zenzai トレイトなし。Windows の元ビルドと同じ）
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
        // `Bundle.module` の解決の実測（KanaKanjiConverterModuleWithDefaultDictionary の資源バンドル）
        .executableTarget(
            name: "BundleGolden",
            dependencies: [
                .product(name: "KanaKanjiConverterModuleWithDefaultDictionary", package: "AzooKeyKanaKanjiConverter"),
            ],
            swiftSettings: [.enableUpcomingFeature("ExistentialAny")]
        ),
    ]
)
