# Computes the SHA-256 of every file the CPUI installer embeds in its payload
# staging directory. installer.nsi embeds the resulting digests into the
# installer; the elevated setup helper re-hashes the extracted files before
# mutating anything. Files staged under a user-writable temp directory cannot
# be trusted without this independent reference.
param(
    [Parameter(Mandatory = $true)][string]$StageDir,
    [Parameter(Mandatory = $true)][string]$OutFile
)

$ErrorActionPreference = "Stop"

function Get-Sha256Hex {
    param([string]$Path)
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            $hashBytes = $sha.ComputeHash($stream)
        } finally {
            $sha.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
    return ($hashBytes | ForEach-Object { $_.ToString("x2") }) -join ""
}

$items = @(
    @{ Name = "linkpilot-ui.exe"; Path = (Join-Path $StageDir "linkpilot-ui.exe") },
    @{ Name = "linkpilot-backend.exe"; Path = (Join-Path $StageDir "linkpilot-backend.exe") },
    @{ Name = "linkpilot-engine.exe"; Path = (Join-Path (Join-Path $StageDir "bin") "linkpilot-engine.exe") },
    @{ Name = "sing-box.exe"; Path = (Join-Path (Join-Path $StageDir "bin") "sing-box.exe") },
    @{ Name = "wintun.dll"; Path = (Join-Path (Join-Path $StageDir "bin") "wintun.dll") }
)

$digests = @()
foreach ($item in $items) {
    if (-not (Test-Path -LiteralPath $item.Path -PathType Leaf)) {
        Write-Error "CPUI payload binary missing: $($item.Path)"
        exit 1
    }
    $info = Get-Item -LiteralPath $item.Path
    if ($info.Length -le 0) {
        Write-Error "CPUI payload binary is empty: $($item.Path)"
        exit 1
    }
    $digests += "$($item.Name)=$(Get-Sha256Hex -Path $item.Path)"
}

Set-Content -LiteralPath $OutFile -Value ('!define LINKPILOT_PAYLOAD_SHA256 "' + ($digests -join " ") + '"') -Encoding ASCII
