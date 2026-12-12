// dicdata モード: DicdataStore の静的な部分と、数の変換の golden。
// - `NumberFormatter`（spellOut・ja-JP）の結果（`getWiseDicdata` の漢数字）
// - `applyingTransform(.fullwidthToHalfwidth)`（記号の半角・全角の表）
// - wordTypes・penaltyRatio・predictionUsable・needWValueMemory・isClause・includeMMValueCalculation
// - JapaneseNumber.swift（`getJapaneseNumberDicdata`）
// 使い方は ../../README.md。
import Foundation
import SwiftUtils
@testable import DictionaryData

private struct SpellOut: Codable {
    var n: Int
    var s: String?
}

private struct JapaneseNumberCase: Codable {
    var head: String
    var words: [String]
    var values: [UInt32]
}

private struct DicdataGoldenJSON: Codable {
    var spellOut: [SpellOut]
    var fullwidthFrom: [String]
    var fullwidthTo: [String]
    var wordTypes: [UInt8]
    var penaltyRatio: [UInt32]
    var predictionUsable: [Bool]
    var needWValueMemory: [Bool]
    /// (lcid, rcid) を 0...1319 の全部の組で調べた結果のビット列（行優先、lcid が行）の FNV-1a 64
    var includeMMHash: String
    var includeMMTrueCount: Int
    var isClauseHash: String
    var isClauseTrueCount: Int
    var japaneseNumber: [JapaneseNumberCase]
    /// `Character.isNumber`（先頭のスカラーの `numericType != nil`）が true になるスカラー値の範囲 [from, to]
    var numericRanges: [[UInt32]]
}

private struct Fnv {
    var h: UInt64 = 0xcbf29ce484222325
    mutating func add(_ b: UInt8) {
        h ^= UInt64(b)
        h = h &* 0x100000001b3
    }
    var hex: String {
        let s = String(h, radix: 16)
        return String(repeating: "0", count: 16 - s.count) + s
    }
}

private struct Lcg {
    var state: UInt64
    mutating func next() -> UInt64 {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return state >> 11
    }
}

func runDicdata(_ outPath: String, _ unused: String) throws {
    let formatter = NumberFormatter()
    formatter.numberStyle = .spellOut
    formatter.locale = .init(identifier: "ja-JP")
    var numbers: [Int] = Array(-1000 ... 12000)
    var pow10 = 1
    for k in 0 ... 12 {
        if k >= 4 {
            for d in 1 ... 9 {
                for delta in -1 ... 1 {
                    numbers.append(d * pow10 + delta)
                    numbers.append(-(d * pow10 + delta))
                }
            }
        }
        pow10 *= 10
    }
    var lcg = Lcg(state: 20261212)
    for _ in 0 ..< 4000 {
        let digits = Int(lcg.next() % 12) + 1
        var limit = 1
        for _ in 0 ..< digits { limit *= 10 }
        let value = Int(lcg.next() % UInt64(limit))
        numbers.append(lcg.next() % 4 == 0 ? -value : value)
    }
    numbers.append(1_000_000_000_000)
    numbers.append(-1_000_000_000_000)
    let spell = numbers.map { SpellOut(n: $0, s: formatter.string(from: NSNumber(value: $0))) }

    let source = "＋ー＊＝・！＃％＆＇＂〜｜￡＄￥＠｀；：＜＞，．＼／＿￣－"
    let transformed = source.applyingTransform(.fullwidthToHalfwidth, reverse: false)!

    let wordTypes = DicdataStore.wordTypes
    let penaltyRatio = DicdataStore.penaltyRatio.map { $0.bitPattern }
    let predictionUsable = DicdataStore.predictionUsable
    func element(lcid: Int, rcid: Int) -> DicdataElement {
        DicdataElement(word: "a", ruby: "a", lcid: lcid, rcid: rcid, mid: 501, value: -1)
    }
    let needW = (0 ... 1319).map { DicdataStore.needWValueMemory(element(lcid: $0, rcid: $0)) }
    var mmHash = Fnv()
    var mmCount = 0
    var clauseHash = Fnv()
    var clauseCount = 0
    for l in 0 ... 1319 {
        for r in 0 ... 1319 {
            let mm = DicdataStore.includeMMValueCalculation(element(lcid: l, rcid: r))
            mmHash.add(mm ? 1 : 0)
            if mm { mmCount += 1 }
            let clause = DicdataStore.isClause(l, r)
            clauseHash.add(clause ? 1 : 0)
            if clause { clauseCount += 1 }
        }
    }

    // JapaneseNumber
    let tokens = [
        "イチ", "イッ", "ニ", "サン", "ヨン", "シ", "シチ", "ナナ", "ゴ", "ロク", "ロッ", "ハチ", "ハッ", "キュウ", "ク", "ゼロ", "レイ", "マル",
        "ジュウ", "ジュッ", "ヒャク", "ビャク", "ピャク", "セン", "ゼン", "マン", "オク", "チョウ", "ア", "ー", "ン"
    ]
    var heads: [String] = [
        "イチマン", "ニオクロクセンヨンヒャクマンキュウ", "シ", "シチ", "シマル", "シジュウ", "シマエル", "マルマン", "アマン", "イチリン",
        "ニムリョウタイスウサンガイ", "", "ゼロ", "マル", "ヒャク", "ジュウ", "セン", "センマン", "イチオクイチマン", "ジュウニ", "ニジュウ",
        "サンビャクロクジュウゴ", "キュウセンキュウヒャクキュウジュウキュウオクキュウセンキュウヒャクキュウジュウキュウマンキュウセンキュウヒャクキュウジュウキュウ"
    ]
    for a in tokens { for b in tokens { heads.append(a + b); for c in tokens.prefix(24) { heads.append(a + b + c) } } }
    for _ in 0 ..< 2500 {
        let n = Int(lcg.next() % 6) + 3
        var s = ""
        for _ in 0 ..< n { s += tokens[Int(lcg.next() % UInt64(tokens.count))] }
        heads.append(s)
    }
    let store = DicdataStore()
    let japanese = heads.map { head -> JapaneseNumberCase in
        let result = store.getJapaneseNumberDicdata(head: head)
        return JapaneseNumberCase(head: head, words: result.map(\.word), values: result.map { $0.baseValue.bitPattern })
    }

    var numericRanges: [[UInt32]] = []
    var rangeStart: UInt32?
    var previous: UInt32 = 0
    for value in UInt32(0) ... 0x10FFFF {
        guard let scalar = Unicode.Scalar(value) else {
            continue
        }
        if Character(scalar).isNumber {
            if let start = rangeStart, previous + 1 == value {
                _ = start
            } else {
                if let start = rangeStart {
                    numericRanges.append([start, previous])
                }
                rangeStart = value
            }
            previous = value
        }
    }
    if let start = rangeStart {
        numericRanges.append([start, previous])
    }

    try writeJSON(
        DicdataGoldenJSON(
            spellOut: spell,
            fullwidthFrom: source.map(String.init),
            fullwidthTo: transformed.map(String.init),
            wordTypes: wordTypes,
            penaltyRatio: penaltyRatio,
            predictionUsable: predictionUsable,
            needWValueMemory: needW,
            includeMMHash: mmHash.hex,
            includeMMTrueCount: mmCount,
            isClauseHash: clauseHash.hex,
            isClauseTrueCount: clauseCount,
            japaneseNumber: japanese,
            numericRanges: numericRanges
        ),
        outPath
    )
    print("dicdata spell=\(spell.count) japanese=\(japanese.count) nonEmpty=\(japanese.filter { !$0.words.isEmpty }.count) fullwidth \(source.count)->\(transformed.count)")
}
