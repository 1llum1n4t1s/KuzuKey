$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# テストと測定に使う変換モデル（Mitsume v1）を target/model に取得する（docs/agents/mitsume-model.md）。
# 取得するものは crates/server/src/neural_model.rs の FILES と合わせる。
$output = Join-Path (Split-Path $PSScriptRoot -Parent) 'target/model'
$nano = 'https://huggingface.co/sizumita/mitsume-v1-nano/resolve/439969321d08f1a198bb0ce77cb933d98b35bd3f'
$medium = 'https://huggingface.co/sizumita/mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8'
$files = @(
    @('english.dat', "$medium/english.dat", '53247a324f0baeb0da71999aabc991f364fc407209b1587fc9ab28263114e7e3'),
    @('lexicon.dict', "$medium/lexicon.dict", 'd4bc2913c05dc6ef3133aea5f803853003175331b14c408ed58cc01d8feec583'),
    @('vocab.json', "$medium/vocab.json", '14cc2904402d95ee037070133d0964663d34145d189dbc9997950d4d8c577bb7'),
    @('medium/config.json', "$medium/config.json", 'f01c1af6daf9289586228464d5ac788912e57901ae71af11856d1b3ec7d75aec'),
    @('medium/model.safetensors', "$medium/model.safetensors", '672ab473614efece38238f03e98df313440d09c7c424b7c693aba9372316f85b'),
    @('nano/config.json', "$nano/config.json", '4eb058ebef9c0089b3802c73b163e7cd06eeaf9b7590e7e19475766f7349f2ca'),
    @('nano/model.safetensors', "$nano/model.safetensors", '1033a6026f485999dbfff62eac9aed7956bcdbcb2ab6f8a6eace09eb7d6f9a79')
)

foreach ($file in $files) {
    $path = Join-Path $output $file[0]
    if ((Test-Path -LiteralPath $path) -and ((Get-FileHash -LiteralPath $path).Hash -eq $file[2])) { continue }
    New-Item -ItemType Directory -Force (Split-Path $path -Parent) | Out-Null
    Invoke-WebRequest -Uri $file[1] -OutFile "$path.part" -MaximumRetryCount 5 -RetryIntervalSec 10
    if ((Get-FileHash -LiteralPath "$path.part").Hash -ne $file[2]) {
        Remove-Item -LiteralPath "$path.part" -Force
        throw "取得したファイルの SHA-256 が違います: $($file[0])"
    }
    Move-Item -LiteralPath "$path.part" -Destination $path -Force
}
