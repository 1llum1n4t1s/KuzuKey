// heap モード: swift-collections 1.7.7 の `Heap`（min-max ヒープ）の同点時の挙動の golden。
// 同点の多い操作列（insert・replaceMin・replaceMax・popMin・popMax）を実機の `Heap` に実行させ、1 操作ごとに
// 戻り値・`unordered`・`max`・`min` を記録する。要素は比較キー `key` だけで `<` が決まり（`id` は識別用）、
// 同点のとき `id` でどの要素が選ばれたかが分かる。Rust の手移植（zenzai/zenz/heap.rs）は同じ操作列で全ステップ一致させる。
// 使い方は ../../README.md。
import Collections
import Foundation

private struct HeapElement: Comparable {
    var key: Int
    var id: Int

    static func == (lhs: HeapElement, rhs: HeapElement) -> Bool { lhs.key == rhs.key }
    static func < (lhs: HeapElement, rhs: HeapElement) -> Bool { lhs.key < rhs.key }
}

private struct HeapOp: Codable {
    var op: String
    var key: Int?
    var id: Int?
}

private struct HeapStep: Codable {
    /// 戻り値の `id`（戻り値なし・nil は -1）
    var result: Int
    var unordered: [Int]
    var max: Int
    var min: Int
}

private struct HeapCase: Codable {
    var keyRange: Int
    var ops: [HeapOp]
    var steps: [HeapStep]
}

private struct HeapGoldenFile: Codable {
    var cases: [HeapCase]
}

/// 線形合同法（Rust 側は操作列を読むだけなので、生成法は再現不要）
private struct Lcg {
    var state: UInt64
    mutating func next(_ bound: Int) -> Int {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return Int((state >> 33) % UInt64(bound))
    }
}

func runHeap(_ out: String) throws {
    var cases: [HeapCase] = []
    let configs: [(keyRange: Int, length: Int, seed: UInt64)] = [
        (1, 80, 1), (2, 120, 2), (3, 200, 3), (4, 200, 4), (5, 300, 5),
        (8, 300, 6), (16, 400, 7), (50, 400, 8), (3, 600, 9), (6, 600, 10),
    ]
    for config in configs {
        var rng = Lcg(state: config.seed)
        var heap = Heap<HeapElement>()
        var nextID = 0
        var ops: [HeapOp] = []
        var steps: [HeapStep] = []
        for _ in 0 ..< config.length {
            // 空に近いときは insert を多くする
            let roll = rng.next(100)
            let kind: String
            if heap.count == 0 {
                kind = "insert"
            } else if roll < 45 {
                kind = "insert"
            } else if roll < 60 {
                kind = "replaceMin"
            } else if roll < 70 {
                kind = "replaceMax"
            } else if roll < 85 {
                kind = "popMax"
            } else {
                kind = "popMin"
            }
            var result = -1
            switch kind {
            case "insert":
                let element = HeapElement(key: rng.next(config.keyRange), id: nextID)
                nextID += 1
                ops.append(HeapOp(op: kind, key: element.key, id: element.id))
                heap.insert(element)
            case "replaceMin":
                let element = HeapElement(key: rng.next(config.keyRange), id: nextID)
                nextID += 1
                ops.append(HeapOp(op: kind, key: element.key, id: element.id))
                result = heap.replaceMin(with: element).id
            case "replaceMax":
                let element = HeapElement(key: rng.next(config.keyRange), id: nextID)
                nextID += 1
                ops.append(HeapOp(op: kind, key: element.key, id: element.id))
                result = heap.replaceMax(with: element).id
            case "popMax":
                ops.append(HeapOp(op: kind, key: nil, id: nil))
                result = heap.popMax()?.id ?? -1
            default:
                ops.append(HeapOp(op: kind, key: nil, id: nil))
                result = heap.popMin()?.id ?? -1
            }
            steps.append(HeapStep(
                result: result,
                unordered: heap.unordered.map(\.id),
                max: heap.max?.id ?? -1,
                min: heap.min?.id ?? -1
            ))
        }
        cases.append(HeapCase(keyRange: config.keyRange, ops: ops, steps: steps))
    }
    try writeJSON(HeapGoldenFile(cases: cases), out)
    print("heap: \(cases.count) cases, \(cases.reduce(0) { $0 + $1.ops.count }) ops")
}
