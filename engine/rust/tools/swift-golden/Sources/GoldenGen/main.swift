// golden データ生成。元の SwiftUtils・EfficientNGram のソースをそのまま使い、Swift 6.4.3 での実測値を JSON で書く。
// 使い方は ../../README.md。
@_spi(_Unicode) import Swift
import EfficientNGram
import Foundation
@testable import SwiftUtils

// MARK: - 共通

func writeJSON(_ value: some Encodable, _ path: String) throws {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.withoutEscapingSlashes]
    try encoder.encode(value).write(to: URL(fileURLWithPath: path))
}

func readJSON<T: Decodable>(_ type: T.Type, _ path: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(contentsOf: URL(fileURLWithPath: path)))
}

func flag(_ value: Bool) -> String { value ? "1" : "0" }

func hex(_ scalars: String.UnicodeScalarView) -> String {
    scalars.map { String($0.value, radix: 16) }.joined(separator: " ")
}

/// 昇順の値を `a-b,c,d-e`（16 進）にまとめる。
func ranges(_ values: [UInt32]) -> String {
    var out: [String] = []
    var start: UInt32?
    var previous: UInt32 = 0
    func flush() {
        guard let s = start else { return }
        out.append(s == previous ? String(s, radix: 16) : "\(String(s, radix: 16))-\(String(previous, radix: 16))")
    }
    for v in values {
        if let s = start, v == previous + 1 {
            _ = s
        } else {
            flush()
            start = v
        }
        previous = v
    }
    flush()
    return out.joined(separator: ",")
}

func allScalars() -> [Unicode.Scalar] {
    (UInt32(0) ... 0x10FFFF).compactMap { Unicode.Scalar($0) }
}

// MARK: - strings: SwiftUtils の関数（StringUtils・CharacterUtils・Float/Double の description）

struct StringsGolden: Codable {
    var strings: [[String]]
    var chars: [[String]]
    var f32: [[String]]
    var f64: [[String]]
}

func stringRow(_ input: String) -> [String] {
    let flags = [
        input.onlyRomanAlphabetOrNumber, input.onlyRomanAlphabet, input.isEnglishDictionaryPrefix, input.isEnglishDictionaryWord,
        input.containsRomanAlphabet, input.isEnglishSentence, input.isKana,
    ].map(flag).joined()
    return [input, flags, input.toKatakana(), input.toHiragana(), input.templateDataSpecificEscaped(), input.templateDataSpecificUnescaped()]
}

func charRow(_ input: String) -> [String] {
    let c = Character(input)
    let flags = [CharacterUtils.isKogana(c), CharacterUtils.isDakuten(c), CharacterUtils.isHandakuten(c), c.isLowercase, c.isUppercase].map(flag).joined()
    return [
        input, flags,
        String(CharacterUtils.kogaki(c)), String(CharacterUtils.ogaki(c)), String(CharacterUtils.dakuten(c)), String(CharacterUtils.mudakuten(c)),
        String(CharacterUtils.handakuten(c)), String(CharacterUtils.muhandakuten(c)), CharacterUtils.requestChange(c),
        String(c.toKatakana()), String(c.toHiragana()), c.uppercased(), c.lowercased(),
    ]
}

/// 複数スカラーの `Character`（`isLowercase`・`isUppercase` の式の確認用）。
let multiScalarCharacters: [String] = [
    "ª\u{301}", "𝐍\u{301}", "ĸ\u{301}", "1\u{345}", "\u{600}a", "\u{600}A", "e\u{301}", "E\u{301}", "a\u{345}", "A\u{345}",
    "ǅ\u{301}", "ß\u{301}", "ǆ\u{301}", "Ǆ\u{301}", "\u{600}\u{600}a", "\u{600}1", "\u{600}ª", "\u{600}𝐍", "か\u{3099}", "は\u{309A}",
    "\u{1F1EF}\u{1F1F5}", "👍🏽", "👨\u{200D}👩\u{200D}👧", "한", "\u{1100}\u{1161}", "\u{AC00}\u{11A8}", "ñ", "n\u{303}", "N\u{303}",
    "ı\u{307}", "i\u{307}", "İ", "I\u{307}", "σ\u{301}", "Σ\u{301}", "ς\u{301}", "ﬁ\u{301}", "ǰ\u{301}", "ŉ\u{301}", "ΐ\u{301}",
    "\u{DF}\u{600}", "a\u{600}", "A\u{600}", "z\u{200D}", "Z\u{200D}", "a\u{903}", "A\u{903}", "a\u{E33}", "ａ\u{301}", "Ａ\u{301}",
]

func runStrings(_ outPath: String, _ inPath: String) throws {
    let base = try readJSON(StringsGolden.self, inPath)
    var chars: [[String]] = base.chars.map { charRow($0[0]) }
    let known = Set(chars.map { $0[0] })
    for extra in multiScalarCharacters where !known.contains(extra) && extra.count == 1 {
        chars.append(charRow(extra))
    }
    var f32: [[String]] = []
    var f64: [[String]] = []
    var lcg: UInt64 = 0xdead_beef
    func rnd() -> UInt64 {
        lcg = 6364136223846793005 &* lcg &+ 1442695040888963407
        return lcg
    }
    let sp32: [Float] = [0, -0.0, 1, -1, 0.5, 0.1, 0.3, 1.5, 100, 1e-4, 9.99e-5, 1e-5, 0.001, 0.0001, 123456.789, 16777216, 16777217, 16777218, 33554432, 1e10, 1e16, 1e-10, 3.4028235e38, 1.1754944e-38, 1e-45, .infinity, -.infinity, .nan, 65504, 65520, 12345678, 123456789, 0.00012345, 4.7947006, -4.7947006, 2.0, 10.0, 1e7, 1e8, 99999.99, 1e15, 1e17]
    let sp64: [Double] = [0, -0.0, 1, -1, 0.5, 0.1, 0.3, 1.5, 100, 1e-4, 9.99e-5, 1e-5, 0.001, 123456.789, 16777216, 1e10, 1e15, 9007199254740992, 9007199254740993, 18014398509481984, 18014398509481985, 1e16, 1e17, 1.5e16, 1e-10, 1.7976931348623157e308, 2.2250738585072014e-308, 5e-324, .infinity, -.infinity, .nan, 0.00012345, 1e22, 1e21, 123456789012345678, 2.0 / 3.0, 1.0 / 6000]
    for v in sp32 { f32.append([String(v.bitPattern), "\(v)"]) }
    for v in sp64 { f64.append([String(v.bitPattern), "\(v)"]) }
    for _ in 0 ..< 3000 {
        let v = Float(bitPattern: UInt32(truncatingIfNeeded: rnd() >> 20))
        f32.append([String(v.bitPattern), "\(v)"])
        let w = Double(bitPattern: rnd())
        f64.append([String(w.bitPattern), "\(w)"])
        let h = Float(Int(rnd() >> 40) % 2_000_000 - 1_000_000) / Float([1, 10, 100, 1000, 10000, 1_000_000][Int(rnd() >> 50) % 6])
        f32.append([String(h.bitPattern), "\(h)"])
        let h2 = Double(Int(rnd() >> 40) % 2_000_000 - 1_000_000) / Double([1, 10, 100, 1000, 10000, 1_000_000][Int(rnd() >> 50) % 6])
        f64.append([String(h2.bitPattern), "\(h2)"])
    }
    try writeJSON(StringsGolden(strings: base.strings.map { stringRow($0[0]) }, chars: chars, f32: f32, f64: f64), outPath)
    print("strings \(base.strings.count) chars \(chars.count) f32 \(f32.count)")
}

// MARK: - tokenizer

struct TokenizerGolden: Codable {
    var enc: [[AnyCodable]]
    var dec: [[AnyCodable]]
    var vocabDecode: [String]
    var blockHashes: [String]
    var startTokenID: Int
    var endTokenID: Int
    var vocabSize: Int
}

enum AnyCodable: Codable {
    case string(String)
    case ints([Int])
    init(from decoder: any Decoder) throws {
        let c = try decoder.singleValueContainer()
        if let s = try? c.decode(String.self) { self = .string(s) } else { self = .ints(try c.decode([Int].self)) }
    }
    func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case let .string(s): try c.encode(s)
        case let .ints(a): try c.encode(a)
        }
    }
}

func fnv(_ h: inout UInt64, _ bytes: [UInt8]) {
    for byte in bytes {
        h ^= UInt64(byte)
        h = h &* 0x100000001b3
    }
}

func runTokenizer(_ outPath: String) throws {
    let tok = ZenzTokenizer()
    let slowOnly = ZenzTokenizer(enableFastTokenizerPath: false)
    let texts: [String] = [
        "これは日本語です", "あいうえお", "ガッツポーズ", "。、！？（）", "abcXYZ123", "2026-03-01", "🇯🇵", "❤️", "e\u{301}", "ば", "",
        " ", "  ", "a b", "x\ny", "x\r\ny", "\t", "\0", "\u{4}", "\u{11}", "\u{16}", "\u{19}", "\u{1a}", "a\u{4}b",
        "<s>あ", "</s>", "[UNK]", "[PAD]", "<s>", "あ<s>い", "<unk>", "<0xE3>",
        "こんにちは 世界", "こんにちは\n世界", "hello world", "Hello, World!", "don't", "I'm", "it's", "a  b", " a", "a ",
        "😀", "😀😀", "𠮷", "𝒳", "\u{80000}", "\u{F0000}", "\u{F2000}", "\u{F4000}", "\u{10FFFF}", "\u{100000}", "\u{E0001}", "\u{20000}",
        "\u{300}", "か\u{3099}", "👍🏽", "👨\u{200D}👩\u{200D}👧", "\u{200D}", "\u{FEFF}", "\u{FFFD}", "\u{7F}", "\u{80}", "\u{9F}", "\u{A0}", "\u{AD}",
        "日本語\u{3000}テスト", "1,234.56", "https://example.com/a?b=c", "foo_bar", "x+y=z", "\"quoted\"", "'single'",
        "ｶﾀｶﾅ", "ＡＢＣ", "αβγ", "Привет", "مرحبا", "你好", "한국어", "ไทย", "\u{1F600}\u{1F601} a",
    ]
    var enc: [[AnyCodable]] = []
    for t in texts {
        let fast = tok.encode(text: t)
        let slow = slowOnly.encode(text: t)
        precondition(slow == tok.encodeSlow(text: t))
        enc.append([.string(t), .ints(slow), .ints(fast)])
    }
    var dec: [[AnyCodable]] = []
    func addDec(_ ids: [Int]) { dec.append([.ints(ids), .string(tok.decode(tokens: ids))]) }
    let idLists: [[Int]] = [
        [], [0], [1], [2], [3], [2, 277], [277, 3], [0, 0], [5999], [6000], [6001], [9999], [-1], [268, 262, 253, 304, 358, 698, 246, 255],
        [2, 3, 0, 1], [100, 6000, 200], [246], [255], [246, 255], [253, 304],
    ]
    for ids in idLists { addDec(ids) }
    var vocabDecode: [String] = []
    for id in 0 ..< tok.vocabSize { vocabDecode.append(tok.decode(tokens: [id])) }
    for a in 0 ..< 60 { for b in 0 ..< 60 { addDec([a, b]) } }
    var broken: [Int] = []
    for id in 0 ..< tok.vocabSize where vocabDecode[id].unicodeScalars.contains(where: { $0.value == 0xFFFD }) { broken.append(id) }
    var lcg: UInt64 = 0x1234_5678
    func nextRand() -> Int {
        lcg = 6364136223846793005 &* lcg &+ 1442695040888963407
        return Int(lcg >> 33)
    }
    for a in broken.prefix(120) {
        for b in 0 ..< 120 {
            addDec([a, b])
            addDec([b, a])
        }
    }
    for _ in 0 ..< 3000 {
        let n = 1 + nextRand() % 5
        var ids: [Int] = []
        for _ in 0 ..< n {
            if nextRand() % 2 == 0, !broken.isEmpty { ids.append(broken[nextRand() % broken.count]) } else { ids.append(nextRand() % 6000) }
        }
        addDec(ids)
    }
    var blockHashes: [String] = []
    var cp: UInt32 = 0
    while cp <= 0x10FFFF {
        var h: UInt64 = 0xcbf29ce484222325
        for v in cp ..< min(cp + 256, 0x110000) {
            guard let sc = UnicodeScalar(v) else { continue }
            let ids = tok.encode(text: String(sc))
            fnv(&h, Array(("\(v):" + ids.map(String.init).joined(separator: ",") + "\n").utf8))
        }
        blockHashes.append(String(h, radix: 16))
        cp += 256
    }
    try writeJSON(TokenizerGolden(enc: enc, dec: dec, vocabDecode: vocabDecode, blockHashes: blockHashes, startTokenID: tok.startTokenID, endTokenID: tok.endTokenID, vocabSize: tok.vocabSize), outPath)
    print("tokenizer enc \(enc.count) dec \(dec.count)")
}

/// 全文 encode だけで差が出る入力。値は `[入力, "id,id,..."]`。
func runSlowExtra(_ outPath: String) throws {
    let tk = ZenzTokenizer(enableFastTokenizerPath: false)
    var cases: [String] = []
    for sp in ["\u{B}", "\u{C}", "\u{1C}", "\u{85}", "\u{A0}", "\u{2028}", "\u{2029}", "\u{200B}", "\u{3000}", "\u{2003}", "\t", "\n", "\r", " "] {
        cases += ["a" + sp + "b", sp + "a", "a" + sp, sp + sp + "a", " " + sp + "a", "a" + sp + sp, "あ" + sp + "い", sp + "1", "1" + sp + "2", sp + "!", sp + " " + sp]
    }
    cases += ["it's", "'s", "'S", "x'll", "can't've", "I'd", "'re", "'m'", "''s", "a'b", "ab12cd", "١٢٣", "Ⅷ", "²", "e\u{301}x", "a\u{301}", "\u{301}a", "1\u{301}", "!\u{301}", "  ", "   a", "a   b", "a  \nb", "\n\n", "\r\n", "a\r\nb", "x \u{301}", "<s> <s>", "<s><s>", "a</s>b[UNK]c[PAD]", "<s", "s>", "<", "[UNK", "あ<s>\n", "\n<s>"]
    // added token の区切り位置が UTF-16 位置と書記素位置でずれる元の不具合（PreTokenizer.swift の split(by:)）
    cases += [
        "😀<s>abc", "\r\n<s>x", "か\u{3099}<s>yz", "🇯🇵<s>a", "👨\u{200D}👩\u{200D}👧</s>b[UNK]", "e\u{301}<s>", "<s>😀<s>😀<s>", "ab😀😀<s>cd</s>ef",
        "한국<s>", "\u{1100}\u{1161}<s>q", "x<s>\r\n<s>y", "😀😀😀<s>", "😀<s>", "<s>😀", "😀[UNK]😀[PAD]", "あ😀い<s>う😀え</s>お", "\u{10FFFF}<s>a",
        "\u{1F600}\u{1F601}\u{1F602}<s>abcdef", "a😀b😀c<s>d<s>e<s>f", "😀</s>", "😀<s></s>", "😀😀<s><s>zz", "\u{1F1EF}\u{1F1F5}\u{1F1EF}\u{1F1F5}<s>abc",
        "\u{AC00}\u{11A8}<s>hi", "e\u{301}e\u{301}e\u{301}<s>abcdefg",
    ]
    var outs: [[String]] = []
    for c in cases { outs.append([c, tk.encode(text: c).map(String.init).joined(separator: ",")]) }
    try writeJSON(outs, outPath)
    print("slow-extra \(outs.count)")
}

// MARK: - unicode: 全スカラーの表

struct UnicodeTables: Codable {
    var lowercase: String // Character.isLowercase が真のスカラー
    var uppercase: String // Character.isUppercase が真のスカラー
    var lowercaseMap: [[String]] // [cp, String(sc).lowercased()]（変わるものだけ）
    var uppercaseMap: [[String]]
    var icuLetter: String // \p{L}
    var icuNumber: String // \p{N}
    var icuSeparator: String // \p{Z}
    var icuSpace: String // \s
    var replaceStop: String // 直後に置くと replacingOccurrences の一致を止めるスカラー
    var nfd: [[String]] // 標準ライブラリの NFD（変わるものだけ）
    var nfc: [[String]]
    var stdlibNfdMismatch: [String] // stdlib の == が自分の NFD と一致しないスカラー（空のはず）
    var xExtend: String // "x" + sc が 1 文字になるスカラー
    var scX: String // sc + "x" が 1 文字になるスカラー
    var singleNotOne: String // String(sc).count != 1 のスカラー（空のはず）
}

func hasMatch(_ s: String, _ pattern: String) -> Bool {
    s.range(of: pattern, options: .regularExpression) != nil
}

func runUnicode(_ outPath: String) throws {
    var lower: [UInt32] = [], upper: [UInt32] = []
    var lowerMap: [[String]] = [], upperMap: [[String]] = []
    var l: [UInt32] = [], n: [UInt32] = [], z: [UInt32] = [], s: [UInt32] = []
    var stop: [UInt32] = []
    var nfd: [[String]] = [], nfc: [[String]] = []
    var mismatch: [String] = []
    var xext: [UInt32] = [], scx: [UInt32] = [], notOne: [UInt32] = []
    for sc in allScalars() {
        let v = sc.value
        let str = String(sc)
        let ch = Character(sc)
        if ch.isLowercase { lower.append(v) }
        if ch.isUppercase { upper.append(v) }
        let lo = str.lowercased(), up = str.uppercased()
        if lo != str || lo.unicodeScalars.map(\.value) != [v] { lowerMap.append([String(v, radix: 16), hex(lo.unicodeScalars)]) }
        if up != str || up.unicodeScalars.map(\.value) != [v] { upperMap.append([String(v, radix: 16), hex(up.unicodeScalars)]) }
        if hasMatch(str, #"\p{L}"#) { l.append(v) }
        if hasMatch(str, #"\p{N}"#) { n.append(v) }
        if hasMatch(str, #"\p{Z}"#) { z.append(v) }
        if hasMatch(str, #"\s"#) { s.append(v) }
        if ("x," + str).replacingOccurrences(of: ",", with: "Q") == "x," + str { stop.append(v) }
        // 標準ライブラリの正規化（`==`・ハッシュが使うもの）
        let d = String(String.UnicodeScalarView(str._nfd)), c = String(String.UnicodeScalarView(str._nfc))
        if d.unicodeScalars.map(\.value) != [v] { nfd.append([String(v, radix: 16), hex(d.unicodeScalars)]) }
        if c.unicodeScalars.map(\.value) != [v] { nfc.append([String(v, radix: 16), hex(c.unicodeScalars)]) }
        if str != d { mismatch.append(String(v, radix: 16)) }
        if ("x" + str).count == 1 { xext.append(v) }
        if (str + "x").count == 1 { scx.append(v) }
        if str.count != 1 { notOne.append(v) }
    }
    try writeJSON(UnicodeTables(lowercase: ranges(lower), uppercase: ranges(upper), lowercaseMap: lowerMap, uppercaseMap: upperMap, icuLetter: ranges(l), icuNumber: ranges(n), icuSeparator: ranges(z), icuSpace: ranges(s), replaceStop: ranges(stop), nfd: nfd, nfc: nfc, stdlibNfdMismatch: mismatch, xExtend: ranges(xext), scX: ranges(scx), singleNotOne: ranges(notOne)), outPath)
    print("unicode lower \(lower.count) upper \(upper.count) stop \(stop.count) nfd \(nfd.count) mismatch \(mismatch.count)")
}

// MARK: - segmentation: 書記素分割と NFC の代表的な列

struct SegmentationGolden: Codable {
    var seg: [[String]] // [text, 各書記素のスカラー数（カンマ区切り）]
    var nfc: [[String]] // [text, 標準ライブラリの NFC（16 進）, NFD（16 進）]
}

func runSegmentation(_ outPath: String) throws {
    let scalars: [String] = [
        "a", "1", " ", "\r", "\n", "\u{0}", "\u{7F}", "\u{301}", "\u{200C}", "\u{3099}", "\u{1F3FB}", "\u{200D}", "\u{903}", "\u{E33}", "\u{600}",
        "\u{110BD}", "\u{1100}", "\u{1161}", "\u{11A8}", "\u{AC00}", "\u{AC01}", "\u{1F1EF}", "\u{1F1F5}", "\u{1F468}", "\u{1F469}", "\u{1F9D1}",
        "\u{2764}", "\u{FE0F}", "\u{1F600}", "\u{2640}", "\u{915}", "\u{94D}", "\u{937}", "\u{995}", "\u{9CD}", "\u{200B}", "\u{AD}", "\u{2028}",
        "\u{E0061}", "\u{E007F}", "\u{E01}", "\u{A4D}", "\u{A15}", "\u{D4E}", "\u{1B44}", "\u{1BA1}", "\u{FF9E}",
    ]
    var texts: [String] = []
    for a in scalars { texts.append(a); for b in scalars { texts.append(a + b) } }
    let triple = Array(scalars.prefix(40).enumerated().filter { $0.offset % 2 == 0 || $0.offset > 28 }.map(\.element))
    for a in triple { for b in triple { for c in triple { texts.append(a + b + c) } } }
    // 結合列・肌色・旗・家族・インドの合字など
    texts += [
        "\u{1F1EF}\u{1F1F5}\u{1F1EF}", "\u{1F1EF}\u{1F1F5}\u{1F1EF}\u{1F1F5}", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
        "\u{1F9D1}\u{1F3FB}\u{200D}\u{1F9B0}", "\u{2764}\u{FE0F}\u{200D}\u{1F525}", "\u{915}\u{94D}\u{937}", "\u{915}\u{94D}\u{200D}\u{937}", "\u{915}\u{94D}\u{94D}\u{937}",
        "\u{995}\u{9CD}\u{995}", "\u{1100}\u{1100}\u{1161}\u{11A8}\u{11A8}", "\u{AC00}\u{11A8}\u{11A8}", "\u{AC01}\u{11A8}", "\r\n\r\n", "\n\r", "e\u{301}\u{323}", "e\u{323}\u{301}",
        "\u{600}\u{600}\u{600}a", "\u{600}\r", "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}", "a\u{200D}b", "\u{1F600}\u{200D}\u{1F600}",
        "\u{2640}\u{FE0F}", "\u{1F468}\u{1F3FB}\u{200D}\u{1F469}\u{1F3FD}", "a\u{FF9E}", "\u{AD}\u{301}",
    ]
    // NFC 用: 合成済み・分解済みの組
    var nfcTexts: [String] = texts
    nfcTexts += [
        "\u{E9}", "e\u{301}", "\u{1E0B}\u{323}", "d\u{323}\u{307}", "d\u{307}\u{323}", "\u{1100}\u{1161}", "\u{AC00}\u{11A8}", "\u{212B}", "\u{C5}", "A\u{30A}", "\u{212A}", "K", "\u{37E}", ";",
        "\u{1F71}", "\u{3AC}", "\u{344}", "\u{308}\u{301}", "\u{F73}", "\u{F71}\u{F72}", "\u{2ADC}", "\u{1D15E}", "\u{FB1D}", "\u{958}", "\u{915}\u{93C}", "か\u{3099}", "が", "\u{1E9B}\u{323}",
        "\u{1EA0}\u{302}", "\u{1EAC}", "\u{A8}\u{301}", "\u{2000}", "\u{2002}", "\u{CE}\u{301}", "\u{FDFA}", "\u{FF76}\u{FF9E}", "\u{321D}",
    ]
    var seg: [[String]] = []
    for t in texts { seg.append([t, t.map { String($0.unicodeScalars.count) }.joined(separator: ",")]) }
    var nfc: [[String]] = []
    for t in nfcTexts {
        let c = String(String.UnicodeScalarView(t._nfc))
        let d = String(String.UnicodeScalarView(t._nfd))
        nfc.append([t, hex(c.unicodeScalars), hex(d.unicodeScalars)])
    }
    try writeJSON(SegmentationGolden(seg: seg, nfc: nfc), outPath)
    print("segmentation seg \(seg.count) nfc \(nfc.count)")
}

// MARK: - replace: Foundation の replacingOccurrences

func runReplace(_ outPath: String) throws {
    let items: [String] = [
        "か\u{3099}", "が", "\u{37E}", ";", "\u{212A}", "K", "k", "\u{1E0B}\u{323}", "\u{1E0D}\u{307}", "d\u{323}\u{307}", "d\u{307}\u{323}", "d", "é", "e\u{301}", "e", "\u{301}", "a", "a\u{301}b",
        "한", "\u{1112}\u{1161}\u{11AB}", "\u{1112}", "\u{212B}", "\u{C5}", "A\u{30A}", "A", ",", ",\u{301}", "x", "\u{3AC}", "\u{1F71}", "\u{3B1}\u{301}", "\u{344}", "\u{308}\u{301}", "\u{1D15E}",
        "\u{958}", "\u{915}\u{93C}", "\u{FB1D}", "\u{FDFA}", "\u{2126}", "\u{3A9}", "\r\n", "\r", "\n", "\\d", "\\d\u{301}", " ", " .", ".", " ' ",
    ]
    var rows: [[String]] = []
    for text in items {
        for target in items where !target.isEmpty {
            for (pre, post) in [("", ""), ("x", ""), ("", "y"), ("x", "\u{301}")] {
                let t = pre + text + post
                rows.append([t, target, "<R>", t.replacingOccurrences(of: target, with: "<R>")])
            }
            let t2 = text + target + text
            rows.append([t2, target, "<R>", t2.replacingOccurrences(of: target, with: "<R>")])
        }
    }
    try writeJSON(rows, outPath)
    print("replace \(rows.count)")
}

let args = CommandLine.arguments
let mode = args.count > 1 ? args[1] : ""
let out = args.count > 2 ? args[2] : ""
let input = args.count > 3 ? args[3] : ""
switch mode {
case "strings": try runStrings(out, input)
case "tokenizer": try runTokenizer(out)
case "slow-extra": try runSlowExtra(out)
case "unicode": try runUnicode(out)
case "segmentation": try runSegmentation(out)
case "replace": try runReplace(out)
case "dictionary": try runDictionary(out, input)
case "memory": try runMemory(out, input)
case "memory-cross": try runMemoryCross(out, input, args.count > 4 ? args[4] : "")
case "dicdata": try runDicdata(out, input)
case "heap": try runHeap(out)
case "probe": try runProbe(out, input)
default: print("usage: GoldenGen strings|tokenizer|slow-extra|unicode|segmentation|replace|dictionary|memory|memory-cross|dicdata|heap <out> [<in>]")
}
