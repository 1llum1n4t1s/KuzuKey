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

$dd = Join-Path $here 'Sources\DictionaryData'
foreach ($name in 'Entry', 'DataStructure') {
    $dest = Join-Path $dd $name
    if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force -Confirm:$false }
    Copy-Item -LiteralPath (Join-Path $engine "KanaKanjiConverterModule\DictionaryManagement\$name") -Destination $dest -Recurse
}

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
$endLine = ($ds | Select-String -Pattern "^}\s*$" | Select-Object -Last 1).LineNumber
if (-not $startLine -or -not $endLine -or $startLine -ge $endLine) { throw "DicdataStore.swift: 静的な部分の範囲が見つからない" }
$body = $ds[($startLine - 1)..($endLine - 2)]
if ($body[-1].Trim() -ne "}") { throw "DicdataStore.swift: 抜き出しの終端が違う" }
$shell = @('import Foundation', 'import SwiftUtils', '', '// DicdataStore.swift から抜き出した静的な部分（copy-sources.ps1 が生成）', 'final class DicdataStore {', '    init() {}', '    static func __goldenPlaceholder() {}') + $body + @('}')
[System.IO.File]::WriteAllText((Join-Path $learn 'DicdataStoreStatics.swift'), ($shell -join "`n") + "`n", (New-Object System.Text.UTF8Encoding($false)))
