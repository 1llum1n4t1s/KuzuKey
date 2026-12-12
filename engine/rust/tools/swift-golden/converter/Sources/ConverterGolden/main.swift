// ConversionAlgorithms の golden を作る。使い方は ../../README.md（converter の節）。
// 入力: [{"id","text","style"}]（style は "direct" か "roman"）。出力: 入力ごとの変換結果（候補の文字列・値のビット・ruby・順序）。
@testable import KanaKanjiConverterModule
import Foundation
import SwiftUtils

struct DataJ: Codable {
    var word: String
    var ruby: String
    var lcid: Int
    var rcid: Int
    var mid: Int
    var value: UInt32
}

struct CandJ: Codable {
    var text: String
    var value: UInt32
    var composing: String
    var lastMid: Int
    var data: [DataJ]
}

struct PostJ: Codable {
    var text: String
    var value: UInt32
    var kind: String
    var target: [DataJ]
    var data: [DataJ]
}

struct InputJ: Codable {
    var id: String
    var text: String
    var style: String
}

struct RecordJ: Codable {
    var id: String
    var text: String
    var style: String
    var all: ListJ<CandJ> = .empty
    var allTypo: ListJ<CandJ> = .empty
    var steps: [ListJ<CandJ>] = []
    var noChange: ListJ<CandJ> = .empty
    var prefix10: ListJ<CandJ> = .empty
    var prefix1: ListJ<CandJ> = .empty
    var prefixEos: ListJ<CandJ> = .empty
    var incremental: ListJ<CandJ> = .empty
    var predict: [ListJ<CandJ>] = []
    var post: ListJ<PostJ> = .empty
    var zero: ListJ<PostJ> = .empty
    var complete: ListJ<CandJ> = .empty
    var latticeNodes: ListJ<String> = .empty
}

/// 一覧の要約。件数・値の列のハッシュ・値の降順（同点は元の順）で並べた先頭 `topLimit` 件。
/// 全件を保存すると 1 GB 近くになるので、先頭だけ詳しく残す。
let topLimit = 8
/// 1 文字ずつの入力の各ステップは先頭 3 件だけ残す（件数が多いので）
let stepTopLimit = 3

struct ListJ<T: Codable>: Codable {
    var count: Int
    var valuesHash: String
    var top: [T]
    static var empty: Self { Self(count: 0, valuesHash: fnv([]), top: []) }
}

func fnv(_ values: [UInt32]) -> String {
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    for v in values {
        for shift in stride(from: 0, to: 32, by: 8) {
            h ^= UInt64((v >> UInt32(shift)) & 0xff)
            h = h &* 0x0000_0100_0000_01b3
        }
    }
    return String(h, radix: 16)
}

func shape<T: Codable>(_ items: [T], value: (T) -> UInt32) -> ListJ<T> {
    let sorted = items.enumerated().sorted { a, b in
        let va = Float(bitPattern: value(a.element))
        let vb = Float(bitPattern: value(b.element))
        return va != vb ? va > vb : a.offset < b.offset
    }.map(\.element)
    return ListJ(count: items.count, valuesHash: fnv(sorted.map(value)), top: Array(sorted.prefix(topLimit)))
}

func trimmed<T: Codable>(_ list: ListJ<T>, _ limit: Int) -> ListJ<T> {
    var l = list
    l.top = Array(l.top.prefix(limit))
    return l
}

func shapeC(_ items: [CandJ]) -> ListJ<CandJ> { shape(items) { $0.value } }
func shapeP(_ items: [PostJ]) -> ListJ<PostJ> { shape(items) { $0.value } }

func dataJ(_ d: DicdataElement) -> DataJ {
    DataJ(word: d.word, ruby: d.ruby, lcid: d.lcid, rcid: d.rcid, mid: d.mid, value: d.value().bitPattern)
}

func composingString(_ c: ComposingCount) -> String {
    switch c {
    case .inputCount(let n): return "i\(n)"
    case .surfaceCount(let n): return "s\(n)"
    case .composite(let l, let r): return composingString(l) + composingString(r)
    }
}

func candJ(_ c: Candidate) -> CandJ {
    CandJ(text: c.text, value: c.value.bitPattern, composing: composingString(c.composingCount), lastMid: c.lastMid, data: c.data.map(dataJ))
}

func postJ(_ c: PostCompositionPredictionCandidate) -> PostJ {
    switch c.type {
    case .additional(let data):
        return PostJ(text: c.text, value: c.value.bitPattern, kind: "additional", target: [], data: data.map(dataJ))
    case .replacement(let target, let replacement):
        return PostJ(text: c.text, value: c.value.bitPattern, kind: "replacement", target: target.map(dataJ), data: replacement.map(dataJ))
    }
}

func candidates(_ kana2kanji: Kana2Kanji, _ result: LatticeNode) -> ListJ<CandJ> {
    shapeC(result.getCandidateData().map { candJ(kana2kanji.processClauseCandidate($0)) })
}

func makeText(_ text: String, style: String) -> ComposingText {
    var c = ComposingText()
    c.insertAtCursorPosition(text, inputStyle: style == "roman" ? .roman2kana : .direct)
    return c
}

func rangeString(_ r: Lattice.LatticeRange) -> String {
    switch r {
    case .input(let from, let to): "i\(from)-\(to)"
    case .surface(let from, let to): "s\(from)-\(to)"
    }
}

func lattice(_ l: Lattice) -> ListJ<String> {
    // ノードの集合（順序は照合しない）。読み・表記・範囲・値。文字列を並べ替えてバイト列のハッシュを取る
    var out: [String] = []
    for nodes in l {
        for node in nodes {
            out.append("\(node.data.word)\t\(node.data.ruby)\t\(rangeString(node.range))\t\(node.data.value().bitPattern)\t\(node.data.lcid)\t\(node.data.rcid)\t\(node.data.mid)")
        }
    }
    // Swift の String の < は正規等価で比べるので使わず、UTF-8 のバイト列で並べる
    let sortedBytes = out.map { Array($0.utf8) }.sorted { $0.lexicographicallyPrecedes($1) }
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    for bytes in sortedBytes {
        for b in bytes {
            h ^= UInt64(b)
            h = h &* 0x0000_0100_0000_01b3
        }
        h ^= 0x0a
        h = h &* 0x0000_0100_0000_01b3
    }
    return ListJ(count: out.count, valuesHash: String(h, radix: 16), top: [])
}

let args = CommandLine.arguments
guard args.count >= 4 else {
    print("usage: ConverterGolden <out> <inputs.json> <dictionary>")
    exit(2)
}
let inputs = try JSONDecoder().decode([InputJ].self, from: Data(contentsOf: URL(fileURLWithPath: args[2])))
let dictURL = URL(fileURLWithPath: args[3], isDirectory: true)
let store = DicdataStore(dictionaryURL: dictURL)
let kana2kanji = Kana2Kanji(dicdataStore: store)
let state = DicdataStoreState(dictionaryURL: dictURL)

var records: [RecordJ] = []
for input in inputs {
    var record = RecordJ(id: input.id, text: input.text, style: input.style)
    let ct = makeText(input.text, style: input.style)
    if ct.input.isEmpty {
        records.append(record)
        continue
    }
    // (a) 全文変換
    let all = kana2kanji.kana2lattice_all(ct, N_best: 10, needTypoCorrection: false, dicdataStoreState: state)
    record.all = candidates(kana2kanji, all.result)
    record.latticeNodes = lattice(all.lattice)
    record.allTypo = candidates(kana2kanji, kana2kanji.kana2lattice_all(ct, N_best: 10, needTypoCorrection: true, dicdataStoreState: state).result)

    // (b) 1 文字ずつ入力
    do {
        let chars = Array(input.text)
        var current = makeText(String(chars[0]), style: input.style)
        var previous = current
        var step = kana2kanji.kana2lattice_all(current, N_best: 10, needTypoCorrection: false, dicdataStoreState: state)
        record.steps.append(trimmed(candidates(kana2kanji, step.result), stepTopLimit))
        for ch in chars.dropFirst() {
            current.insertAtCursorPosition(String(ch), inputStyle: input.style == "roman" ? .roman2kana : .direct)
            let diff = current.differenceSuffix(to: previous)
            step = kana2kanji.kana2lattice_changed(
                current,
                N_best: 10,
                counts: diff,
                previousResult: (inputData: previous, lattice: step.lattice),
                needTypoCorrection: false,
                dicdataStoreState: state
            )
            previous = current
            record.steps.append(trimmed(candidates(kana2kanji, step.result), stepTopLimit))
        }
        let noChange = kana2kanji.kana2lattice_no_change(N_best: 10, previousResult: (inputData: previous, lattice: step.lattice))
        record.noChange = candidates(kana2kanji, noChange.result)
    }

    guard let top = all.result.getCandidateData().first else {
        records.append(record)
        continue
    }
    let topCandidate = kana2kanji.processClauseCandidate(top)

    // (c) 接頭辞制約
    do {
        let topChars = Array(topCandidate.text)
        let half = String(topChars.prefix(max(1, topChars.count / 2)))
        record.prefix10 = candidates(kana2kanji, kana2kanji.kana2lattice_all_with_prefix_constraint(ct, N_best: 10, constraint: Kana2Kanji.PrefixConstraint(Array(half.utf8)), dicdataStoreState: state).result)
        record.prefix1 = candidates(kana2kanji, kana2kanji.kana2lattice_all_with_prefix_constraint(ct, N_best: 1, constraint: Kana2Kanji.PrefixConstraint(Array(half.utf8)), dicdataStoreState: state).result)
        record.prefixEos = candidates(kana2kanji, kana2kanji.kana2lattice_all_with_prefix_constraint(ct, N_best: 10, constraint: Kana2Kanji.PrefixConstraint(Array(topCandidate.text.utf8), hasEOS: true), dicdataStoreState: state).result)
    }

    // (d) 増分キャッシュ付きの辞書引き
    do {
        let chars = Array(input.text)
        if chars.count >= 2 {
            let prevText = makeText(String(chars.dropLast()), style: input.style)
            let prev = kana2kanji.kana2lattice_all(prevText, N_best: 10, needTypoCorrection: false, dicdataStoreState: state)
            let built = kana2kanji.buildLatticeWithIncrementalCache(
                inputData: ct,
                inputCount: ct.input.count,
                surfaceCount: ct.convertTarget.count,
                incrementalCacheInfo: (inputData: prevText, lattice: prev.lattice),
                dicdataStoreState: state
            )
            let r = kana2kanji.kana2lattice_all(ct, N_best: 10, needTypoCorrection: false, preprocessedLattice: built, dicdataStoreState: state)
            record.incremental = candidates(kana2kanji, r.result)
        }
    }

    // (e) 変換中の予測変換（KanaKanjiConverter.getPredictionCandidates と同じ呼び方）
    do {
        var prepart = top
        var lastpart: CandidateData.ClausesUnit?
        var count = 0
        while true {
            if count == 2 { break }
            if prepart.isEmpty { break }
            if let oldlastPart = lastpart {
                let lastUnit = prepart.clauses.popLast()!
                var newUnit = lastUnit.clause
                newUnit.merge(with: oldlastPart.clause)
                let newValue = lastUnit.value + oldlastPart.value
                let newlastPart: CandidateData.ClausesUnit = (clause: newUnit, value: newValue)
                let predictions = kana2kanji.getPredictionCandidates(composingText: ct, prepart: prepart, lastClause: newlastPart.clause, N_best: 5, dicdataStoreState: state)
                lastpart = newlastPart
                if !predictions.isEmpty {
                    record.predict.append(shapeC(predictions.map(candJ)))
                    count += 1
                }
            } else {
                lastpart = prepart.clauses.popLast()
                let predictions = kana2kanji.getPredictionCandidates(composingText: ct, prepart: prepart, lastClause: lastpart!.clause, N_best: 5, dicdataStoreState: state)
                if !predictions.isEmpty {
                    record.predict.append(shapeC(predictions.map(candJ)))
                    count += 1
                }
            }
        }
        if !prepart.isEmpty, let lastpart {
            var fullClause = prepart.clauses.first!.clause
            for unit in prepart.clauses.dropFirst() {
                fullClause.merge(with: unit.clause)
            }
            fullClause.merge(with: lastpart.clause)
            let emptyPrepart = CandidateData(clauses: [], data: [])
            let predictions = kana2kanji.getPredictionCandidates(composingText: ct, prepart: emptyPrepart, lastClause: fullClause, N_best: 5, dicdataStoreState: state)
            record.predict.append(shapeC(predictions.map(candJ)))
        }
    }

    // (f) 確定後の予測変換とゼロヒント予測
    record.post = shapeP(kana2kanji.getPredictionCandidates(prepart: topCandidate, N_best: 15, dicdataStoreState: state).map(postJ))
    record.zero = shapeP(kana2kanji.getZeroHintPredictionCandidates(preparts: [topCandidate], N_best: 10).map(postJ))

    // (g) 文節確定の後（先頭の文節を確定して残りを再変換）
    if top.clauses.count >= 2, let first = top.clauses.first {
        var count = 0
        var str = ""
        let prestring = first.clause.text
        while str != prestring && count < top.data.count {
            str += top.data[count].word
            count += 1
        }
        if str == prestring {
            let firstData = CandidateData(clauses: [first], data: Array(top.data.prefix(count)))
            let completed = kana2kanji.processClauseCandidate(firstData)
            var rest = ct
            rest.prefixComplete(composingCount: completed.composingCount)
            if !rest.input.isEmpty {
                let r = kana2kanji.kana2lattice_afterComplete(rest, completedData: completed, N_best: 10, previousResult: (inputData: ct, lattice: all.lattice), needTypoCorrection: false)
                record.complete = candidates(kana2kanji, r.result)
            }
        }
    }
    records.append(record)
}

let encoder = JSONEncoder()
encoder.keyEncodingStrategy = .convertToSnakeCase
encoder.outputFormatting = [.sortedKeys]
try encoder.encode(records).write(to: URL(fileURLWithPath: args[1]))
print("wrote \(records.count) records")
