// probe モード: Double(String)・Float/Double の nan(payload)・components(separatedBy: .newlines)・JSONDecoder の文字コード判定の実測。
// 入力は float_parse.json（[入力, bitPattern?] の列）。出力は 1 つの JSON（キーごとに Rust 側の golden へ分ける）。
import Foundation

struct ProbeGolden: Encodable {
    var double: [[ProbeCell]]
    var nan: [[ProbeCell]]
    var newlines: [[ProbeCell]]
    var json: [[ProbeCell]]
    var jsonOdd: [[ProbeCell]]
}

enum ProbeCell: Encodable {
    case string(String)
    case uint(UInt64)
    case null
    case strings([String])

    func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .string(let s): try c.encode(s)
        case .uint(let v): try c.encode(v)
        case .null: try c.encodeNil()
        case .strings(let a): try c.encode(a)
        }
    }
}

func optBits(_ v: UInt64?) -> ProbeCell { v.map { .uint($0) } ?? .null }

func runProbe(_ outPath: String, _ inPath: String) throws {
    let floatRows = try readJSON([ProbeInputRow].self, inPath)
    var inputs = floatRows.map(\.input)
    let hexExtras = [
        "0x1p3", "0x1.8p1", "-0X.8p0", "0x1p", "0x1", "0x", "0x.", "0x.p1", "0x1.p1", "0x.8", "0x1p+3", "0x1p-3", "0X1P3", "+0x1p3",
        "0x1p1024", "0x1p-1074", "0x1p-1075", "0x1.fffffffffffffp1023", "0x1.fffffffffffff8p1023", "0x1.00000000000008p0", "0x1.000000000000081p0",
        "0x1.00000000000018p0", "0xFFFFFFFFFFFFFFFFFFp0", "0x0.0000000000001p-1022", "0x1p-1022", "0x1p99999999999", "0x1p-99999999999",
        "0x1.8", "0x10", "0xAbC.dEfP2", "0x_1", "0x1_0", "0x1p3 ", " 0x1p3", "0x1p3f", "0xp", "0x-1", "-0x", "0x0", "-0x0", "0x0p5", "0x1e3", "0x1.2.3", "0xg",
        "1e400", "1e-400", "4.9e-324", "2.4703282292062328e-324", "2.4703282292062327e-324", "1.7976931348623157e308", "1.7976931348623159e308",
        "9007199254740993", "0.1", "123456789012345678901234567890", "-0", "-0.0", "nan", "-nan", "inf", "-inf", "infinity", "Infinity", "INFINITY",
        "infinit", "i", "n", "+inf", "+nan", "snan", "-snan",
    ]
    inputs += hexExtras
    var seen = Set<String>()
    inputs = inputs.filter { seen.insert($0).inserted }
    let double: [[ProbeCell]] = inputs.map { [.string($0), optBits(Double($0)?.bitPattern)] }

    let nanInputs = [
        "nan(0xABC)", "nan(123)", "snan(0x1)", "nan()", "-nan(0x7)", "nan(0x0)", "nan(0)", "nan(010)", "nan(08)", "nan(0X1)", "nan(-1)", "nan(+1)", "nan( 1)", "nan(1 )",
        "nan(0x)", "nan(abc)", "nan(0xg)", "nan(1", "nan1)", "nan(1)x", "nan((1))", "NAN(0x1)", "NaN(5)", "SNAN(0x2)", "snan()", "snan(5)", "-snan(0x3)", "+nan(0x4)",
        "nan(0x400000)", "nan(0x7fffff)", "nan(0x800000)", "nan(0xFFFFFFFF)", "nan(0x100000000)", "nan(0xFFFFFFFFFFFFFFFF)", "nan(0x10000000000000000)",
        "nan(0x1fffffffffffff)", "nan(0x7ffffffffffff)", "nan(0x8000000000000)", "nan(0xfffffffffffff)", "nan(0x10000000000000)", "nan(0x200000)", "nan(0x1fffff)",
        "nan(18446744073709551615)", "nan(18446744073709551616)", "nan(99999999999999999999999)", "nan(0777)", "nan(0x1_0)", "nan(0b1)",
        "snan(0x200000)", "snan(0x0)", "snan(0x400000)", "snan(0x8000000000000)", "snan(0x4000000000000)", "-nan()", "-nan", "nan", "snan", "nan ", " nan(1)", "nan(0x1) ",
        "nan(\u{FF11})", "nan(1)\u{0}", "nan(\u{0})",
    ]
    let nan: [[ProbeCell]] = nanInputs.map {
        [.string($0), optBits(Float($0).map { UInt64($0.bitPattern) }), optBits(Double($0)?.bitPattern)]
    }

    let newlineInputs = [
        "", "a", "a\nb", "a\r\nb", "a\rb", "a\n\rb", "a\u{2028}b", "a\u{2029}b", "a\u{85}b", "a\u{0B}b", "a\u{0C}b",
        "\n", "\r\n", "\r", "\n\r", "a\n", "a\r\n", "a\r", "a\n\r", "\na", "\r\na", "\ra", "\n\ra",
        "a\r\n\r\nb", "a\n\nb", "a\r\rb", "a\r\n\nb", "a\n\r\nb", "a\r\r\nb", "a\n\r\r\nb", "a\r\n\rb", "a\n\n\rb", "a\n\r\n\rb",
        "\r\n\r\n", "\n\n", "\r\r", "\n\r\n\r", "\n\r\n", "\r\n\r", "\r\n\n", "\n\n\r",
        "a\u{2028}\u{2028}b", "a\u{85}\u{85}b", "a\r\u{85}b", "a\u{85}\r\nb", "a\u{2028}\r\nb", "a\r\n\u{2028}b", "a\u{0B}\u{0C}b",
        "あ\r\nい\rう\nえ\u{2028}お\u{85}か\n\rき", "e\u{301}\r\nb", "e\r\u{301}b", "e\n\u{301}b", "a\r\n\u{301}b", "a\u{301}\nb", "a\n\u{301}",
        "a\u{200D}\nb", "a\u{200D}\r\nb", "\u{301}\n", "a\r\n\r\n\r\nb", "a\n\r\n\r\nb", "a\n\r\n\r\r\nb",
    ]
    let newlines: [[ProbeCell]] = newlineInputs.map { [.string($0), .strings($0.components(separatedBy: .newlines))] }

    let payload = #"[{"word":"a"}]"#
    let utf8 = Array(payload.utf8)
    let u16le = Array(payload.utf16).flatMap { [UInt8($0 & 0xFF), UInt8($0 >> 8)] }
    let u16be = Array(payload.utf16).flatMap { [UInt8($0 >> 8), UInt8($0 & 0xFF)] }
    let u32le = payload.unicodeScalars.flatMap { s in (0 ..< 4).map { UInt8((s.value >> (8 * UInt32($0))) & 0xFF) } }
    let u32be = payload.unicodeScalars.flatMap { s in (0 ..< 4).reversed().map { UInt8((s.value >> (8 * UInt32($0))) & 0xFF) } }
    let bomUtf8: [UInt8] = [0xEF, 0xBB, 0xBF]
    let bom16le: [UInt8] = [0xFF, 0xFE]
    let bom16be: [UInt8] = [0xFE, 0xFF]
    let bom32le: [UInt8] = [0xFF, 0xFE, 0, 0]
    let bom32be: [UInt8] = [0, 0, 0xFE, 0xFF]
    let jp = #"[{"word":"あ😀"}]"#
    func u16le2(_ s: String) -> [UInt8] { Array(s.utf16).flatMap { [UInt8($0 & 0xFF), UInt8($0 >> 8)] } }
    func u16be2(_ s: String) -> [UInt8] { Array(s.utf16).flatMap { [UInt8($0 >> 8), UInt8($0 & 0xFF)] } }
    func u32le2(_ s: String) -> [UInt8] { s.unicodeScalars.flatMap { s in (0 ..< 4).map { UInt8((s.value >> (8 * UInt32($0))) & 0xFF) } } }
    func u32be2(_ s: String) -> [UInt8] { s.unicodeScalars.flatMap { s in (0 ..< 4).reversed().map { UInt8((s.value >> (8 * UInt32($0))) & 0xFF) } } }
    let cases: [(String, [UInt8])] = [
        ("utf8", utf8), ("utf16le", u16le), ("utf16be", u16be), ("utf32le", u32le), ("utf32be", u32be),
        ("bom8", bomUtf8 + utf8), ("bom8x2", bomUtf8 + bomUtf8 + utf8), ("bom16le", bom16le + u16le), ("bom16be", bom16be + u16be),
        ("bom32le", bom32le + u32le), ("bom32be", bom32be + u32be),
        ("bom16le-with-be-body", bom16le + u16be), ("bom16be-with-le-body", bom16be + u16le),
        ("bom32le-with-16-body", bom32le + u16le), ("bom16le-with-32-body", bom16le + u32le),
        ("nul-first-garbage", [0, 1, 2, 3]), ("nul-first-utf8", [0] + utf8), ("nul-nul-first", [0, 0] + utf8), ("nul3-first", [0, 0, 0] + utf8),
        ("nul-only", [0]), ("nul2-only", [0, 0]), ("nul4-only", [0, 0, 0, 0]), ("empty", []), ("one-byte", [0x5B]), ("two-bytes-ascii", [0x5B, 0x5D]),
        ("utf16le-odd", u16le + [0x20]), ("utf16be-odd", u16be + [0x20]), ("utf16le-trailing-nul", u16le + [0, 0]),
        ("utf32le-odd", u32le + [0x20]), ("utf32be-odd", u32be + [0x20]), ("utf32le-3extra", u32le + [0x20, 0, 0]), ("utf32be-3extra", [0, 0, 0] + u32be),
        ("utf16le-short", Array(u16le.prefix(2))), ("utf16be-short", Array(u16be.prefix(2))), ("utf32le-short", Array(u32le.prefix(4))), ("utf32be-short", Array(u32be.prefix(4))),
        ("utf16le-3", Array(u16le.prefix(3))), ("utf32le-3", Array(u32le.prefix(3))),
        ("utf16le-jp", u16le2(jp)), ("utf16be-jp", u16be2(jp)), ("utf32le-jp", u32le2(jp)), ("utf32be-jp", u32be2(jp)),
        ("utf16le-lone-surrogate", u16le2(#"[{"word":""#) + [0x00, 0xD8] + u16le2(#""}]"#)),
        ("utf16be-lone-surrogate", u16be2(#"[{"word":""#) + [0xD8, 0x00] + u16be2(#""}]"#)),
        ("utf32le-surrogate-scalar", u32le2(#"[{"word":""#) + [0x00, 0xD8, 0, 0] + u32le2(#""}]"#)),
        ("utf32le-too-big", u32le2(#"[{"word":""#) + [0x00, 0x00, 0x11, 0x00] + u32le2(#""}]"#)),
        ("utf32be-too-big", u32be2(#"[{"word":""#) + [0x00, 0x11, 0x00, 0x00] + u32be2(#""}]"#)),
        ("utf16le-2nd-nul-nonzero", [0x5B, 0x00, 0x7B, 0x00]),
        ("utf16le-first-nonzero-second-nul-then-more", [0x5B, 0x00, 0x00, 0x7B]),
        ("a-nul-nul-nul", [0x5B, 0, 0, 0]), ("nul-nul-nul-a", [0, 0, 0, 0x5B]),
        ("utf8-invalid", [0x5B, 0xFF, 0x5D]), ("utf8-ws-then-json", Array(" \n".utf8) + utf8),
        ("utf16le-ws", u16le2(" [{\"word\":\"a\"}]\n")), ("utf16be-ws", u16be2(" [{\"word\":\"a\"}]\n")),
        ("utf16le-nonascii-first", u16le2(#"{"word":"a"}"#)), ("utf16be-bmp-first", u16be2("あ")),
    ]
    let json: [[ProbeCell]] = cases.map { name, bytes in
        let hexString = bytes.map { String(format: "%02x", $0) }.joined()
        let decoded: String?
        do {
            let items = try JSONDecoder().decode([[String: String]].self, from: Data(bytes))
            decoded = items.map { $0.sorted(by: { $0.key < $1.key }).map { "\($0.key)=\($0.value)" }.joined(separator: ",") }.joined(separator: ";")
        } catch {
            decoded = nil
        }
        return [.string(name), .string(hexString), decoded.map { .string($0) } ?? .null]
    }

    // BOM 付きの UTF-16・UTF-32 で長さに端数のバイトがあるとき
    let oddCases: [(String, [UInt8])] = [
        ("bom16le-odd1", bom16le + u16le + [0x20]), ("bom16be-odd1", bom16be + u16be + [0x20]),
        ("bom16le-odd-nul", bom16le + u16le + [0x00]), ("bom16be-odd-nul", bom16be + u16be + [0x00]),
        ("bom16le-odd-ff", bom16le + u16le + [0xFF]), ("bom16be-odd-ff", bom16be + u16be + [0xFF]),
        ("bom16le-odd-d8", bom16le + u16le + [0x00, 0xD8, 0x20]), ("bom16be-odd-d8", bom16be + u16be + [0xD8, 0x00, 0x20]),
        ("bom16le-only-odd", bom16le + [0x5B]), ("bom16be-only-odd", bom16be + [0x5B]),
        ("bom16le-jp-odd", bom16le + u16le2(jp) + [0x20]), ("bom16be-jp-odd", bom16be + u16be2(jp) + [0x20]),
        ("bom16le-only", bom16le), ("bom16be-only", bom16be),
        ("bom32be-odd1", bom32be + u32be + [0x20]), ("bom32be-odd3", bom32be + u32be + [0x20, 0, 0]),
        ("bom32be-odd-nul", bom32be + u32be + [0x00]),
        ("bom8-odd", bomUtf8 + utf8 + [0x20]),
    ]
    let jsonOdd: [[ProbeCell]] = oddCases.map { name, bytes in
        let hexString = bytes.map { String(format: "%02x", $0) }.joined()
        let decoded: String?
        do {
            let items = try JSONDecoder().decode([[String: String]].self, from: Data(bytes))
            decoded = items.map { $0.sorted(by: { $0.key < $1.key }).map { "\($0.key)=\($0.value)" }.joined(separator: ",") }.joined(separator: ";")
        } catch {
            decoded = nil
        }
        return [.string(name), .string(hexString), decoded.map { .string($0) } ?? .null]
    }

    try writeJSON(ProbeGolden(double: double, nan: nan, newlines: newlines, json: json, jsonOdd: jsonOdd), outPath)
    print("probe double \(double.count) nan \(nan.count) newlines \(newlines.count) json \(json.count)")
}

struct ProbeInputRow: Decodable {
    let input: String
    init(from decoder: any Decoder) throws {
        var c = try decoder.unkeyedContainer()
        input = try c.decode(String.self)
    }
}
