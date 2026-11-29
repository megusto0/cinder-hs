# Game FPS Impact Harness (`Baseline vs Cinder vs HDT`)

Passive, ToS-safe measurement suite implementing [GAME_FPS_IMPACT_SPEC.md](../../GAME_FPS_IMPACT_SPEC.md) using **Intel PresentMon 2.x** (ETW) and synchronized per-second CPU/RAM logging.

## 1. One-time Setup

1. Download the latest Intel **PresentMon 2.x CLI** release (`PresentMon-2.x.x-x64.exe` or `PresentMon.exe`) from `https://github.com/GameTechDev/PresentMon/releases`.
2. Drop the executable right inside this folder: `tools\fps-impact\` (or anywhere on `PATH`).
3. Close external overlays (Discord, Steam, GeForce/NVIDIA App, Xbox Game Bar, RTSS).
4. Set Hearthstone to borderless fullscreen, fixed resolution, highest FPS cap, VSync **off**.

## 2. Quick Controlled Test (60s Static / Hover)

Tests composition cost (`PresentMode`), static overlay `presents/s` (Cinder budget = **0**), and hover style-toggle stutters without Battlegrounds RNG:

Open an **Administrator PowerShell** at the repo root:

```powershell
# Baseline (neither tracker running)
.\tools\fps-impact\capture.ps1 -Tracker baseline -DurationSeconds 60 -Tag static -Run 1

# Cinder (repeat once sweeping mouse over rail/opponent panel with -Tag hover)
.\tools\fps-impact\capture.ps1 -Tracker cinder -DurationSeconds 60 -Tag static -Run 1

# HDT
.\tools\fps-impact\capture.ps1 -Tracker hdt -DurationSeconds 60 -Tag static -Run 1
```

## 3. Full Battlegrounds Comparison Suite (`Baseline vs Cinder vs HDT`)

Runs a balanced **ABC-CBA** sequence (`baseline -> cinder -> hdt -> hdt -> cinder -> baseline`), prompting you between steps so combat RNG and late-game animations average cleanly:

```powershell
.\tools\fps-impact\capture.ps1 -Suite vs-hdt -DurationSeconds 300 -Tag bg
```

Or Cinder-only ABBA (`baseline -> cinder -> cinder -> baseline`):

```powershell
.\tools\fps-impact\capture.ps1 -Suite abba-cinder -DurationSeconds 300 -Tag bg
```

## 4. Analyze & Compare Results

```powershell
python tools\fps-impact\analyze.py tools\fps-impact\runs --out tools\fps-impact\report.md
```

Key columns to compare:
- **1% Low / p99 ms / Stutters/min**: exposes combat-start simulation bursts and hover hitches even when average FPS looks flat or capped.
- **Indep Flip % / Mode Flaps/min**: checks whether an overlay forces Hearthstone out of `Hardware: Independent Flip` into `Composed: Flip` (+1 frame latency) or flaps between modes.
- **Overlay Pres/s**: confirms Cinder presents `0.00/s` when nothing changes on screen.
- **Tracker CPU & RAM**: compares core-% and working set between native Rust (`cinder.exe`) and `.NET/WPF` (`HearthstoneDeckTracker.exe`).
