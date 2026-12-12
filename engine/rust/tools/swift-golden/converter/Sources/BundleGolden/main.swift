// `Bundle.module`（SwiftPM が作る resource_bundle_accessor）が Windows で指す場所を実測する。
// 使い方は ../../README.md（converter の節）。モード:
//   `resolve [出力]`: 実行ファイルの場所・`Bundle.main`・`withDefaultDictionary()` が使った辞書フォルダー・
//                     絵文字辞書の有無を JSON で書く（出力を省くと標準出力）。
// `Bundle.module` は対象の内側でだけ見える internal なので、`DicdataStore` の private な `dictionaryURL` を
// Mirror で読んで、解決の結果を調べる（`@testable import` と `-enable-testing` が要る）。
@testable import KanaKanjiConverterModule
import Foundation
import KanaKanjiConverterModuleWithDefaultDictionary

func mirrorURL(_ value: Any, label: String) -> URL? {
    for child in Mirror(reflecting: value).children where child.label == label {
        return child.value as? URL
    }
    return nil
}

func resolve(out: String?) throws {
    let store = DicdataStore.withDefaultDictionary()
    let dictionaryURL = mirrorURL(store, label: "dictionaryURL")
    let emoji = TextReplacer.withDefaultEmojiDictionary()
    let fm = FileManager.default
    var result: [String: Any] = [:]
    result["argv0"] = CommandLine.arguments[0]
    result["mainBundleURLPath"] = Bundle.main.bundleURL.path
    result["mainBundleURLAbsoluteString"] = Bundle.main.bundleURL.absoluteString
    result["mainResourceURLPath"] = Bundle.main.resourceURL?.path ?? NSNull()
    result["executablePath"] = Bundle.main.executablePath ?? NSNull()
    result["dictionaryURLPath"] = dictionaryURL?.path ?? NSNull()
    result["dictionaryURLAbsoluteString"] = dictionaryURL?.absoluteString ?? NSNull()
    result["dictionaryURLIsFileURL"] = dictionaryURL?.isFileURL ?? NSNull()
    if let dictionaryURL {
        result["dictionaryExists"] = fm.fileExists(atPath: dictionaryURL.path)
        result["charIDExists"] = fm.fileExists(atPath: dictionaryURL.appendingPathComponent("louds/charID.chid").path)
        result["resourcesDirectory"] = dictionaryURL.deletingLastPathComponent().path
    }
    result["emojiDictionaryNonEmpty"] = !emoji.isEmpty
    let data = try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    if let out {
        try data.write(to: URL(fileURLWithPath: out))
    } else {
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write(Data("\n".utf8))
    }
}

let args = CommandLine.arguments
guard args.count >= 2 else {
    FileHandle.standardError.write(Data("usage: BundleGolden resolve [out]\n".utf8))
    exit(2)
}
switch args[1] {
case "resolve":
    try resolve(out: args.count >= 3 ? args[2] : nil)
default:
    FileHandle.standardError.write(Data("unknown mode: \(args[1])\n".utf8))
    exit(2)
}
