# Emits one GitHub Actions error annotation summarizing a failed Go test log.
# The full log already streams to the step output; this surfaces the failing
# tests and nearby diagnostics directly on the run summary.
param(
    [Parameter(Mandatory = $true)]
    [string]$LogPath
)

$ErrorActionPreference = "Stop"

$lines = @(Get-Content -LiteralPath $LogPath | ForEach-Object { [string]$_ })
$relevant = @($lines | Where-Object {
    $_ -match '--- FAIL:|^FAIL\b|panic:|_test\.go:\d+:|test timed out|no loopback port'
})
$annotation = (($relevant + @($lines | Select-Object -Last 25)) | Select-Object -Unique) -join "`n"
if ($annotation.Length -gt 3000) {
    $annotation = $annotation.Substring($annotation.Length - 3000)
}
$annotation = $annotation.Replace('%', '%25').Replace("`r", '').Replace("`n", '%0A')
Write-Host "::error title=Go test failure::$annotation"
