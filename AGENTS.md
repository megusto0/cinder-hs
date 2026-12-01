# `cinder` Engineering Mandate — Performance First

**Blazing-fast performance is the #1 non-negotiable priority for this repository.**
If any feature, refactor, or implementation violates the performance budgets or architecture rules below, **reject or redesign the implementation** rather than shipping a regression.

---

## Hard Performance Budgets

1. **Cold Start to First Interactive Frame:**
   - **Strong target:** **< 300 ms**
   - **Hard ceiling:** **< 500 ms**
   - `CinderApp::new` must never block on SQLite queries, large JSON deserialization, `Power.log` replay, asset `.bin` decoding, or network calls before the first frame paints.
2. **Idle & Background CPU:**
   - **0% idle CPU** on the UI thread via strictly event-driven repaints (`request_repaint` / `request_repaint_of` only on real state changes or bounded < 100 ms UI animations that settle immediately).
   - Never poll OS process lists (`CreateToolhelp32Snapshot`) at high frequency — cap process discovery to **>= 1,000 ms** intervals.
   - Background post-match work (`Order LUL`, round-odds backfill) must run on **1–2 low-priority threads** (`THREAD_PRIORITY_BELOW_NORMAL` on Windows) and must **never** execute while a Battlegrounds match is `LIVE` or while the Simulator is active.
3. **Zero UI-Thread Blocking & Zero Per-Frame Bloat:**
   - Offload SQLite reads/writes, `Power.log` parsing, image decoding, HTTP fetches, and Monte Carlo simulations onto dedicated worker threads.
   - Never deep-clone `LiveMatchState`, `Snapshot`, or `Vec<Combat>` per frame in `update()` or `show()`; gate snapshots on `state_revision` and build collections lazily only when an action button is clicked.
   - Parse large JSON files from contiguous byte slices (`serde_json::from_slice`), not unbuffered/small-chunk `from_reader`.
   - Use **O(log N)** (`binary_search_by`) or hash lookups for card metadata lookups instead of linear scans over the 5,700+ card catalog.
4. **Lean Storage & Memory Footprint:**
   - Never persist dead `SideSnapshot::logged_entities` into SQLite (`bg-storage`) or retain them on live `MatchRecord` entries.
   - Enforce strict LRU caps on GPU textures (hover cards, portraits, modifier tiles) and disk caches (`bgs_cache/`).
5. **Non-Negotiable Architecture & ToS Guardrails:**
   - Single native Rust binary `target/release/cinder.exe` — no WebView/Electron, no `tokio`, no `wasmtime` / plugin host bloat.
   - 100% passive `Power.log` tailing — **zero** `OpenProcess` or `ReadProcessMemory` anywhere in `bg-overlay-ui/src/`.
   - Keep the 6 snapshot-dependent `Partial` simulation entries in `bg-sim-core/src/support.rs` (`BG22_HERO_305p`, `BG20_HERO_282p`, `BG22_HERO_000p_Alt`, `BG23_HERO_201p`, `TB_BaconShop_HP_069`, `BG35_MagicItem_732`) strictly unpromoted.
   - Preserve pure `#000000` OLED Dark Mode / `#F6F4EF` Warm Paper Light Mode, `1px` hairlines, tabular numerals, and uncluttered layout.

---

## Mandatory Verification Gate

Any change touching startup, storage, UI rendering, asset loading, or background workers MUST pass all of the following before completion:

1. `rustfmt --edition 2024 --check` and `cargo clippy --locked` with **0 warnings** (`-D warnings`) on touched crates.
2. `cargo test --locked` passing on all touched crates.
3. Guardrail check confirming `0` occurrences of `OpenProcess|ReadProcessMemory` in `bg-overlay-ui/src/`.
4. Release build (`cargo build --release --locked -p bg-overlay-ui --bin cinder`) + cold-start timing & idle-CPU verification confirming **< 300 ms** target (**< 500 ms** hard ceiling) to `MainWindowHandle` / first interactive frame and low idle CPU. If a feature breaks these budgets, **reject or redesign it before finishing**.

---

## Workspace & Build Cache Hygiene

Cargo never auto-prunes old incremental compilation sessions, superseded crate-hash `.rlib`/test binaries, or MSVC `.pdb` files, which can easily grow `target/` past 40+ GB.

1. **Threshold:** Check `target/` periodically and prune stale build caches whenever `target/` exceeds **10 GB** or after completing a major feature/release cycle.
2. **Safe Cleanup Actions:**
   - Prune `target/debug/` (especially `target/debug/incremental/` and `target/debug/deps/`, or run `cargo clean --profile dev`) when debug artifacts grow large; they rebuild cleanly on demand.
   - Remove unlocked stale backup/legacy binaries (`target/release/cinder.exe.bak.*`, legacy `tavern-trace-*` binaries/PDBs, `target/tmp*`) and superseded staging directories in `../artifacts/` (keep the latest released `.zip` and `.sha256`).
   - If `target/release/deps/` grows large with stale hashes, prune with `cargo sweep` (if installed) or clean release deps while preserving the running binary.
3. **Safety Guardrails:**
   - When shipping or verifying a new release build, **always** gracefully close any running `cinder.exe`, replace `target/release/cinder.exe` via `cargo build --release --locked -p bg-overlay-ui --bin cinder`, and relaunch `target/release/cinder.exe`.
   - For cache cleanup without a rebuild, skip any locked `.bak.*` files rather than deleting user data.
   - **Never** delete `.git/`, user SQLite databases, tracked `assets/`, or active spec/plan documents.
