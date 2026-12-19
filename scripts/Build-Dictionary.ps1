# 配布する変換辞書を target/dictionary/Dictionary に作る。
#
# Mozc の辞書（コミットと SHA-256 で固定）に azooKey の辞書（サブモジュール）を混ぜ、文章から数えた単語と
# 相性の点数を足す（engine/rust/DECISIONS.md の ADR-035〜ADR-037）。作る元が前回と同じなら何もしない。
# 全体ビルド（Makefile.toml の fetch_dictionary）、CI の test job、手元の server のテストの前に使う。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path $PSScriptRoot -Parent
$commit = '777d74052f210f307ebab08d7ae052cdba36da19'
$files = [ordered]@{
    'LICENSE' = '44cdd923b91ea9199293abecc2762c70c87dbf1e581c027a94c416368d1a648c'
    'src/data/rules/boundary.def' = '756608fa8359c9a8c0af5661522412db860939f32833a4cb75ff63219d8dbd14'
    'src/data/dictionary_oss/README.txt' = '6b1de66bc6fa30e0b45dc45b8c8f6c57bd78aff923c261a3efffac8eb86f7bac'
    'src/data/dictionary_oss/id.def' = '07a05a268c3783b7e02b36e4aa591555a2dd19a1f3c93891576740761c154f2d'
    'src/data/dictionary_oss/connection_single_column.txt' = '07aa59453223ecbff74739b5219da7bfdc6a3691a6f8a13a56fc2d4d509432c5'
    'src/data/dictionary_oss/dictionary00.txt' = '039b20a4b438ab7093b5ac4cef156dac0b14b1a9085eaa8e2f1fb22be7c25e69'
    'src/data/dictionary_oss/dictionary01.txt' = '520eff6061e4c5e353c9be3e5c1a15045073cf9f0a923dddac49a9ad326c1271'
    'src/data/dictionary_oss/dictionary02.txt' = '179724de6225d211ccaff4b9cffc77bb3c0efdb741b8048d732cc21f5732c2f1'
    'src/data/dictionary_oss/dictionary03.txt' = 'ce17e3b0bcc99e93f62bfffce2a90b949cbddd1888ae39f8eed5ce1e39db8886'
    'src/data/dictionary_oss/dictionary04.txt' = '344ffdeb3e47da57bd61f205d44c7e603a3133c650efbe6fb2ebf1ba1d2cb85e'
    'src/data/dictionary_oss/dictionary05.txt' = '9b19fc5846dd7cb99ce8c042b4323221c612fe7a4ad74dae76d8709b3f3a188f'
    'src/data/dictionary_oss/dictionary06.txt' = '81fdbd1c2c43be71c9fb29008be4816f2b67077a19c3ce9360c6f7a9b0de983b'
    'src/data/dictionary_oss/dictionary07.txt' = '22313f1e26bf6c79ae01e1097f64a610014025e3ae3de3ff9f0687084ec7f835'
    'src/data/dictionary_oss/dictionary08.txt' = '65bb3f78f21dbe07597dbf484cdbf36a3d8a287c7eb02e32bdbb0523679d21bb'
    'src/data/dictionary_oss/dictionary09.txt' = '4de999526072040953294b2b326db4a0064a2e896213246f6eb0969caf7cf5ce'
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
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/google/mozc/$commit/$($file.Key)" -OutFile "$path.part"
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
