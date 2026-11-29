<div align="center">
  <img src="bg-overlay-ui/assets/cinder-logo-128.png" alt="cinder logo" width="84" />
  <h1>cinder</h1>
  <p>A fast, native Hearthstone Battlegrounds tracker, overlay, and combat simulator for Windows.</p>
  <p>
    <a href="#download--quick-start">Download</a> ·
    <a href="#benchmarks">Benchmarks</a> ·
    <a href="#features">Features</a>
  </p>
</div>

<img src="docs/media/cinder-hero.jpg" alt="cinder Battlegrounds tracker and match history" width="100%" />

## Order Optimizer & Tech Tester

Find your highest-winrate positioning and test tech swaps in milliseconds.

<img src="docs/media/simulator-demo.gif" alt="cinder order optimizer and test tech demo" width="100%" />

## Features

- **Instant startup, zero drag** — Launches in ~37 ms, uses ~230 MB RAM and 0.0% CPU during a match, and keeps your game's FPS intact.
- **Fast combat odds & replay** — Simulates fights in 3.8 ms median with lethal odds, damage ranges, board editor, best-order finder, and tech tester.
- **Safe by design** — Reads Hearthstone's built-in game log only. Never reads or touches game memory.
- **Built for Battlegrounds** — Live in-game odds HUD, opponent board hover, filterable minion library, match history, automatic updates from Releases, and English / Russian support.

## Benchmarks

<p align="center">
  <img src="docs/media/benchmarks.png" alt="cinder vs HDT vs Firestone Standalone benchmarks" width="880" />
</p>

<p align="center">
  <sub>Measured on the same Windows PC against Hearthstone Deck Tracker and Firestone Standalone (without Overwolf). Lower is better for startup, simulation, RAM, and CPU; higher is better for FPS.</sub>
</p>

## Download & Quick Start

1. Download `cinder-v0.1.0-beta.1-win64.zip` from **Releases**.
2. Extract the entire ZIP into a folder (keep `cinder.exe` and `assets\` together) and run `cinder.exe`.
   - Because beta builds are unsigned, Windows SmartScreen may ask for confirmation — click **More info → Run anyway**.
3. Launch Hearthstone and play. *(If you've never used a tracker before, cinder will prompt you to enable logging in one click.)*

<details>
<summary>Build from source (Windows MSVC)</summary>

Requires Rust 1.95+ (`x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, and Windows 10 SDK (`rc.exe`).

```powershell
cargo fmt --all -- --check
cargo clippy --locked -p bg-overlay-ui --all-targets -- -D warnings
cargo test --locked -p bg-overlay-ui
cargo build --release --locked -p bg-overlay-ui --bin cinder
```

Run offline demo mode without Hearthstone:

```powershell
.\target\release\cinder.exe --demo
```

Build the portable release archive (`..\artifacts\cinder-v0.1.0-beta.1-win64.zip`):

```powershell
.\package-windows.ps1
```

</details>

---

Licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-or-later`).  
Hearthstone and all related card names, mechanics, and artwork are trademarks and/or copyrights of Blizzard Entertainment, Inc. **cinder** is an unofficial fan project and is not affiliated with or endorsed by Blizzard Entertainment.
