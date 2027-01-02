#Requires -Version 7
param(
    [Parameter(Mandatory)][string]$Destination,
    [ValidateSet('cmake', 'llvm', 'inno', 'cargo-make')][string[]]$Tools = @('cmake', 'llvm', 'inno', 'cargo-make')
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$ProgressPreference = 'SilentlyContinue'

$Destination = (New-Item -ItemType Directory -Force $Destination).FullName
$downloads = (New-Item -ItemType Directory -Force (Join-Path $Destination 'downloads')).FullName
$tar = Join-Path $env:SystemRoot 'System32\tar.exe'
$sevenZip = (Get-Command 7z -ErrorAction SilentlyContinue)?.Source ?? (Join-Path $env:ProgramFiles '7-Zip\7z.exe')

function Get-Verified([string]$Url, [string]$Sha256) {
    $file = Join-Path $downloads ([Uri]$Url).Segments[-1]
    if (-not (Test-Path $file) -or (Get-FileHash $file).Hash -ne $Sha256) {
        Invoke-WebRequest -Uri $Url -OutFile $file -MaximumRetryCount 5 -RetryIntervalSec 10
        if ((Get-FileHash $file).Hash -ne $Sha256) { throw "SHA-256 が一致しません: $Url" }
    }
    $file
}

$variables = [ordered]@{}
$paths = @()

if ('cmake' -in $Tools) {
    $cmakeZip = Get-Verified 'https://github.com/Kitware/CMake/releases/download/v4.5.2/cmake-4.5.2-windows-x86_64.zip' `
        '146CB18047DB605762C0AC1297FC52236D6D03AC0B866A40BBD680534D96D01D'
    $cmakeDir = (New-Item -ItemType Directory -Force (Join-Path $Destination 'cmake')).FullName
    & $tar -xf $cmakeZip -C $cmakeDir --strip-components=1
    $paths += Join-Path $cmakeDir 'bin'
    & (Join-Path $cmakeDir 'bin\cmake.exe') --version | Select-Object -First 1
}

if ('llvm' -in $Tools) {
    $llvmZst = Get-Verified 'https://github.com/llvm/llvm-project/releases/download/llvmorg-23.1.7/clang%2Bllvm-23.1.7-x86_64-pc-windows-msvc.tar.zst' `
        '525654AF41500B4EAD89A02F1657D23FC1351FFB3950A936155FD19BF77C5322'
    $llvmDir = (New-Item -ItemType Directory -Force (Join-Path $Destination 'llvm')).FullName
    & $sevenZip x $llvmZst "-o$downloads" -y -bso0 -bsp0
    $llvmTar = $llvmZst -replace '\.zst$'
    & $tar -xf $llvmTar -C $llvmDir --strip-components=1 '*/bin/libclang.dll' '*/bin/clang.exe' '*/lib/clang/*'
    Remove-Item -LiteralPath $llvmTar
    $variables.LIBCLANG_PATH = Join-Path $llvmDir 'bin'
    $variables.CLANG_PATH = Join-Path $llvmDir 'bin\clang.exe'
    & $variables.CLANG_PATH --version | Select-Object -First 1
}

if ('inno' -in $Tools) {
    $innoSetup = Get-Verified 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' `
        '8A5A6711C3766A6E5FB74F280BA0E3551E719CE94538D901FDBD1F8F9920B3F0'
    $innoDir = Join-Path $Destination 'inno'
    $installer = Start-Process -FilePath $innoSetup -Wait -PassThru -ArgumentList @(
        '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/PORTABLE=1', '/CURRENTUSER', "/DIR=`"$innoDir`""
    )
    if ($installer.ExitCode -ne 0) { throw "Inno Setup の展開に失敗しました (exit $($installer.ExitCode))" }
    $variables.ISCC = Join-Path $innoDir 'ISCC.exe'
    "Inno Setup $(& $variables.ISCC --version)"
}

if ('cargo-make' -in $Tools) {
    $cargoMakeZip = Get-Verified 'https://github.com/sagiegurari/cargo-make/releases/download/0.39.0/cargo-make-v0.39.0-x86_64-pc-windows-msvc.zip' `
        'D63937B54D91DA4B22D0294903E4A54787D263E4687273FF3393967F4F8A5E4F'
    $cargoMakeDir = (New-Item -ItemType Directory -Force (Join-Path $Destination 'cargo-make')).FullName
    & $tar -xf $cargoMakeZip -C $cargoMakeDir
    $paths += $cargoMakeDir
    & (Join-Path $cargoMakeDir 'cargo-make.exe') make --version
}

foreach ($name in $variables.Keys) {
    "$name=$($variables[$name])"
    if ($env:GITHUB_ENV) { "$name=$($variables[$name])" >> $env:GITHUB_ENV }
}
foreach ($path in $paths) {
    "PATH+=$path"
    if ($env:GITHUB_PATH) { $path >> $env:GITHUB_PATH }
}
