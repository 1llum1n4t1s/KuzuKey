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
