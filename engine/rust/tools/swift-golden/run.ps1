# 使い方: pwsh -NoProfile -File run.ps1 <モード> <出力ファイル> [入力ファイル]
# Swift 6.4.3 / VS Build Tools の開発環境が要る（PATH にユーザーの PATH が要る。無いと終了コード 53）。
param([Parameter(Mandatory)][string]$Mode, [string]$Out = '', [string]$In = '', [string]$In2 = '')
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer"
$env:SDKROOT = [Environment]::GetEnvironmentVariable('SDKROOT', 'User')
& 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\Tools\Launch-VsDevShell.ps1' -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$env:GIT_CONFIG_COUNT = '1'; $env:GIT_CONFIG_KEY_0 = 'core.symlinks'; $env:GIT_CONFIG_VALUE_0 = 'false'
Set-Location $here
if ($Mode -eq 'build') { swift build -c release -Xswiftc -enable-testing 2>&1 | Select-Object -Last 30; "exit=$LASTEXITCODE"; return }
swift run -c release -Xswiftc -enable-testing GoldenGen $Mode $Out $In $In2 2>&1 | Select-Object -Last 30
"exit=$LASTEXITCODE"
