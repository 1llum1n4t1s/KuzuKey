#requires -Version 7.2
<#
.SYNOPSIS
署名済みのインストーラーを Cloudflare R2（kuzukey-updates / https://kuzukey.kagayoi.com）へ配信する。

.DESCRIPTION
release.yml（main のコミットへの版タグ v<版> の push）から呼ぶ。GitHub Release は使わず、R2 を唯一の配布元にする。

置き場（バケット直下）:
  <ver>/kuzukey-setup-<ver>.exe           版付き・不変（immutable）
  <ver>/kuzukey-setup-<ver>.exe.sha256    版付き・不変（immutable）
  latest.json                             固定名のフィード。最後に置き、固定名だけキャッシュを purge する

latest.json の形式（パスは BaseUrl からの相対）:
  {"version":"0.1.1","setup":"0.1.1/kuzukey-setup-0.1.1.exe","sha256":"0.1.1/kuzukey-setup-0.1.1.exe.sha256"}

配信の順序と安全策:
  1. 入力検査（ファイル名・.sha256 の中身が実ハッシュと一致するか）と、bucket・zone の権限確認を、何も書く前に行う。
  2. 版付きファイルを先に置く。同じキーが既にあって内容が同一なら成功（再実行を許す）。
     内容が違えば上書きせず失敗する（署名のタイムスタンプが変わる再ビルドで、同じ版の別内容を上げない）。
  3. 公開 URL（Cloudflare 経由）から版付きファイルを取り直して照合する。公開ドメイン未設定・誤設定のまま
     フィードだけを進めないための確認。
  4. R2 の latest.json の版が今回より新しければ latest.json は更新しない（後退防止）。同じか古ければ更新する。
  5. 固定名（latest.json）だけを purge する。purge の失敗は警告（latest.json は no-cache で配るため）。
  6. 旧版を清掃する。残すのは今回の版と、その直前の 1 版だけ（R2 の無料枠 10 GB に収めるため）。
     公開 latest.json が今回の版を指していて、参照先の 2 ファイルが R2 に在るときだけ実行する。
     取得できない・形式が不正・フィードが今回の版でない・アップロード失敗（後退防止で latest.json を据え置いた場合を含む）なら実行しない。
     消すのは <ver>/kuzukey-setup-<ver>.exe(.sha256) の形のキーだけで、固定名や他のキーには触れない。清掃の失敗は警告（配信は完了済み）。

認証: 環境変数 CLOUDFLARE_API_TOKEN（R2 書込み＋キャッシュ purge 権限。CI では Environment の Secret）。
転送実装は Sigilune・Edictora・Vigilia と同一の R2Transfer.Core.cs / R2Distribution.Common.ps1（同梱コピー。片方だけ直さない）。
#>
[CmdletBinding()]
param(
    # 配信する版（例 0.1.1）。版タグと一致していること（呼び出し側で保証する）。
    [Parameter(Mandatory)][string]$Version,
    # 署名・検証済みのインストーラー。隣に <exe>.sha256 があること。
    [Parameter(Mandatory)][string]$SetupPath,
    [string]$Bucket = 'kuzukey-updates',
    [string]$BaseUrl = 'https://kuzukey.kagayoi.com',
    # Cloudflare アカウント ID（秘密ではない。他アプリと同じアカウント）。
    [string]$AccountId = '10901bfadbf1005164774a7350082985',
    # 入力検査と latest.json の生成だけを行い、ネットワークへは一切接続しない（ローカル検証用）。
    [switch]$ValidateOnly
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# 清掃で消してよいキーを選ぶ（純粋関数）。版付きの配置 <ver>/kuzukey-setup-<ver>.exe(.sha256) だけを対象にし、
# その版のうち新しい方から $KeepCount 個を残す。保護キー（フィードが参照するもの）と、版付きでないキーは必ず残す。
# 今回の版が残す版に入らない（R2 に今回より新しい版が複数ある等）ときは、何かがおかしいので消さずに例外にする。
function Get-R2PruneKeys {
    param([string[]]$Keys, [string]$CurrentVersion, [string[]]$ProtectedKeys, [int]$KeepCount = 2)
    if (@($ProtectedKeys).Count -eq 0) { throw 'prune stopped: no protected keys' }
    foreach ($protected in $ProtectedKeys) {
        if ($Keys -cnotcontains $protected) { throw "prune stopped: protected key is missing from the bucket: $protected" }
    }
    $pattern = '^(\d+\.\d+\.\d+)/kuzukey-setup-\1\.exe(\.sha256)?$'
    $versions = @($Keys | Where-Object { $_ -cmatch $pattern } | ForEach-Object { [version]([regex]::Match($_, $pattern).Groups[1].Value) } |
            Sort-Object -Unique)
    $keepVersions = @($versions | Select-Object -Last $KeepCount | ForEach-Object { $_.ToString() })
    if ($keepVersions -cnotcontains $CurrentVersion) {
        throw "prune stopped: $CurrentVersion is not among the versions to keep ($($keepVersions -join ', '))"
    }
    return @($Keys | Where-Object {
            $_ -cmatch $pattern -and $ProtectedKeys -cnotcontains $_ -and
            $keepVersions -cnotcontains [regex]::Match($_, $pattern).Groups[1].Value
        })
}

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "version must look like 1.2.3: $Version" }
$BaseUrl = $BaseUrl.TrimEnd('/')
if ($BaseUrl -notmatch '^https://') { throw "BaseUrl must be https: $BaseUrl" }

# --- 入力検査 ------------------------------------------------------------------------------------
$setupFile = Get-Item -LiteralPath $SetupPath -ErrorAction Stop
$sumFile = Get-Item -LiteralPath "$($setupFile.FullName).sha256" -ErrorAction Stop
$setupName = "kuzukey-setup-$Version.exe"
if ($setupFile.Name -cne $setupName) { throw "setup must be named $setupName (got $($setupFile.Name))" }

$setupHash = (Get-FileHash -LiteralPath $setupFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$sumText = (Get-Content -LiteralPath $sumFile.FullName -Raw).Trim()
# 形式は `<hash>  <ファイル名>`（sha256sum 互換）。
if ($sumText -cne "$setupHash  $setupName") { throw "$($sumFile.Name) does not match the setup (expected '$setupHash  $setupName')" }

$setupKey = "$Version/$setupName"
$sumKey = "$setupKey.sha256"
$feed = [ordered]@{ version = $Version; setup = $setupKey; sha256 = $sumKey }
$feedJson = ($feed | ConvertTo-Json -Compress) + "`n"
$work = Join-Path ([IO.Path]::GetTempPath()) ('kuzukey-publish-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$feedFile = Join-Path $work 'latest.json'
[IO.File]::WriteAllText($feedFile, $feedJson, [Text.UTF8Encoding]::new($false))
Write-Host "package ok: $setupName sha256=$setupHash"
Write-Host "feed: $($feedJson.Trim())"
if ($ValidateOnly) {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host 'ValidateOnly: no network access.'
    return
}

try {
    if (-not $env:CLOUDFLARE_API_TOKEN) { throw 'CLOUDFLARE_API_TOKEN is not set' }
    . (Join-Path $PSScriptRoot 'R2Distribution.Common.ps1')
    $api = 'https://api.cloudflare.com/client/v4'
    $headers = @{ Authorization = "Bearer $($env:CLOUDFLARE_API_TOKEN)" }

    # --- 書く前の権限確認（途中まで公開された状態を防ぐ） -----------------------------------------
    $bucketResponse = Invoke-RestMethod -Uri "$api/accounts/$AccountId/r2/buckets/$([uri]::EscapeDataString($Bucket))" `
        -Headers $headers -TimeoutSec 30 -MaximumRedirection 0
    if (-not $bucketResponse.success -or $bucketResponse.result.name -cne $Bucket) { throw "R2 bucket '$Bucket' was not found" }
    # <sub>.kagayoi.com -> kagayoi.com（apex）。キャッシュ purge に zone ID が要る。
    $zoneName = ([uri]$BaseUrl).Host -replace '^[^.]+\.', ''
    $zoneResponse = Invoke-RestMethod -Uri "$api/zones?name=$zoneName" -Headers $headers -TimeoutSec 30 -MaximumRedirection 0
    if (-not $zoneResponse.success -or @($zoneResponse.result).Count -eq 0) { throw "Cloudflare zone '$zoneName' was not found" }
    $zoneId = $zoneResponse.result[0].id

    # --- 後退防止の判定材料: いま公開されている latest.json の版 ----------------------------------
    # 固定名は no-cache で配っているため、公開 URL から読む。無い（404）なら初回配信。
    $remote = Invoke-WebRequest -Uri "$BaseUrl/latest.json" -SkipHttpErrorCheck -MaximumRedirection 0 -TimeoutSec 30
    $remoteVersion = $null
    if ($remote.StatusCode -eq 200) {
        $remoteFeed = $remote.Content | ConvertFrom-Json
        # 壊れたフィードを黙って上書きしない（原因を確かめてから）。
        if (-not ($remoteFeed.PSObject.Properties.Name -contains 'version') -or "$($remoteFeed.version)" -notmatch '^\d+\.\d+\.\d+$') {
            throw "the published latest.json has no valid version; check $BaseUrl/latest.json"
        }
        $remoteVersion = [version]$remoteFeed.version
    } elseif ($remote.StatusCode -ne 404) {
        throw "could not read $BaseUrl/latest.json (HTTP $($remote.StatusCode))"
    }

    # --- 版付き（不変）ファイルを先に置く ----------------------------------------------------------
    # Immutable: 既存と同一なら成功（Changed=false）、既存と内容が違えば照合で失敗し上書きしない。
    $immutableCache = 'public, max-age=31536000, immutable'
    foreach ($item in @(
            @{ File = $setupFile.FullName; Key = $setupKey; Type = 'application/vnd.microsoft.portable-executable' },
            @{ File = $sumFile.FullName; Key = $sumKey; Type = 'text/plain; charset=utf-8' })) {
        $result = Publish-R2Object -AccountId $AccountId -Bucket $Bucket -FilePath $item.File -Key $item.Key `
            -ApiToken $env:CLOUDFLARE_API_TOKEN -ContentType $item.Type -CacheControl $immutableCache -Immutable
        Write-Host ("  {0}  {1}" -f $(if ($result.Changed) { 'uploaded ' } else { 'unchanged' }), $item.Key)
    }

    # --- 公開 URL から取り直して照合（フィードを進める前の最終確認） --------------------------------
    $publicSum = (Invoke-WebRequest -Uri "$BaseUrl/$sumKey" -MaximumRedirection 0 -TimeoutSec 60).Content
    if ($publicSum -is [byte[]]) { $publicSum = [Text.Encoding]::UTF8.GetString($publicSum) }
    if ($publicSum.Trim() -cne "$setupHash  $setupName") { throw "$BaseUrl/$sumKey does not serve the uploaded checksum" }
    $publicSetup = Join-Path $work $setupName
    Invoke-WebRequest -Uri "$BaseUrl/$setupKey" -OutFile $publicSetup -MaximumRedirection 0 -TimeoutSec 600
    if ((Get-FileHash -LiteralPath $publicSetup -Algorithm SHA256).Hash.ToLowerInvariant() -cne $setupHash) {
        throw "$BaseUrl/$setupKey does not serve the uploaded setup"
    }
    Write-Host "public URL verified: $BaseUrl/$setupKey"

    # --- フィード（最後） ---------------------------------------------------------------------------
    if ($remoteVersion -and $remoteVersion -gt [version]$Version) {
        # 古い版の再実行などで latest を後退させない。版付きファイルは置いたので配信自体は成功。
        Write-Warning "published latest.json is already $remoteVersion (newer than $Version); latest.json was left unchanged."
        return
    }
    # 固定名は毎回再検証させる。Publish-R2Object は既存の ETag を If-Match に使い、同時更新を検出する。
    $null = Publish-R2Object -AccountId $AccountId -Bucket $Bucket -FilePath $feedFile -Key 'latest.json' `
        -ApiToken $env:CLOUDFLARE_API_TOKEN -ContentType 'application/json' -CacheControl 'no-cache, must-revalidate'
    Write-Host '  uploaded   latest.json'

    # --- 固定名だけ purge（版付きは URL が一意なので不要）。失敗は警告にとどめる -------------------
    try {
        $body = @{ files = @("$BaseUrl/latest.json") } | ConvertTo-Json -Compress
        $purge = Invoke-RestMethod -Method Post -Uri "$api/zones/$zoneId/purge_cache" -Headers $headers `
            -ContentType 'application/json' -Body $body -TimeoutSec 30 -MaximumRedirection 0
        if (-not $purge.success) { throw ($purge.errors | ConvertTo-Json -Compress) }
        Write-Host '  purged     latest.json'
    } catch {
        Write-Warning "uploaded, but the cache purge failed: $($_.Exception.Message)"
    }
    Write-Host "published KuzuKey $Version to $BaseUrl"

    # --- 旧版清掃（今回の版と直前の 1 版だけ残す）。配信は完了済みなので、失敗は警告にとどめる ------------
    try {
        # 公開フィードを取り直し、今回の版を指していることを確かめてから消す（取得不可・不正なら何も消さない）。
        $live = Invoke-WebRequest -Uri "$BaseUrl/latest.json?prune=$([guid]::NewGuid().ToString('N'))" -SkipHttpErrorCheck `
            -MaximumRedirection 0 -TimeoutSec 30
        if ($live.StatusCode -ne 200) { throw "could not read $BaseUrl/latest.json (HTTP $($live.StatusCode))" }
        $liveFeed = $live.Content | ConvertFrom-Json
        $liveProps = $liveFeed.PSObject.Properties.Name
        foreach ($name in 'version', 'setup', 'sha256') {
            if ($liveProps -cnotcontains $name) { throw "the published latest.json has no '$name'" }
        }
        if ("$($liveFeed.version)" -cne $Version -or "$($liveFeed.setup)" -cne $setupKey -or "$($liveFeed.sha256)" -cne $sumKey) {
            throw "the published latest.json does not point to $Version"
        }

        $bucketApi = "$api/accounts/$AccountId/r2/buckets/$([uri]::EscapeDataString($Bucket))"
        $allKeys = [System.Collections.Generic.List[string]]::new()
        $cursor = ''
        while ($true) {
            $page = Invoke-RestMethod -Uri ("$bucketApi/objects?per_page=1000" + $(if ($cursor) { "&cursor=$([uri]::EscapeDataString($cursor))" })) `
                -Headers $headers -TimeoutSec 30 -MaximumRedirection 0
            if (-not $page.success) { throw 'listing the bucket failed' }
            foreach ($object in @($page.result)) { $allKeys.Add([string]$object.key) }
            # 全件が 1 ページに収まると result_info が省略される（StrictMode 下の直接参照は例外になる）。
            $info = $page.PSObject.Properties['result_info']
            if (-not $info -or -not $info.Value) { break }
            $truncated = $info.Value.PSObject.Properties['is_truncated']
            $next = $info.Value.PSObject.Properties['cursor']
            if (-not $truncated -or -not $truncated.Value -or -not $next -or -not $next.Value) { break }
            $cursor = [string]$next.Value
        }

        $prune = @(Get-R2PruneKeys -Keys $allKeys.ToArray() -CurrentVersion $Version -ProtectedKeys @($setupKey, $sumKey, 'latest.json'))
        Write-Host "prune: $($prune.Count) old object(s) of $($allKeys.Count)"
        foreach ($key in $prune) {
            $null = Invoke-RestMethod -Method Delete -Uri "$bucketApi/objects/$([uri]::EscapeDataString($key))" `
                -Headers $headers -TimeoutSec 30 -MaximumRedirection 0
            Write-Host "  deleted    $key"
        }
    } catch {
        Write-Warning "published, but the old-version cleanup was skipped: $($_.Exception.Message)"
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
