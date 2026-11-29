<#
.SYNOPSIS
    Capture passive PresentMon + CPU/RAM metrics for Baseline, Cinder, HDT, and Firestone against Hearthstone.exe.
.DESCRIPTION
    Implements the Game FPS Impact protocol in GAME_FPS_IMPACT_SPEC.md using Intel PresentMon (ETW)
    and 1-second process resource sampling. Requires an elevated (Administrator) PowerShell session.
.EXAMPLE
    .\tools\fps-impact\capture.ps1 -Tracker baseline -DurationSeconds 60 -Tag static -Run 1
.EXAMPLE
    .\tools\fps-impact\capture.ps1 -Tracker firestone -DurationSeconds 60 -Tag static -Run 1
.EXAMPLE
    .\tools\fps-impact\capture.ps1 -Suite vs-hdt -DurationSeconds 300 -Tag bg
#>
[CmdletBinding()]
param(
    [ValidateSet("baseline", "cinder", "hdt", "firestone")]
    [string]$Tracker = "",

    [ValidateSet("single", "abba-cinder", "vs-hdt", "vs-firestone")]
    [string]$Suite = "single",

    [ValidateRange(5, 3600)]
    [int]$DurationSeconds = 300,

    [ValidateRange(1, 999)]
    [int]$Run = 1,

    [string]$Tag = "",

    [string]$OutDir = "",

    [string]$PresentMonPath = ""
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $ScriptDir "runs"
}

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Resolve-PresentMonPath {
    param([string]$ExplicitPath)

    if (-not [string]::IsNullOrWhiteSpace($ExplicitPath)) {
        if (Test-Path -LiteralPath $ExplicitPath) {
            return (Resolve-Path -LiteralPath $ExplicitPath).Path
        }
        throw "Explicit -PresentMonPath not found: $ExplicitPath"
    }

    $localPatterns = @("PresentMon*.exe")
    foreach ($pat in $localPatterns) {
        $hit = Get-ChildItem -Path $ScriptDir -Filter $pat -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            Select-Object -First 1
        if ($hit) { return $hit.FullName }
    }

    foreach ($cmdName in @("PresentMon.exe", "PresentMonConsole.exe")) {
        $cmd = Get-Command $cmdName -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
    }

    $searchRoots = @(
        (Join-Path $env:USERPROFILE "Downloads"),
        (Join-Path $env:ProgramFiles "Intel\PresentMon"),
        (Join-Path $env:ProgramFiles "PresentMon"),
        $env:LOCALAPPDATA
    )
    foreach ($root in $searchRoots) {
        if (-not [string]::IsNullOrWhiteSpace($root) -and (Test-Path -LiteralPath $root)) {
            $hit = Get-ChildItem -Path $root -Filter "PresentMon*.exe" -Recurse -Depth 2 -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTime -Descending |
                Select-Object -First 1
            if ($hit) { return $hit.FullName }
        }
    }

    return $null
}

function Format-InvariantNumber {
    param([double]$Value, [int]$Decimals = 2)
    return $Value.ToString("F$Decimals", [System.Globalization.CultureInfo]::InvariantCulture)
}

function Get-PresentMonCapabilities {
    param([string]$ExePath)
    $helpText = ""
    $prevEap = $ErrorActionPreference
    try {
        # PresentMon 2.x prints --help to stderr with exit code 1, which would throw under "Stop".
        $ErrorActionPreference = "Continue"
        $helpText = (& $ExePath --help 2>&1 | Out-String)
    } catch {
        $helpText = ""
    } finally {
        $ErrorActionPreference = $prevEap
    }
    return @{
        HasTimed         = ($helpText -match "--timed\b")
        HasTerminate     = ($helpText -match "--terminate_after_timed\b")
        HasQpcTime       = ($helpText -match "--qpc_time\b")
        HasStopExisting  = ($helpText -match "--stop_existing_session\b")
        HasNoConsole     = ($helpText -match "--no_console_stats\b")
    }
}

function Warn-ConflictingApps {
    param([string]$ActiveTracker)

    $otherOverlays = if ($ActiveTracker -eq "firestone") {
        @("Discord", "GameOverlayUI", "NVIDIA Share", "RTSS", "CapFrameX")
    } else {
        @("Discord", "GameOverlayUI", "NVIDIA Share", "RTSS", "Overwolf", "CapFrameX")
    }
    foreach ($name in $otherOverlays) {
        $procs = Get-Process -Name $name -ErrorAction SilentlyContinue
        if ($procs) {
            Write-Warning "Other overlay/capture process detected ($name). Close external overlays for clean PresentMode measurements."
        }
    }

    $cinderRunning = [bool](Get-Process -Name "cinder" -ErrorAction SilentlyContinue)
    $hdtRunning = [bool](Get-Process -Name "HearthstoneDeckTracker", "Hearthstone Deck Tracker" -ErrorAction SilentlyContinue)
    $firestoneRunning = [bool](Get-Process -Name "Firestone Standalone", "Firestone", "OverwolfBrowser" -ErrorAction SilentlyContinue)

    if ($ActiveTracker -eq "baseline") {
        if ($cinderRunning) { Write-Warning "cinder.exe is running during a BASELINE run! Close cinder before continuing." }
        if ($hdtRunning) { Write-Warning "Hearthstone Deck Tracker is running during a BASELINE run! Close HDT before continuing." }
        if ($firestoneRunning) { Write-Warning "Firestone is running during a BASELINE run! Close Firestone before continuing." }
    } elseif ($ActiveTracker -eq "cinder") {
        if (-not $cinderRunning) { Write-Warning "cinder.exe does not appear to be running." }
        if ($hdtRunning) { Write-Warning "HDT is running during a CINDER run! Close HDT so runs do not contaminate each other." }
        if ($firestoneRunning) { Write-Warning "Firestone is running during a CINDER run! Close Firestone so runs do not contaminate each other." }
    } elseif ($ActiveTracker -eq "hdt") {
        if (-not $hdtRunning) { Write-Warning "Hearthstone Deck Tracker does not appear to be running." }
        if ($cinderRunning) { Write-Warning "cinder.exe is running during an HDT run! Close cinder so runs do not contaminate each other." }
        if ($firestoneRunning) { Write-Warning "Firestone is running during an HDT run! Close Firestone so runs do not contaminate each other." }
    } elseif ($ActiveTracker -eq "firestone") {
        if (-not $firestoneRunning) { Write-Warning "Firestone does not appear to be running." }
        if ($cinderRunning) { Write-Warning "cinder.exe is running during a FIRESTONE run! Close cinder so runs do not contaminate each other." }
        if ($hdtRunning) { Write-Warning "HDT is running during a FIRESTONE run! Close HDT so runs do not contaminate each other." }
    }
}

function Get-TrackerProcessNames {
    param([string]$ActiveTracker)
    if ($ActiveTracker -eq "cinder") {
        return @("cinder")
    }
    if ($ActiveTracker -eq "hdt") {
        $running = Get-Process -Name "HearthstoneDeckTracker", "Hearthstone Deck Tracker" -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty ProcessName -Unique
        if ($running) {
            return @($running)
        }
        return @("HearthstoneDeckTracker", "Hearthstone Deck Tracker")
    }
    if ($ActiveTracker -eq "firestone") {
        $running = Get-Process -Name "Firestone Standalone", "Firestone", "Overwolf", "OverwolfBrowser", "OverwolfHelper", "OverwolfHelper64" -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty ProcessName -Unique
        if ($running) {
            return @($running)
        }
        return @("Firestone Standalone", "Firestone")
    }
    return @()
}

function Get-SampleRowsForProcesses {
    param(
        [string[]]$Names,
        [string]$RoleLabel
    )
    $rows = @()
    foreach ($n in $Names) {
        $procs = Get-Process -Name $n -ErrorAction SilentlyContinue
        if ($procs) {
            $cpuSec = ($procs | Measure-Object -Property CPU -Sum).Sum
            if ($null -eq $cpuSec) { $cpuSec = 0.0 }
            $wsMb = (($procs | Measure-Object -Property WorkingSet64 -Sum).Sum) / 1MB
            $pmMb = (($procs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum) / 1MB
            $threads = 0
            foreach ($pr in $procs) {
                if ($pr.Threads) { $threads += $pr.Threads.Count }
            }
            $rows += [pscustomobject]@{
                Role       = $RoleLabel
                Name       = $n
                CpuSec     = [double]$cpuSec
                WsMb       = [math]::Round($wsMb, 2)
                PrivMb     = [math]::Round($pmMb, 2)
                Threads    = $threads
            }
        }
    }
    if ($rows.Count -eq 0) { return $null }
    return [pscustomobject]@{
        Role    = $RoleLabel
        CpuSec  = [double](($rows | Measure-Object -Property CpuSec -Sum).Sum)
        WsMb    = [math]::Round((($rows | Measure-Object -Property WsMb -Sum).Sum), 2)
        PrivMb  = [math]::Round((($rows | Measure-Object -Property PrivMb -Sum).Sum), 2)
        Threads = [int](($rows | Measure-Object -Property Threads -Sum).Sum)
    }
}

function Get-HardwareMetadata {
    $gpuName = "Unknown"
    $res = "Unknown"
    $osVer = [System.Environment]::OSVersion.VersionString
    $gitCommit = ""
    try {
        $vc = Get-CimInstance -ClassName Win32_VideoController -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($vc) {
            $gpuName = $vc.Name
            if ($vc.CurrentHorizontalResolution -and $vc.CurrentVerticalResolution) {
                $res = "$($vc.CurrentHorizontalResolution)x$($vc.CurrentVerticalResolution)"
            }
        }
    } catch {}
    try {
        $gitCommit = (& git -C (Join-Path $ScriptDir "..\..") rev-parse --short HEAD 2>$null | Out-String).Trim()
    } catch {}
    return @{
        gpu           = $gpuName
        resolution    = $res
        logical_cores = [Environment]::ProcessorCount
        os_version    = $osVer
        git_commit    = $gitCommit
    }
}

function Invoke-SingleCapture {
    param(
        [string]$PmExe,
        [hashtable]$Caps,
        [string]$ActiveTracker,
        [int]$RunNumber,
        [int]$Duration,
        [string]$RunTag,
        [string]$DestinationDir
    )

    $hsProc = Get-Process -Name "Hearthstone" -ErrorAction SilentlyContinue
    if (-not $hsProc) {
        Write-Warning "Hearthstone.exe is not currently running! Start Hearthstone before capturing real frames."
    }

    Warn-ConflictingApps -ActiveTracker $ActiveTracker

    if (-not (Test-Path -LiteralPath $DestinationDir)) {
        New-Item -ItemType Directory -Path $DestinationDir -Force | Out-Null
    }

    $scenario = if ([string]::IsNullOrWhiteSpace($RunTag)) {
        $ActiveTracker
    } else {
        "$ActiveTracker`_$RunTag"
    }
    $stem = "{0}_run{1}" -f $scenario, $RunNumber
    $pmCsv = Join-Path $DestinationDir "$stem.presentmon.csv"
    $sysCsv = Join-Path $DestinationDir "$stem.sys.csv"
    $metaJson = Join-Path $DestinationDir "$stem.meta.json"

    $trackerNames = Get-TrackerProcessNames -ActiveTracker $ActiveTracker
    $argList = New-Object System.Collections.Generic.List[string]
    $argList.Add("--process_name")
    $argList.Add("Hearthstone.exe")
    foreach ($tn in $trackerNames) {
        $argList.Add("--process_name")
        if ($tn -match "\s") {
            $argList.Add("`"$tn.exe`"")
        } else {
            $argList.Add("$tn.exe")
        }
    }
    $argList.Add("--output_file")
    if ($pmCsv -match "\s") { $argList.Add("`"$pmCsv`"") } else { $argList.Add($pmCsv) }
    if ($Caps.HasTimed) {
        $argList.Add("--timed")
        $argList.Add("$Duration")
    }
    if ($Caps.HasTerminate) { $argList.Add("--terminate_after_timed") }
    if ($Caps.HasQpcTime) { $argList.Add("--qpc_time") }
    if ($Caps.HasStopExisting) { $argList.Add("--stop_existing_session") }
    if ($Caps.HasNoConsole) { $argList.Add("--no_console_stats") }

    $startedAt = (Get-Date).ToUniversalTime().ToString("o")
    $hw = Get-HardwareMetadata
    Write-Host ("[{0}] Starting capture: tracker={1} run={2} duration={3}s -> {4}" -f (Get-Date -Format "HH:mm:ss"), $ActiveTracker, $RunNumber, $Duration, $pmCsv)

    $proc = Start-Process -FilePath $PmExe -ArgumentList ($argList -join " ") -PassThru -NoNewWindow

    $sysRows = New-Object System.Collections.Generic.List[object]
    $prevHsCpu = $null
    $prevTrCpu = $null
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $prevElapsed = 0.0

    while (-not $proc.HasExited) {
        Start-Sleep -Milliseconds 1000
        $elapsed = $sw.Elapsed.TotalSeconds
        $dt = [math]::Max(0.2, $elapsed - $prevElapsed)
        $prevElapsed = $elapsed

        $hs = Get-SampleRowsForProcesses -Names @("Hearthstone") -RoleLabel "game"
        $tr = if ($trackerNames.Count -gt 0) {
            Get-SampleRowsForProcesses -Names $trackerNames -RoleLabel "tracker"
        } else { $null }

        $hsCpuPct = ""
        if ($hs) {
            if ($null -ne $prevHsCpu) {
                $hsCpuPct = Format-InvariantNumber ([math]::Max(0.0, ($hs.CpuSec - $prevHsCpu) / $dt) * 100.0) 2
            }
            $prevHsCpu = $hs.CpuSec
        }
        $trCpuPct = ""
        if ($tr) {
            if ($null -ne $prevTrCpu) {
                $trCpuPct = Format-InvariantNumber ([math]::Max(0.0, ($tr.CpuSec - $prevTrCpu) / $dt) * 100.0) 2
            }
            $prevTrCpu = $tr.CpuSec
        }

        $sysRows.Add([pscustomobject]@{
            elapsed_s       = Format-InvariantNumber $elapsed 2
            hs_cpu_pct      = $hsCpuPct
            hs_ram_mb       = if ($hs) { Format-InvariantNumber $hs.WsMb 2 } else { "" }
            tracker_cpu_pct = $trCpuPct
            tracker_ram_mb  = if ($tr) { Format-InvariantNumber $tr.WsMb 2 } else { "" }
            tracker_priv_mb = if ($tr) { Format-InvariantNumber $tr.PrivMb 2 } else { "" }
            tracker_threads = if ($tr) { $tr.Threads } else { "" }
        })

        if ($elapsed -ge ($Duration + 15) -and -not $proc.HasExited) {
            Write-Warning "PresentMon exceeded timed duration + 15s grace; terminating gracefully."
            try { $proc.Kill() } catch {}
            break
        }
    }

    $proc.WaitForExit()
    $sysRows | Export-Csv -Path $sysCsv -NoTypeInformation -Encoding UTF8

    $meta = [ordered]@{
        scenario      = $scenario
        tracker       = $ActiveTracker
        tag           = $RunTag
        run           = $RunNumber
        duration_s    = $Duration
        started_at    = $startedAt
        qpc_frequency = [System.Diagnostics.Stopwatch]::Frequency
        presentmon    = $PmExe
        hardware      = $hw
    }
    $meta | ConvertTo-Json -Depth 4 | Set-Content -Path $metaJson -Encoding UTF8

    Write-Host ("[{0}] Saved PresentMon CSV ({1}) + sys CSV ({2})" -f (Get-Date -Format "HH:mm:ss"), (Split-Path -Leaf $pmCsv), (Split-Path -Leaf $sysCsv))
}

if (-not (Test-IsAdministrator)) {
    Write-Error @"
PresentMon ETW tracing requires an Administrator PowerShell window.
Right-click PowerShell / Windows Terminal -> 'Run as administrator', then re-run:
  .\tools\fps-impact\capture.ps1 -Tracker $Tracker -DurationSeconds $DurationSeconds -Tag $Tag -Run $Run
"@
    exit 1
}

$pmExe = Resolve-PresentMonPath -ExplicitPath $PresentMonPath
if (-not $pmExe) {
    Write-Error @"
Intel PresentMon 2.x executable was not found.
Download PresentMon CLI (PresentMon-2.x.x-x64.exe or PresentMon.exe) from:
  https://github.com/GameTechDev/PresentMon/releases
and place it in:
  $ScriptDir
or pass -PresentMonPath <path-to-PresentMon.exe>.
"@
    exit 1
}

$caps = Get-PresentMonCapabilities -ExePath $pmExe

$plan = New-Object System.Collections.Generic.List[object]
if ($Suite -eq "single") {
    if ([string]::IsNullOrWhiteSpace($Tracker)) {
        $Tracker = "cinder"
    }
    $plan.Add([pscustomobject]@{ Tracker = $Tracker; Run = $Run })
} elseif ($Suite -eq "abba-cinder") {
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run + 1 })
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run + 1 })
} elseif ($Suite -eq "vs-hdt") {
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "hdt"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "hdt"; Run = $Run + 1 })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run + 1 })
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run + 1 })
} elseif ($Suite -eq "vs-firestone") {
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "firestone"; Run = $Run })
    $plan.Add([pscustomobject]@{ Tracker = "firestone"; Run = $Run + 1 })
    $plan.Add([pscustomobject]@{ Tracker = "cinder"; Run = $Run + 1 })
    $plan.Add([pscustomobject]@{ Tracker = "baseline"; Run = $Run + 1 })
}

$stepIdx = 0
foreach ($step in $plan) {
    $stepIdx += 1
    if ($plan.Count -gt 1) {
        Write-Host ""
        Write-Host ("=== Step {0}/{1}: tracker={2}, run={3}, duration={4}s ===" -f $stepIdx, $plan.Count, $step.Tracker, $step.Run, $DurationSeconds)
        if ($step.Tracker -eq "baseline") {
            Write-Host "Ensure cinder.exe, HDT, and Firestone are all closed, with Hearthstone open."
        } elseif ($step.Tracker -eq "cinder") {
            Write-Host "Ensure ONLY cinder.exe (+ Hearthstone) is running."
        } elseif ($step.Tracker -eq "hdt") {
            Write-Host "Ensure ONLY Hearthstone Deck Tracker (+ Hearthstone) is running."
        } elseif ($step.Tracker -eq "firestone") {
            Write-Host "Ensure ONLY Firestone (+ Hearthstone) is running."
        }
        Read-Host "Press Enter when ready to start capture" | Out-Null
    }
    Invoke-SingleCapture -PmExe $pmExe -Caps $caps -ActiveTracker $step.Tracker -RunNumber $step.Run -Duration $DurationSeconds -RunTag $Tag -DestinationDir $OutDir
}

Write-Host ""
Write-Host "Done! Generate comparison report with:"
Write-Host ("  python tools\fps-impact\analyze.py `"{0}`"" -f $OutDir)
