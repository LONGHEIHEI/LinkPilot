# Packages the LinkPilot CPUI desktop (Rust UI + headless Go backend + Core).
#
# What this script does:
#   * builds (or copies fixture) binaries into <OutputRoot>\staging:
#       linkpilot-ui.exe, linkpilot-backend.exe, linkpilot-setup.exe,
#       bin\linkpilot-engine.exe, bin\sing-box.exe, bin\wintun.dll
#   * optionally runs a pre-reserved signing command hook over the staged files
#   * writes a deterministic manifest and SHA-256 list
#   * compiles desktop\build\cpui\installer.nsi with makensis when available
#     and writes LinkPilot-Setup-<version>.exe + .sha256
#
# What this script never does:
#   * install/uninstall any system software, including NSIS itself
#   * run the installer/uninstaller, touch services, firewall, proxy or RDP
#   * download anything from the network
#
# PowerShell 5.1 compatible (also runs on pwsh). Use -WhatIf to print the plan
# without creating files, -StagingOnly (or -SkipInstaller) to stop before NSIS,
# and -AllowMissingMakensis when staging on a machine without NSIS.
param(
    [string]$OutputRoot = "",
    [string]$Version = "",
    [ValidateSet("amd64", "arm64")]
    [string]$Arch = "amd64",
    [ValidateSet("machine", "user")]
    [string]$InstallScope = "machine",
    [switch]$SkipBuild,
    [switch]$StagingOnly,
    [switch]$SkipInstaller,
    [switch]$AllowMissingMakensis,
    [switch]$WhatIf,
    [string]$Makensis = "",
    [string]$UiBinary = "",
    [string]$BackendBinary = "",
    [string]$HelperBinary = "",
    [string]$EngineBinary = "",
    [string]$SingBoxBinary = "",
    [string]$WintunDll = "",
    [string]$GoExe = "go",
    [string]$CargoExe = "cargo",
    [string]$SignCommand = "",
    [string]$SignInstallerCommand = "",
    [string]$SignCertificate = "",
    [string]$SignThumbprint = "",
    [string]$TimestampServer = ""
)

$ErrorActionPreference = "Stop"

function Get-LinkPilotEnv {
    param([string]$Name)
    # Centralized canonical-first environment lookup. The pre-rename HYPOMUX_*
    # name is consulted only when the canonical LINKPILOT_* variable is unset.
    if (-not $Name.StartsWith("LINKPILOT_")) {
        throw "Get-LinkPilotEnv requires a LINKPILOT_* name: $Name"
    }
    $value = [Environment]::GetEnvironmentVariable($Name, "Process")
    if ($null -eq $value) {
        $legacyName = "HYPOMUX_" + $Name.Substring("LINKPILOT_".Length)
        $value = [Environment]::GetEnvironmentVariable($legacyName, "Process")
    }
    return $value
}

function Get-FullPath {
    param([string]$Path)
    if ([System.IO.Path]::IsPathRooted($Path)) {
        return [System.IO.Path]::GetFullPath($Path)
    }
    return [System.IO.Path]::GetFullPath((Join-Path (Get-Location).Path $Path))
}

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
    return (($hashBytes | ForEach-Object { $_.ToString("x2") }) -join "")
}

function Write-Utf8NoBom {
    param([string]$Path, [string]$Text)
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Text, $encoding)
}

function Invoke-External {
    param(
        [string]$FilePath,
        [string[]]$Arguments,
        [string]$WorkingDirectory
    )
    $display = "$FilePath $($Arguments -join ' ')"
    Write-Host "[cpui-package] run: $display"
    Push-Location -LiteralPath $WorkingDirectory
    try {
        & $FilePath @Arguments
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($code -ne 0) {
        throw "Command failed with exit code $code`: $display"
    }
}

function Copy-StagedFile {
    param([string]$Source, [string]$Destination, [string]$Label)
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
        throw "CPUI staging input missing ($Label): $Source"
    }
    $info = Get-Item -LiteralPath $Source
    if ($info.Length -le 0) {
        throw "CPUI staging input is empty ($Label): $Source"
    }
    $parent = Split-Path -Parent $Destination
    if (-not (Test-Path -LiteralPath $parent -PathType Container)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    Copy-Item -LiteralPath $Source -Destination $Destination -Force
    $staged = Get-Item -LiteralPath $Destination
    if ($staged.Length -le 0) {
        throw "CPUI staged file is empty ($Label): $Destination"
    }
}

function Invoke-SignHook {
    param([string]$Template, [string]$FilePath, [string]$Label)
    if (-not $Template) {
        return
    }
    $quoted = "'" + $FilePath.Replace("'", "''") + "'"
    if ($Template.Contains("{file}")) {
        $expanded = $Template.Replace("{file}", $quoted)
    } else {
        $expanded = $Template + " " + $quoted
    }
    Write-Host "[cpui-package] signing hook ($Label): $expanded"
    $global:LASTEXITCODE = 0
    Invoke-Expression $expanded
    if (-not $? -or $LASTEXITCODE -ne 0) {
        throw "Signing hook failed for $Label (exit $LASTEXITCODE)"
    }
}

$scriptDir = Get-FullPath (Split-Path -Parent $MyInvocation.MyCommand.Path)
$repoRoot = Get-FullPath (Join-Path $scriptDir "..\..\..")

# Version metadata must agree across desktop/VERSION and the generated NSIS
# include; a stale include would mislabel the installer and Windows version
# resource.
$desktopVersionPath = Join-Path (Join-Path $repoRoot "desktop") "VERSION"
if (-not (Test-Path -LiteralPath $desktopVersionPath -PathType Leaf)) {
    throw "desktop/VERSION not found: $desktopVersionPath"
}
$desktopVersion = (Get-Content -LiteralPath $desktopVersionPath -Raw).Trim()
$versionNshPath = Get-FullPath (Join-Path $scriptDir "..\windows\nsis\version.nsh")
if (-not (Test-Path -LiteralPath $versionNshPath -PathType Leaf)) {
    throw "NSIS version.nsh not found: $versionNshPath"
}
$versionNsh = Get-Content -LiteralPath $versionNshPath -Raw
if ($versionNsh -notmatch '!define\s+INFO_PRODUCTVERSION\s+"([^"]+)"') {
    throw "INFO_PRODUCTVERSION missing from $versionNshPath"
}
$nshVersion = $Matches[1]
if ($nshVersion -ne $desktopVersion) {
    throw "version mismatch: desktop/VERSION is '$desktopVersion' but version.nsh is '$nshVersion'"
}
if ($versionNsh -notmatch '!define\s+LINKPILOT_WINDOWS_VERSION\s+"([^"]+)"') {
    throw "LINKPILOT_WINDOWS_VERSION missing from $versionNshPath"
}
if ($Matches[1] -notmatch '^\d+\.\d+\.\d+\.\d+$') {
    throw "LINKPILOT_WINDOWS_VERSION is not a 4-part version: $($Matches[1])"
}
if (-not $Version) {
    $Version = $desktopVersion
} elseif ($Version -ne $desktopVersion) {
    throw "requested version '$Version' does not match desktop/VERSION '$desktopVersion'"
}

if (-not $OutputRoot) {
    $OutputRoot = Join-Path (Join-Path $repoRoot "dist") "cpui"
} else {
    $OutputRoot = Get-FullPath $OutputRoot
}
$stageDir = Join-Path $OutputRoot "staging"
$stageBinDir = Join-Path $stageDir "bin"
$installerName = "LinkPilot-Setup-$Version.exe"
$installerPath = Join-Path $OutputRoot $installerName

$skipInstaller = [bool]$StagingOnly -or [bool]$SkipInstaller

$effectiveSignCommand = $SignCommand
if (-not $effectiveSignCommand) {
    $effectiveSignCommand = Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_COMMAND"
}
$effectiveSignInstallerCommand = $SignInstallerCommand
if (-not $effectiveSignInstallerCommand) {
    $effectiveSignInstallerCommand = Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND"
}
if ($SignCertificate) {
    $env:LINKPILOT_CPUI_SIGN_CERTIFICATE = $SignCertificate
} else {
    $resolvedCertificate = Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_CERTIFICATE"
    if ($null -ne $resolvedCertificate) {
        $env:LINKPILOT_CPUI_SIGN_CERTIFICATE = $resolvedCertificate
    }
}
if ($SignThumbprint) {
    $env:LINKPILOT_CPUI_SIGN_THUMBPRINT = $SignThumbprint
} else {
    $resolvedThumbprint = Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_THUMBPRINT"
    if ($null -ne $resolvedThumbprint) {
        $env:LINKPILOT_CPUI_SIGN_THUMBPRINT = $resolvedThumbprint
    }
}
if ($TimestampServer) {
    $env:LINKPILOT_CPUI_TIMESTAMP_SERVER = $TimestampServer
} else {
    $resolvedTimestamp = Get-LinkPilotEnv "LINKPILOT_CPUI_TIMESTAMP_SERVER"
    if ($null -ne $resolvedTimestamp) {
        $env:LINKPILOT_CPUI_TIMESTAMP_SERVER = $resolvedTimestamp
    }
}

$stagedRelativeNames = @(
    "linkpilot-ui.exe",
    "linkpilot-backend.exe",
    "linkpilot-setup.exe",
    "bin/linkpilot-engine.exe",
    "bin/sing-box.exe",
    "bin/wintun.dll"
)
$payloadNames = @(
    "linkpilot-ui.exe",
    "linkpilot-backend.exe",
    "bin/linkpilot-engine.exe",
    "bin/sing-box.exe",
    "bin/wintun.dll"
)

# Resolve inputs. Build mode writes directly into staging; SkipBuild copies the
# provided fixtures (or the default local build outputs) for deterministic
# packaging/staging tests that do not need a full toolchain.
$defaultUi = Join-Path (Join-Path (Join-Path $repoRoot "ui") "target") "release\linkpilot-ui.exe"
$windowsIconPath = Join-Path (Join-Path (Join-Path $repoRoot "desktop") "build") "windows\icon.ico"
$defaultBackend = Join-Path (Join-Path $repoRoot "desktop") "bin\linkpilot-backend.exe"
$defaultHelper = Join-Path (Join-Path $repoRoot "desktop") "bin\linkpilot-setup.exe"
$defaultEngine = Join-Path (Join-Path $repoRoot "desktop") "bin\linkpilot-engine.exe"
$defaultSingBox = Join-Path (Join-Path $repoRoot "bin") "sing-box.exe"
$defaultWintun = Join-Path (Join-Path $repoRoot "bin") "wintun.dll"

if (-not $UiBinary) { $UiBinary = $defaultUi }
if (-not $BackendBinary) { $BackendBinary = $defaultBackend }
if (-not $HelperBinary) { $HelperBinary = $defaultHelper }
if (-not $EngineBinary) { $EngineBinary = $defaultEngine }
if (-not $SingBoxBinary) { $SingBoxBinary = $defaultSingBox }
if (-not $WintunDll) { $WintunDll = $defaultWintun }

if ($SkipBuild) {
    $fixtureInputs = @(
        @{ Label = "ui"; Path = $UiBinary },
        @{ Label = "backend"; Path = $BackendBinary },
        @{ Label = "helper"; Path = $HelperBinary },
        @{ Label = "engine"; Path = $EngineBinary },
        @{ Label = "sing-box"; Path = $SingBoxBinary },
        @{ Label = "wintun"; Path = $WintunDll }
    )
    foreach ($item in $fixtureInputs) {
        if (-not (Test-Path -LiteralPath $item.Path -PathType Leaf)) {
            throw "CPUI staging input missing ($($item.Label)): $($item.Path)"
        }
        if ((Get-Item -LiteralPath $item.Path).Length -le 0) {
            throw "CPUI staging input is empty ($($item.Label)): $($item.Path)"
        }
    }
} else {
    $hostArch = $env:PROCESSOR_ARCHITECTURE
    if ($hostArch -eq "AMD64") { $hostArch = "amd64" }
    elseif ($hostArch -eq "ARM64") { $hostArch = "arm64" }
    elseif ($hostArch -eq "x86") { $hostArch = "x86" }
    if ($hostArch -ne $Arch) {
        throw "native CPUI build must target the host architecture (host=$hostArch, requested=$Arch); pass -SkipBuild with fixture binaries for staging-only tests"
    }
}

# Find makensis without installing anything.
$resolvedMakensis = $null
if (-not $skipInstaller) {
    $candidates = @()
    if ($Makensis) {
        # An explicit -Makensis path is authoritative; do not silently fall
        # back to another compiler on the machine.
        $candidates += $Makensis
    } else {
        if ($env:MAKENSIS) { $candidates += $env:MAKENSIS }
        $command = Get-Command "makensis.exe" -ErrorAction SilentlyContinue
        if ($command) { $candidates += $command.Source }
        $command = Get-Command "makensis" -ErrorAction SilentlyContinue
        if ($command) { $candidates += $command.Source }
        if (${env:ProgramFiles(x86)}) {
            $candidates += (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe")
        }
        if ($env:ProgramFiles) {
            $candidates += (Join-Path $env:ProgramFiles "NSIS\makensis.exe")
        }
    }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
            $resolvedMakensis = $candidate
            break
        }
    }
}

if ($WhatIf) {
    Write-Host "[cpui-package] WhatIf: repository=$repoRoot"
    Write-Host "[cpui-package] WhatIf: version=$Version arch=$Arch scope=$InstallScope"
    Write-Host "[cpui-package] WhatIf: staging=$stageDir"
    if (-not $SkipBuild) {
        Write-Host "[cpui-package] WhatIf: would run go build for engine/backend/helper and cargo build --release --locked --package linkpilot-ui"
        Write-Host "[cpui-package] WhatIf: would verify linkpilot-ui.exe embeds $windowsIconPath"
    } else {
        Write-Host "[cpui-package] WhatIf: would copy fixture binaries from -UiBinary/-BackendBinary/-HelperBinary/-EngineBinary/-SingBoxBinary/-WintunDll"
    }
    if ($effectiveSignCommand) {
        Write-Host "[cpui-package] WhatIf: would run LINKPILOT_CPUI_SIGN_COMMAND over staged binaries (not executed)"
    }
    if ($skipInstaller) {
        Write-Host "[cpui-package] WhatIf: would stop after staging (installer skipped)"
    } elseif (-not $resolvedMakensis) {
        Write-Host "[cpui-package] WhatIf: makensis was not found; installer compile would be skipped/blocked per -AllowMissingMakensis"
    } else {
        Write-Host "[cpui-package] WhatIf: would compile installer.nsi with $resolvedMakensis -> $installerPath"
    }
    if ($effectiveSignInstallerCommand) {
        Write-Host "[cpui-package] WhatIf: would run LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND on the installer (not executed)"
    }
    exit 0
}

Write-Host "[cpui-package] staging CPUI payload into $stageDir"
if (Test-Path -LiteralPath $stageDir) {
    Remove-Item -LiteralPath $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
New-Item -ItemType Directory -Force -Path $stageBinDir | Out-Null

if ($SkipBuild) {
    Copy-StagedFile -Source $UiBinary -Destination (Join-Path $stageDir "linkpilot-ui.exe") -Label "ui"
    Copy-StagedFile -Source $BackendBinary -Destination (Join-Path $stageDir "linkpilot-backend.exe") -Label "backend"
    Copy-StagedFile -Source $HelperBinary -Destination (Join-Path $stageDir "linkpilot-setup.exe") -Label "helper"
    Copy-StagedFile -Source $EngineBinary -Destination (Join-Path $stageBinDir "linkpilot-engine.exe") -Label "engine"
    Copy-StagedFile -Source $SingBoxBinary -Destination (Join-Path $stageBinDir "sing-box.exe") -Label "sing-box"
    Copy-StagedFile -Source $WintunDll -Destination (Join-Path $stageBinDir "wintun.dll") -Label "wintun"
} else {
    $previousCGO = $env:CGO_ENABLED
    $previousGOOS = $env:GOOS
    $previousGOARCH = $env:GOARCH
    try {
        $env:CGO_ENABLED = "0"
        $env:GOOS = "windows"
        $env:GOARCH = $Arch

        $commit = "unknown"
        try {
            $commitOutput = & git -C $repoRoot rev-parse HEAD 2>$null
            if ($LASTEXITCODE -eq 0 -and $commitOutput) {
                $commit = ($commitOutput | Select-Object -First 1).ToString().Trim()
            }
        } catch {
            $commit = "unknown"
        }

        $engineDir = Join-Path $repoRoot "engine"
        $engineOut = Join-Path $stageBinDir "linkpilot-engine.exe"
        $engineLdflags = "-w -s -X main.version=$Version -X main.commit=$commit"
        Invoke-External -FilePath $GoExe -Arguments @(
            "build", "-trimpath", "-buildvcs=false", "-ldflags", $engineLdflags,
            "-o", $engineOut, "./cmd/linkpilot-engine"
        ) -WorkingDirectory $engineDir

        $desktopDir = Join-Path $repoRoot "desktop"
        $backendOut = Join-Path $stageDir "linkpilot-backend.exe"
        Invoke-External -FilePath $GoExe -Arguments @(
            "build", "-trimpath", "-buildvcs=false", "-ldflags", "-w -s",
            "-o", $backendOut, "./cmd/linkpilot-backend"
        ) -WorkingDirectory $desktopDir

        $helperOut = Join-Path $stageDir "linkpilot-setup.exe"
        Invoke-External -FilePath $GoExe -Arguments @(
            "build", "-trimpath", "-buildvcs=false", "-ldflags", "-w -s",
            "-o", $helperOut, "./cmd/linkpilot-setup"
        ) -WorkingDirectory $desktopDir

        $uiDir = Join-Path $repoRoot "ui"
        Invoke-External -FilePath $CargoExe -Arguments @(
            "build", "--release", "--locked", "--package", "linkpilot-ui"
        ) -WorkingDirectory $uiDir
        Copy-StagedFile -Source $defaultUi -Destination (Join-Path $stageDir "linkpilot-ui.exe") -Label "ui"
        & (Join-Path $scriptDir "verify-exe-icon.ps1") -Exe (Join-Path $stageDir "linkpilot-ui.exe") -Icon $windowsIconPath
        Copy-StagedFile -Source $defaultSingBox -Destination (Join-Path $stageBinDir "sing-box.exe") -Label "sing-box"
        Copy-StagedFile -Source $defaultWintun -Destination (Join-Path $stageBinDir "wintun.dll") -Label "wintun"
    } finally {
        $env:CGO_ENABLED = $previousCGO
        $env:GOOS = $previousGOOS
        $env:GOARCH = $previousGOARCH
    }
}

# Optional signing hook over staged payload files. No signing occurs unless a
# command hook is explicitly configured by the caller/environment.
$signingExecuted = $false
if ($effectiveSignCommand) {
    foreach ($relative in $stagedRelativeNames) {
        $stagedPath = Join-Path $stageDir ($relative -replace '/', '\')
        Invoke-SignHook -Template $effectiveSignCommand -FilePath $stagedPath -Label $relative
    }
    $signingExecuted = $true
}

$payloadFiles = @()
$checksumLines = @()
foreach ($relative in $stagedRelativeNames) {
    $stagedPath = Join-Path $stageDir ($relative -replace '/', '\')
    if (-not (Test-Path -LiteralPath $stagedPath -PathType Leaf)) {
        throw "Staged payload file missing: $stagedPath"
    }
    $info = Get-Item -LiteralPath $stagedPath
    if ($info.Length -le 0) {
        throw "Staged payload file is empty: $stagedPath"
    }
    $hash = Get-Sha256Hex -Path $stagedPath
    $payloadFiles += [ordered]@{
        name = [System.IO.Path]::GetFileName($relative)
        relative_path = "staging/$relative"
        bytes = $info.Length
        sha256 = $hash
    }
    $checksumLines += "$hash  staging/$relative"
}

$manifest = [ordered]@{
    schema_version = 1
    product = "LinkPilot"
    version = $Version
    arch = $Arch
    install_scope = $InstallScope
    staging_dir = "staging"
    payload_files = $payloadFiles
    installer = [ordered]@{
        built = $false
        file = $null
        sha256 = $null
        reason = $null
    }
    signing = [ordered]@{
        command_configured = [bool]$effectiveSignCommand
        installer_command_configured = [bool]$effectiveSignInstallerCommand
        executed = $signingExecuted
        reserved_env = @(
            "LINKPILOT_CPUI_SIGN_COMMAND",
            "LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND",
            "LINKPILOT_CPUI_SIGN_CERTIFICATE",
            "LINKPILOT_CPUI_SIGN_THUMBPRINT",
            "LINKPILOT_CPUI_TIMESTAMP_SERVER"
        )
    }
}

function Write-PackageMetadata {
    $manifestPath = Join-Path $OutputRoot "linkpilot-package-manifest.json"
    $checksumPath = Join-Path $OutputRoot "SHA256SUMS.txt"
    Write-Utf8NoBom -Path $manifestPath -Text ((ConvertTo-Json -InputObject $manifest -Depth 8) + "`n")
    $checksumText = ($checksumLines -join "`n")
    if ($checksumText) { $checksumText += "`n" }
    Write-Utf8NoBom -Path $checksumPath -Text $checksumText
}

if ($skipInstaller) {
    $manifest['installer']['reason'] = "installer_skipped"
    Write-PackageMetadata
    Write-Host "[cpui-package] staging complete; installer skipped (-StagingOnly/-SkipInstaller)"
    Write-Host "[cpui-package] manifest: $(Join-Path $OutputRoot 'linkpilot-package-manifest.json')"
    exit 0
}

if (-not $resolvedMakensis) {
    $manifest['installer']['reason'] = "makensis_not_found"
    Write-PackageMetadata
    $message = "makensis was not found (checked -Makensis, MAKENSIS, PATH, Program Files). No system software was installed."
    if ($AllowMissingMakensis) {
        Write-Warning $message
        Write-Host "[cpui-package] staging complete; installer not built because makensis is unavailable"
        exit 0
    }
    throw "$message Pass -AllowMissingMakensis or -StagingOnly to keep the staged payload without an installer."
}

$makensisVersion = (& $resolvedMakensis /VERSION 2>&1 | Out-String).Trim()
if ($LASTEXITCODE -ne 0) {
    throw "makensis /VERSION failed with exit code $LASTEXITCODE`: $makensisVersion"
}
Write-Host "[cpui-package] makensis=$resolvedMakensis version=$makensisVersion"

$makensisArgs = @(
    "/V2",
    "/DLINKPILOT_CPUI_ARCH=$Arch",
    "/DLINKPILOT_CPUI_STAGE_DIR=$stageDir",
    "/DLINKPILOT_INSTALLER_OUTFILE=$installerPath"
)
if ($InstallScope -eq "user") {
    $makensisArgs += "/DWAILS_INSTALL_SCOPE=user"
    $makensisArgs += "/DREQUEST_EXECUTION_LEVEL=user"
}
$makensisArgs += (Join-Path $scriptDir "installer.nsi")

try {
    Invoke-External -FilePath $resolvedMakensis -Arguments $makensisArgs -WorkingDirectory $scriptDir
} catch {
    $manifest['installer']['reason'] = "makensis_failed"
    Write-PackageMetadata
    throw
}

if (-not (Test-Path -LiteralPath $installerPath -PathType Leaf)) {
    $manifest['installer']['reason'] = "installer_missing_after_makensis"
    Write-PackageMetadata
    throw "makensis succeeded but did not produce $installerPath"
}
$installerInfo = Get-Item -LiteralPath $installerPath
if ($installerInfo.Length -le 0) {
    $manifest['installer']['reason'] = "installer_empty"
    Write-PackageMetadata
    throw "makensis produced an empty installer: $installerPath"
}

if ($effectiveSignInstallerCommand) {
    Invoke-SignHook -Template $effectiveSignInstallerCommand -FilePath $installerPath -Label $installerName
    $manifest['signing']['executed'] = $true
}

$installerHash = Get-Sha256Hex -Path $installerPath
$checksumFile = "$installerPath.sha256"
Write-Utf8NoBom -Path $checksumFile -Text ("$installerHash  $installerName`n")
$checksumLines += "$installerHash  $installerName"
$manifest['installer']['built'] = $true
$manifest['installer']['file'] = $installerName
$manifest['installer']['sha256'] = $installerHash
$manifest['installer']['reason'] = $null
Write-PackageMetadata

Write-Host "[cpui-package] installer: $installerPath"
Write-Host "[cpui-package] sha256: $installerHash"
Write-Host "[cpui-package] manifest: $(Join-Path $OutputRoot 'linkpilot-package-manifest.json')"
exit 0
