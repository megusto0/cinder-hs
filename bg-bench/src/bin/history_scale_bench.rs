use anyhow::{Context, Result};
use bg_state_engine::{Combat, CombatSetup, Fighter, Minion, Phase, Snapshot};
use bg_storage::Store;
use rusqlite::{Connection, OpenFlags, params};
use std::{
    collections::BTreeMap,
    env, fs,
    hint::black_box,
    path::{Path, PathBuf},
    time::Instant,
};

#[cfg(windows)]
fn process_working_set_bytes() -> u64 {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(
            process: isize,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let mut pmc = std::mem::MaybeUninit::<ProcessMemoryCounters>::zeroed();
    let cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    unsafe {
        (*pmc.as_mut_ptr()).cb = cb;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), pmc.as_mut_ptr(), cb) != 0 {
            return pmc.assume_init().working_set_size as u64;
        }
    }
    0
}

#[cfg(not(windows))]
fn process_working_set_bytes() -> u64 {
    0
}

fn default_source_db() -> Option<PathBuf> {
    if let Some(p) = env::var_os("BG_BENCH_SOURCE_DB") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    env::var_os("LOCALAPPDATA")
        .map(|p| {
            PathBuf::from(p)
                .join("TavernTrace")
                .join("cinder_matches.sqlite3")
        })
        .filter(|p| p.is_file())
}

fn load_seed_snapshots(source_db: Option<&Path>) -> Result<Vec<Snapshot>> {
    if let Some(path) = source_db {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("open read-only seed DB {}", path.display()))?;
        let mut stmt = conn.prepare(
            "SELECT snapshot FROM matches WHERE length(snapshot) > 0 ORDER BY id DESC LIMIT 12",
        )?;
        let mut out = Vec::new();
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            if let Ok(doc) = row
                && let Ok(snap) = serde_json::from_str::<Snapshot>(&doc)
            {
                out.push(snap);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
        // Fallback if source DB is already migrated to v7: load via Store::load.
        drop(stmt);
        drop(conn);
        let store = Store::open(path)?;
        let summaries = store.latest(12)?;
        for s in summaries {
            if let Ok(snap) = store.load(s.id) {
                out.push(snap);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }

    // Fallback synthetic 12-round match fixture.
    let make_minion = |pos: u8, id: &str| Minion {
        entity_id: u32::from(pos) * 10,
        card_id: Some(id.to_owned()),
        position: pos,
        attack: Some(24),
        health: Some(30),
        keywords: vec!["DIVINE_SHIELD".to_owned()],
        golden: Some(pos.is_multiple_of(3)),
        tavern_tier: Some(4),
        enchantments: Vec::new(),
    };
    let fights = (1..=12)
        .map(|round| Combat {
            round,
            clock: format!("12:{:02}:00.0", round * 2),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("TB_BaconShop_HERO_01".to_owned()),
            observed_ghost: Some(false),
            friendly: (1..=7).map(|p| make_minion(p, "BG26_817")).collect(),
            opposing: (1..=7).map(|p| make_minion(p, "BGS_119")).collect(),
            setup: CombatSetup {
                friendly: Fighter {
                    tavern_tier: Some(4),
                    effective_health: Some(35),
                    ..Fighter::default()
                },
                opposing: Fighter {
                    tavern_tier: Some(4),
                    effective_health: Some(28),
                    ..Fighter::default()
                },
                ..CombatSetup::default()
            },
            observed_damage: Some(if round % 2 == 0 { 6 } else { -4 }),
            snapshot: None,
            start: None,
            combat_resolved: true,
            lookahead_revision: 0,
        })
        .collect();
    Ok(vec![Snapshot {
        match_number: 1,
        mode: "GT_BATTLEGROUNDS".to_owned(),
        phase: Phase::GameOver,
        round: 12,
        local_seat: Some(1),
        local_hero: Some("TB_BaconShop_HERO_18".to_owned()),
        teammate: None,
        observed_placement: Some(2),
        next_opponent_seat: None,
        reported_timeout_seconds: None,
        recruit_timer: None,
        phase_clock_ms: None,
        friendly: (1..=7).map(|p| make_minion(p, "BG26_817")).collect(),
        lobby_heroes: Vec::new(),
        fights,
        triples: Vec::new(),
        upgrades: Vec::new(),
        actions: Vec::new(),
        scaling: BTreeMap::new(),
        hs_build: 237_001,
        season_tag: "BG37".to_owned(),
        active_mechanic: "timewarps".to_owned(),
        decisions: Vec::new(),
        modifiers: Vec::new(),
        active_tribes: vec!["PIRATE".to_owned(), "DRAGON".to_owned()],
        tier7_active: false,
        visual_phase: None,
        game_seed: None,
    }])
}

fn cleanup_db(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(format!("{}-wal", path.display()));
    let _ = fs::remove_file(format!("{}-shm", path.display()));
}

fn db_total_bytes(path: &Path) -> u64 {
    let main = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let wal = fs::metadata(format!("{}-wal", path.display()))
        .map(|m| m.len())
        .unwrap_or(0);
    main + wal
}

fn generate_synthetic_db(path: &Path, count: usize, seeds: &[Snapshot]) -> Result<()> {
    cleanup_db(path);
    let store = Store::open(path)?;
    let first_log = PathBuf::from("Hearthstone_2026_11_27_00_00_00/Power.log");
    // Prime with real Store::save once for exact DDL, then replicate rapidly via prepared SQL + PRAGMA synchronous=OFF for fast bench generation.
    let mut seed_payloads: Vec<(Snapshot, String)> = Vec::with_capacity(seeds.len());
    for s in seeds {
        let mut copy = s.clone();
        copy.phase = Phase::GameOver;
        if copy.match_number == 0 {
            copy.match_number = 1;
        }
        let json = serde_json::to_string(&copy)?;
        seed_payloads.push((copy, json));
    }
    let _ = first_log;
    drop(store);

    let mut conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA synchronous = OFF; PRAGMA journal_mode = WAL;")?;
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO matches (
                session, match_number, imported_at, mode, rounds, hero_card, placement,
                hs_build, season_tag, active_mechanic, snapshot
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?;
        let base_ts: i64 = 1_795_000_000;
        for i in 0..count {
            let (snap, json) = &seed_payloads[i % seed_payloads.len()];
            let session = format!("bench_session_{}", i / 50);
            let match_num = ((i % 50) + 1) as u32;
            let imported_at = base_ts + (i as i64) * 1200;
            let placement = Some(((i % 8) + 1) as u8);
            stmt.execute(params![
                session,
                match_num,
                imported_at,
                snap.mode,
                snap.round,
                snap.local_hero,
                placement,
                snap.hs_build,
                snap.season_tag,
                snap.active_mechanic,
                json,
            ])?;
        }
    }
    tx.commit()?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}

fn run_baseline(counts: &[usize], seeds: &[Snapshot]) -> Result<()> {
    println!("=== BASELINE (v6 load_full_matches) ===");
    for &n in counts {
        let db_path = env::temp_dir().join(format!(
            "cinder_bench_baseline_{n}_{}.sqlite3",
            std::process::id()
        ));
        generate_synthetic_db(&db_path, n, seeds)?;
        let disk_bytes = db_total_bytes(&db_path);
        let kb_per_match = disk_bytes as f64 / 1024.0 / n as f64;

        let store = Store::open(&db_path)?;

        let ws_before = process_working_set_bytes();
        let t0 = Instant::now();
        let cap500 = store.load_full_matches(500)?;
        let load500_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ws_after_500 = process_working_set_bytes();

        let t1 = Instant::now();
        let search_hits_500 = cap500
            .iter()
            .filter(|m| {
                m.summary
                    .hero_card
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("hero")
            })
            .count();
        let search500_ms = t1.elapsed().as_secs_f64() * 1000.0;
        drop(cap500);

        let t2 = Instant::now();
        let all = store.load_full_matches(n as u32)?;
        let load_all_ms = t2.elapsed().as_secs_f64() * 1000.0;
        let ws_after_all = process_working_set_bytes();
        black_box(search_hits_500);
        black_box(&all);
        drop(all);

        let mut new_snap = seeds[0].clone();
        new_snap.phase = Phase::GameOver;
        new_snap.match_number = 9999;
        let save_log = PathBuf::from("Hearthstone_2026_11_27_99_00_00/Power.log");
        let t_save = Instant::now();
        let _ = store.save(&save_log, &new_snap)?;
        let save_ms = t_save.elapsed().as_secs_f64() * 1000.0;

        println!(
            "n={n:5} | disk={:7.2} MB ({kb_per_match:6.1} KB/match) | load(500)={load500_ms:8.1} ms (dWS={:6.1} MB) | load(all)={load_all_ms:8.1} ms (dWS={:6.1} MB) | search_scan(500)={search500_ms:5.2} ms | save()={save_ms:6.2} ms",
            disk_bytes as f64 / (1024.0 * 1024.0),
            ws_after_500.saturating_sub(ws_before) as f64 / (1024.0 * 1024.0),
            ws_after_all.saturating_sub(ws_before) as f64 / (1024.0 * 1024.0),
        );

        drop(store);
        cleanup_db(&db_path);
    }
    Ok(())
}

fn generate_synthetic_v7_db(path: &Path, count: usize, seeds: &[Snapshot]) -> Result<()> {
    cleanup_db(path);
    let seed_count = seeds.len().max(1);
    let store = Store::open(path)?;
    let mut seed_ids = Vec::with_capacity(seed_count);
    for (idx, seed) in seeds.iter().enumerate() {
        let mut s = seed.clone();
        s.phase = Phase::GameOver;
        s.match_number = (idx + 1) as u32;
        s.observed_placement = Some(((idx % 8) + 1) as u8);
        let log = PathBuf::from(format!("Hearthstone_2026_11_27_00_00_{idx:02}/Power.log"));
        seed_ids.push(store.save(&log, &s)?);
    }
    drop(store);

    if count <= seed_count {
        return Ok(());
    }

    let mut conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA synchronous = OFF; PRAGMA journal_mode = WAL; PRAGMA foreign_keys = OFF;",
    )?;

    struct SeedRoundRow {
        round: u32,
        opponent_hero: Option<String>,
        opponent_seat: Option<u8>,
        ghost: i32,
        friendly_tier: u8,
        opponent_tier: u8,
        friendly_hp: u16,
        opponent_hp: u16,
        actual_damage: Option<i16>,
        friendly_board_json: String,
        opponent_board_json: String,
    }

    // Cache pre-serialized seed rows in RAM for fast cloning into 500 / 2,000 / 10,000 matches.
    struct SeedRow {
        mode: String,
        rounds: u32,
        hero_card: Option<String>,
        hs_build: u32,
        season_tag: String,
        active_mechanic: String,
        duration_secs: Option<u32>,
        final_board_json: Option<String>,
        friendly_mods_json: Option<String>,
        active_tribes_json: Option<String>,
        rounds_rows: Vec<SeedRoundRow>,
        combats_rows: Vec<(u32, i32, Vec<u8>)>,
        doc_row: Option<(i32, Vec<u8>)>,
    }

    let mut cached_seeds = Vec::with_capacity(seed_ids.len());
    for id in seed_ids {
        let (
            mode,
            rounds,
            hero_card,
            hs_build,
            season_tag,
            active_mechanic,
            duration_secs,
            final_board_json,
            friendly_mods_json,
            active_tribes_json,
        ) = conn.query_row(
            "SELECT mode, rounds, hero_card, hs_build, season_tag, active_mechanic,
                    duration_secs, final_board_json, friendly_mods_json, active_tribes_json
             FROM matches WHERE id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )?;
        let rounds_rows = {
            let mut st = conn.prepare(
                "SELECT round, opponent_hero, opponent_seat, ghost, friendly_tier, opponent_tier,
                        friendly_hp, opponent_hp, actual_damage, friendly_board_json, opponent_board_json
                 FROM match_rounds WHERE match_id = ?1",
            )?;
            let mapped = st.query_map(params![id], |r| {
                Ok(SeedRoundRow {
                    round: r.get(0)?,
                    opponent_hero: r.get(1)?,
                    opponent_seat: r.get(2)?,
                    ghost: r.get(3)?,
                    friendly_tier: r.get(4)?,
                    opponent_tier: r.get(5)?,
                    friendly_hp: r.get(6)?,
                    opponent_hp: r.get(7)?,
                    actual_damage: r.get(8)?,
                    friendly_board_json: r.get(9)?,
                    opponent_board_json: r.get(10)?,
                })
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let combats_rows = {
            let mut st = conn
                .prepare("SELECT round, codec, payload FROM match_combats WHERE match_id = ?1")?;
            let mapped = st.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let doc_row = conn
            .query_row(
                "SELECT codec, payload FROM match_docs WHERE match_id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        cached_seeds.push(SeedRow {
            mode,
            rounds,
            hero_card,
            hs_build,
            season_tag,
            active_mechanic,
            duration_secs,
            final_board_json,
            friendly_mods_json,
            active_tribes_json,
            rounds_rows,
            combats_rows,
            doc_row,
        });
    }

    let tx = conn.transaction()?;
    {
        let mut ins_m = tx.prepare(
            "INSERT INTO matches (
                session, match_number, imported_at, mode, rounds, hero_card, placement,
                hs_build, season_tag, active_mechanic, snapshot,
                duration_secs, final_board_json, friendly_mods_json, active_tribes_json, v7
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, '', ?11, ?12, ?13, ?14, 1)",
        )?;
        let mut ins_r = tx.prepare(
            "INSERT INTO match_rounds (
                match_id, round, opponent_hero, opponent_seat, ghost, friendly_tier, opponent_tier,
                friendly_hp, opponent_hp, actual_damage, friendly_board_json, opponent_board_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        let mut ins_c = tx.prepare(
            "INSERT INTO match_combats (match_id, round, codec, payload) VALUES (?1, ?2, ?3, ?4)",
        )?;
        let mut ins_d =
            tx.prepare("INSERT INTO match_docs (match_id, codec, payload) VALUES (?1, ?2, ?3)")?;

        let base_ts: i64 = 1_795_000_000;
        for i in seed_count..count {
            let sr = &cached_seeds[i % cached_seeds.len()];
            let session = format!("bench_v7_session_{}", i / 50);
            let match_num = ((i % 50) + 1) as u32;
            let imported_at = base_ts + (i as i64) * 1200;
            let placement = Some(((i % 8) + 1) as u8);
            ins_m.execute(params![
                session,
                match_num,
                imported_at,
                sr.mode,
                sr.rounds,
                sr.hero_card,
                placement,
                sr.hs_build,
                sr.season_tag,
                sr.active_mechanic,
                sr.duration_secs,
                sr.final_board_json,
                sr.friendly_mods_json,
                sr.active_tribes_json,
            ])?;
            let new_id = tx.last_insert_rowid();
            for rr in &sr.rounds_rows {
                ins_r.execute(params![
                    new_id,
                    rr.round,
                    rr.opponent_hero,
                    rr.opponent_seat,
                    rr.ghost,
                    rr.friendly_tier,
                    rr.opponent_tier,
                    rr.friendly_hp,
                    rr.opponent_hp,
                    rr.actual_damage,
                    rr.friendly_board_json,
                    rr.opponent_board_json,
                ])?;
            }
            for cr in &sr.combats_rows {
                ins_c.execute(params![new_id, cr.0, cr.1, cr.2])?;
            }
            if let Some((codec, payload)) = &sr.doc_row {
                ins_d.execute(params![new_id, codec, payload])?;
            }
        }
    }
    tx.commit()?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}

fn run_v7(counts: &[usize], seeds: &[Snapshot]) -> Result<()> {
    println!("=== V7 (tiered summaries + deflated combats) ===");
    for &n in counts {
        let db_path = env::temp_dir().join(format!(
            "cinder_bench_v7_{n}_{}.sqlite3",
            std::process::id()
        ));
        generate_synthetic_v7_db(&db_path, n, seeds)?;
        let disk_bytes = db_total_bytes(&db_path);
        let kb_per_match = disk_bytes as f64 / 1024.0 / n as f64;

        let store = Store::open(&db_path)?;

        let ws_before = process_working_set_bytes();
        let t0 = Instant::now();
        let summaries = store.load_summaries()?;
        let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ws_after = process_working_set_bytes();
        assert_eq!(summaries.len(), n);

        // Precompute lightweight search haystacks as the UI does once at load.
        let haystacks: Vec<String> = summaries
            .iter()
            .map(|s| {
                format!(
                    "{}\n{}\n{}",
                    s.hero_card.as_deref().unwrap_or("").to_lowercase(),
                    s.season_tag.to_lowercase(),
                    s.active_mechanic.to_lowercase()
                )
            })
            .collect();
        let t_search = Instant::now();
        let search_hits = haystacks.iter().filter(|h| h.contains("hero")).count();
        let search_ms = t_search.elapsed().as_secs_f64() * 1000.0;
        black_box(search_hits);

        let sample_id = summaries[0].id;
        let t_detail = Instant::now();
        let detail = store.load_match_detail(sample_id)?.expect("detail present");
        let detail_ms = t_detail.elapsed().as_secs_f64() * 1000.0;

        let mid_round = detail.rounds.last().map(|r| r.round).unwrap_or(1);
        let t_combat = Instant::now();
        let combat = store.load_combat(sample_id, mid_round)?;
        let combat_ms = t_combat.elapsed().as_secs_f64() * 1000.0;
        black_box((detail, combat));

        let mut in_prog = seeds[0].clone();
        in_prog.phase = Phase::Recruit;
        in_prog.observed_placement = None;
        in_prog.match_number = 9999;
        if in_prog.fights.len() > 1 {
            in_prog.fights.pop();
        }
        let save_log = PathBuf::from("Hearthstone_2026_11_27_99_00_00/Power.log");
        let _ = store.save_in_progress(&save_log, &in_prog)?;

        let mut new_snap = seeds[0].clone();
        new_snap.phase = Phase::GameOver;
        new_snap.match_number = 9999;
        let t_save = Instant::now();
        let new_id = store.save(&save_log, &new_snap)?;
        let save_ms = t_save.elapsed().as_secs_f64() * 1000.0;

        let t_refresh = Instant::now();
        let saved_row = store.load_summary(new_id)?;
        let refresh_ms = t_refresh.elapsed().as_secs_f64() * 1000.0;
        black_box(saved_row);

        println!(
            "n={n:5} | disk={:7.2} MB ({kb_per_match:5.1} KB/match) | load_summaries={load_ms:6.2} ms (dWS={:5.1} MB) | search_scan={search_ms:5.3} ms | gameover_save={save_ms:5.2} ms | ui_refresh={refresh_ms:5.3} ms | detail={detail_ms:5.2} ms | combat={combat_ms:5.2} ms",
            disk_bytes as f64 / (1024.0 * 1024.0),
            ws_after.saturating_sub(ws_before) as f64 / (1024.0 * 1024.0),
        );

        drop(summaries);
        drop(haystacks);
        drop(store);
        cleanup_db(&db_path);
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let mode = args
        .windows(2)
        .find(|w| w[0] == "--mode")
        .map(|w| w[1].as_str())
        .unwrap_or("baseline");

    let source = default_source_db();
    let seeds = load_seed_snapshots(source.as_deref())?;
    println!(
        "Loaded {} seed match(es) (rounds: {:?}) from {:?}",
        seeds.len(),
        seeds.iter().map(|s| s.fights.len()).collect::<Vec<_>>(),
        source
    );

    let baseline_counts = [500_usize, 2_000];
    let v7_counts = [500_usize, 2_000, 10_000];
    match mode {
        "baseline" => run_baseline(&baseline_counts, &seeds)?,
        "v7" => run_v7(&v7_counts, &seeds)?,
        other => anyhow::bail!("Unknown --mode {other}"),
    }
    Ok(())
}
