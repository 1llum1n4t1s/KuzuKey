// ConverterAPI の golden を作る。使い方は ../../README.md（converter の節）。
// モード: `template <出力> <入力 JSON>`（DateFormatter の書式）、`width <出力>`（applyingTransform(.fullwidthToHalfwidth) の対応表）、
// `api <出力> <入力 JSON> <Dictionary フォルダー> <絵文字辞書のファイル>`（requestCandidates の最終候補一覧）。
@testable import KanaKanjiConverterModule
import Foundation
import SwiftUtils

struct TemplateCaseJ: Codable {
    var format: String
    var type: String
    var language: String
    var seconds: Double
    var tzOffset: Int
}

struct TemplateResultJ: Codable {
    var format: String
    var type: String
    var language: String
    var seconds: Double
    var tzOffset: Int
    var result: String
}

func runTemplate(out: String, input: String) throws {
    let data = try Data(contentsOf: URL(fileURLWithPath: input))
    let cases = try JSONDecoder().decode([TemplateCaseJ].self, from: data)
    var results: [TemplateResultJ] = []
    for c in cases {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: c.language)
        formatter.calendar = Calendar(identifier: c.type == "japanese" ? .japanese : .gregorian)
        formatter.timeZone = TimeZone(secondsFromGMT: c.tzOffset)
        formatter.dateFormat = c.format
        let s = formatter.string(from: Date(timeIntervalSince1970: c.seconds))
        results.append(TemplateResultJ(format: c.format, type: c.type, language: c.language, seconds: c.seconds, tzOffset: c.tzOffset, result: s))
    }
    let enc = JSONEncoder()
    enc.outputFormatting = [.withoutEscapingSlashes]
    try enc.encode(results).write(to: URL(fileURLWithPath: out))
    print("template: \(results.count) cases, tz=\(TimeZone.current.identifier)")
}

// MARK: - eras

struct EraJ: Codable {
    var unixDay: Int
    var index: Int
    var ja: [String]
    var en: [String]
}

/// 和暦の元号の変わり目を、1 日ずつ走査して実測する（ICU の JapaneseCalendar の元号表）。
func runEras(out: String) throws {
    var gmt = Calendar(identifier: .japanese)
    gmt.timeZone = TimeZone(secondsFromGMT: 0)!
    func names(_ locale: String, _ date: Date) -> [String] {
        ["G", "GGGG", "GGGGG"].map { pattern in
            let f = DateFormatter()
            f.locale = Locale(identifier: locale)
            f.calendar = gmt
            f.timeZone = TimeZone(secondsFromGMT: 0)
            f.dateFormat = pattern
            return f.string(from: date)
        }
    }
    var result: [EraJ] = []
    var last = Int.min
    // 西暦 600 年（-1.1e11 秒付近）から 1900 年まで
    var day = -506_000
    while day < -25_000 {
        let date = Date(timeIntervalSince1970: Double(day) * 86400)
        let era = gmt.component(.era, from: date)
        if era != last {
            result.append(EraJ(unixDay: day, index: era, ja: names("ja_JP", date), en: names("en_US", date)))
            last = era
        }
        day += 1
    }
    let enc = JSONEncoder()
    enc.outputFormatting = [.withoutEscapingSlashes]
    try enc.encode(result).write(to: URL(fileURLWithPath: out))
    print("eras: \(result.count)")
}

// MARK: - width

struct WidthJ: Codable {
    var forward: [[String]]
    var reverse: [[String]]
    var forwardPairs: [[String]]
    var reversePairs: [[String]]
}

func runWidth(out: String) throws {
    var forward: [[String]] = []
    var reverse: [[String]] = []
    func scalarString(_ v: UInt32) -> String? {
        guard let u = Unicode.Scalar(v) else { return nil }
        return String(Character(u))
    }
    for v in UInt32(0) ..< 0x30000 {
        guard let s = scalarString(v) else { continue }
        let f = s.applyingTransform(.fullwidthToHalfwidth, reverse: false) ?? ""
        let r = s.applyingTransform(.fullwidthToHalfwidth, reverse: true) ?? ""
        if f != s { forward.append([s, f]) }
        if r != s { reverse.append([s, r]) }
    }
    // 半角カナ + 濁点・半濁点 / 結合濁点・結合半濁点（連続）
    var reversePairs: [[String]] = []
    var forwardPairs: [[String]] = []
    let marks: [UInt32] = [0xFF9E, 0xFF9F, 0x3099, 0x309A, 0x309B, 0x309C]
    for v in UInt32(0x3000) ... 0xFFEF {
        guard let a = scalarString(v) else { continue }
        for m in marks {
            guard let b = scalarString(m) else { continue }
            let pair = a + b
            let r = pair.applyingTransform(.fullwidthToHalfwidth, reverse: true) ?? ""
            let singles = (a.applyingTransform(.fullwidthToHalfwidth, reverse: true) ?? "") + (b.applyingTransform(.fullwidthToHalfwidth, reverse: true) ?? "")
            if r != singles { reversePairs.append([pair, r]) }
            let f = pair.applyingTransform(.fullwidthToHalfwidth, reverse: false) ?? ""
            let fsingles = (a.applyingTransform(.fullwidthToHalfwidth, reverse: false) ?? "") + (b.applyingTransform(.fullwidthToHalfwidth, reverse: false) ?? "")
            if f != fsingles { forwardPairs.append([pair, f]) }
        }
    }
    let enc = JSONEncoder()
    enc.outputFormatting = [.withoutEscapingSlashes]
    try enc.encode(WidthJ(forward: forward, reverse: reverse, forwardPairs: forwardPairs, reversePairs: reversePairs)).write(to: URL(fileURLWithPath: out))
    print("width: forward \(forward.count), reverse \(reverse.count), forwardPairs \(forwardPairs.count), reversePairs \(reversePairs.count)")
}

// MARK: - api

struct ApiCaseJ: Codable {
    var id: String
    var text: String
    var style: String
    var nBest: Int
    var typo: String
    var enRoman: Bool
    var kb: String
    var jaPred: String
    var enPred: String
    var fullWidth: Bool
    var halfWidth: Bool
    var query: String
    var providers: String
    var learn: Bool
    var emoji: Bool
}

struct ApiCandJ: Codable {
    var text: String
    var ruby: String
    var value: UInt32
    var composing: String
    var lastMid: Int
    var nData: Int
}

struct ApiRunJ: Codable {
    var main: [ApiCandJ]
    var first: [ApiCandJ]
    var prediction: [ApiCandJ]
    var english: [ApiCandJ]
}

struct ApiResultJ: Codable {
    var id: String
    var runs: [ApiRunJ]
}

func composingString(_ c: ComposingCount) -> String {
    switch c {
    case .inputCount(let n): "i\(n)"
    case .surfaceCount(let n): "s\(n)"
    case .composite(let l, let r): "(\(composingString(l)),\(composingString(r)))"
    }
}

/// `parseTemplate` を通った候補（text が data の word の連結と違い、word に `<` がある）の text は実行時刻・乱数で変わるので、
/// data の word の連結に置き換えて記録する（Rust 側も同じ規則）。
func goldenText(_ c: Candidate) -> String {
    let words = c.data.map(\.word).joined()
    return (words != c.text && words.contains("<")) ? "TEMPLATE:" + words : c.text
}

func summarize(_ cs: [Candidate]) -> [ApiCandJ] {
    cs.map {
        ApiCandJ(
            text: goldenText($0),
            ruby: $0.data.map(\.ruby).joined(),
            value: $0.value.bitPattern,
            composing: composingString($0.composingCount),
            lastMid: $0.lastMid,
            nData: $0.data.count
        )
    }
}

func predictionMode(_ s: String) -> ConvertRequestOptions.PredictionMode {
    switch s {
    case "autoMix": .autoMix
    case "manualMix": .manualMix
    default: .disabled
    }
}

func runApi(out: String, input: String, dict: String, emoji: String) throws {
    let data = try Data(contentsOf: URL(fileURLWithPath: input))
    let cases = try JSONDecoder().decode([ApiCaseJ].self, from: data)
    let dictURL = URL(fileURLWithPath: dict, isDirectory: true)
    let emojiURL = URL(fileURLWithPath: emoji)
    let replacer = TextReplacer { emojiURL }
    var results: [ApiResultJ] = []
    for c in cases {
        let memory = FileManager.default.temporaryDirectory.appendingPathComponent("ApiGolden-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: memory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: memory) }
        var options = ConvertRequestOptions(
            N_best: c.nBest,
            requireJapanesePrediction: predictionMode(c.jaPred),
            requireEnglishPrediction: predictionMode(c.enPred),
            keyboardLanguage: c.kb == "en_US" ? .en_US : .ja_JP,
            englishCandidateInRoman2KanaInput: c.enRoman,
            fullWidthRomanCandidate: c.fullWidth,
            halfWidthKanaCandidate: c.halfWidth,
            learningType: c.learn ? .inputAndOutput : .nothing,
            maxMemoryCount: 65536,
            shouldResetMemory: false,
            memoryDirectoryURL: memory,
            sharedContainerURL: URL(fileURLWithPath: ""),
            textReplacer: c.emoji ? replacer : .empty,
            specialCandidateProviders: c.providers == "default" ? KanaKanjiConverter.defaultSpecialCandidateProviders : [],
            typoCorrectionMode: c.typo == "enabled" ? .enabled : (c.typo == "disabled" ? .disabled : .automatic),
            metadata: .init(versionString: "api golden")
        )
        if c.query == "exact" {
            options.requestQuery = .完全一致
        }
        let style: InputStyle = switch c.style {
        case "roman": .roman2kana
        case "azik": .mapped(id: .defaultAZIK)
        default: .direct
        }
        let converter = KanaKanjiConverter(dictionaryURL: dictURL)
        var composing = ComposingText()
        composing.insertAtCursorPosition(c.text, inputStyle: style)
        var runs: [ApiRunJ] = []
        func record(_ r: ConversionResult) {
            runs.append(ApiRunJ(
                main: summarize(r.mainResults),
                first: summarize(r.firstClauseResults),
                prediction: summarize(r.predictionResults),
                english: summarize(r.englishPredictionResults)
            ))
        }
        let r1 = converter.requestCandidates(composing, options: options)
        record(r1)
        if c.learn, let top = r1.mainResults.first {
            converter.setCompletedData(top)
            converter.updateLearningData(top)
            converter.commitUpdateLearningData()
            record(converter.requestCandidates(composing, options: options))
        }
        results.append(ApiResultJ(id: c.id, runs: runs))
    }
    let enc = JSONEncoder()
    enc.outputFormatting = [.withoutEscapingSlashes]
    try enc.encode(results).write(to: URL(fileURLWithPath: out))
    print("api: \(results.count) cases")
}

let args = CommandLine.arguments
guard args.count >= 3 else {
    print("usage: ApiGolden template <out> <in> | width <out> | api <out> <in> <dict> <emoji file>")
    exit(2)
}
switch args[1] {
case "template":
    try runTemplate(out: args[2], input: args[3])
case "eras":
    try runEras(out: args[2])
case "width":
    try runWidth(out: args[2])
case "api":
    try runApi(out: args[2], input: args[3], dict: args[4], emoji: args[5])
default:
    print("unknown mode \(args[1])")
    exit(2)
}
