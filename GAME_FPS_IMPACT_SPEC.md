# Game FPS Impact — Measurement Protocol and Improvement Plan

Status: **Draft** · Crates: `bg-overlay-ui` (overlay, workers), `bg-sim-core` (thread pools)
Related: `AGENTS.md` (performance mandate), `MATCH_HISTORY_SCALE_SPEC.md` (per-round saves)

---

## 1. Goal

cinder should be the tracker that **costs the game nothing measurable**, and be able to prove it with published numbers.

### Budgets (overlay on vs cinder not running)

| Metric (Hearthstone.exe) | Budget | Stretch |
|---|---|---|
| Average FPS | ≤ 1 % lower | 0 % within noise |
| 1 % low FPS | ≤ 2 % lower | ≤ 1 % |
| Frame time p99 | ≤ +0.5 ms | ≤ +0.2 ms |
| Present mode | no flapping between modes during a match | stays **Hardware: Independent Flip** while overlay visible |
| Display latency | ≤ +1 frame | ≤ +1 ms |
| Frames > 2× median attributable to cinder (§4.4) | 0 per match | 0 |

| Metric (cinder.exe) | Budget |
|---|---|
| Overlay presents/s when nothing changes | **0** |
| CPU per combat (live odds) | ≤ 60 core-ms, never all logical cores at normal priority |
| CPU at idle in a match (recruit phase, no input) | < 0.2 % of one core |

---

## 2. How the overlay works today (facts this plan builds on)

| Area | Current behaviour | Ref |
|---|---|---|
| Renderer | wgpu **DX12**, swapchain via **DirectComposition** (`DxgiFromVisual`) — the cheapest path for a transparent window | `cinder/main.rs:81-86` |
| Overlay window | Topmost, transparent, no taskbar, **sized to the entire Hearthstone client area** although it only draws the odds bar, right rail and opponent panel | `cinder/app.rs:379-394` |
| Click-through | Toggled by cursor position: entering an interactive region **removes `WS_EX_LAYERED | WS_EX_TRANSPARENT`**, leaving adds them back | `cinder/app.rs:609-633`, `windows.rs:540-547` |
| Window sync | `SetWindowPos(HWND_TOPMOST…)` only when visibility, bounds or passthrough change (already gated ✓) | `cinder/app.rs:622-633` |
| Window tracking + hotkeys | Thread loops every **60 ms** for the app's lifetime | `cinder/workers.rs:2513` |
| Live combat odds | `estimate` batches run on the **global rayon pool** (all logical cores, normal priority) | `bg-sim-core/src/lib.rs:2131-2133` (also 1720, 1877, 1923) |
| Yieldable audits | 2-thread **below-normal** rayon pool | `bg-sim-core/src/lib.rs:1748-1760, 1854` |
| Live match persistence | `save_in_progress` serialises the whole match snapshot (**1–2 MB JSON**) per round | `cinder/workers.rs:2079`, `bg-storage` |
| Main window | `with_transparent(true)` + transparent clear colour although content is opaque | `cinder/main.rs:97`, `cinder/app.rs:643-645` |

---

## 3. What can cost the game frames (ranked)

1. **Composition** — a topmost per-pixel-alpha window over the game can stop Hearthstone's frames from going straight to the screen (independent flip). DWM then composites every frame: extra copy, +1 frame latency, more stutter on weak GPUs. Full-client-size overlay maximises this.
2. **Window style changes** — removing/adding `WS_EX_LAYERED` on hover recreates the window's redirection/composition state; doing it while the user moves the mouse over the rail can cause compositor hitches.
3. **CPU contention at combat start** — live odds burst on every logical core at normal priority exactly while Hearthstone animates combat.
4. **Background spikes during combat** — 1–2 MB JSON serialisation + SQLite write per round, art fetch/decode, texture uploads.
5. **Overlay rendering** — unnecessary presents, large swapchain (full client size), texture uploads.
6. **Constant wakeups** — 60 ms polling thread (small, but measurable on laptops).
7. **Hybrid-GPU laptops** — if the overlay renders on a different adapter than Hearthstone, every overlay frame is copied across adapters.

---

## 4. Measurement protocol

### 4.1 Tools (all passive, ETW-based — no injection, ToS-safe)
- **PresentMon 2.x CLI** — per-process presents, `PresentMode`, `MsBetweenPresents`, `MsBetweenDisplayChange`, display latency, GPU busy. Captures both `Hearthstone.exe` and `cinder.exe`.
- **CapFrameX** (optional GUI over PresentMon) for charts.
- **Windows Performance Recorder / WPA** (`wpr -start GeneralProfile -start GPU`) for deep dives into a specific hitch.
- **cinder perf event log** (new, §4.4) for attributing hitches to cinder events.
- `Get-Counter '\Process(cinder)\% Processor Time'` sampled every second.

### 4.2 Test matrix

| Axis | Values |
|---|---|
| Scenario | **S0** cinder not running · **S1** cinder running, overlay disabled · **S2** overlay visible, no interaction · **S3** overlay + hovering rail/opponent panel (passthrough toggles) · **S4** combat with live odds (part of every BG run) · **S5** companion window open on a second monitor |
| Display mode | Hearthstone fullscreen (borderless) · windowed |
| Resolution | 1920×1080 · 2560×1440 |
| Hardware tier | **Low**: 4-core laptop iGPU · **Hybrid**: laptop iGPU + dGPU · **Mid/High**: desktop dGPU |
| Hearthstone FPS cap | highest available, vsync off for measurement; if capped, judge by frame-time p99, GPU busy and 1 % lows rather than average FPS |

### 4.3 Procedure
1. Same HS settings, same resolution, other overlays (Discord, Steam, GeForce, Xbox Game Bar) **off**.
2. Each run = **5 min of Battlegrounds** covering recruit and combat phases. Battlegrounds can't be replayed deterministically, so use **ABBA ordering** (S0, S2, S2, S0 …) and **≥ 3 runs per scenario**; report medians and the spread.
3. Capture:
   ```powershell
   PresentMon.exe --process_name Hearthstone.exe --process_name cinder.exe `
     --output_file fps_<scenario>_<run>.csv --timed 300 --terminate_after_timed --qpc_time
   ```
4. Run `tools/fps-impact/analyze.py` (new) → table per scenario:
   avg FPS, 1 % low, p99 frame time, share of each `PresentMode`, mode transitions per minute, display latency, cinder presents/s, cinder CPU %.
5. **Deterministic stand-in** (for fast A/B during development): `tools/fps-impact/standin` — a tiny uncapped DX12 borderless-fullscreen renderer named like a game window. Launch cinder with `--demo` overlay targeting it. This removes Battlegrounds randomness; every improvement is first validated here, then confirmed in real matches.

### 4.4 Attribution: cinder perf event log
Opt-in, zero cost when off (`CINDER_PERF_LOG=1`): append `QPC timestamp, event, duration` lines to `%LOCALAPPDATA%\TavernTrace\perf.log` for:
`overlay_present`, `overlay_style_change`, `overlay_setwindowpos`, `texture_upload(bytes)`, `sim_start/sim_end(threads, iterations)`, `db_save(bytes)`, `art_decode`, `log_batch(lines)`.
`analyze.py` joins these with PresentMon frames (same QPC clock) and flags any Hearthstone frame > 2× the rolling median that overlaps a cinder event.

---

## 5. Improvements

Each item lists expected impact, risk, and how to verify. Order = expected impact ÷ effort.

### I1 — Shrink the overlay to what it draws ⭐ biggest
- **Change:** replace the one full-client window with **one small window per element** (odds bar, right rail, opponent panel), each sized to its content and positioned relative to the game client rect. Hide a window when its element isn't shown.
- **Why:** a small surface is cheaper to blend, more likely to be promoted to a hardware overlay plane (MPO) with DirectComposition, and gives Windows the best chance to keep Hearthstone in independent flip.
- **Risk:** more windows to keep in sync on move/resize; 3 swapchains instead of 1 (each tiny).
- **Verify:** PresentMon `PresentMode` share for Hearthstone in S2 (before/after), 1 % lows, display latency.

### I2 — Never toggle window styles on hover
- **Change:** with I1, passive elements (odds bar, opponent panel) are **always** click-through (`WS_EX_TRANSPARENT | WS_EX_LAYERED` set once); interactive elements (rail) are **never** click-through but only as large as the rail. No style change on mouse move.
- **Interim (without I1):** keep styles constant and only change passthrough via the viewport command; if a style change is unavoidable, debounce it (≥ 150 ms dwell).
- **Verify:** S3 — `overlay_style_change` count = 0 per minute; no hitch spikes while hovering.

### I3 — Bound live-odds CPU
- **Change:** run live estimates in a **dedicated pool**: `threads = clamp(logical_cores / 2 − 1, 1, 4)`, **below-normal** priority (same start handler as `low_priority_pool`). Keep progressive results (preview → refine) and the time budget.
- **Why:** a 15–20 ms burst on every core at normal priority lands exactly on combat animation; on 4-core machines that can drop a frame.
- **Risk:** slightly slower time-to-final-odds on many-core CPUs (still ≪ 250 ms target).
- **Verify:** S4 1 % lows on the Low tier; `sim_start/sim_end` threads/duration in perf log; time-to-first-odds stays < 50 ms.

### I4 — Nothing heavy during combat
- **Change:**
  - Persist only the **new round** (per `MATCH_HISTORY_SCALE_SPEC.md` §5) and do it in the **recruit phase**, not at combat start.
  - Art prefetch/decode for the next opponent during recruit; no network or decode during combat.
  - Backfill/migration never while LIVE (already a mandate — verify in perf log).
- **Verify:** perf log shows no `db_save`, `art_decode` or backfill `sim_*` overlapping combat; S4 p99 frame time.

### I5 — Texture upload budget
- **Change:** cap GPU uploads to ~2 MB per overlay frame; upload portraits/tiles at displayed size (not full-res then downscaled); pre-upload the next opponent's board during recruit.
- **Verify:** `texture_upload` sizes per frame; no Hearthstone frame spike aligned with uploads.

### I6 — Zero presents when static
- **Change:** audit every overlay `request_repaint` path; hover/fade animations must stop on their own (< 100 ms, AGENTS.md).
- **Verify:** PresentMon reports **0 presents/s for cinder.exe** during idle recruit phases (S2).

### I7 — Event-driven window tracking
- **Change:** replace the 60 ms loop with `SetWinEventHook` (`EVENT_OBJECT_LOCATIONCHANGE` for the Hearthstone window, `EVENT_SYSTEM_FOREGROUND`, `EVENT_OBJECT_SHOW/HIDE`) plus a ≥ 1 s fallback poll; process discovery stays ≥ 1 s (mandate). Hotkeys via `RegisterHotKey` instead of `GetAsyncKeyState` polling.
- **Verify:** wakeups/s at idle in WPA ≈ 0; overlay still follows window moves within one frame.

### I8 — GPU adapter on hybrid laptops
- **Change:** pick the adapter Hearthstone runs on (or default to the same preference HS uses, typically high-performance); expose a hidden setting for override.
- **Verify:** Hybrid tier — compare S2 with overlay on iGPU vs dGPU; choose the default with lower Hearthstone frame-time p99.

### I9 — Opaque main window
- **Change:** companion window `with_transparent(false)` and clear colour = palette background (audit B16).
- **Why:** removes per-pixel-alpha composition for a window that is opaque anyway (matters in S5 and when it overlaps the game on the same monitor).
- **Verify:** S5 numbers; no first-paint flash.

### I10 — Avoid composition-mode flapping
- **Change:** if measurements show Hearthstone switching present mode every time the overlay shows/hides between phases, prefer keeping element windows visible-but-empty (0 presents) over hide/show, or vice versa — **decide by measurement**.
- **Verify:** mode transitions per minute = 0 during a match.

---

## 6. Deliverables

| Item | Location |
|---|---|
| Capture script (PresentMon wrapper, scenario naming, ABBA prompts) | `tools/fps-impact/capture.ps1` |
| Analyzer (CSV + perf log → markdown table) | `tools/fps-impact/analyze.py` |
| Deterministic stand-in renderer | `tools/fps-impact/standin/` (dev-only, not shipped) |
| Perf event log (`CINDER_PERF_LOG=1`) | `bg-overlay-ui` |
| Results table per release | `BENCHMARKS.md` → "Game FPS impact" |

## 7. Order of work
1. **Measure first:** perf event log + capture/analyze scripts + baseline on at least Low and Mid tiers (S0–S4).
2. **I3, I6, I4** — small, low-risk, likely visible in 1 % lows.
3. **I1 + I2** together — the structural change with the biggest expected win.
4. **I7, I9, I5** — polish and laptop wins.
5. **I8, I10** — only if measurements show a problem.

## 8. Acceptance criteria
- [ ] Baseline and after-change tables published in `BENCHMARKS.md` for Low and Mid tiers at 1080p and 1440p.
- [ ] All §1 budgets met in S2–S4 on the Mid tier; Low tier within 2× budgets.
- [ ] cinder.exe 0 presents/s when the overlay is static.
- [ ] 0 window style changes per minute while hovering overlay elements.
- [ ] No cinder heavy work (`db_save`, `art_decode`, backfill) overlapping combat in the perf log.
- [ ] AGENTS.md gate: rustfmt, clippy `-D warnings`, tests, `OpenProcess|ReadProcessMemory` = 0, release build + cold start < 300 ms.
