# 変換の品質を測る（crates/server/tests/quality.rs）。結果は target/quality に出る。
#
#   pwsh scripts/Measure-Quality.ps1 [-Name 名前] [-Base 比べる名前] [-Zenzai off]
#
# 公開ベンチマーク AJIMEE-Bench（https://github.com/azooKey/AJIMEE-Bench）はリポジトリに入れず、
# コミットと SHA-256 を固定して取得する。先に scripts/Build-Dictionary.ps1 を実行し、Zenzai の
# モデル（target/zenz/zenz.gguf。全体ビルドが取得する）を用意する。
param(
    [string]$Name = 'current',
    [string]$Base = '',
    [ValidateSet('on', 'off')][string]$Zenzai = 'on'
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path $PSScriptRoot -Parent
$commit = '06753ff9d9195b83bd1195bf6766c7b51a5ba60e'
$hash = 'e9eb668fd6aa14b1e26436f429b5550108af0a1dfd443b8cea0bcb3ab3028fca'
$bench = Join-Path $root 'target/quality/ajimee.json'
if (-not ((Test-Path -LiteralPath $bench) -and ((Get-FileHash -LiteralPath $bench).Hash -eq $hash))) {
    New-Item -ItemType Directory -Force (Split-Path $bench -Parent) | Out-Null
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/azooKey/AJIMEE-Bench/$commit/JWTD_v2/v1/evaluation_items.json" -OutFile "$bench.part" -MaximumRetryCount 5 -RetryIntervalSec 10
    if ((Get-FileHash -LiteralPath "$bench.part").Hash -ne $hash) {
        Remove-Item -LiteralPath "$bench.part" -Force
        throw 'SHA-256 of the downloaded AJIMEE-Bench does not match'
    }
    Move-Item -Force -LiteralPath "$bench.part" -Destination $bench
}

$env:KUZUKEY_ZENZ_GGUF = Join-Path $root 'target/zenz/zenz.gguf'
$env:KUZUKEY_QUALITY_NAME = $Name
$env:KUZUKEY_QUALITY_BASE = if ($Base) { $Base } else { $null }
$env:KUZUKEY_QUALITY_ZENZAI = $Zenzai
Push-Location $root
try {
    cargo test --release --locked -p kuzukey-server --features zenzai-cpu --test quality -- --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw "quality measurement failed (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}
