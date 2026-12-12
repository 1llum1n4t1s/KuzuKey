// dictionary モード: DataStructure（LOUDS・DictionaryBuilder）の golden。
// (a) 元の DictionaryBuilder で作った辞書ファイルのバイト列（合成した入力と、実辞書から読み戻した入力）
// (b) 元の LOUDS 読み込みで実辞書の全ファイルを引いた結果（ハッシュと代表の抜き取り）
// 使い方は ../../README.md。
import Foundation
import SwiftUtils
@testable import DictionaryData

// MARK: - ハッシュ（FNV-1a 64）。Rust 側の `Fnv` と同じ並べ方

private struct FnvHasher {
    var h: UInt64 = 0xcbf29ce484222325
    mutating func add(bytes: some Sequence<UInt8>) {
        for b in bytes {
            h ^= UInt64(b)
            h = h &* 0x100000001b3
        }
    }
    mutating func add(u64 v: UInt64) { add(bytes: withUnsafeBytes(of: v.littleEndian) { Array($0) }) }
    mutating func add(int v: Int) { add(u64: UInt64(bitPattern: Int64(v))) }
    mutating func add(string s: String) {
        add(int: s.utf8.count)
        add(bytes: s.utf8)
    }
    var hex: String {
        let s = String(h, radix: 16)
        return String(repeating: "0", count: 16 - s.count) + s
    }
}

// MARK: - JSON の形

private struct EntryJSON: Codable {
    var ruby: String
    var word: String
    var lcid: Int
    var rcid: Int
    var mid: Int
    /// `Float.bitPattern`
    var value: UInt32
    var adjust: UInt32
}

private struct FileJSON: Codable {
    var name: String
    var size: Int
    var fnv: String
    /// 小さいファイルだけ中身（base64）を持つ
    var b64: String?
}

private struct BuildCase: Codable {
    var name: String
    var baseName: String
    var shardByFirstCharacter: Bool
    var shardShift: Int?
    var chars: [String]
    var ids: [Int]
    var entries: [EntryJSON]
    var files: [FileJSON]
}

private struct RealBuild: Codable {
    var identifier: String
    var entryCount: Int
    var files: [FileJSON]
    /// 実辞書の同名ファイルとバイト単位で同じだった数（情報。照合の対象ではない）
    var sameAsShipped: Int
}

private struct RealLouds: Codable {
    var identifier: String
    var nodeCount: Int
    var childHash: String
    var shardCount: Int
    var parsedCount: Int
    var parseHash: String
    var rubyCount: Int
    var unmappedRubyCount: Int
    var searchHash: String
    var searchMismatch: Int
    var negativeHash: String
    var prefixHash: String
    var helperHash: String
}

private struct SampleSearch: Codable {
    var identifier: String
    var ruby: String
    var nodeIndex: Int
}

private struct DictionaryGoldenJSON: Codable {
    var build: [BuildCase]
    var realBuild: [RealBuild]
    var real: [RealLouds]
    var samples: [SampleSearch]
    /// 存在しない識別子の読み込みが nil になるか
    var missingLoadIsNil: Bool
    /// 書記素の分け方の確認（入力のタブ・制御文字と結合文字の並び）。`[文字列, 書記素の数, スカラー列]`
    var graphemes: [[String]]
    /// `String.contains("\t")`（Foundation）の結果。`[文字列, "1" か "0"]`
    var containsTab: [[String]]
}

// MARK: - 補助

private func fileJSON(_ name: String, _ data: Data, withBody: Bool) -> FileJSON {
    var hasher = FnvHasher()
    hasher.add(bytes: data)
    return FileJSON(name: name, size: data.count, fnv: hasher.hex, b64: withBody ? data.base64EncodedString() : nil)
}

private func listFiles(_ dir: URL) throws -> [String] {
    try FileManager.default.contentsOfDirectory(atPath: dir.path).sorted { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }
}

private func makeTmpDir(_ name: String) throws -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("GoldenDictionary-\(name)-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

private func element(_ e: EntryJSON) -> DicdataElement {
    DicdataElement(
        word: e.word, ruby: e.ruby, lcid: e.lcid, rcid: e.rcid, mid: e.mid,
        value: Float(bitPattern: e.value), adjust: Float(bitPattern: e.adjust)
    )
}

private func entryJSON(_ e: DicdataElement) -> EntryJSON {
    EntryJSON(
        ruby: e.ruby, word: e.word, lcid: e.lcid, rcid: e.rcid, mid: e.mid,
        value: e.baseValue.bitPattern, adjust: e.adjust.bitPattern
    )
}

private func entry(_ word: String, _ ruby: String, _ lcid: Int, _ mid: Int, _ value: Float, adjust: Float = 0) -> EntryJSON {
    EntryJSON(ruby: ruby, word: word, lcid: lcid, rcid: lcid, mid: mid, value: value.bitPattern, adjust: adjust.bitPattern)
}

private func buildCase(
    name: String, baseName: String = "user", sharded: Bool, shift: Int? = nil,
    chars: [String], entries: [EntryJSON]
) throws -> BuildCase {
    let dir = try makeTmpDir(name)
    defer { try? FileManager.default.removeItem(at: dir) }
    var map: [Character: UInt8] = [:]
    var ids: [Int] = []
    for (i, c) in chars.enumerated() {
        map[Character(c)] = UInt8(i + 1)
        ids.append(i + 1)
    }
    try DictionaryBuilder.exportDictionary(
        entries: entries.map(element), to: dir, baseName: baseName, shardByFirstCharacter: sharded,
        char2UInt8: map, shardShift: shift
    )
    var files: [FileJSON] = []
    for f in try listFiles(dir) {
        let data = try Data(contentsOf: dir.appendingPathComponent(f))
        files.append(fileJSON(f, data, withBody: data.count <= 40000))
    }
    return BuildCase(name: name, baseName: baseName, shardByFirstCharacter: sharded, shardShift: shift, chars: chars, ids: ids, entries: entries, files: files)
}

// MARK: - (a) 合成した入力

private func syntheticCases() throws -> [BuildCase] {
    var cases: [BuildCase] = []
    let sample: [EntryJSON] = [
        entry("亜", "あ", 10, 1, -100), entry("阿", "あ", 10, 2, -90),
        entry("愛", "あい", 11, 3, -80), entry("藍", "あい", 11, 4, -70),
        entry("胃", "い", 12, 5, -60), entry("蚊", "か", 13, 6, -50),
    ]
    cases.append(try buildCase(name: "sample-user", sharded: false, chars: ["あ", "い", "か"], entries: sample))
    cases.append(try buildCase(name: "sample-sharded", sharded: true, chars: ["あ", "い", "か"], entries: sample))

    // 乱数（Rust 側は入力を JSON から読むので、生成の再現は要らない）
    var lcg: UInt64 = 0x1234_5678_9abc_def0
    func rnd(_ n: Int) -> Int {
        lcg = 6364136223846793005 &* lcg &+ 1442695040888963407
        return Int((lcg >> 33) % UInt64(n))
    }
    let alphabet = ["あ", "い", "う", "え", "お", "か", "き", "く", "a", "b", "/", " "]
    let words = ["亜", "愛", "x", "表記", "あ\tい", "ひ\u{301}", "", "ア"]
    var random: [EntryJSON] = []
    for _ in 0 ..< 500 {
        let len = 1 + rnd(4)
        var ruby = ""
        for _ in 0 ..< len { ruby += alphabet[rnd(alphabet.count)] }
        var word = words[rnd(words.count)]
        if word.isEmpty || rnd(5) == 0 { word = ruby }
        let value = -Float(rnd(20000)) / 100
        let adjust = rnd(4) == 0 ? Float(rnd(300)) / 100 : 0
        random.append(entry(word, ruby, rnd(2000), rnd(2000), value, adjust: adjust))
    }
    cases.append(try buildCase(name: "random-shift3", sharded: false, shift: 3, chars: alphabet, entries: random))
    cases.append(try buildCase(name: "random-sharded-shift4", sharded: true, shift: 4, chars: alphabet, entries: random))
    cases.append(try buildCase(name: "random-default-shift", baseName: "memory", sharded: false, chars: alphabet, entries: random))

    // 先頭が非 BMP の文字・複数スカラーの Character
    let wide = ["😀", "🇯🇵", "あ", "e\u{301}", "x"]
    let wideEntries: [EntryJSON] = [
        entry("笑", "😀", 1, 1, -1), entry("日本", "🇯🇵", 2, 2, -2), entry("あ", "あ", 3, 3, -3),
        entry("é", "e\u{301}", 4, 4, -4), entry("笑顔", "😀x", 5, 5, -5), entry("国旗", "🇯🇵あ", 6, 6, -6),
        entry("x", "x", 7, 7, -7), entry("é", "é", 8, 8, -8),
    ]
    cases.append(try buildCase(name: "wide-chars-sharded", sharded: true, shift: 4, chars: wide, entries: wideEntries))
    cases.append(try buildCase(name: "wide-chars-user", sharded: false, shift: 4, chars: wide, entries: wideEntries))

    // 正規等価（が と か + 濁点）・先頭の Character の表現の違い
    let canon = ["が", "か", "ア"]
    let canonEntries: [EntryJSON] = [
        entry("が", "か\u{3099}", 1, 1, -1), entry("か\u{3099}", "が", 2, 2, -2), entry("x", "が", 3, 3, -3),
        entry("か", "か", 4, 4, -4), entry("ア", "ア", 5, 5, -5), entry("が", "がア", 6, 6, -6),
        entry("か\u{3099}", "か\u{3099}ア", 7, 7, -7),
    ]
    cases.append(try buildCase(name: "canonical-user", sharded: false, shift: 4, chars: canon, entries: canonEntries))
    cases.append(try buildCase(name: "canonical-sharded", sharded: true, shift: 4, chars: canon, entries: canonEntries))
    cases.append(try buildCase(name: "canonical-sharded-reversed", sharded: true, shift: 4, chars: canon, entries: canonEntries.reversed()))

    // タブ（単独・結合文字つき）・空の ruby・マップに無い文字・値の端
    let tabChars = ["ア", "イ", "\t", "ウ"]
    let tabEntries: [EntryJSON] = [
        entry("愛", "アイ", 1, 1, -1), entry("あ\tい", "アイ", 2, 2, -2), entry("藍", "ア\tイ", 3, 3, -3),
        entry("結合", "ア\t\u{301}イ", 4, 4, -4), entry("結合語\t\u{301}", "アウ", 5, 5, -5),
        entry("空", "", 6, 6, -6), entry("未知", "アエ", 7, 7, -7), entry("ウ", "ウ", 8, 8, -8),
        entry("正", "ウア", 9, 9, 5.5), entry("負ゼロ", "ウイ", 10, 10, -0.0), entry("無限", "ウウ", 11, 11, -Float.infinity),
        entry("非数", "ウウア", 12, 12, Float.nan), entry("小", "ウウイ", 13, 13, -Float.leastNonzeroMagnitude),
        entry("最大", "アア", 65535, 65535, -3.4028235e38, adjust: 1e30),
    ]
    cases.append(try buildCase(name: "tab-edge-user", sharded: false, shift: 4, chars: tabChars, entries: tabEntries))
    cases.append(try buildCase(name: "tab-edge-sharded", sharded: true, shift: 4, chars: tabChars, entries: tabEntries))

    // 空の入力
    cases.append(try buildCase(name: "empty-user", sharded: false, shift: 3, chars: ["あ"], entries: []))
    cases.append(try buildCase(name: "empty-sharded", sharded: true, shift: 3, chars: ["あ"], entries: []))
    // 64 ビットを超える LOUDS（ちょうど 64 の倍数のビット数になる入力も含める）
    for n in [20, 21, 22, 31, 32, 33] {
        var es: [EntryJSON] = []
        for i in 0 ..< n { es.append(entry("w\(i)", String(repeating: "あ", count: 1) + alphabet[i % 8], 1, 1, -Float(i))) }
        cases.append(try buildCase(name: "bits-\(n)", sharded: false, shift: 4, chars: alphabet, entries: es))
    }
    return cases
}

// MARK: - (b) 実辞書

private func loadCharIDs(_ loudsDir: URL) throws -> [Character: UInt8] {
    let string = try String(contentsOf: loudsDir.appendingPathComponent("charID.chid", isDirectory: false), encoding: .utf8)
    return [Character: UInt8](uniqueKeysWithValues: string.enumerated().map { ($0.element, UInt8($0.offset)) })
}

/// 1 つの識別子について、読み込み・検索・解析の結果をまとめる。
private func analyze(id: String, dictURL: URL, charIDs: [Character: UInt8], samples: inout [SampleSearch], wantSamples: Bool) throws -> RealLouds {
    let loudsDir = dictURL.appendingPathComponent("louds", isDirectory: true)
    guard let louds = LOUDS.load(id, dictionaryURL: dictURL) else { fatalError("load failed: \(id)") }
    let nodeCount = try Data(contentsOf: loudsDir.appendingPathComponent("\(id).loudschars2")).count

    var child = FnvHasher()
    for p in 1 ..< nodeCount {
        let r = louds.childNodeIndices(from: p)
        child.add(int: r.lowerBound)
        child.add(int: r.upperBound)
    }

    var parse = FnvHasher()
    var parsedCount = 0
    var shardCount = 0
    var rubies: [(ruby: String, ids: [UInt8], shard: Int, local: Int)] = []
    var unmapped = 0
    var shard = 0
    while FileManager.default.fileExists(atPath: loudsDir.appendingPathComponent("\(id)\(shard).loudstxt3").path) {
        let data = try Data(contentsOf: loudsDir.appendingPathComponent("\(id)\(shard).loudstxt3"))
        shardCount += 1
        let count = LOUDS.loudstxt3EntryCount(binary: data) ?? 0
        parse.add(int: count)
        for local in 0 ..< count {
            let elements = LOUDS.parseLoudstxt3Binary(binary: data, indices: [local])
            parse.add(int: elements.count)
            parsedCount += elements.count
            for e in elements {
                parse.add(string: e.ruby)
                parse.add(string: e.word)
                parse.add(int: e.lcid)
                parse.add(int: e.rcid)
                parse.add(int: e.mid)
                parse.add(u64: UInt64(e.baseValue.bitPattern))
                parse.add(u64: UInt64(e.adjust.bitPattern))
                parse.add(u64: UInt64(e.metadata.rawValue))
            }
            if let first = elements.first {
                let mapped = first.ruby.map { charIDs[$0] }
                if mapped.contains(where: { $0 == nil }) {
                    unmapped += 1
                } else {
                    rubies.append((first.ruby, mapped.map { $0! }, shard, local))
                }
            }
        }
        shard += 1
    }
    // 全分割を一括で読んだ結果も、1 つずつの結果と同じになる
    var bulkTotal = 0
    for s in 0 ..< shardCount {
        let data = try Data(contentsOf: loudsDir.appendingPathComponent("\(id)\(s).loudstxt3"))
        let count = LOUDS.loudstxt3EntryCount(binary: data) ?? 0
        bulkTotal += LOUDS.parseLoudstxt3Binary(binary: data, indices: Array(0 ..< count)).count
    }
    parse.add(int: bulkTotal)

    var search = FnvHasher()
    var mismatch = 0
    for (n, r) in rubies.enumerated() {
        let idx = louds.searchNodeIndex(chars: r.ids)
        search.add(int: idx ?? -1)
        if idx != r.shard * DictionaryBuilder.entriesPerShard + r.local { mismatch += 1 }
        if wantSamples, n % max(1, rubies.count / 40) == 0 {
            samples.append(SampleSearch(identifier: id, ruby: r.ruby, nodeIndex: idx ?? -1))
        }
    }

    var negative = FnvHasher()
    let extra = charIDs[Character("ン")] ?? 1
    for (n, r) in rubies.enumerated() where n % 7 == 0 {
        negative.add(int: louds.searchNodeIndex(chars: r.ids + [extra]) ?? -1)
        negative.add(int: louds.searchNodeIndex(chars: [UInt8.max] + r.ids) ?? -1)
    }

    var prefix = FnvHasher()
    for (n, r) in rubies.enumerated() where n % 11 == 0 {
        let p = Array(r.ids.prefix(max(1, r.ids.count / 2)))
        for (depth, maxCount) in [(2, 50), (100, 10), (1, 1000)] {
            let result = louds.prefixNodeIndices(chars: p, maxDepth: depth, maxCount: maxCount)
            prefix.add(int: result.count)
            for v in result { prefix.add(int: v) }
        }
        var options: [[UInt8]] = [[r.ids[0], r.ids[0] &+ 1]]
        if r.ids.count > 1 { options.append([r.ids[1], r.ids[0]]) }
        let withOptions = louds.prefixNodeIndices(charOptions: options, maxCount: 20)
        prefix.add(int: withOptions.count)
        for v in withOptions { prefix.add(int: v) }
        prefix.add(int: louds.prefixNodeIndices(charOptions: options, maxCount: 0).count)
    }

    var helperHash = FnvHasher()
    for (n, r) in rubies.enumerated() where n % 13 == 0 {
        var helper = LOUDS.MovingTowardPrefixSearchHelper(louds: louds)
        let half = Array(r.ids.prefix(max(1, r.ids.count / 2)))
        for target in [r.ids, half, half + [r.ids[r.ids.count - 1]], r.ids] {
            let (updated, available) = helper.update(target: target)
            helperHash.add(int: updated ? 1 : 0)
            helperHash.add(int: available)
        }
        helperHash.add(int: helper.indices.count)
        for (d, i) in helper.indices { helperHash.add(int: d); helperHash.add(int: i) }
        for v in helper.indicesInDepth(depth: 0 ..< 2) { helperHash.add(int: v) }
    }

    return RealLouds(
        identifier: id, nodeCount: nodeCount, childHash: child.hex, shardCount: shardCount,
        parsedCount: parsedCount, parseHash: parse.hex, rubyCount: rubies.count, unmappedRubyCount: unmapped,
        searchHash: search.hex, searchMismatch: mismatch, negativeHash: negative.hex,
        prefixHash: prefix.hex, helperHash: helperHash.hex
    )
}

/// 実辞書の識別子 1 つ分の loudstxt3 を全部読み戻して DictionaryBuilder で作り直す。
private func rebuild(id: String, dictURL: URL, charIDs: [Character: UInt8]) throws -> RealBuild {
    let loudsDir = dictURL.appendingPathComponent("louds", isDirectory: true)
    var entries: [DicdataElement] = []
    var shard = 0
    while FileManager.default.fileExists(atPath: loudsDir.appendingPathComponent("\(id)\(shard).loudstxt3").path) {
        let data = try Data(contentsOf: loudsDir.appendingPathComponent("\(id)\(shard).loudstxt3"))
        let count = LOUDS.loudstxt3EntryCount(binary: data) ?? 0
        entries += LOUDS.parseLoudstxt3Binary(binary: data, indices: Array(0 ..< count))
        shard += 1
    }
    let dir = try makeTmpDir("real")
    defer { try? FileManager.default.removeItem(at: dir) }
    try DictionaryBuilder.exportDictionary(entries: entries, to: dir, baseName: "ignored", shardByFirstCharacter: true, char2UInt8: charIDs)
    var files: [FileJSON] = []
    var same = 0
    for f in try listFiles(dir) {
        let data = try Data(contentsOf: dir.appendingPathComponent(f))
        files.append(fileJSON(f, data, withBody: false))
        if let shipped = try? Data(contentsOf: loudsDir.appendingPathComponent(f)), shipped == data { same += 1 }
    }
    return RealBuild(identifier: id, entryCount: entries.count, files: files, sameAsShipped: same)
}

func runDictionary(_ outPath: String, _ dictPath: String) throws {
    let dictURL = URL(fileURLWithPath: dictPath, isDirectory: true)
    let loudsDir = dictURL.appendingPathComponent("louds", isDirectory: true)
    let charIDs = try loadCharIDs(loudsDir)
    let identifiers = try FileManager.default.contentsOfDirectory(atPath: loudsDir.path)
        .filter { $0.hasSuffix(".louds") }
        .map { String($0.dropLast(".louds".count)) }
        .sorted { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }

    let build = try syntheticCases()
    print("build cases \(build.count)")
    var samples: [SampleSearch] = []
    var real: [RealLouds] = []
    let sampleIDs: Set<String> = ["[30B7]", "[3042]", "[0041]", "[0021]"]
    for id in identifiers {
        real.append(try analyze(id: id, dictURL: dictURL, charIDs: charIDs, samples: &samples, wantSamples: sampleIDs.contains(id)))
    }
    print("real louds \(real.count)")
    var realBuild: [RealBuild] = []
    for id in ["[0021]", "[3042]", "[30B7]"] where identifiers.contains(id) {
        realBuild.append(try rebuild(id: id, dictURL: dictURL, charIDs: charIDs))
    }
    print("real build \(realBuild.count)")
    let missing = LOUDS.load("[no-such-id]", dictionaryURL: dictURL) == nil
        && LOUDS.load("[30B7]x", dictionaryURL: dictURL) == nil
    let graphemeInputs = ["\t\u{301}", "ア\t\u{301}イ", "\r\n", "\n\u{301}", "\u{0}\u{301}", "\t", "ア\u{301}", "\u{7f}\u{301}", "\t\u{903}", "\t\u{200D}", "\t\u{FE0F}", "x\t", "\ta", "a\tb\t\u{301}", "\t\u{301}\t", "\t\u{1F3FB}", "\t\u{3099}"]
    let graphemes = graphemeInputs.map { s in [s, String(s.count), hex(s.unicodeScalars)] + s.map { hex($0.unicodeScalars) } }
    // `String.contains("\t")` の結果も、書記素の違いが届くかを見るために記録する
    let containsTab = graphemeInputs.map { [$0, $0.contains("\t") ? "1" : "0"] }
    try writeJSON(DictionaryGoldenJSON(build: build, realBuild: realBuild, real: real, samples: samples, missingLoadIsNil: missing, graphemes: graphemes, containsTab: containsTab), outPath)
    print("dictionary build \(build.count) real \(real.count) samples \(samples.count)")
}
