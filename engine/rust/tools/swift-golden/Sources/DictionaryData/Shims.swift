// copy-sources.ps1 が `Learning/` へコピーする元のソース（LearningMemory.swift など）を、
// ConverterAPI などを持ち込まずにコンパイルするための殻。
import Foundation

/// `LearningManager` が（使わずに）持つ型。中身は要らない。
struct ConvertRequestOptions {}

/// 固定できる時計。`LearningManager.today` が読む（元は `Date()`）。単位は 1970-01-01 からの秒。
nonisolated(unsafe) var goldenClockSeconds: Double = 0
