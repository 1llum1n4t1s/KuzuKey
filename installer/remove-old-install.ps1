# Removes the files that an older KuzuKey setup put in %APPDATA%\KuzuKey. Run by the installer as the
# installing user, because that folder is writable without elevation. Settings, the user dictionary and the
# learning history live in the same folder and are kept. A DLL that an app still has loaded is left behind.
# Keep comments ASCII (Windows PowerShell 5.1 reads this file as ANSI).
param(
    [Parameter(Mandatory = $true)]
    [string]$Dir
)

# Setup started from an elevated process runs this elevated too. Never touch user-writable paths then:
# a link planted there would redirect the deletion.
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { exit 0 }

# Old setups also installed the settings app per user. Its uninstaller removes its shortcut and registry entry.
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
    # Windows PowerShell 5.1 follows junctions on recursive delete
    $path = Join-Path $Dir $name
    if (Test-Link $path) { continue }
    Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue
}
