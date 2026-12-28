# 配布する変換辞書を target/dictionary/Dictionary に作る。
#
# Mozc の辞書（コミットと SHA-256 で固定）に azooKey の辞書（サブモジュール）を混ぜ、文章から数えた単語と
# 相性の点数を足す（engine/rust/DECISIONS.md の ADR-035〜ADR-037）。作る元が前回と同じなら何もしない。
# 全体ビルド（Makefile.toml の fetch_dictionary）、CI の test job、手元の server のテストの前に使う。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path $PSScriptRoot -Parent
$commit = '83e3c2bc7dd937cdfaeefc12dffce68a1e4a58bb'
$files = [ordered]@{
    'LICENSE' = '44cdd923b91ea9199293abecc2762c70c87dbf1e581c027a94c416368d1a648c'
    'src/data/rules/boundary.def' = '756608fa8359c9a8c0af5661522412db860939f32833a4cb75ff63219d8dbd14'
    'src/data/dictionary_oss/README.txt' = '6b1de66bc6fa30e0b45dc45b8c8f6c57bd78aff923c261a3efffac8eb86f7bac'
    'src/data/dictionary_oss/id.def' = '07a05a268c3783b7e02b36e4aa591555a2dd19a1f3c93891576740761c154f2d'
    'src/data/dictionary_oss/connection_single_column.txt' = '07aa59453223ecbff74739b5219da7bfdc6a3691a6f8a13a56fc2d4d509432c5'
    'src/data/dictionary_oss/dictionary00.txt' = '5b81c3daccdb4cd61606d61f136ed1f553df64ffde3f3ebcb586e389fb298f83'
    'src/data/dictionary_oss/dictionary01.txt' = '1cc98c17fb138adacfa380074519923b3509fa6b153eb2bb71ca0889e090c80a'
    'src/data/dictionary_oss/dictionary02.txt' = '5541d559213a80dfd63c81b1e6976f20d5321342103cdb1e3b8aeb727fb4f99f'
    'src/data/dictionary_oss/dictionary03.txt' = '2f40116c3fc09edea0989f2856f556a34d25f1cc239b56e7243e175c30290a8f'
    'src/data/dictionary_oss/dictionary04.txt' = '1b08889c527afc3dad403f89452d1fc60187fed8131eb1101ffadb0ecb82bc9a'
    'src/data/dictionary_oss/dictionary05.txt' = '614b4b8246173e68d80bfaae897dfb4990eac3ee9c8bb2eedc3c1f2a3d681d00'
    'src/data/dictionary_oss/dictionary06.txt' = 'f22dd6184e46e49ec302b42746626af3d4e0ecd269b3b96316e57343af777c34'
    'src/data/dictionary_oss/dictionary07.txt' = 'd05ecfb3d4e4ae721637dba56ff63057255ebb8e350b0e2996796df9323a5755'
    'src/data/dictionary_oss/dictionary08.txt' = 'b5446c22b68efed2f8b070abd8b127d352a74c21398e59ab40dbf5b4f8ae8906'
    'src/data/dictionary_oss/dictionary09.txt' = '1258bf824c44186917a6501884f336b7c04aad1983e7d7e60573800ef39aa886'
}
$azookey = Join-Path $root 'engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage'
$data = Join-Path $root 'crates/dictionary/data'
$source = Join-Path $root 'target/dictionary-source'
$output = Join-Path $root 'target/dictionary'

if (-not (Test-Path -LiteralPath (Join-Path $azookey 'Dictionary/louds/charID.chid'))) {
    throw 'azooKey の辞書がありません。git submodule update --init で取得してください。'
}

# 辞書の中身を決めるもの全部のハッシュ。辞書のファイルは多いので、名前と大きさも含めて順に足す
$management = Join-Path $root 'engine/rust/crates/kana-kanji-converter/src/dictionary_management'
$inputs = @(
    $PSCommandPath
    (Join-Path $root 'crates/dictionary/src')
    $data
    (Join-Path $management 'data_structure')
    (Join-Path $management 'entry')
    (Join-Path $management 'affinity.rs')
    (Join-Path $root 'engine/rust/crates/swift-utils/src')
    (Join-Path $root 'Cargo.lock')
    (Join-Path $azookey 'LICENSE')
    (Join-Path $azookey 'Dictionary')
)
$lines = Get-ChildItem -LiteralPath $inputs -Recurse -File | Sort-Object FullName | ForEach-Object {
    "$([System.IO.Path]::GetRelativePath($root, $_.FullName)) $((Get-FileHash -LiteralPath $_.FullName).Hash)"
}
$bytes = [System.Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
$stamp = [System.Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($bytes))
$stampFile = Join-Path $output 'stamp.txt'
if ((Test-Path -LiteralPath $stampFile) -and ((Get-Content -LiteralPath $stampFile -Raw).Trim() -eq $stamp)) {
    exit 0
}

foreach ($file in $files.GetEnumerator()) {
    $path = Join-Path $source $file.Key
    if ((Test-Path -LiteralPath $path) -and ((Get-FileHash -LiteralPath $path).Hash -eq $file.Value)) { continue }
    New-Item -ItemType Directory -Force (Split-Path $path -Parent) | Out-Null
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/google/mozc/$commit/$($file.Key)" -OutFile "$path.part" -MaximumRetryCount 5 -RetryIntervalSec 10
    if ((Get-FileHash -LiteralPath "$path.part").Hash -ne $file.Value) {
        Remove-Item -LiteralPath "$path.part" -Force
        throw "SHA-256 of the downloaded $($file.Key) does not match"
    }
    Move-Item -Force -LiteralPath "$path.part" -Destination $path
}

# 作りかけの辞書を使わないように、別の場所で作ってから置き換える
$work = Join-Path $root 'target/dictionary.new'
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
New-Item -ItemType Directory -Force $work | Out-Null
Push-Location $root
try {
    cargo run --locked --release -p dictionary --features build --bin dictionary-build -- `
        (Join-Path $source 'src/data') (Join-Path $azookey 'Dictionary') (Join-Path $work 'Dictionary') $data
    if ($LASTEXITCODE -ne 0) { throw "dictionary-build failed (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}

$rule = "`n`n" + ('=' * 79) + "`n`n"
$license = @(
    @"
KuzuKey の変換辞書（Dictionary フォルダー）

このフォルダーのデータは、次のものを KuzuKey の形式に変換し、点数を混ぜて作ったものです。元のままではありません。

1. Mozc の辞書（https://github.com/google/mozc、コミット $commit）
   BSD 3-Clause License。辞書には IPAdic と沖縄辞書が含まれます。
2. azooKey の辞書（https://github.com/ensan-hcl/azooKey_dictionary_storage）
   Apache License 2.0。
3. 文章から数えた値（単語どうしの相性の表 affinity.bin と、louds フォルダーの単語の点数に足した値）
   次の 2 つの文章から数えました。この値は CC BY-SA 4.0（https://creativecommons.org/licenses/by-sa/4.0/）で
   利用できます。文章そのものは入っていません。
   - 日本語版 Wikipedia（https://ja.wikipedia.org/、各記事の執筆者は記事の履歴にあります）。
     元は https://huggingface.co/datasets/wikimedia/wikipedia の 20231101.ja（CC BY-SA 3.0・GFDL）。
   - FineWeb-2（https://huggingface.co/datasets/HuggingFaceFW/fineweb-2）の jpn_Jpan。
     Contains information from FineWeb-2, which is made available under the ODC Attribution License
     (ODC-By) v1.0（https://opendatacommons.org/licenses/by/1-0/）。元の Web の文章は Common Crawl のものです。
4. 片仮名の読みで引く英単語
   次の 4 つから作りました。このデータは CC BY-SA 4.0（https://creativecommons.org/licenses/by-sa/4.0/）で
   利用できます。
   - JMdict（https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project、CC BY-SA 4.0）。
     This product uses the JMdict/EDICT dictionary files. These files are the property of the Electronic
     Dictionary Research and Development Group, and are used in conformance with the Group's licence
     (https://www.edrdg.org/edrdg/licence.html).
   - FrequencyWords（https://github.com/hermitdave/FrequencyWords、CC BY-SA 4.0）
   - SCOWL 2020.12.07（http://wordlist.aspell.net/、Copyright 2000-2018 by Kevin Atkinson）。含まれる
     UK Advanced Cryptics Dictionary は Copyright (c) J Ross Beresford 1993-1999. All Rights Reserved.
   - e2k（https://github.com/Patchethium/e2k、Unlicense）

5. 片仮名の日本語名で引くゲームタイトル
   Wikidata（https://www.wikidata.org/、CC0 1.0）から作りました。

6. 苗字と下の名前
   JMnedict（https://www.edrdg.org/enamdict/enamdict_doc.html、CC BY-SA 4.0）の一部を抜き出し、並びを付けた
   ものです。このデータは CC BY-SA 4.0（https://creativecommons.org/licenses/by-sa/4.0/）で利用できます。
   This product uses the JMnedict dictionary file. This file is the property of the Electronic Dictionary
   Research and Development Group, and is used in conformance with the Group's licence
   (https://www.edrdg.org/edrdg/licence.html).

1 と 2、4 の SCOWL の条文は、この下にあります。
"@
    "1. Mozc`n`n" + (Get-Content -LiteralPath (Join-Path $source 'LICENSE') -Raw)
    "1. Mozc の辞書（src/data/dictionary_oss/README.txt）`n`n" + (Get-Content -LiteralPath (Join-Path $source 'src/data/dictionary_oss/README.txt') -Raw)
    "2. azooKey の辞書`n`n" + (Get-Content -LiteralPath (Join-Path $azookey 'LICENSE') -Raw)
    "4. SCOWL`n`n" + (Get-Content -LiteralPath (Join-Path $data 'scowl-LICENSE.txt') -Raw)
) -join $rule
Set-Content -LiteralPath (Join-Path $work 'Dictionary/LICENSE.txt') -Value $license -Encoding utf8BOM
if (Test-Path -LiteralPath $output) { Remove-Item -LiteralPath $output -Recurse -Force }
Move-Item -LiteralPath $work -Destination $output
Set-Content -LiteralPath $stampFile -Value $stamp -NoNewline
