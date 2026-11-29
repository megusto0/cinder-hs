//! Combat auditor: replays every saved Power.log, simulates each logged fight and reports
//! fights where the simulator never produced the real result or the real damage.
//!
//! A contradiction counts against the gate only when the fight has no unsupported effects;
//! fights with unsupported effects are listed with their count but cannot fail the gate.

use anyhow::{Context, Result};
use bg_card_db::Card;
use bg_sim_core::{Settings, observed};
use bg_state_engine::{Change, Combat, DuosCombat, EntityState, Minion, Phase, Teammate, Tracker};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

pub const DEFAULT_ITERATIONS: u32 = 2_000;
pub const SOLO_BRIER_TARGET: f64 = 0.150;
pub const DUOS_BRIER_TARGET: f64 = 0.190;
pub const OVERCONFIDENCE_GAP_LIMIT: f64 = 0.02;

#[derive(Debug, Default)]
pub struct Summary {
    pub logs: usize,
    pub fights: usize,
    pub checked: usize,
    pub agreed: usize,
    pub contradictions: usize,
    pub with_unsupported: usize,
    pub unsupported_contradictions: usize,
    pub no_result: usize,
    pub duos: usize,
    pub failed_estimates: usize,
}

impl Summary {
    pub fn passed(&self) -> bool {
        self.contradictions == 0 && self.failed_estimates == 0
    }
}

#[derive(Debug, Default, Clone)]
pub struct CalibrationBucket {
    pub count: usize,
    pub predicted_sum: f64,
    pub empirical_sum: f64,
}

#[derive(Debug, Default)]
pub struct CalibrationSummary {
    pub logs: usize,
    pub solo_checked: usize,
    pub solo_brier_sum: f64,
    pub duos_checked: usize,
    pub duos_brier_sum: f64,
    pub skipped_unsupported: usize,
    pub skipped_no_result: usize,
    pub failed_estimates: usize,
    pub buckets: [CalibrationBucket; 5],
    pub zero_probability_fights: usize,
}

impl CalibrationSummary {
    pub fn solo_brier(&self) -> Option<f64> {
        (self.solo_checked > 0).then(|| self.solo_brier_sum / self.solo_checked as f64)
    }

    pub fn duos_brier(&self) -> Option<f64> {
        (self.duos_checked > 0).then(|| self.duos_brier_sum / self.duos_checked as f64)
    }

    pub fn high_confidence_gap(&self) -> Option<f64> {
        let bucket = &self.buckets[4];
        (bucket.count > 0)
            .then(|| (bucket.predicted_sum - bucket.empirical_sum) / bucket.count as f64)
    }
}

/// Explicit input files and current or rotated Power logs below input directories.
pub fn collect_logs(inputs: &[&Path]) -> Result<Vec<PathBuf>> {
    fn walk(directory: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
        let mut entries: Vec<_> = fs::read_dir(directory)
            .with_context(|| format!("Cannot read {}", directory.display()))?
            .collect::<std::io::Result<_>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(&path, found)?;
            } else if kind.is_file()
                && path.file_name().is_some_and(|name| {
                    name.eq_ignore_ascii_case("Power.log")
                        || name.eq_ignore_ascii_case("Power_old.log")
                })
            {
                found.push(path);
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    for input in inputs {
        if input.is_dir() {
            walk(input, &mut found)?;
        } else {
            found.push(input.to_path_buf());
        }
    }
    anyhow::ensure!(
        !found.is_empty(),
        "No Power.log or Power_old.log files found"
    );
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for path in found {
        let identity = path
            .canonicalize()
            .with_context(|| format!("Cannot open {}", path.display()))?;
        if seen.insert(identity) {
            unique.push(path);
        }
    }
    Ok(unique)
}

pub fn run(cards: &[Card], logs: &[PathBuf], iterations: u32, out: &mut String) -> Result<Summary> {
    let names: HashMap<&str, &str> = cards
        .iter()
        .map(|card| (card.id.as_str(), card.name.as_str()))
        .collect();
    let settings = Settings {
        iterations,
        seed: 1,
        time_budget: None,
        precision: None,
    };
    let mut summary = Summary::default();
    // Fights blocked from the gate by each effect, to pick what to implement next.
    let mut blockers: HashMap<String, (usize, String)> = HashMap::new();
    for path in logs {
        summary.logs += 1;
        let log = BufReader::new(File::open(path).with_context(|| path.display().to_string())?);
        for recorded in bg_state_engine::replay::matches(log)? {
            for fight in &recorded.fights {
                summary.fights += 1;
                let place = format!(
                    "{} · match {} · round {} · {}",
                    path.display(),
                    recorded.match_number,
                    fight.round,
                    fight.clock
                );
                if recorded.mode.contains("DUO") {
                    summary.duos += 1;
                    continue;
                }
                let Some(real) = fight.observed_damage else {
                    summary.no_result += 1;
                    continue;
                };
                let estimate = match observed::estimate(fight, cards, settings) {
                    Ok(estimate) => estimate,
                    Err(error) => {
                        summary.failed_estimates += 1;
                        let _ = writeln!(out, "\nESTIMATE FAILED · {place}\n  {error:#}");
                        describe_fight(out, fight, &names);
                        continue;
                    }
                };
                let simulation = &estimate.simulation;
                let distribution = &simulation.damage.distribution;
                let outcome_trials: u32 = distribution
                    .iter()
                    .filter(|bin| bin.damage.signum() == real.signum())
                    .map(|bin| bin.trials)
                    .sum();
                let damage_trials = distribution
                    .iter()
                    .find(|bin| bin.damage == real)
                    .map_or(0, |bin| bin.trials);
                let unsupported = estimate.unsupported_effects.len();
                let mut seen = std::collections::HashSet::new();
                for effect in &estimate.unsupported_effects {
                    let key = format!(
                        "{} · {}",
                        effect.source.label(),
                        effect.card_id.as_deref().unwrap_or(&effect.name)
                    );
                    if seen.insert(key.clone()) {
                        let entry = blockers
                            .entry(key)
                            .or_insert_with(|| (0, format!("{}: {}", effect.name, effect.detail)));
                        entry.0 += 1;
                    }
                }
                if let Some(path) = std::env::var_os("TAVERN_TRACE_AUDIT_BLOCKERS") {
                    use std::io::Write as _;
                    let mut file = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)?;
                    let mut keys: Vec<_> = seen.iter().cloned().collect();
                    keys.sort();
                    writeln!(file, "{place}\t{}", keys.join("\t"))?;
                }
                if unsupported > 0 {
                    summary.with_unsupported += 1;
                } else {
                    summary.checked += 1;
                }
                if outcome_trials > 0 && damage_trials > 0 {
                    if unsupported == 0 {
                        summary.agreed += 1;
                    }
                    continue;
                }
                let completed = simulation.completed.max(1);
                let percent = |count: u32| f64::from(count) * 100.0 / f64::from(completed);
                let reason = if outcome_trials == 0 {
                    format!(
                        "real result {} ({real:+}) never happened in {} trials",
                        outcome_name(real),
                        simulation.completed
                    )
                } else {
                    let mut common: Vec<_> = distribution.iter().collect();
                    common.sort_by_key(|bin| std::cmp::Reverse(bin.trials));
                    let common: Vec<_> = common
                        .iter()
                        .take(5)
                        .map(|bin| format!("{:+} ({:.1}%)", bin.damage, percent(bin.trials)))
                        .collect();
                    format!(
                        "real damage {real:+} never simulated; simulated {}..{}, most often {}",
                        simulation.damage.minimum.unwrap_or_default(),
                        simulation.damage.maximum.unwrap_or_default(),
                        common.join(", ")
                    )
                };
                if unsupported > 0 {
                    summary.unsupported_contradictions += 1;
                    let _ = writeln!(
                        out,
                        "\n(not gated: {unsupported} unsupported effects) {place}\n  {reason}"
                    );
                    continue;
                }
                summary.contradictions += 1;
                let _ = writeln!(
                    out,
                    "\nCONTRADICTION · {place}\n  {reason}\n  simulated: win {:.1}% · tie {:.1}% · loss {:.1}% · {} trials{}",
                    percent(simulation.wins),
                    percent(simulation.ties),
                    percent(simulation.losses),
                    simulation.completed,
                    if simulation.indeterminate > 0 {
                        format!(" · {} stalled", simulation.indeterminate)
                    } else {
                        String::new()
                    }
                );
                describe_fight(out, fight, &names);
            }
        }
    }
    let mut blockers: Vec<_> = blockers.into_iter().collect();
    blockers.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    if !blockers.is_empty() {
        let _ = writeln!(
            out,
            "\nUnsupported effects, by fights they keep out of the gate:"
        );
        for (key, (fights, detail)) in blockers.iter().take(40) {
            let _ = writeln!(out, "  {fights:3} fights · {key} · {detail}");
        }
    }
    let _ = writeln!(
        out,
        "\n{} logs · {} fights · {} checked without unsupported effects: {} agree, {} contradictions · {} estimate failures · {} fights with unsupported effects ({} would contradict) · {} without a logged result · {} Duos skipped\nGATE: {}",
        summary.logs,
        summary.fights,
        summary.checked,
        summary.agreed,
        summary.contradictions,
        summary.failed_estimates,
        summary.with_unsupported,
        summary.unsupported_contradictions,
        summary.no_result,
        summary.duos,
        if summary.passed() { "PASS" } else { "FAIL" }
    );
    Ok(summary)
}

struct AuditRound {
    match_number: u32,
    kind: AuditRoundKind,
}

enum AuditRoundKind {
    Solo(Box<Combat>),
    Duos {
        waves: Vec<DuosCombat>,
        teammate: Option<Box<Teammate>>,
        observed_damage: Option<i16>,
    },
}

fn replay_audit_rounds(path: &Path) -> Result<Vec<AuditRound>> {
    let file = File::open(path).with_context(|| path.display().to_string())?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut tracker = Tracker::default();
    let mut line = Vec::new();
    let mut rounds_out: Vec<AuditRound> = Vec::new();
    let mut flushed_match = 0_u32;
    let mut duos_teammates: BTreeMap<u32, Teammate> = BTreeMap::new();
    let mut duos_start_ehp: BTreeMap<u32, u16> = BTreeMap::new();
    let mut duos_damage: BTreeMap<u32, i16> = BTreeMap::new();
    let mut active_duos_round: Option<u32> = None;

    let flush_match = |tracker: &Tracker,
                       flushed_match: &mut u32,
                       duos_teammates: &mut BTreeMap<u32, Teammate>,
                       duos_start_ehp: &mut BTreeMap<u32, u16>,
                       duos_damage: &mut BTreeMap<u32, i16>,
                       out: &mut Vec<AuditRound>| {
        let number = tracker.match_number();
        let has_fights = if tracker.mode().contains("DUO") {
            !tracker.duos_fights().is_empty()
        } else {
            !tracker.fights().is_empty()
        };
        if number == 0 || number == *flushed_match || !has_fights {
            return;
        }
        *flushed_match = number;
        if tracker.mode().contains("DUO") {
            let mut by_round: BTreeMap<u32, Vec<DuosCombat>> = BTreeMap::new();
            for wave in tracker.duos_fights() {
                by_round.entry(wave.round).or_default().push(wave.clone());
            }
            for (round, waves) in by_round {
                let observed_damage = waves
                    .iter()
                    .find_map(|wave| wave.combat.observed_damage)
                    .or_else(|| duos_damage.get(&round).copied());
                out.push(AuditRound {
                    match_number: number,
                    kind: AuditRoundKind::Duos {
                        waves,
                        teammate: duos_teammates.get(&round).cloned().map(Box::new),
                        observed_damage,
                    },
                });
            }
        } else {
            for fight in tracker.fights() {
                out.push(AuditRound {
                    match_number: number,
                    kind: AuditRoundKind::Solo(Box::new(fight.clone())),
                });
            }
        }
        duos_teammates.clear();
        duos_start_ehp.clear();
        duos_damage.clear();
    };

    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let bytes = line.strip_suffix(b"\n").unwrap_or(&line);
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        if bytes.windows(11).any(|window| window == b"CREATE_GAME") {
            flush_match(
                &tracker,
                &mut flushed_match,
                &mut duos_teammates,
                &mut duos_start_ehp,
                &mut duos_damage,
                &mut rounds_out,
            );
            active_duos_round = None;
        }
        let change = tracker.ingest(bytes);
        if tracker.mode().contains("DUO") {
            if change == Change::Combat
                && let Some(snapshot) = tracker.snapshot()
            {
                let round = snapshot.round;
                active_duos_round = Some(round);
                if let Some(teammate) = snapshot.teammate {
                    duos_teammates.entry(round).or_insert(teammate);
                }
                if let Some(ehp) = tracker
                    .duos_fights_for_round(round)
                    .first()
                    .and_then(|wave| {
                        if wave.friendly_is_teammate {
                            wave.combat.setup.friendly.effective_health
                        } else {
                            duos_teammates
                                .get(&round)
                                .and_then(|tm| tm.effective_health)
                                .or(wave.combat.setup.friendly.effective_health)
                        }
                    })
                {
                    duos_start_ehp.entry(round).or_insert(ehp);
                }
            } else if change == Change::Phase
                && let Some(round) = active_duos_round.take()
                && let Some(snapshot) = tracker.snapshot()
                && snapshot.phase != Phase::Combat
                && let (Some(&before), Some(after)) = (
                    duos_start_ehp.get(&round),
                    snapshot.teammate.and_then(|tm| tm.effective_health),
                )
                && before > after
                && let Ok(loss) = i16::try_from(before - after)
            {
                duos_damage.entry(round).or_insert(-loss);
            }
        }
    }
    flush_match(
        &tracker,
        &mut flushed_match,
        &mut duos_teammates,
        &mut duos_start_ehp,
        &mut duos_damage,
        &mut rounds_out,
    );
    Ok(rounds_out)
}

pub fn run_calibration(
    cards: &[Card],
    logs: &[PathBuf],
    iterations: u32,
    out: &mut String,
) -> Result<CalibrationSummary> {
    let names: HashMap<&str, &str> = cards
        .iter()
        .map(|card| (card.id.as_str(), card.name.as_str()))
        .collect();
    let settings = Settings {
        iterations,
        seed: 1,
        time_budget: None,
        precision: None,
    };
    let mut summary = CalibrationSummary::default();
    let mut impossibilities = String::new();

    for path in logs {
        summary.logs += 1;
        for round in replay_audit_rounds(path)? {
            let (is_duos, round_number, clock, real, representative, estimate) = match &round.kind {
                AuditRoundKind::Solo(fight) => {
                    let Some(real) = fight.observed_damage else {
                        summary.skipped_no_result += 1;
                        continue;
                    };
                    let est = observed::estimate(fight, cards, settings);
                    (
                        false,
                        fight.round,
                        fight.clock.as_str(),
                        real,
                        fight.as_ref(),
                        est,
                    )
                }
                AuditRoundKind::Duos {
                    waves,
                    teammate,
                    observed_damage,
                } => {
                    let Some(front) = waves.first() else {
                        continue;
                    };
                    let Some(real) = *observed_damage else {
                        summary.skipped_no_result += 1;
                        continue;
                    };
                    let est = observed::estimate_duos(waves, teammate.as_deref(), cards, settings);
                    (
                        true,
                        front.round,
                        front.combat.clock.as_str(),
                        real,
                        &front.combat,
                        est,
                    )
                }
            };
            let place = format!(
                "{} · match {} · round {} · {}",
                path.display(),
                round.match_number,
                round_number,
                clock
            );
            let estimate = match estimate {
                Ok(estimate) => estimate,
                Err(error) => {
                    summary.failed_estimates += 1;
                    let _ = writeln!(out, "ESTIMATE FAILED · {place}\n  {error:#}");
                    continue;
                }
            };
            if !estimate.unsupported_effects.is_empty() {
                summary.skipped_unsupported += 1;
                continue;
            }
            let simulation = &estimate.simulation;
            if simulation.completed == 0 {
                summary.failed_estimates += 1;
                continue;
            }
            let completed = f64::from(simulation.completed);
            let predicted =
                (f64::from(simulation.wins) + 0.5 * f64::from(simulation.ties)) / completed;
            let empirical = match real.signum() {
                1 => 1.0,
                0 => 0.5,
                _ => 0.0,
            };
            let brier = (predicted - empirical).powi(2);
            if is_duos {
                summary.duos_checked += 1;
                summary.duos_brier_sum += brier;
            } else {
                summary.solo_checked += 1;
                summary.solo_brier_sum += brier;
            }
            let bucket_index = ((predicted * 5.0).floor() as isize).clamp(0, 4) as usize;
            let bucket = &mut summary.buckets[bucket_index];
            bucket.count += 1;
            bucket.predicted_sum += predicted;
            bucket.empirical_sum += empirical;

            let outcome_trials: u32 = simulation
                .damage
                .distribution
                .iter()
                .filter(|bin| bin.damage.signum() == real.signum())
                .map(|bin| bin.trials)
                .sum();
            if outcome_trials == 0 {
                summary.zero_probability_fights += 1;
                let mode = if is_duos { "Duos" } else { "Solo" };
                let _ = writeln!(
                    impossibilities,
                    "\n0%-IMPOSSIBILITY ({mode}) · {place}\n  observed: {} ({real:+}) · predicted: win {:.1}% · tie {:.1}% · loss {:.1}% ({} trials)",
                    outcome_name(real),
                    f64::from(simulation.wins) * 100.0 / completed,
                    f64::from(simulation.ties) * 100.0 / completed,
                    f64::from(simulation.losses) * 100.0 / completed,
                    simulation.completed
                );
                describe_fight(&mut impossibilities, representative, &names);
            }
        }
    }

    let format_brier = |score: Option<f64>, count: usize, target: f64| -> String {
        match score {
            Some(value) => {
                let status = if value < target { "PASS" } else { "FAIL" };
                format!("{value:.4} (n={count}, target < {target:.3}: {status})")
            }
            None => format!("N/A (n=0, target < {target:.3}: N/A)"),
        }
    };
    let _ = writeln!(
        out,
        "Calibration Audit ({} logs · {} iterations/fight · skipped: {} unsupported, {} no result, {} failed)",
        summary.logs,
        iterations,
        summary.skipped_unsupported,
        summary.skipped_no_result,
        summary.failed_estimates
    );
    let _ = writeln!(
        out,
        "Solo Brier Score: {}",
        format_brier(
            summary.solo_brier(),
            summary.solo_checked,
            SOLO_BRIER_TARGET
        )
    );
    let _ = writeln!(
        out,
        "Duos Brier Score: {}",
        format_brier(
            summary.duos_brier(),
            summary.duos_checked,
            DUOS_BRIER_TARGET
        )
    );
    let _ = writeln!(
        out,
        "\nCalibration Table:\n| Bucket | Count | Predicted Win % | Empirical Win % | Gap (Pred - Emp) |\n| --- | ---: | ---: | ---: | ---: |"
    );
    let labels = ["0–20%", "20–40%", "40–60%", "60–80%", "80–100%"];
    for (idx, label) in labels.iter().enumerate() {
        let bucket = &summary.buckets[idx];
        if bucket.count == 0 {
            let _ = writeln!(out, "| {label} | 0 | - | - | - |");
        } else {
            let count = bucket.count as f64;
            let pred_pct = bucket.predicted_sum * 100.0 / count;
            let emp_pct = bucket.empirical_sum * 100.0 / count;
            let gap_pct = pred_pct - emp_pct;
            let flag = if idx == 4 && (gap_pct / 100.0) > OVERCONFIDENCE_GAP_LIMIT {
                " [FLAG > 2% overconfidence]"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "| {label} | {} | {pred_pct:.2}% | {emp_pct:.2}% | {gap_pct:+.2}%{flag} |",
                bucket.count
            );
        }
    }
    if let Some(gap) = summary.high_confidence_gap() {
        let status = if gap > OVERCONFIDENCE_GAP_LIMIT {
            "FLAG: overconfidence gap > 2.0%"
        } else {
            "OK"
        };
        let _ = writeln!(
            out,
            "80–100% High-Confidence Gap: {:+.2}% ({status})",
            gap * 100.0
        );
    }
    if summary.zero_probability_fights == 0 {
        let _ = writeln!(out, "\n0%-Impossibility List: none (0 fights).");
    } else {
        let _ = writeln!(
            out,
            "\n0%-Impossibility List ({} fights):",
            summary.zero_probability_fights
        );
        out.push_str(&impossibilities);
    }
    Ok(summary)
}

fn outcome_name(damage: i16) -> &'static str {
    match damage.signum() {
        1 => "win",
        -1 => "loss",
        _ => "tie",
    }
}

fn describe_fight(out: &mut String, fight: &Combat, names: &HashMap<&str, &str>) {
    let name = |id: Option<&str>| -> String {
        match id {
            Some(id) => match names.get(id) {
                Some(name) => format!("{name} [{id}]"),
                None => id.to_owned(),
            },
            None => "?".to_owned(),
        }
    };
    let entities = |list: &[EntityState]| -> String {
        if list.is_empty() {
            return "none".to_owned();
        }
        list.iter()
            .map(|entity| name(entity.card_id.as_deref()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let board = |minions: &[Minion]| -> String {
        minions
            .iter()
            .map(|minion| {
                let mut text = format!(
                    "{} {}/{}",
                    name(minion.card_id.as_deref()),
                    minion.attack.map_or("?".into(), |a| a.to_string()),
                    minion.health.map_or("?".into(), |h| h.to_string())
                );
                if !minion.keywords.is_empty() {
                    let _ = write!(text, " ({})", minion.keywords.join(" "));
                }
                text
            })
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let setup = &fight.setup;
    let _ = writeln!(
        out,
        "  first attacker: {:?} · tiers {:?}/{:?} · damage cap {:?}",
        setup.first_attacker,
        setup.friendly.tavern_tier,
        setup.opposing.tavern_tier,
        setup.damage_cap
    );
    if let Some(snapshot) = fight.snapshot.as_deref() {
        if !snapshot.anomalies.is_empty() {
            let _ = writeln!(out, "  anomalies: {}", entities(&snapshot.anomalies));
        }
        for (label, side) in [
            ("you", &snapshot.friendly),
            ("opponent", &snapshot.opposing),
        ] {
            let _ = writeln!(
                out,
                "  {label}: hero {} · hero powers {} · trinkets {} · quests {}",
                name(side.hero.as_ref().and_then(|hero| hero.card_id.as_deref())),
                entities(&side.hero_powers),
                entities(&side.trinkets),
                entities(&side.quests)
            );
        }
    } else {
        let _ = writeln!(out, "  (no combat snapshot recorded)");
    }
    let _ = writeln!(out, "  your board: {}", board(&fight.friendly));
    let _ = writeln!(out, "  opponent board: {}", board(&fight.opposing));
}
