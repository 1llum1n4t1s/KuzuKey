param([Parameter(Mandatory)][string]$Mode, [string]$Out = '', [string]$In = '', [string]$In2 = '')
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer"
$env:SDKROOT = [Environment]::GetEnvironmentVariable('SDKROOT', 'User')
& 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\Tools\Launch-VsDevShell.ps1' -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$env:GIT_CONFIG_COUNT = '1'; $env:GIT_CONFIG_KEY_0 = 'core.symlinks'; $env:GIT_CONFIG_VALUE_0 = 'false'
Set-Location $here
if ($Mode -eq 'build') { swift build --manifest-cache none -c release -Xswiftc -enable-testing 2>&1 | Select-Object -Last 30; "exit=$LASTEXITCODE"; return }
swift run --manifest-cache none -c release -Xswiftc -enable-testing GoldenGen $Mode $Out $In $In2 2>&1 | Select-Object -Last 30
"exit=$LASTEXITCODE"
