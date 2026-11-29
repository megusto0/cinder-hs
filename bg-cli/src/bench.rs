//! Benchmarks simulator state layout, mid/late-game throughput, and Successive Halving
//! board-order optimization.

use anyhow::Result;
use bg_sim_core::{
    Avenge, AvengeEffect, CombatEffects, Deathrattle, FriendlyDeathrattle, Keyword, Minion,
    Scenario, Settings, Tribe, Warband, compile_scenario, simulate, state_sizes,
};
use std::{
    io::Write,
    num::NonZeroU8,
    time::{Duration, Instant},
};

const THROUGHPUT_ITERATIONS: u32 = 10_000;
const OPTIMIZER_HARD_BUDGET: Duration = Duration::from_millis(2_500);
const RUNG_INITIAL_ITERATIONS: u32 = 5;
const OPTIMIZER_MIN_SURVIVORS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MinionKey {
    attack: i32,
    health: i32,
    tier: u8,
    golden: bool,
    keywords_mask: u16,
    has_deathrattle: bool,
    has_avenge: bool,
}

fn keyword_mask(keywords: &[Keyword]) -> u16 {
    keywords
        .iter()
        .fold(0_u16, |mask, keyword| mask | (1_u16 << (*keyword as u8)))
}

fn minion_key(minion: &Minion) -> MinionKey {
    MinionKey {
        attack: minion.attack,
        health: minion.health,
        tier: minion.tier,
        golden: minion.golden,
        keywords_mask: keyword_mask(&minion.keywords),
        has_deathrattle: minion.deathrattle.is_some(),
        has_avenge: minion.avenge.is_some(),
    }
}

fn unit(
    attack: i32,
    health: i32,
    tier: u8,
    tribes: Vec<Tribe>,
    keywords: Vec<Keyword>,
    deathrattle: Option<Deathrattle>,
    avenge: Option<Avenge>,
) -> Minion {
    Minion {
        attack,
        health,
        tier,
        keywords,
        tribes,
        deathrattle,
        avenge,
        ..Minion::default()
    }
}

fn token_dr(attack: i32, health: i32, tier: u8, count: u8, tribe: Tribe) -> Deathrattle {
    Deathrattle {
        attack,
        health,
        tier,
        count,
        tribes: vec![tribe],
        ..Deathrattle::default()
    }
}

fn standard_midgame_scenario() -> Scenario {
    let friendly = Warband {
        tavern_tier: 4,
        hero_health: 30,
        minions: vec![
            unit(
                18,
                14,
                3,
                vec![Tribe::Mech],
                vec![Keyword::DivineShield],
                None,
                None,
            ),
            unit(
                14,
                22,
                4,
                vec![Tribe::Dragon],
                vec![Keyword::Windfury],
                None,
                None,
            ),
            unit(
                12,
                16,
                3,
                vec![Tribe::Beast],
                vec![],
                Some(token_dr(4, 4, 2, 2, Tribe::Beast)),
                None,
            ),
            unit(
                16,
                12,
                4,
                vec![Tribe::Undead],
                vec![Keyword::Reborn],
                None,
                None,
            ),
            unit(
                10,
                24,
                3,
                vec![Tribe::Quilboar],
                vec![Keyword::Taunt],
                None,
                None,
            ),
            unit(
                9,
                11,
                3,
                vec![Tribe::Pirate],
                vec![],
                Some(token_dr(3, 3, 1, 2, Tribe::Pirate)),
                None,
            ),
        ],
        ..Warband::default()
    };
    let opponent = Warband {
        tavern_tier: 4,
        hero_health: 30,
        minions: vec![
            unit(
                16,
                18,
                4,
                vec![Tribe::Beast],
                vec![Keyword::Cleave],
                None,
                None,
            ),
            unit(
                15,
                15,
                3,
                vec![Tribe::Mech],
                vec![Keyword::DivineShield, Keyword::Taunt],
                None,
                None,
            ),
            unit(
                13,
                19,
                3,
                vec![Tribe::Undead],
                vec![Keyword::Reborn],
                Some(token_dr(5, 3, 1, 1, Tribe::Undead)),
                None,
            ),
            unit(
                17,
                12,
                4,
                vec![Tribe::Naga],
                vec![Keyword::DivineShield],
                None,
                None,
            ),
            unit(
                11,
                14,
                2,
                vec![Tribe::Beast],
                vec![],
                Some(token_dr(3, 4, 1, 2, Tribe::Beast)),
                None,
            ),
            unit(14, 15, 4, vec![Tribe::Murloc], vec![], None, None),
        ],
        ..Warband::default()
    };
    Scenario {
        friendly,
        opponent,
        damage_cap: Some(15),
    }
}

fn heavy_lategame_side() -> Warband {
    let nested_dr = Deathrattle {
        attack: 8,
        health: 8,
        tier: 3,
        count: 2,
        tribes: vec![Tribe::Undead],
        keywords: vec![Keyword::Reborn],
        summoned_deathrattle: Some(Box::new(token_dr(5, 4, 1, 2, Tribe::Undead))),
        ..Deathrattle::default()
    };
    let buff_dr = Deathrattle {
        friendly_effect: Some(FriendlyDeathrattle::BuffWarband {
            attack: 6,
            health: 6,
        }),
        ..Deathrattle::default()
    };
    let summon_beasts_dr = Deathrattle {
        attack: 12,
        health: 12,
        tier: 4,
        count: 2,
        tribes: vec![Tribe::Beast],
        keywords: vec![Keyword::Taunt],
        ..Deathrattle::default()
    };
    Warband {
        tavern_tier: 6,
        hero_health: 40,
        minions: vec![
            unit(
                64,
                58,
                6,
                vec![Tribe::Beast],
                vec![Keyword::Cleave, Keyword::DivineShield],
                None,
                None,
            ),
            unit(
                42,
                38,
                5,
                vec![Tribe::Undead],
                vec![Keyword::Reborn],
                Some(nested_dr),
                None,
            ),
            unit(
                48,
                62,
                5,
                vec![Tribe::Mech],
                vec![Keyword::DivineShield, Keyword::Taunt],
                Some(summon_beasts_dr),
                None,
            ),
            unit(
                36,
                40,
                5,
                vec![Tribe::Dragon],
                vec![Keyword::DivineShield],
                Some(buff_dr.clone()),
                None,
            ),
            unit(
                52,
                46,
                6,
                vec![Tribe::Beast],
                vec![Keyword::Windfury, Keyword::Reborn],
                Some(token_dr(16, 16, 4, 2, Tribe::Beast)),
                None,
            ),
            unit(
                28,
                44,
                4,
                vec![Tribe::Demon],
                vec![],
                Some(buff_dr),
                Some(Avenge {
                    deaths: NonZeroU8::new(3).expect("non-zero"),
                    effect: AvengeEffect::BuffSelf {
                        attack: 8,
                        health: 8,
                    },
                }),
            ),
            unit(14, 28, 5, vec![], vec![Keyword::Stealth], None, None),
        ],
        effects: CombatEffects {
            extra_deathrattle_triggers: 2,
            ..CombatEffects::default()
        },
        ..Warband::default()
    }
}

fn heavy_lategame_scenario() -> Scenario {
    Scenario {
        friendly: heavy_lategame_side(),
        opponent: heavy_lategame_side(),
        damage_cap: Some(15),
    }
}

fn deduplicated_permutations(minions: &[Minion]) -> Vec<Vec<usize>> {
    fn backtrack(
        keys: &[MinionKey],
        used: &mut [bool],
        current: &mut Vec<usize>,
        out: &mut Vec<Vec<usize>>,
    ) {
        if current.len() == keys.len() {
            out.push(current.clone());
            return;
        }
        let mut seen_at_depth: Vec<MinionKey> = Vec::with_capacity(keys.len());
        for idx in 0..keys.len() {
            if used[idx] || seen_at_depth.contains(&keys[idx]) {
                continue;
            }
            seen_at_depth.push(keys[idx]);
            used[idx] = true;
            current.push(idx);
            backtrack(keys, used, current, out);
            current.pop();
            used[idx] = false;
        }
    }
    let keys: Vec<_> = minions.iter().map(minion_key).collect();
    let mut used = vec![false; keys.len()];
    let mut current = Vec::with_capacity(keys.len());
    let mut out = Vec::new();
    backtrack(&keys, &mut used, &mut current, &mut out);
    out
}

fn bench_fixture(name: &str, scenario: &Scenario, out: &mut impl Write) -> Result<()> {
    let settings = Settings {
        iterations: THROUGHPUT_ITERATIONS,
        seed: 1,
        time_budget: None,
        precision: None,
    };
    let started = Instant::now();
    let sim = simulate(scenario, settings)?;
    let elapsed = started.elapsed();
    let elapsed_ms = elapsed.as_secs_f64() * 1_000.0;
    let ns_per_trial = elapsed.as_nanos() as f64 / f64::from(sim.completed.max(1));
    writeln!(
        out,
        "{name}: completed={} · wall={elapsed_ms:.2} ms · {ns_per_trial:.1} ns/trial (win {:.1}%, tie {:.1}%, loss {:.1}%)",
        sim.completed,
        f64::from(sim.wins) * 100.0 / f64::from(sim.completed.max(1)),
        f64::from(sim.ties) * 100.0 / f64::from(sim.completed.max(1)),
        f64::from(sim.losses) * 100.0 / f64::from(sim.completed.max(1)),
    )?;
    Ok(())
}

const OPTIMIZER_CHUNK_SIZE: usize = 1024;

fn bench_successive_halving(base: &Scenario, out: &mut impl Write) -> Result<()> {
    let base_minions = &base.friendly.minions;
    let mut candidates = deduplicated_permutations(base_minions);
    let unique_perms = candidates.len();

    let started = Instant::now();
    let compiled = compile_scenario(base)?;
    let mut rung = 0_u32;
    let mut rung_iterations = RUNG_INITIAL_ITERATIONS;
    let mut total_fights = 0_u64;
    let mut best_score = 0.0_f64;
    let mut best_order: Vec<usize> = candidates.first().cloned().unwrap_or_default();

    while !candidates.is_empty() && started.elapsed() < OPTIMIZER_HARD_BUDGET {
        rung += 1;
        let mut scored: Vec<(f64, Vec<usize>)> = Vec::with_capacity(candidates.len());
        for chunk in candidates.chunks(OPTIMIZER_CHUNK_SIZE) {
            if started.elapsed() >= OPTIMIZER_HARD_BUDGET {
                break;
            }
            let evals =
                compiled.eval_friendly_permutations_par(chunk, rung_iterations, u64::from(rung));
            for (perm, eval) in chunk.iter().zip(evals) {
                total_fights += u64::from(eval.completed);
                let completed = f64::from(eval.completed.max(1));
                let win_eq = (f64::from(eval.wins) + 0.5 * f64::from(eval.ties)) / completed;
                scored.push((win_eq, perm.clone()));
            }
        }
        if scored.is_empty() {
            break;
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        best_score = scored[0].0;
        best_order = scored[0].1.clone();
        if candidates.len() <= OPTIMIZER_MIN_SURVIVORS || started.elapsed() >= OPTIMIZER_HARD_BUDGET
        {
            break;
        }
        let keep = candidates.len().div_ceil(2).max(OPTIMIZER_MIN_SURVIVORS);
        candidates = scored
            .into_iter()
            .take(keep)
            .map(|(_, perm)| perm)
            .collect();
        rung_iterations = rung_iterations.saturating_mul(2);
    }

    let elapsed = started.elapsed();
    let elapsed_ms = elapsed.as_secs_f64() * 1_000.0;
    let ns_per_trial = elapsed.as_nanos() as f64 / total_fights.max(1) as f64;
    let budget_hit = elapsed >= OPTIMIZER_HARD_BUDGET;
    writeln!(
        out,
        "Successive Halving optimizer: unique_perms={unique_perms} · rungs={rung} · fights={total_fights} · wall={elapsed_ms:.2} ms (budget 2500.00 ms, capped={budget_hit}) · {ns_per_trial:.1} ns/trial · best_equity={:.1}% order={best_order:?}",
        best_score * 100.0
    )?;
    Ok(())
}

pub fn run(out: &mut impl Write) -> Result<()> {
    let sizes = state_sizes();
    writeln!(
        out,
        "State sizes (bytes): fight_state={} · board={} · unit={} · minion={}",
        sizes.fight_state, sizes.board, sizes.unit, sizes.minion
    )?;

    let midgame = standard_midgame_scenario();
    bench_fixture("Standard mid-game (6v6, 10k sims)", &midgame, out)?;

    let lategame = heavy_lategame_scenario();
    bench_fixture(
        "Heavy late-game DR/Titus/Reborn (7v7, 10k sims)",
        &lategame,
        out,
    )?;

    bench_successive_halving(&lategame, out)?;
    Ok(())
}
