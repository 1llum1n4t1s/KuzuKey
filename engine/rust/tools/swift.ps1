# 元の Swift エンジン（engine/）を Windows で動かすための環境を整えて swift を呼ぶ。
# 例: pwsh -NoProfile -File engine\rust\tools\swift.ps1 build -c release --product CliTool
#     pwsh -NoProfile -File engine\rust\tools\swift.ps1 test -c release
# 必要なもの: Swift 6.4.3（winget Swift.Toolchain）、Visual Studio Build Tools 2026（C++）。
# - VS の開発環境が無いと link が見つからない。
# - SDKROOT はユーザー環境変数にあるが、新しいプロセスに入っていないことがあるので読み直す。
# - 開発者モードが無効だと git がシンボリックリンクを作れないので core.symlinks=false にする。
#   swift-argument-parser の Plugins/*/GenerateCommon はリンクの代わりにテキストになるので、
#   `swift test` の前に ../GenerateCommon フォルダーの実体へ置き換える（下で自動で行う）。
# - 実行時は Swift の Runtimes\6.4.3\usr\bin が PATH に要る。無いと終了コード 53 で何も出さずに終わる。
$ErrorActionPreference = 'Stop'
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer"
$env:SDKROOT = [Environment]::GetEnvironmentVariable('SDKROOT', 'User')
& 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\Tools\Launch-VsDevShell.ps1' -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$env:GIT_CONFIG_COUNT = '1'; $env:GIT_CONFIG_KEY_0 = 'core.symlinks'; $env:GIT_CONFIG_VALUE_0 = 'false'
$engine = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$plugins = Join-Path $engine '.build\checkouts\swift-argument-parser\Plugins'
if (Test-Path (Join-Path $plugins 'GenerateCommon')) {
    foreach ($d in 'GenerateDoccReference', 'GenerateManual') {
        $link = Join-Path $plugins "$d\GenerateCommon"
        if ((Test-Path $link -PathType Leaf)) {
            Remove-Item -LiteralPath $link -Force
            Copy-Item -LiteralPath (Join-Path $plugins 'GenerateCommon') -Destination $link -Recurse
        }
    }
}
Set-Location $engine
swift @args
exit $LASTEXITCODE
