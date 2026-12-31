param(
    [Parameter(Mandatory = $true)]
    [string]$Dir
)

$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { exit 0 }

$uninstaller = Join-Path $env:LOCALAPPDATA 'KuzuKey\uninstall.exe'
if (Test-Path -LiteralPath $uninstaller) {
    Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait
}

function Test-Link($path) {
    $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    return $item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)
}

if ((Test-Link $Dir) -or -not (Test-Path -LiteralPath (Join-Path $Dir 'kuzukey-server.exe'))) { exit 0 }

$files = 'kuzukey.dll', 'kuzukey32.dll', 'kuzukey_windows.dll', 'kuzukey-server.exe', 'launcher.exe', 'ui.exe',
    'launch.vbs', 'ime-tip.ps1', 'remove-old-install.ps1', 'NOTICE.md', 'zenz.gguf', 'unins000.exe', 'unins000.dat'
$folders = 'x86', 'Dictionary', 'EmojiDictionary', 'fonts', 'ui.exe.WebView2'

foreach ($name in $files) {
    Remove-Item -LiteralPath (Join-Path $Dir $name) -Force -ErrorAction SilentlyContinue
}
foreach ($name in $folders) {
    $path = Join-Path $Dir $name
    if (Test-Link $path) { continue }
    Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue
}
