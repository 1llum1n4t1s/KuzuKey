param(
    [string]$Target = (Join-Path (Split-Path $PSScriptRoot -Parent) 'target'),
    [double]$LimitGB = 40,
    [double]$KeepGB = 20
)
$ErrorActionPreference = 'Stop'

$all = [IO.EnumerationOptions]::new()
$all.RecurseSubdirectories = $true
$all.AttributesToSkip = [IO.FileAttributes]::ReparsePoint

function Measure-Unit([IO.DirectoryInfo]$Directory) {
    $size = 0L
    $written = [datetime]::MinValue
    try {
        foreach ($file in $Directory.EnumerateFiles('*', $all)) {
            $size += $file.Length
            if ($file.LastWriteTimeUtc -gt $written) { $written = $file.LastWriteTimeUtc }
        }
    } catch [IO.DirectoryNotFoundException] {
        return
    }
    [pscustomobject]@{ Path = $Directory.FullName; Size = $size; Written = $written }
}

if (-not (Test-Path -LiteralPath $Target)) { exit 0 }
$Target = (Resolve-Path -LiteralPath $Target).ProviderPath
$profiles = @($Target) + @(Get-ChildItem -LiteralPath $Target -Directory -Filter '*-*-*' | ForEach-Object FullName) |
    ForEach-Object { Join-Path $_ 'debug'; Join-Path $_ 'release' } |
    Where-Object { Test-Path -LiteralPath (Join-Path $_ '.cargo-lock') }

foreach ($directory in $profiles) {
    $locks = [Collections.Generic.List[IO.FileStream]]::new()
    try {
        try {
            foreach ($name in '.cargo-lock', '.cargo-build-lock', '.cargo-artifact-lock') {
                $path = Join-Path $directory $name
                if (-not (Test-Path -LiteralPath $path)) { continue }
                $stream = [IO.FileStream]::new($path, 'Open', 'ReadWrite', 'ReadWrite')
                $locks.Add($stream)
                $stream.Lock(0, [long]::MaxValue)
            }
        } catch [IO.IOException] {
            Write-Host "$directory は使用中なので、そのままにします"
            continue
        }
        $units = @(
            foreach ($crate in Get-ChildItem -LiteralPath (Join-Path $directory 'build') -Directory -ErrorAction Ignore) {
                Get-ChildItem -LiteralPath $crate.FullName -Directory | ForEach-Object { Measure-Unit $_ }
            }
            Get-ChildItem -LiteralPath (Join-Path $directory 'incremental') -Directory -ErrorAction Ignore |
                ForEach-Object { Measure-Unit $_ }
        )
        $total = ($units | Measure-Object Size -Sum).Sum
        if ($total -le $LimitGB * 1GB) { continue }
        $before = $total
        foreach ($unit in $units | Sort-Object Written) {
            if ($total -le $KeepGB * 1GB) { break }
            $linked = [IO.EnumerationOptions]::new()
            $linked.RecurseSubdirectories = $true
            $linked.AttributesToSkip = 0
            $link = [IO.DirectoryInfo]::new($unit.Path).EnumerateFileSystemInfos('*', $linked) |
                Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } | Select-Object -First 1
            if ($link) { continue }
            try { Remove-Item -LiteralPath $unit.Path -Recurse -Force } catch { Write-Host "消せませんでした: $($unit.Path)"; continue }
            $total -= $unit.Size
        }
        Write-Host ('{0}: {1:n1} GB -> {2:n1} GB' -f $directory, ($before / 1GB), ($total / 1GB))
    } finally {
        foreach ($stream in $locks) { $stream.Dispose() }
    }
}
