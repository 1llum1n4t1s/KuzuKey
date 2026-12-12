// 元の `PValue` は ConversionAlgorithms/Kana2Kanji.swift にある（iOS・tvOS は Float16、それ以外は Float32）。
// Windows の元と同じ Float32 だけをここに置く（Entry・DataStructure を単独で動かすため）。
public typealias PValue = Float32
