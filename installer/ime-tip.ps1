param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Add', 'Remove')]
    [string]$Action
)

$env:PSModulePath = Join-Path $PSHOME 'Modules'

$tip = '0411:{2B442F5B-53A9-4687-BAC6-1BC6037A4FDD}{DA1A381B-C650-4C35-8E18-372F0F0C9F5D}'

try {
    $list = Get-WinUserLanguageList
    $ja = $list | Where-Object { $_.LanguageTag -like 'ja*' } | Select-Object -First 1

    if ($Action -eq 'Add') {
        if (-not $ja) {
            $ja = (New-WinUserLanguageList -Language 'ja')[0]
            $list.Add($ja)
        }
        if ($ja.InputMethodTips -notcontains $tip) {
            $ja.InputMethodTips.Add($tip)
        }
    }
    else {
        if (-not $ja -or $ja.InputMethodTips -notcontains $tip) { exit 0 }
        $ja.InputMethodTips.Remove($tip) | Out-Null
    }

    Set-WinUserLanguageList -LanguageList $list -Force
}
catch {
    Write-Error $_
    exit 1
}
