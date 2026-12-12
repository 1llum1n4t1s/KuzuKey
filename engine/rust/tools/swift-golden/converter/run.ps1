# 使い方: pwsh -NoProfile -File converter\run.ps1 <出力ファイル> <入力一覧 JSON> <Dictionary フォルダー> [build]
# ConversionAlgorithms の golden を Swift 6.4.3 で作る。環境の整え方は ..\run.ps1 と同じ。
# ConverterAPI の golden（ApiGolden）: pwsh -NoProfile -File converter\run.ps1 -Target ApiGolden -ApiArgs template,<出力>,<入力 JSON>
#   / width,<出力> / api,<出力>,<入力 JSON>,<Dictionary フォルダー>,<絵文字辞書のファイル>
param([string]$Out = 'build', [string]$In = '', [string]$Dict = '', [string]$Build = '', [string]$Target = 'ConverterGolden', [string[]]$ApiArgs = @())
$ErrorActionPreference = 'Stop'
$ApiArgs = @($ApiArgs | ForEach-Object { $_ -split ',' })   # -File では配列が 1 つの文字列で来るので、カンマで分ける
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer"
$env:SDKROOT = [Environment]::GetEnvironmentVariable('SDKROOT', 'User')
& 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\Tools\Launch-VsDevShell.ps1' -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$env:GIT_CONFIG_COUNT = '1'; $env:GIT_CONFIG_KEY_0 = 'core.symlinks'; $env:GIT_CONFIG_VALUE_0 = 'false'
Set-Location $here
if ($Out -eq 'build' -and $Target -eq 'ConverterGolden') { swift build -c release -Xswiftc -enable-testing 2>&1 | Select-Object -Last 40; "exit=$LASTEXITCODE"; return }
if ($Target -eq 'BundleGolden') { swift build -c release -Xswiftc -enable-testing --product BundleGolden 2>&1 | Select-Object -Last 30; "exit=$LASTEXITCODE"; return }
if ($Target -eq 'ApiGolden') { swift run -c release -Xswiftc -enable-testing ApiGolden @ApiArgs 2>&1 | Select-Object -Last 30 }
else { swift run -c release -Xswiftc -enable-testing ConverterGolden $Out $In $Dict 2>&1 | Select-Object -Last 30 }
"exit=$LASTEXITCODE"
