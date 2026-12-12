// memory モード: 学習（LearningManager・LongTermLearningMemory）がディスクへ書くファイルの golden。
// 操作列（ops）を元の LearningMemory.swift にそのまま実行させ、1 操作ごとにフォルダーの全ファイル（名前・サイズ・FNV-1a 64）と、
// LOUDS 経由で読み戻した状態・一時記憶の状態を記録する。Rust 側は同じ ops を実行して、全ステップで一致することを確かめる。
// memory-cross モード: Rust が書いたファイルを元の実装に読ませて、最後の「tail」の操作列を実行させる。
// 使い方は ../../README.md。
import Foundation
import SwiftUtils
@testable import DictionaryData

// MARK: - JSON の形

private struct MElement: Codable {
    var word: String
    var ruby: String
    var lcid: Int
    var rcid: Int
    var mid: Int
    /// `Float.bitPattern`
    var value: UInt32
}

private struct MOp: Codable {
    var op: String
    var type: String?
    var max: Int?
    /// 学習フォルダー（基準フォルダーからの相対名。既定は `mem`）
    var dir: String?
    var noURL: Bool?
    var day: Int?
    var data: [MElement]?
    var part: [MElement]?
    var name: String?
    var from: String?
    var b64: String?
    var length: Int?
    var times: Int?
}

private struct MFile: Codable {
    var name: String
    var size: Int
    var fnv: String
    /// 小さいファイルだけ中身（base64）を持つ
    var b64: String?
}

private struct MEntry: Codable {
    var word: String
    var ruby: String
    var lcid: Int
    var rcid: Int
    var mid: Int
    var value: UInt32
    var adjust: UInt32
    var metadata: UInt32
}

private struct MLookup: Codable {
    var ruby: String
    var found: Bool
    var entries: [MEntry]
}

private struct MStep: Codable {
    var op: Int
    var result: Bool?
    var files: [MFile]
    var collapsed: Bool
    var enabled: Bool
    var probes: [String]
    var memory: [MLookup]
    var temp: [MLookup]
}

private struct MFileFull: Codable {
    var name: String
    var b64: String
}

private struct MScenario: Codable {
    var name: String
    var ops: [MOp]
    var tailStart: Int
    /// tail の時点の学習フォルダー（`config` の `dir`）
    var tailDir: String
    /// tail の直前（`tailStart - 1` 番目の操作の後）のフォルダーの全ファイル
    var tailFiles: [MFileFull]
    var steps: [MStep]
}

private struct MCross: Codable {
    var name: String
    var steps: [MStep]
}

// MARK: - ハッシュ

private struct MemFnv {
    var h: UInt64 = 0xcbf29ce484222325
    mutating func add(_ bytes: some Sequence<UInt8>) {
        for b in bytes {
            h ^= UInt64(b)
            h = h &* 0x100000001b3
        }
    }
    var hex: String {
        let s = String(h, radix: 16)
        return String(repeating: "0", count: 16 - s.count) + s
    }
}

// MARK: - 実行

private let baseDay = 20000

private final class MemoryRunner {
    let dictionaryURL: URL
    let base: URL
    var manager: LearningManager
    var curDir = "mem"
    var opRubies: Set<String> = []

    init(dictionaryURL: URL) throws {
        self.dictionaryURL = dictionaryURL
        self.base = FileManager.default.temporaryDirectory.appendingPathComponent("swift-golden-memory-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: base.appendingPathComponent("mem", isDirectory: true), withIntermediateDirectories: true)
        self.manager = LearningManager(dictionaryURL: dictionaryURL)
        goldenClockSeconds = Double(baseDay + 19000) * 86400 + 3600
    }

    func cleanup() {
        try? FileManager.default.removeItem(at: base)
    }

    func url(_ dir: String?) -> URL {
        base.appendingPathComponent(dir ?? "mem", isDirectory: true)
    }

    func elements(_ list: [MElement]?) -> [DicdataElement] {
        (list ?? []).map {
            DicdataElement(word: $0.word, ruby: $0.ruby, lcid: $0.lcid, rcid: $0.rcid, mid: $0.mid, value: Float(bitPattern: $0.value))
        }
    }

    /// 1 操作を実行する。戻り値は `save`・`config` の結果。
    func run(_ op: MOp) throws -> Bool? {
        switch op.op {
        case "clock":
            goldenClockSeconds = Double((op.day ?? 0) + 19000) * 86400 + 3600
            return nil
        case "restart":
            manager = LearningManager(dictionaryURL: dictionaryURL)
            opRubies = []
            return nil
        case "config":
            let type: LearningType = switch op.type ?? "inputAndOutput" {
            case "onlyOutput": .onlyOutput
            case "nothing": .nothing
            default: .inputAndOutput
            }
            curDir = op.dir ?? "mem"
            let memoryURL: URL? = (op.noURL ?? false) ? nil : url(op.dir)
            return manager.updateConfig(LearningConfig(learningType: type, maxMemoryCount: op.max ?? 0, memoryURL: memoryURL))
        case "update":
            let data = elements(op.data)
            opRubies.formUnion(data.map(\.ruby))
            for _ in 0 ..< (op.times ?? 1) {
                manager.update(data: data)
            }
            return nil
        case "updateEach":
            let data = elements(op.data)
            opRubies.formUnion(data.map(\.ruby))
            for element in data {
                manager.update(data: [element])
            }
            return nil
        case "updatePart":
            let data = elements(op.data)
            let part = elements(op.part)
            opRubies.formUnion(data.map(\.ruby))
            opRubies.formUnion(part.map(\.ruby))
            manager.update(data: data, updatePart: part)
            return nil
        case "save":
            return manager.save()
        case "forget":
            manager.forgetMemory(data: elements(op.data))
            return nil
        case "reset":
            manager.resetMemory()
            return nil
        case "mkdir":
            try FileManager.default.createDirectory(at: url(op.dir), withIntermediateDirectories: true)
            return nil
        case "writeFile":
            try Data(base64Encoded: op.b64 ?? "")!.write(to: url(op.dir).appendingPathComponent(op.name!))
            return nil
        case "appendFile":
            let target = url(op.dir).appendingPathComponent(op.name!)
            var data = try Data(contentsOf: target)
            data.append(Data(base64Encoded: op.b64 ?? "")!)
            try data.write(to: target)
            return nil
        case "truncateFile":
            let target = url(op.dir).appendingPathComponent(op.name!)
            let data = try Data(contentsOf: target)
            try Data(data.prefix(op.length!)).write(to: target)
            return nil
        case "deleteFile":
            try FileManager.default.removeItem(at: url(op.dir).appendingPathComponent(op.name!))
            return nil
        case "copyFile":
            let dir = url(op.dir)
            let to = dir.appendingPathComponent(op.name!)
            try? FileManager.default.removeItem(at: to)
            try FileManager.default.copyItem(at: dir.appendingPathComponent(op.from!), to: to)
            return nil
        default:
            fatalError("unknown op \(op.op)")
        }
    }

    func listFiles(full: Bool) -> (files: [MFile], full: [MFileFull]) {
        let dir = url(curDir)
        let names = ((try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [])
            .sorted { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }
        var files: [MFile] = []
        var fullFiles: [MFileFull] = []
        for name in names {
            guard let data = try? Data(contentsOf: dir.appendingPathComponent(name)) else { continue }
            var h = MemFnv()
            h.add(data)
            files.append(MFile(name: name, size: data.count, fnv: h.hex, b64: data.count <= 128 ? data.base64EncodedString() : nil))
            if full {
                fullFiles.append(MFileFull(name: name, b64: data.base64EncodedString()))
            }
        }
        return (files, fullFiles)
    }

    func storedRubies() -> [String] {
        let dir = url(curDir)
        var rubies: [String] = []
        var shard = 0
        while let data = try? Data(contentsOf: dir.appendingPathComponent("memory\(shard).loudstxt3")) {
            if let count = LOUDS.loudstxt3EntryCount(binary: data) {
                for element in LOUDS.parseLoudstxt3Binary(binary: data, indices: Array(0 ..< count)) {
                    rubies.append(element.ruby)
                }
            }
            shard += 1
        }
        return rubies
    }

    private func entry(_ e: DicdataElement) -> MEntry {
        MEntry(word: e.word, ruby: e.ruby, lcid: e.lcid, rcid: e.rcid, mid: e.mid, value: e.baseValue.bitPattern, adjust: e.adjust.bitPattern, metadata: e.metadata.rawValue)
    }

    func readback() -> (probes: [String], memory: [MLookup], temp: [MLookup]) {
        var set = opRubies
        set.formUnion(storedRubies())
        let probes = Array(set.sorted { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }.prefix(60))
        let dir = url(curDir)
        let louds = LOUDS.loadMemory(memoryURL: dir)
        var memory: [MLookup] = []
        var temp: [MLookup] = []
        for ruby in probes {
            let ids = ruby.map { manager.char2UInt8[$0, default: .max] }
            if let louds, let index = louds.searchNodeIndex(chars: ids) {
                let data = LOUDS.getMemoryDataForLoudstxt3(
                    "memory\(index >> DictionaryBuilder.shardShift)",
                    indices: [index & DictionaryBuilder.localMask],
                    cache: nil,
                    memoryURL: dir
                )
                memory.append(MLookup(ruby: ruby, found: true, entries: data.map(entry)))
            } else {
                memory.append(MLookup(ruby: ruby, found: false, entries: []))
            }
            let t = manager.temporaryPerfectMatch(charIDs: ids)
            temp.append(MLookup(ruby: ruby, found: !t.isEmpty, entries: t.map(entry)))
        }
        return (probes, memory, temp)
    }

    func step(_ index: Int, result: Bool?) -> MStep {
        let (files, _) = listFiles(full: false)
        let (probes, memory, temp) = readback()
        let memoryURL = manager.config.memoryURL
        return MStep(
            op: index,
            result: result,
            files: files,
            collapsed: memoryURL.map { LongTermLearningMemory.memoryCollapsed(directoryURL: $0) } ?? false,
            enabled: manager.enabled,
            probes: probes,
            memory: memory,
            temp: temp
        )
    }
}

// MARK: - シナリオ

private struct Builder {
    var ops: [MOp] = []
    var day = baseDay
    var dir = "mem"
    var max = 32

    private mutating func add(_ op: MOp) { ops.append(op) }
    mutating func clock(_ d: Int) { day = d; add(MOp(op: "clock", day: d)) }
    mutating func config(_ type: String = "inputAndOutput", max: Int = 32, dir: String = "mem", noURL: Bool = false) {
        self.dir = dir
        self.max = max
        add(MOp(op: "config", type: type, max: max, dir: dir, noURL: noURL ? true : nil))
    }
    mutating func restart() { add(MOp(op: "restart")) }
    mutating func update(_ data: [MElement], times: Int? = nil) { add(MOp(op: "update", data: data, times: times)) }
    mutating func updateEach(_ data: [MElement]) { add(MOp(op: "updateEach", data: data)) }
    mutating func updatePart(_ data: [MElement], _ part: [MElement]) { add(MOp(op: "updatePart", data: data, part: part)) }
    mutating func save() { add(MOp(op: "save")) }
    mutating func forget(_ data: [MElement]) { add(MOp(op: "forget", data: data)) }
    mutating func reset() { add(MOp(op: "reset")) }
    mutating func mkdir(_ dir: String) { add(MOp(op: "mkdir", dir: dir)) }
    mutating func writeFile(_ name: String, _ bytes: [UInt8], dir: String? = nil) {
        add(MOp(op: "writeFile", dir: dir ?? self.dir, name: name, b64: Data(bytes).base64EncodedString()))
    }
    mutating func appendFile(_ name: String, _ bytes: [UInt8]) {
        add(MOp(op: "appendFile", dir: dir, name: name, b64: Data(bytes).base64EncodedString()))
    }
    mutating func truncateFile(_ name: String, _ length: Int) { add(MOp(op: "truncateFile", dir: dir, name: name, length: length)) }
    mutating func deleteFile(_ name: String) { add(MOp(op: "deleteFile", dir: dir, name: name)) }
    mutating func copyFile(_ from: String, _ to: String) { add(MOp(op: "copyFile", dir: dir, name: to, from: from)) }

    /// 共通の締めくくり。`tailStart` 以降は `memory-cross` が Rust の書いたファイルから実行する。
    mutating func tail() -> Int {
        let start = ops.count
        restart()
        clock(day)
        config("inputAndOutput", max: 64, dir: dir)
        update([E("テスト", "テスト")])
        save()
        update([E("タイル", "タイル", value: -9), E("テスター", "テスター", value: -12)])
        save()
        forget([E("テスト", "テスト")])
        save()
        return start
    }
}

private func E(_ word: String, _ ruby: String, cid: Int = 1285, rcid: Int? = nil, mid: Int = 501, value: Float = -10) -> MElement {
    MElement(word: word, ruby: ruby, lcid: cid, rcid: rcid ?? cid, mid: mid, value: value.bitPattern)
}

private let kanaPool = Array("アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン")

private func manyElements(_ count: Int, prefix: String = "語") -> [MElement] {
    var result: [MElement] = []
    outer: for a in kanaPool {
        for b in kanaPool {
            if result.count == count { break outer }
            result.append(E("\(prefix)\(result.count)", "\(a)\(b)", value: -8 - Float(result.count % 7)))
        }
    }
    return result
}

private func scenarios() -> [(name: String, builder: Builder)] {
    var list: [(String, Builder)] = []
    func scenario(_ name: String, _ body: (inout Builder) -> Void) {
        var b = Builder()
        body(&b)
        list.append((name, b))
    }
    let a = E("テスト", "テスト")
    let b = E("テスター", "テスター", value: -12)
    let c = E("タイル", "タイル", value: -9)
    let d = E("ヘンカン", "ヘンカン", cid: 1288, value: -7)

    scenario("basic-save-twice") { s in
        s.config()
        s.update([a]); s.save()
        s.update([a]); s.save()
        s.update([a, b]); s.save()
        s.update([c]); s.update([d]); s.save()
    }
    scenario("multi-clause-bigram") { s in
        s.config(max: 64)
        // 名詞・助詞・名詞・助動詞・動詞（文節の境界をまたぐ）
        let data = [
            E("私", "ワタシ", cid: 1285, value: -6),
            E("は", "ハ", cid: 261, mid: 501, value: -4),
            E("学校", "ガッコウ", cid: 1285, value: -7),
            E("に", "ニ", cid: 300, mid: 501, value: -4),
            E("行く", "イク", cid: 700, rcid: 710, mid: 120, value: -8),
            E("です", "デス", cid: 460, value: -5)
        ]
        s.update(data); s.save()
        s.update(data); s.save()
        s.update(Array(data.prefix(3))); s.save()
    }
    scenario("update-part") { s in
        s.config(max: 64)
        let data = [E("私", "ワタシ", value: -6), E("は", "ハ", cid: 261, value: -4)]
        let part = [E("学校", "ガッコウ", value: -7), E("に", "ニ", cid: 300, value: -4), E("行く", "イク", cid: 700, rcid: 710, mid: 120, value: -8)]
        s.updatePart(data, part); s.save()
        s.updatePart([], [a]); s.save() // 合計 1 件
        s.updatePart([a], []); s.save()
        s.updatePart([a], [b]); s.save()
        s.updatePart([], [E("、", "、", cid: 6, value: -3)]); s.save() // needWValueMemory が false
    }
    scenario("forget") { s in
        s.config(max: 64)
        s.update([a]); s.update([b]); s.update([c]); s.save()
        s.update([d])
        s.forget([b])
        s.update([a]); s.forget([E("テスト", "テスト", cid: 1288)]) // 品詞違いでも消える（粗い一致）
        s.forget([E("存在", "😀")]) // 文字 ID が無い ruby
        s.forget([E("存在しない", "ネコ")])
        s.save()
    }
    scenario("forget-no-url") { s in
        s.config(noURL: true)
        s.update([a]); s.forget([a]); s.save()
        s.config(max: 64)
        s.update([a]); s.save()
    }
    scenario("reset-files") { s in
        s.config()
        s.update([a, b]); s.save()
        s.writeFile("keep.txt", [1, 2, 3])
        s.writeFile("learningMemory.txt", [4])
        s.writeFile("old.loudstxt3.2", [5])
        s.writeFile("old.louds.2", [5])
        s.writeFile("x.memorymetadata.2", [5])
        s.writeFile("x.loudschars2.2", [5])
        s.writeFile(".pause", [])
        s.reset()
        s.update([a]); s.save()
        s.reset()
    }
    scenario("pause-recovery-from-config") { s in
        s.config()
        s.update([a]); s.save()
        s.update([b]); s.save()
        s.writeFile(".pause", [])
        s.restart()
        s.config() // ここで復旧
        s.update([c]); s.save()
    }
    scenario("pause-recovery-base-missing") { s in
        s.config()
        s.update([a]); s.save()
        s.update([b]); s.save()
        s.deleteFile("memory.louds")
        s.deleteFile("memory0.loudstxt3")
        s.writeFile(".pause", [])
        s.restart()
        s.config()
        s.update([c]); s.save()
    }
    scenario("pause-temp-missing") { s in
        s.config()
        s.update([a]); s.save()
        s.deleteFile("memory.louds.2")
        s.writeFile(".pause", [])
        s.restart()
        s.config() // 復旧に失敗する
        s.update([c]); s.save()
        s.update([d]); s.save()
    }
    scenario("pause-temp-stale") { s in
        s.config()
        s.update([a]); s.save()
        s.update([b]); s.save()
        // base を古い内容へ戻し、.pause を置く（.2 が新しい）
        s.writeFile("memory.memorymetadata", [0, 0, 0, 0])
        s.writeFile(".pause", [])
        s.restart()
        s.config()
        s.update([c]); s.save()
    }
    scenario("pause-without-temp-files") { s in
        s.config()
        s.update([a]); s.save()
        s.writeFile(".pause", [])
        for name in ["memory.louds.2", "memory.loudschars2.2", "memory.memorymetadata.2", "memory0.loudstxt3.2"] { s.deleteFile(name) }
        s.update([b]); s.save() // 実行中の merge で復旧を試みて失敗する
        s.restart()
        s.config()
    }
    scenario("pause-extra-shard-temp") { s in
        s.config()
        s.update([a]); s.save()
        s.writeFile("memory7.loudstxt3.2", [9, 9, 9])
        s.writeFile(".pause", [])
        s.restart()
        s.config() // `.loudstxt3.2` を列挙して全部コピーする
        s.update([b]); s.save()
    }
    for (label, bytes) in [
        ("empty", [UInt8]()),
        ("three-bytes", [1, 0, 0]),
        ("zero-count", [0, 0, 0, 0]),
        ("count-1-no-body", [1, 0, 0, 0]),
        ("count-1-one-byte", [1, 0, 0, 0, 0]),
        ("count-big", [255, 255, 255, 255, 1, 1, 0, 0, 0, 0, 0]),
        ("garbage", [UInt8](repeating: 0xFF, count: 40)),
        ("item-count-too-big", [2, 0, 0, 0, 200, 1, 2, 3])
    ] {
        scenario("metadata-corrupt-\(label)") { s in
            s.config(max: 64)
            s.update([a]); s.update([b]); s.save()
            s.writeFile("memory.memorymetadata", bytes)
            s.update([c]); s.save()
            s.update([d]); s.save()
        }
    }
    scenario("metadata-truncated-every-length") { s in
        s.config(max: 64)
        s.update([a]); s.update([b]); s.update([c]); s.save()
        // 保存直後の metadata を、短くしながら更新を繰り返す
        for length in [30, 20, 17, 9, 6, 5, 4, 3, 1, 0] {
            s.truncateFile("memory.memorymetadata", length)
            s.update([d]); s.save()
        }
    }
    scenario("metadata-missing") { s in
        s.config(max: 64)
        s.update([a, b]); s.save()
        s.deleteFile("memory.memorymetadata")
        s.update([c]); s.save()
    }
    scenario("shard-missing") { s in
        s.config(max: 64)
        s.update([a]); s.update([b]); s.save()
        s.deleteFile("memory0.loudstxt3")
        s.update([c]); s.save()
    }
    for (name, mutate) in [
        ("extra-tab", { (s: inout Builder) in s.appendFile("memory0.loudstxt3", Array("\t余分".utf8)) }),
        ("truncated-header", { (s: inout Builder) in s.writeFile("memory0.loudstxt3", [1]) }),
        ("empty-file", { (s: inout Builder) in s.writeFile("memory0.loudstxt3", []) }),
        ("truncated-rows", { (s: inout Builder) in s.truncateFile("memory0.loudstxt3", 30) }),
        ("zero-offset", { (s: inout Builder) in s.writeFile("memory0.loudstxt3", [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]) })
    ] as [(String, (inout Builder) -> Void)] {
        scenario("shard-corrupt-\(name)") { s in
            s.config(max: 64)
            s.update([a]); s.update([b]); s.save()
            mutate(&s)
            s.update([c]); s.save()
        }
    }
    scenario("invalid-text") { s in
        s.config(max: 64)
        s.update([E("テ\tスト", "テスト")]); s.update([E("テスト", "テ\tスト")]); s.update([E("テスト", "")])
        s.save()
        s.update([a, E("テ\tスト", "テスト"), a]); s.save()
        s.update([a]); s.save()
        s.update([E("絵", "😀")]); s.save() // 文字 ID が無い
        s.update([E("が", "ガ"), E("ガ", "ガ"), E("ガ", "ガ")])  // word == ruby（正規等価）
        s.save()
    }
    scenario("canonical-equivalence") { s in
        s.config(max: 64)
        s.update([E("\u{30AB}\u{3099}", "ガ")]); s.update([E("ガ", "ガ")]); s.save()
        s.update([E("\u{30AB}\u{3099}", "ガ")]); s.save()
        s.forget([E("ガ", "ガ")]); s.save()
    }
    scenario("count-saturation") { s in
        s.config(max: 64)
        s.update([a], times: 300)
        s.save()
        s.update([a]); s.save()
        s.clock(baseDay + 1)
        s.update([a]); s.save()
    }
    scenario("aging-and-expiry") { s in
        s.config(max: 64)
        s.update([a], times: 200)
        s.update([b]); s.update([b]); s.update([b]); s.update([c])
        s.save()
        s.clock(baseDay + 20); s.update([d]); s.save()
        s.clock(baseDay + 40); s.update([d]); s.save()
        s.clock(baseDay + 75); s.update([d]); s.save()
        s.clock(baseDay + 110); s.update([d]); s.save()
        s.clock(baseDay + 127); s.save()
        s.update([d]); s.save()
        s.clock(baseDay + 128); s.update([d]); s.save()
        s.clock(baseDay + 300); s.update([E("新", "シン")]); s.save()
    }
    scenario("clock-backwards") { s in
        s.config(max: 64)
        s.update([a, b]); s.save()
        s.clock(baseDay - 10)
        s.update([c]); s.save()
        s.update([a]); s.save()
    }
    scenario("learning-types") { s in
        s.config("onlyOutput", max: 64)
        s.update([a]); s.save()
        s.config("inputAndOutput", max: 64)
        s.update([a]); s.save()
        s.config("onlyOutput", max: 64)
        s.update([b]); s.save()
        s.forget([a]); s.save()
        s.config("nothing", max: 64)
        s.update([c]); s.save()
        s.config("inputAndOutput", max: 64)
        s.update([d]); s.save()
        s.config("nothing", max: 64)
        s.reset()
    }
    scenario("missing-directory") { s in
        s.config(max: 64, dir: "missing/sub")
        s.update([a]); s.save()
        s.mkdir("missing/sub")
        s.save()
        s.update([b]); s.save()
    }
    scenario("unrelated-files") { s in
        s.config(max: 64)
        s.writeFile("notes.txt", [1, 2, 3])
        s.writeFile("memory.louds.bak", [7])
        s.update([a]); s.save()
        s.update([b]); s.save()
        s.reset()
    }
    scenario("many-entries-two-shards") { s in
        s.config(max: 5000)
        s.updateEach(manyElements(2100))
        s.save()
        s.update([a]); s.save()
        s.updateEach(manyElements(30, prefix: "再"))
        s.save()
    }
    scenario("many-entries-limit") { s in
        s.config(max: 100)
        s.updateEach(manyElements(2100))
        s.save()
        s.update([a]); s.save()
        s.update([b]); s.save()
    }
    scenario("shard-later-kept-when-earlier-missing") { s in
        s.config(max: 5000)
        s.updateEach(manyElements(2100))
        s.save()
        s.deleteFile("memory0.loudstxt3")
        s.update([a]); s.save()
    }
    scenario("shard-corrupt-in-big") { s in
        s.config(max: 5000)
        s.updateEach(manyElements(2100))
        s.save()
        s.truncateFile("memory1.loudstxt3", 100)
        s.update([a]); s.save()
        s.writeFile("memory0.loudstxt3", [1])
        s.update([b]); s.save()
    }
    scenario("long-ruby-shard-boundary") { s in
        s.config(max: 5000)
        let longRuby = String(repeating: "テ", count: DictionaryBuilder.entriesPerShard)
        s.update([E("長い読み", longRuby)])
        s.update([E("消える語", "テスト", value: -11)])
        s.save()
        s.deleteFile("memory0.loudstxt3")
        s.update([E("テスター", "テスター", value: -12)]); s.save()
    }
    return list.map { ($0.0, $0.1) }
}

// MARK: - モード

func runMemory(_ outPath: String, _ dictPath: String) throws {
    let dictURL = URL(fileURLWithPath: dictPath, isDirectory: true)
    var out: [MScenario] = []
    for (name, var builder) in scenarios() {
        let tailStart = builder.tail()
        let runner = try MemoryRunner(dictionaryURL: dictURL)
        defer { runner.cleanup() }
        var steps: [MStep] = []
        var tailFiles: [MFileFull] = []
        for (index, op) in builder.ops.enumerated() {
            if index == tailStart {
                tailFiles = runner.listFiles(full: true).full
            }
            let result: Bool?
            do {
                result = try runner.run(op)
            } catch {
                // ファイル操作の失敗は記録しない（シナリオの作り間違い）。
                fatalError("scenario \(name) op \(index) \(op.op) failed: \(error)")
            }
            steps.append(runner.step(index, result: result))
        }
        out.append(MScenario(name: name, ops: builder.ops, tailStart: tailStart, tailDir: builder.dir, tailFiles: tailFiles, steps: steps))
        print("memory \(name) ops=\(builder.ops.count) tailStart=\(tailStart)")
    }
    try writeJSON(out, outPath)
}

/// Rust が書いたファイル（`tailFiles` を差し替えた memory.json と同じ形）から tail を実行する。
func runMemoryCross(_ outPath: String, _ inPath: String, _ dictPath: String) throws {
    let dictURL = URL(fileURLWithPath: dictPath, isDirectory: true)
    let input = try readJSON([MScenario].self, inPath)
    var out: [MCross] = []
    for scenario in input {
        let runner = try MemoryRunner(dictionaryURL: dictURL)
        defer { runner.cleanup() }
        let dir = runner.url(scenario.tailDir)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        runner.curDir = scenario.tailDir
        for file in scenario.tailFiles {
            try Data(base64Encoded: file.b64)!.write(to: dir.appendingPathComponent(file.name))
        }
        var steps: [MStep] = []
        for index in scenario.tailStart ..< scenario.ops.count {
            let result = try runner.run(scenario.ops[index])
            steps.append(runner.step(index, result: result))
        }
        out.append(MCross(name: scenario.name, steps: steps))
        print("memory-cross \(scenario.name)")
    }
    try writeJSON(out, outPath)
}
