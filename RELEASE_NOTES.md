# cinder v0.1.0-beta.1

First closed-beta Windows release of **cinder** — a native Rust Battlegrounds companion, overlay, and combat simulator.

## Install & Setup

1. Download `cinder-v0.1.0-beta.1-win64.zip` and extract the **entire archive** into a folder.
2. Run `cinder.exe` (keep `assets\` alongside `cinder.exe`).
   - Because this beta binary is unsigned, Windows SmartScreen may ask for confirmation: click **More info → Run anyway**.
3. Open **Settings → Enable logging** to update Hearthstone's `log.config`, then restart Hearthstone once if it is already open.

## Included in v0.1.0-beta.1

- Passive `Power.log` tracking and fast multi-match log attach (no `OpenProcess` / memory reading).
- Transparent multi-viewport overlay HUD (combat odds, lethal/death percentages, damage buckets, opponent hover board, counter pills, and filterable library rail).
- Match History & Interactive Combat Simulator (`Best order`, `Test tech`, `Replay worst loss`, drag-and-drop editing, and on-demand round odds calculation).
- Companion window occlusion suppression & unfocused animation skip to minimize game FPS impact.
- Built-in auto-update check and one-click portable updater backed by GitHub Releases (`megusto0/cinder-hs`, SHA-256 verified).
- Settings **Open data folder** shortcut (`%LOCALAPPDATA%\TavernTrace`), build version display, timestamped crash log (`cinder_crash.log`), and automatic WGPU backend fallback if DX12 visual init fails.

## Verification

Verify the download checksum against `cinder-v0.1.0-beta.1-win64.zip.sha256`:

```powershell
Get-FileHash .\cinder-v0.1.0-beta.1-win64.zip -Algorithm SHA256
```
