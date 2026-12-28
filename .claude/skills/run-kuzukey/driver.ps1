#requires -Version 7.4
# 変換エンジンを CLI（anco）で単体実行する driver。IME の登録や常駐中の server には触れない。
# 使い方: pwsh -NoProfile -File driver.ps1 [-Text <かな> | -Roman <ローマ字>] [-Top 3]
param(
    [string]$Text,
    [string]$Roman,
    [int]$Top = 3
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = $OutputEncoding = [Text.UTF8Encoding]::new()
$Repo = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$anco = Join-Path $Repo 'engine/rust/app/target/release/anco.exe'
$bundle = Join-Path $Repo 'target/dictionary'
if (-not (Test-Path $anco)) { throw 'anco.exe がない。engine/rust/app で cargo build --release' }
if (-not (Test-Path (Join-Path $bundle 'Dictionary'))) { throw '辞書がない。scripts/Build-Dictionary.ps1 を実行する' }
$env:RUST_ANYTHING_DICTIONARY_BUNDLE = $bundle

function Convert-Text([string[]]$ArgList) {
    $result = & $anco run @ArgList -n $Top
    if ($LASTEXITCODE -ne 0 -or -not $result) { throw "変換に失敗: exit $LASTEXITCODE" }
    Write-Host "> $($ArgList -join ' ')"
    $result | ForEach-Object { Write-Host "  $_" }
    , @($result)
}

if ($Text) { $null = Convert-Text @($Text) }
elseif ($Roman) { $null = Convert-Text @('--roman2kana', $Roman) }
else {
    $kana = Convert-Text @('きょうはいいてんきですね')
    $romaji = Convert-Text @('--roman2kana', 'nihongonyuuryoku')
    if ($kana[0] -ne '今日はいい天気ですね' -or $romaji[0] -ne '日本語入力') { throw '期待した変換結果ではない' }
    Write-Host 'OK'
}
