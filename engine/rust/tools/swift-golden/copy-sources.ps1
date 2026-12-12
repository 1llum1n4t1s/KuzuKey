# engine/Sources の SwiftUtils と EfficientNGram（推論側）を、このパッケージの Sources にコピーする。
# engine 側のファイルは読むだけで、変更しない。
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$engine = Resolve-Path (Join-Path $here '..\..\..\Sources')
foreach ($name in 'SwiftUtils', 'EfficientNGram') {
    $dest = Join-Path $here "Sources\$name"
    if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force -Confirm:$false }
    New-Item -ItemType Directory -Path $dest | Out-Null
}
Copy-Item -Path (Join-Path $engine 'SwiftUtils\*') -Destination (Join-Path $here 'Sources\SwiftUtils') -Recurse
Copy-Item -LiteralPath (Join-Path $engine 'EfficientNGram\Tokenizer.swift') -Destination (Join-Path $here 'Sources\EfficientNGram')
Copy-Item -LiteralPath (Join-Path $engine 'EfficientNGram\tokenizer') -Destination (Join-Path $here 'Sources\EfficientNGram') -Recurse
# Inference.swift は Windows ではダミーだけなので、probe では使わない

# DictionaryData: DictionaryManagement の Entry と DataStructure（PValue.swift は git に入っている）
$dd = Join-Path $here 'Sources\DictionaryData'
foreach ($name in 'Entry', 'DataStructure') {
    $dest = Join-Path $dd $name
    if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force -Confirm:$false }
    Copy-Item -LiteralPath (Join-Path $engine "KanaKanjiConverterModule\DictionaryManagement\$name") -Destination $dest -Recurse
}

# DictionaryData/Learning: DictionaryManagement 直下の LearningMemory・LearningType・JapaneseNumber と、DicdataStore の静的な部分
# （isClause・wordTypes・penaltyRatio・predictionUsable・needWValueMemory・includeMMValueCalculation）。
# 元のソースは変えず、次の 2 点だけ手を入れる（どちらもこのスクリプトが確かめる）:
#   - LearningManager.today が読む `Date()` を、固定できる時計 `goldenClockSeconds`（Shims.swift）に差し替える
#   - DicdataStore は ConverterAPI などに依存するので、上の静的な部分の行だけを抜き出して殻の class に入れる
$learn = Join-Path $dd 'Learning'
if (Test-Path -LiteralPath $learn) { Remove-Item -LiteralPath $learn -Recurse -Force -Confirm:$false }
New-Item -ItemType Directory -Path $learn | Out-Null
$dm = Join-Path $engine 'KanaKanjiConverterModule\DictionaryManagement'
Copy-Item -LiteralPath (Join-Path $dm 'LearningType.swift') -Destination $learn
Copy-Item -LiteralPath (Join-Path $dm 'JapaneseNumber.swift') -Destination $learn
$lm = Get-Content -LiteralPath (Join-Path $dm 'LearningMemory.swift') -Raw -Encoding UTF8
$needle = 'Int(Date().timeIntervalSince1970)'
if (-not $lm.Contains($needle)) { throw 'LearningMemory.swift: today の Date() が見つからない' }
[System.IO.File]::WriteAllText((Join-Path $learn 'LearningMemory.swift'), $lm.Replace($needle, 'Int(goldenClockSeconds)'), (New-Object System.Text.UTF8Encoding($false)))
$ds = Get-Content -LiteralPath (Join-Path $dm 'DicdataStore.swift') -Encoding UTF8
$startLine = ($ds | Select-String -SimpleMatch '/// class idから、文節かどうかを判断する関数。' | Select-Object -First 1).LineNumber
$endLine = ($ds | Select-String -Pattern "^}\s*$" | Select-Object -Last 1).LineNumber   # class DicdataStore の閉じ括弧
if (-not $startLine -or -not $endLine -or $startLine -ge $endLine) { throw "DicdataStore.swift: 静的な部分の範囲が見つからない" }
$body = $ds[($startLine - 1)..($endLine - 2)]
if ($body[-1].Trim() -ne "}") { throw "DicdataStore.swift: 抜き出しの終端が違う" }
$shell = @('import Foundation', 'import SwiftUtils', '', '// DicdataStore.swift から抜き出した静的な部分（copy-sources.ps1 が生成）', 'final class DicdataStore {', '    init() {}', '    static func __goldenPlaceholder() {}') + $body + @('}')
[System.IO.File]::WriteAllText((Join-Path $learn 'DicdataStoreStatics.swift'), ($shell -join "`n") + "`n", (New-Object System.Text.UTF8Encoding($false)))
