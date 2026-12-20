#Requires -Version 5.1
<#
.SYNOPSIS
  Safe, isolated resource measurement for the LinkPilot CPUI UI + headless backend.

.DESCRIPTION
  Copies the release linkpilot-ui.exe and linkpilot-backend.exe into a temporary
  directory that contains NO engine binary, starts them with a temporary
  LINKPILOT_DATA_DIR profile and a nonexistent LINKPILOT_ENGINE_PATH, measures
  window start-up, idle working set / private bytes / CPU / threads / handles,
  then closes the ordinary window with WM_CLOSE and checks for leftover
  processes. It never calls engine/network/installer/service operations and
  never changes system settings.

  Requires Windows PowerShell 5.1+ on an interactive desktop session.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File ui/scripts/measure-resources.ps1 `
    -UiPath ui/target/release/linkpilot-ui.exe `
    -BackendPath desktop/bin/linkpilot-backend.exe `
    -Runs 3 -IdleSeconds 15 -OutputPath $env:TEMP/cpui-measure.json
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$UiPath,
    [Parameter(Mandatory = $true)][string]$BackendPath,
    [int]$Runs = 3,
    [int]$WarmupSeconds = 4,
    [int]$IdleSeconds = 15,
    [int]$SampleIntervalMs = 1000,
    [ValidateSet('default', 'wallpaper')][string]$Appearance = 'default',
    [string]$Page = '',
    [string]$WindowMode = 'normal',
    [string]$Label = 'measurement',
    [string]$OutputPath = '',
    [switch]$NoWallpaperBlur
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$nativeSource = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class CpuiMeasureNative {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);
    [DllImport("user32.dll")]
    private static extern int GetWindowTextLength(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")]
    private static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    public static IntPtr FindVisibleWindow(int processId, bool requireTitle) {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr hWnd, IntPtr lParam) {
            uint pid;
            GetWindowThreadProcessId(hWnd, out pid);
            if ((int)pid != processId || !IsWindowVisible(hWnd)) {
                return true;
            }
            if (requireTitle && GetWindowTextLength(hWnd) == 0) {
                return true;
            }
            found = hWnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static string WindowTitle(IntPtr hWnd) {
        int length = GetWindowTextLength(hWnd);
        if (length <= 0) return "";
        StringBuilder builder = new StringBuilder(length + 1);
        GetWindowText(hWnd, builder, builder.Capacity);
        return builder.ToString();
    }

    public static bool CloseWindow(IntPtr hWnd) {
        return PostMessage(hWnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
    }

    public static int CloseAllWindowsForProcess(int processId) {
        int count = 0;
        EnumWindows(delegate(IntPtr hWnd, IntPtr lParam) {
            uint pid;
            GetWindowThreadProcessId(hWnd, out pid);
            if ((int)pid == processId) {
                PostMessage(hWnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
                count++;
            }
            return true;
        }, IntPtr.Zero);
        return count;
    }

    // Writes a deterministic 1024x576 24-bit uncompressed BMP with a smooth
    // diagonal gradient so the wallpaper pipeline has real pixel work to do.
    public static void WriteGradientBmp(string path, int width, int height) {
        int stride = (width * 3 + 3) & ~3;
        int pixelBytes = stride * height;
        byte[] data = new byte[54 + pixelBytes];
        data[0] = (byte)'B';
        data[1] = (byte)'M';
        BitConverter.GetBytes(54 + pixelBytes).CopyTo(data, 2);
        BitConverter.GetBytes(54).CopyTo(data, 10);
        BitConverter.GetBytes(40).CopyTo(data, 14);
        BitConverter.GetBytes(width).CopyTo(data, 18);
        BitConverter.GetBytes(height).CopyTo(data, 22);
        BitConverter.GetBytes((short)1).CopyTo(data, 26);
        BitConverter.GetBytes((short)24).CopyTo(data, 28);
        BitConverter.GetBytes(0).CopyTo(data, 30);
        BitConverter.GetBytes(pixelBytes).CopyTo(data, 34);
        for (int y = 0; y < height; y++) {
            int row = 54 + y * stride;
            for (int x = 0; x < width; x++) {
                double t = ((double)x / width + (double)y / height) * 0.5;
                byte b = (byte)(40 + 170 * t);
                byte g = (byte)(70 + 120 * (1.0 - t));
                byte r = (byte)(25 + 150 * ((x % 257) / 257.0));
                int dst = row + x * 3;
                data[dst] = b;
                data[dst + 1] = g;
                data[dst + 2] = r;
            }
        }
        System.IO.File.WriteAllBytes(path, data);
    }
}
'@

if (-not ('CpuiMeasureNative' -as [type])) {
    Add-Type -TypeDefinition $nativeSource -Language CSharp
}

function Resolve-FullPath([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) {
        throw "File not found: $path"
    }
    return (Resolve-Path -LiteralPath $path).Path
}

function Get-ProcessMetrics([int]$ProcessId) {
    try {
        $proc = Get-Process -Id $ProcessId -ErrorAction Stop
        $proc.Refresh()
        return [ordered]@{
            pid            = $proc.Id
            working_set    = [int64]$proc.WorkingSet64
            private_bytes  = [int64]$proc.PrivateMemorySize64
            cpu_seconds    = [double]$proc.TotalProcessorTime.TotalSeconds
            threads        = [int]$proc.Threads.Count
            handles        = [int]$proc.HandleCount
        }
    } catch {
        return $null
    }
}

function Get-ChildProcessIds([int]$ParentId, [string]$ExecutablePath) {
    $ids = @()
    try {
        $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$ParentId" -ErrorAction Stop
        foreach ($child in $children) {
            if ($child.ExecutablePath -and ($child.ExecutablePath -ieq $ExecutablePath)) {
                $ids += [int]$child.ProcessId
            }
        }
    } catch {
        # Fall back to matching by process name and path if CIM is unavailable.
        try {
            foreach ($proc in Get-Process -Name 'linkpilot-backend' -ErrorAction SilentlyContinue) {
                if ($proc.Path -ieq $ExecutablePath) {
                    $ids += [int]$proc.Id
                }
            }
        } catch {}
    }
    return $ids
}

function Get-ProcessTreeMetrics([int]$ParentId, [string]$BackendExe, [hashtable]$KnownBackend) {
    $ui = Get-ProcessMetrics -ProcessId $ParentId
    $backendId = 0
    $childIds = Get-ChildProcessIds -ParentId $ParentId -ExecutablePath $BackendExe
    if ($childIds.Count -gt 0) {
        $backendId = $childIds[0]
        $KnownBackend['pid'] = $backendId
    } elseif ($KnownBackend.ContainsKey('pid')) {
        $backendId = [int]$KnownBackend['pid']
    }
    $backend = $null
    if ($backendId -gt 0) {
        $backend = Get-ProcessMetrics -ProcessId $backendId
    }
    return @{ ui = $ui; backend = $backend; backend_id = $backendId }
}

function Get-Median([double[]]$values) {
    if ($null -eq $values -or $values.Count -eq 0) { return $null }
    $sorted = @($values | Sort-Object)
    $mid = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2 -eq 1) {
        return [double]$sorted[$mid]
    }
    return ([double]$sorted[$mid - 1] + [double]$sorted[$mid]) / 2.0
}

function Get-Range([double[]]$values) {
    if ($null -eq $values -or $values.Count -eq 0) { return $null }
    $sorted = @($values | Sort-Object)
    return @([double]$sorted[0], [double]$sorted[$sorted.Count - 1])
}

function Write-Fixture([string]$ProfileDir, [string]$AppearanceMode, [bool]$NoBlur) {
    New-Item -ItemType Directory -Force -Path $ProfileDir | Out-Null
    if ($AppearanceMode -eq 'wallpaper') {
        $imageDir = Join-Path $ProfileDir 'appearance'
        New-Item -ItemType Directory -Force -Path $imageDir | Out-Null
        $fileName = 'background-measure.bmp'
        [CpuiMeasureNative]::WriteGradientBmp((Join-Path $imageDir $fileName), 1024, 576)
        $settings = [ordered]@{
            presetId         = 'glass'
            mode             = 'dark'
            material         = 'acrylic'
            panelMaterial    = $(if ($NoBlur) { 'solid' } else { 'blur' })
            panelOpacity     = 82
            panelBlur        = 16
            backgroundSource = 'local'
            backgroundBlur   = 0
            backgroundScale  = 'cover'
            accentPreset     = 'linkpilot'
        }
        $document = [ordered]@{
            version           = 1
            settings          = $settings
            background_file   = $fileName
            background_sha256 = 'measure-fixture'
        }
        $json = $document | ConvertTo-Json -Depth 8
        [System.IO.File]::WriteAllText((Join-Path $ProfileDir 'appearance.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
    }
}

$ui = Resolve-FullPath $UiPath
$backend = Resolve-FullPath $BackendPath
$root = Join-Path ([System.IO.Path]::GetTempPath()) ('cpui-measure-' + [Guid]::NewGuid().ToString('N').Substring(0, 10))
$binDir = Join-Path $root 'bin'
$profileDir = Join-Path $root 'profile'
$engineDir = Join-Path $root 'engine'
New-Item -ItemType Directory -Force -Path $binDir, $profileDir, $engineDir | Out-Null
$isolatedUi = Join-Path $binDir 'linkpilot-ui.exe'
$isolatedBackend = Join-Path $binDir 'linkpilot-backend.exe'
Copy-Item -LiteralPath $ui -Destination $isolatedUi -Force
Copy-Item -LiteralPath $backend -Destination $isolatedBackend -Force
Write-Fixture -ProfileDir $profileDir -AppearanceMode $Appearance -NoBlur ([bool]$NoWallpaperBlur)

$enginePath = Join-Path $engineDir 'no-engine-here.exe'
$processNames = @('linkpilot-ui', 'linkpilot-backend', 'linkpilot-engine', 'linkpilot-engine.exe')
$existingIds = @{}
foreach ($name in $processNames) {
    foreach ($proc in Get-Process -Name $name -ErrorAction SilentlyContinue) {
        $existingIds[[int]$proc.Id] = $true
    }
}

$records = @()
for ($run = 1; $run -le $Runs; $run++) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $isolatedUi
    $psi.WorkingDirectory = $binDir
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $false
    if ($WindowMode -eq 'silent') {
        $psi.Arguments = '--silent'
    }
    $psi.EnvironmentVariables['LINKPILOT_BACKEND'] = $isolatedBackend
    $psi.EnvironmentVariables['LINKPILOT_DATA_DIR'] = $profileDir
    $psi.EnvironmentVariables['LINKPILOT_ENGINE_PATH'] = $enginePath
    $psi.EnvironmentVariables['LINKPILOT_UI_LANG'] = 'zh'
    if ($Page) {
        $psi.EnvironmentVariables['LINKPILOT_UI_PAGE'] = $Page
    }

    $startedAt = Get-Date
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $uiProc = [System.Diagnostics.Process]::Start($psi)
    $uiPid = $uiProc.Id
    $windowHwnd = [IntPtr]::Zero
    $startupMs = $null
    $requireTitle = $true
    $startupTimeout = 20000
    while ($sw.ElapsedMilliseconds -lt $startupTimeout) {
        if ($WindowMode -eq 'silent') {
            $uiProc.Refresh()
            if ($uiProc.MainWindowHandle -ne [IntPtr]::Zero) {
                $windowHwnd = $uiProc.MainWindowHandle
                $startupMs = $sw.Elapsed.TotalMilliseconds
                break
            }
        } else {
            $hwnd = [CpuiMeasureNative]::FindVisibleWindow($uiPid, $requireTitle)
            if ($hwnd -ne [IntPtr]::Zero) {
                $windowHwnd = $hwnd
                $startupMs = $sw.Elapsed.TotalMilliseconds
                break
            }
        }
        if ($uiProc.HasExited) { break }
        Start-Sleep -Milliseconds 10
    }
    $windowDetected = ($windowHwnd -ne [IntPtr]::Zero)
    $title = if ($windowDetected) { [CpuiMeasureNative]::WindowTitle($windowHwnd) } else { '' }

    $knownBackend = @{}
    $backendDeadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $backendDeadline) {
        $childIds = Get-ChildProcessIds -ParentId $uiPid -ExecutablePath $isolatedBackend
        if ($childIds.Count -gt 0) {
            $knownBackend['pid'] = [int]$childIds[0]
            break
        }
        if ($uiProc.HasExited) { break }
        Start-Sleep -Milliseconds 25
    }
    $backendPid = if ($knownBackend.ContainsKey('pid')) { [int]$knownBackend['pid'] } else { 0 }

    Start-Sleep -Seconds $WarmupSeconds
    $samples = @()
    $sampleCount = [Math]::Max(2, [int][Math]::Ceiling(($IdleSeconds * 1000.0) / $SampleIntervalMs) + 1)
    for ($i = 0; $i -lt $sampleCount; $i++) {
        $sampledAt = $sw.Elapsed.TotalSeconds
        $tree = Get-ProcessTreeMetrics -ParentId $uiPid -BackendExe $isolatedBackend -KnownBackend $knownBackend
        $samples += [ordered]@{
            elapsed_s = [Math]::Round($sampledAt, 4)
            ui        = $tree.ui
            backend   = $tree.backend
        }
        if ($i -lt ($sampleCount - 1)) {
            Start-Sleep -Milliseconds $SampleIntervalMs
        }
    }

    $uiSamples = @($samples | Where-Object { $null -ne $_.ui })
    $backendSamples = @($samples | Where-Object { $null -ne $_.backend })
    $uiCpuDelta = $null
    $backendCpuDelta = $null
    $sampleWindow = $null
    if ($uiSamples.Count -ge 2) {
        $first = $uiSamples[0]
        $last = $uiSamples[$uiSamples.Count - 1]
        $sampleWindow = [double]$last.elapsed_s - [double]$first.elapsed_s
        $uiCpuDelta = [double]$last.ui.cpu_seconds - [double]$first.ui.cpu_seconds
        if ($backendSamples.Count -ge 2) {
            $backendCpuDelta = [double]$backendSamples[$backendSamples.Count - 1].backend.cpu_seconds - [double]$backendSamples[0].backend.cpu_seconds
        }
    }

    $closeTarget = $windowHwnd
    $closeRequestedAt = $null
    $closeMs = $null
    $uiExitCode = $null
    if (-not $uiProc.HasExited) {
        if ($closeTarget -eq [IntPtr]::Zero) {
            $uiProc.Refresh()
            $closeTarget = $uiProc.MainWindowHandle
        }
        if ($closeTarget -ne [IntPtr]::Zero) {
            $closeSw = [System.Diagnostics.Stopwatch]::StartNew()
            [void][CpuiMeasureNative]::CloseAllWindowsForProcess($uiPid)
            $closeRequestedAt = $closeSw
        }
        if ($uiProc.WaitForExit(15000)) {
            if ($null -ne $closeRequestedAt) { $closeMs = $closeRequestedAt.Elapsed.TotalMilliseconds }
            $uiExitCode = $uiProc.ExitCode
        } else {
            # Isolated test process only: terminate so the measurement session can end.
            try { $uiProc.Kill() } catch {}
            $uiExitCode = -999
        }
    } else {
        $uiExitCode = $uiProc.ExitCode
    }
    if ($null -ne $closeRequestedAt -and $null -eq $closeMs) {
        $closeMs = $closeRequestedAt.Elapsed.TotalMilliseconds
    }

    $backendExitMs = $null
    if ($backendPid -gt 0) {
        $backendDeadline = (Get-Date).AddSeconds(8)
        $waitSw = [System.Diagnostics.Stopwatch]::StartNew()
        while ((Get-Date) -lt $backendDeadline) {
            $still = Get-Process -Id $backendPid -ErrorAction SilentlyContinue
            if ($null -eq $still) { break }
            Start-Sleep -Milliseconds 25
        }
        $backendExitMs = if ($null -eq (Get-Process -Id $backendPid -ErrorAction SilentlyContinue)) { $waitSw.Elapsed.TotalMilliseconds } else { $null }
    }

    Start-Sleep -Milliseconds 250
    $residual = @()
    foreach ($name in $processNames) {
        foreach ($proc in Get-Process -Name $name -ErrorAction SilentlyContinue) {
            $path = ''
            try { $path = $proc.Path } catch {}
            $isNew = -not $existingIds.ContainsKey([int]$proc.Id)
            if ($isNew -and (($path -and $path.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) -or $name -eq 'linkpilot-engine' -or $name -eq 'linkpilot-engine.exe')) {
                $residual += [ordered]@{ pid = [int]$proc.Id; name = $proc.ProcessName; path = $path }
            }
        }
    }
    # Clean up only processes spawned by this isolated measurement if they remain.
    foreach ($item in $residual) {
        if ($item.path -and $item.path.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            try { Stop-Process -Id $item.pid -Force -ErrorAction SilentlyContinue } catch {}
        }
    }

    $uiWs = @($uiSamples | ForEach-Object { [double]$_.ui.working_set })
    $uiPriv = @($uiSamples | ForEach-Object { [double]$_.ui.private_bytes })
    $uiThreads = @($uiSamples | ForEach-Object { [double]$_.ui.threads })
    $uiHandles = @($uiSamples | ForEach-Object { [double]$_.ui.handles })
    $backendWs = @($backendSamples | ForEach-Object { [double]$_.backend.working_set })
    $backendPriv = @($backendSamples | ForEach-Object { [double]$_.backend.private_bytes })
    $backendThreads = @($backendSamples | ForEach-Object { [double]$_.backend.threads })
    $backendHandles = @($backendSamples | ForEach-Object { [double]$_.backend.handles })

    $record = [ordered]@{
        run                     = $run
        phase                   = $(if ($run -eq 1) { 'cold' } else { 'warm' })
        startup_ms              = $startupMs
        window_detected         = $windowDetected
        window_title            = $title
        backend_pid             = $backendPid
        idle_sample_count       = $samples.Count
        idle_window_seconds     = $sampleWindow
        ui_ws_median            = Get-Median $uiWs
        ui_ws_range             = Get-Range $uiWs
        ui_private_median       = Get-Median $uiPriv
        ui_private_range        = Get-Range $uiPriv
        ui_threads_median       = Get-Median $uiThreads
        ui_threads_range        = Get-Range $uiThreads
        ui_handles_median       = Get-Median $uiHandles
        ui_handles_range        = Get-Range $uiHandles
        ui_cpu_delta_seconds    = $uiCpuDelta
        ui_cpu_percent_one_core = $(if ($null -ne $uiCpuDelta -and $sampleWindow -gt 0) { [Math]::Round(($uiCpuDelta / $sampleWindow) * 100.0, 3) } else { $null })
        backend_ws_median       = Get-Median $backendWs
        backend_ws_range        = Get-Range $backendWs
        backend_private_median  = Get-Median $backendPriv
        backend_private_range   = Get-Range $backendPriv
        backend_threads_median  = Get-Median $backendThreads
        backend_threads_range   = Get-Range $backendThreads
        backend_handles_median  = Get-Median $backendHandles
        backend_handles_range   = Get-Range $backendHandles
        backend_cpu_delta_seconds = $backendCpuDelta
        backend_cpu_percent_one_core = $(if ($null -ne $backendCpuDelta -and $sampleWindow -gt 0) { [Math]::Round(($backendCpuDelta / $sampleWindow) * 100.0, 3) } else { $null })
        combined_cpu_delta_seconds = $(if ($null -ne $uiCpuDelta -and $null -ne $backendCpuDelta) { $uiCpuDelta + $backendCpuDelta } else { $null })
        ui_cpu_to_first_sample  = $(if ($uiSamples.Count -gt 0) { [double]$uiSamples[0].ui.cpu_seconds } else { $null })
        backend_cpu_to_first_sample = $(if ($backendSamples.Count -gt 0) { [double]$backendSamples[0].backend.cpu_seconds } else { $null })
        close_ms                = $closeMs
        backend_exit_ms         = $backendExitMs
        ui_exit_code            = $uiExitCode
        residual_processes      = $residual
        samples                 = $samples
    }
    $records += $record
}

$coldRecords = @($records | Where-Object { $_.phase -eq 'cold' })
$warmRecords = @($records | Where-Object { $_.phase -eq 'warm' })
function Get-FieldValues($items, [string]$field) {
    return @($items | Where-Object { $null -ne $_.$field } | ForEach-Object { [double]$_.$field })
}
function Get-Summary($items) {
    if ($items.Count -eq 0) { return $null }
    $fields = @(
        'startup_ms', 'ui_ws_median', 'ui_private_median', 'ui_threads_median', 'ui_handles_median',
        'ui_cpu_delta_seconds', 'ui_cpu_percent_one_core',
        'backend_ws_median', 'backend_private_median', 'backend_threads_median', 'backend_handles_median',
        'backend_cpu_delta_seconds', 'backend_cpu_percent_one_core', 'combined_cpu_delta_seconds',
        'ui_cpu_to_first_sample', 'backend_cpu_to_first_sample',
        'close_ms', 'backend_exit_ms'
    )
    $summary = [ordered]@{ count = $items.Count }
    foreach ($field in $fields) {
        $values = Get-FieldValues $items $field
        $summary[$field] = [ordered]@{
            median = Get-Median $values
            min    = $(if ($values.Count -gt 0) { ($values | Measure-Object -Minimum).Minimum } else { $null })
            max    = $(if ($values.Count -gt 0) { ($values | Measure-Object -Maximum).Maximum } else { $null })
        }
    }
    return $summary
}

$result = [ordered]@{
    label                  = $Label
    timestamp              = (Get-Date).ToString('o')
    machine                = [ordered]@{
        os           = [System.Environment]::OSVersion.VersionString
        processors   = [int][System.Environment]::ProcessorCount
        powershell   = $PSVersionTable.PSVersion.ToString()
    }
    inputs                 = [ordered]@{
        ui_path              = $ui
        backend_path         = $backend
        ui_sha256            = (Get-FileHash -LiteralPath $ui -Algorithm SHA256).Hash.ToLowerInvariant()
        backend_sha256       = (Get-FileHash -LiteralPath $backend -Algorithm SHA256).Hash.ToLowerInvariant()
        ui_bytes             = (Get-Item -LiteralPath $ui).Length
        backend_bytes        = (Get-Item -LiteralPath $backend).Length
        runs                 = $Runs
        warmup_seconds       = $WarmupSeconds
        idle_seconds         = $IdleSeconds
        sample_interval_ms   = $SampleIntervalMs
        appearance           = $Appearance
        no_wallpaper_blur    = [bool]$NoWallpaperBlur
        page                 = $Page
        window_mode          = $WindowMode
        isolated_without_engine = $true
    }
    cold                   = Get-Summary $coldRecords
    warm                   = Get-Summary $warmRecords
    runs                   = $records
    fixture_dir            = $root
}

$json = $result | ConvertTo-Json -Depth 12
if ($OutputPath) {
    $parent = Split-Path -Parent $OutputPath
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    Set-Content -LiteralPath $OutputPath -Value $json -Encoding UTF8
} else {
    Write-Output $json
}
if (-not $env:CPUI_MEASURE_KEEP_FIXTURE) {
    try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue } catch {}
}
