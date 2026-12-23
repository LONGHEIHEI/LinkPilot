# Classifies LinkPilot CI changes into the quick or full tier.
#
# The script is deterministic and side-effect free: it reads an explicit file
# list or a git diff, then emits key=value outputs consumed by GitHub Actions.
# Keep the path rules aligned with docs/CI_TIERING.md.
param(
    [string]$ChangedFilesFile = "",
    [string]$EventName = "",
    [string]$Base = "",
    [string]$Head = "",
    [string]$Labels = "",
    [string]$OutputFile = ""
)

$ErrorActionPreference = "Stop"

$outputKeys = @(
    "tier", "reason", "changed_count", "docs_only", "engine", "desktop",
    "ui", "frontend", "packaging", "version_metadata", "release_sensitive",
    "unmatched", "engine_packages", "desktop_packages", "ui_crates"
)

function Get-BoolText([bool]$Value) {
    if ($Value) { return "true" }
    return "false"
}

function Emit-Classification([hashtable]$Values) {
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($key in $outputKeys) {
        $value = ""
        if ($Values.ContainsKey($key)) {
            $value = [string]$Values[$key]
        }
        if ($value -match "[\r\n]") {
            $value = $value.Replace("`r", " ").Replace("`n", " ")
        }
        $line = "$key=$value"
        [void]$lines.Add($line)
        Write-Output $line
    }
    $block = ($lines -join "`n") + "`n"
    if ($env:GITHUB_OUTPUT) {
        [System.IO.File]::AppendAllText($env:GITHUB_OUTPUT, $block, (New-Object System.Text.UTF8Encoding($false)))
    }
    if ($OutputFile) {
        [System.IO.File]::WriteAllText($OutputFile, $block, (New-Object System.Text.UTF8Encoding($false)))
    }
}

function New-EmptyResult([string]$Tier, [string]$Reason) {
    return @{
        tier = $Tier
        reason = $Reason
        changed_count = "0"
        docs_only = "false"
        engine = "false"
        desktop = "false"
        ui = "false"
        frontend = "false"
        packaging = "false"
        version_metadata = "false"
        release_sensitive = "false"
        unmatched = "false"
        engine_packages = ""
        desktop_packages = ""
        ui_crates = ""
    }
}

$event = ""
if ($EventName) {
    $event = $EventName.Trim().ToLowerInvariant()
}

if ($event -eq "schedule") {
    Emit-Classification (New-EmptyResult "full" "schedule")
    exit 0
}
if ($event -eq "workflow_dispatch") {
    Emit-Classification (New-EmptyResult "full" "workflow-dispatch")
    exit 0
}
if ($event -in @("pull_request", "pull_request_target")) {
    $labelList = @()
    if ($Labels) {
        $labelList = @($Labels -split "[,\r\n]+" |
            ForEach-Object { $_.Trim().ToLowerInvariant() } |
            Where-Object { $_ })
    }
    if ($labelList -contains "full-ci") {
        Emit-Classification (New-EmptyResult "full" "label-full-ci")
        exit 0
    }
}

$changedFiles = New-Object System.Collections.Generic.List[string]
$diffFailureReason = ""

if ($ChangedFilesFile) {
    if (-not (Test-Path -LiteralPath $ChangedFilesFile -PathType Leaf)) {
        Emit-Classification (New-EmptyResult "full" "diff-unavailable")
        exit 0
    }
    foreach ($line in (Get-Content -LiteralPath $ChangedFilesFile)) {
        $trimmed = ([string]$line).Trim()
        if ($trimmed.Length -eq 0) { continue }
        if ($trimmed.StartsWith("./")) { $trimmed = $trimmed.Substring(2) }
        $trimmed = $trimmed.Replace("\", "/")
        [void]$changedFiles.Add($trimmed)
    }
} else {
    if (-not $Base -or -not $Head -or $Base -match "^0+$") {
        $diffFailureReason = "diff-unavailable"
    } else {
        & git rev-parse --verify --quiet "$Base^{commit}" 2>$null | Out-Null
        if ($LASTEXITCODE -ne 0) {
            $diffFailureReason = "diff-unavailable"
        } else {
            & git rev-parse --verify --quiet "$Head^{commit}" 2>$null | Out-Null
            if ($LASTEXITCODE -ne 0) {
                $diffFailureReason = "diff-unavailable"
            }
        }
        if (-not $diffFailureReason) {
            $diffSpec = "$Base..$Head"
            if ($event -in @("pull_request", "pull_request_target")) {
                $diffSpec = "$Base...$Head"
            }
            $diffOutput = @(& git -c core.quotepath=false diff --name-only --diff-filter=ACDMRTUXB $diffSpec 2>$null)
            if ($LASTEXITCODE -ne 0) {
                $diffFailureReason = "diff-unavailable"
            } else {
                foreach ($entry in $diffOutput) {
                    $trimmed = ([string]$entry).Trim()
                    if ($trimmed.Length -eq 0) { continue }
                    $trimmed = $trimmed.Replace("\", "/")
                    [void]$changedFiles.Add($trimmed)
                }
                if ($changedFiles.Count -eq 0) {
                    $diffFailureReason = "empty-diff"
                }
            }
        }
    }
}

if ($diffFailureReason) {
    Emit-Classification (New-EmptyResult "full" $diffFailureReason)
    exit 0
}

$docPattern = '(\.md|\.markdown)$|^docs/|^(license|licence|notice|copying)(\.|$)'
$allDocs = $true
foreach ($file in $changedFiles) {
    $p = $file.ToLowerInvariant()
    if ($p -notmatch $docPattern) {
        $allDocs = $false
        break
    }
}
if ($allDocs) {
    $result = New-EmptyResult "quick" "docs-only"
    $result.changed_count = [string]$changedFiles.Count
    $result.docs_only = "true"
    Emit-Classification $result
    exit 0
}

$engine = $false
$desktop = $false
$ui = $false
$frontend = $false
$packaging = $false
$versionMetadata = $false
$releaseSensitive = $false
$unmatched = $false
$engineAll = $false

$enginePackages = New-Object System.Collections.Generic.List[string]
$desktopPackages = New-Object System.Collections.Generic.List[string]
$uiCrates = New-Object System.Collections.Generic.List[string]

function Add-UniquePackage($List, [string]$Package) {
    if (-not $List.Contains($Package)) {
        [void]$List.Add($Package)
    }
}

foreach ($file in $changedFiles) {
    $p = $file.ToLowerInvariant()
    if ($p -match $docPattern) { continue }
    $matched = $false

    if ($p -like "engine/*" -or $p -like "protocol/*") {
        $engine = $true
        $matched = $true
        if ($p -like "engine/*.go") {
            $slash = $p.LastIndexOf("/")
            if ($slash -lt 0) {
                $engineAll = $true
            } else {
                $dir = $p.Substring(0, $slash)
                if ($dir -eq "engine") {
                    Add-UniquePackage $enginePackages "."
                } elseif ($dir.StartsWith("engine/")) {
                    Add-UniquePackage $enginePackages ("./" + $dir.Substring("engine/".Length))
                } else {
                    $engineAll = $true
                }
            }
        } else {
            $engineAll = $true
        }
    }

    if ($p -like "desktop/*") {
        if ($p -like "desktop/frontend/*") {
            $frontend = $true
            $matched = $true
        } elseif ($p -like "desktop/build/*") {
            $packaging = $true
            $matched = $true
        } else {
            $desktop = $true
            $matched = $true
            if ($p -like "*.go") {
                $slash = $p.LastIndexOf("/")
                if ($slash -ge 0) {
                    $dir = $p.Substring(0, $slash)
                    if ($dir -eq "desktop") {
                        Add-UniquePackage $desktopPackages "."
                    } elseif ($dir.StartsWith("desktop/internal/") -or $dir.StartsWith("desktop/cmd/")) {
                        Add-UniquePackage $desktopPackages ("./" + $dir.Substring("desktop/".Length))
                    }
                }
            }
        }
    }

    if ($p -like "ui/*") {
        $ui = $true
        $matched = $true
        if ($p -like "ui/crates/*") {
            $rest = $p.Substring("ui/crates/".Length)
            $slash = $rest.IndexOf("/")
            if ($slash -gt 0) {
                $crate = $rest.Substring(0, $slash)
                if (-not $uiCrates.Contains($crate)) {
                    [void]$uiCrates.Add($crate)
                }
            }
        }
    }

    if ($p -like ".github/workflows/*" -or $p -like ".github/scripts/*") {
        $packaging = $true
        $matched = $true
    }
    if ($p -eq "desktop/taskfile.yml" -or $p -like "desktop/internal/cpuipackaging/*" -or $p -like "bin/*") {
        $packaging = $true
        $matched = $true
    }

    $isVersionPath = $false
    foreach ($prefix in @(
        "desktop/internal/releaseversion/",
        "desktop/cmd/release-version/"
    )) {
        if ($p.StartsWith($prefix)) { $isVersionPath = $true }
    }
    foreach ($exact in @(
        "desktop/version",
        "desktop/taskfile.yml",
        "desktop/build/config.yml",
        "desktop/frontend/package.json",
        "desktop/internal/services/updater.go",
        "desktop/build/windows/nsis/wails_tools.nsh",
        "desktop/build/windows/nsis/version.nsh",
        "desktop/build/windows/info.json",
        "desktop/build/windows/wails.exe.manifest"
    )) {
        if ($p -eq $exact) { $isVersionPath = $true }
    }
    if ($isVersionPath) {
        $versionMetadata = $true
        $releaseSensitive = $true
        $matched = $true
    }

    $releaseExact = @(
        ".github/workflows/cpui-release.yml",
        ".github/workflows/create-release-tag.yml",
        ".github/workflows/release-smoke.yml",
        ".github/workflows/build.yml",
        "engine/go.mod",
        "engine/go.sum",
        "desktop/go.mod",
        "desktop/go.sum",
        "ui/cargo.toml",
        "ui/cargo.lock"
    )
    if (($releaseExact -contains $p) -or ($p -like ".github/scripts/*") -or ($p -like "bin/*")) {
        $releaseSensitive = $true
        $matched = $true
    }

    if (-not $matched) {
        $unmatched = $true
    }
}

if ($engine -and ($engineAll -or $enginePackages.Count -eq 0)) {
    $enginePackages.Clear()
    [void]$enginePackages.Add("./...")
}

$engineSorted = @($enginePackages | Sort-Object)
$desktopSorted = @($desktopPackages | Sort-Object)
$cratesSorted = @($uiCrates | Sort-Object)

$categoryList = @()
if ($engine) { $categoryList += "engine" }
if ($desktop) { $categoryList += "desktop" }
if ($ui) { $categoryList += "ui" }
if ($frontend) { $categoryList += "frontend" }
if ($packaging) { $categoryList += "packaging" }
if ($versionMetadata) { $categoryList += "version-metadata" }

$tier = "quick"
$reason = "quick:" + ($categoryList -join "+")
if ($releaseSensitive) {
    $tier = "full"
    $reason = "release-sensitive"
} elseif ($unmatched) {
    $tier = "full"
    $reason = "unmatched-path"
} elseif ($categoryList.Count -eq 0) {
    $tier = "full"
    $reason = "no-categories"
}

$result = @{
    tier = $tier
    reason = $reason
    changed_count = [string]$changedFiles.Count
    docs_only = "false"
    engine = Get-BoolText $engine
    desktop = Get-BoolText $desktop
    ui = Get-BoolText $ui
    frontend = Get-BoolText $frontend
    packaging = Get-BoolText $packaging
    version_metadata = Get-BoolText $versionMetadata
    release_sensitive = Get-BoolText $releaseSensitive
    unmatched = Get-BoolText $unmatched
    engine_packages = ($engineSorted -join " ")
    desktop_packages = ($desktopSorted -join " ")
    ui_crates = ($cratesSorted -join " ")
}
Emit-Classification $result
