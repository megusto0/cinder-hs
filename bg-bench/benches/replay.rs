use bg_sim_core::{
    Deathrattle, DuoScenario, DuoTeam, DuoWarband, Keyword, Minion, Scenario, Settings, Warband,
    simulate, simulate_duos,
};
use bg_state_engine::Tracker;
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use std::{env, fs, hint::black_box};

fn replay(c: &mut Criterion) {
    let Some(path) = env::var_os("BG_BENCH_POWER_LOG") else {
        eprintln!("Set BG_BENCH_POWER_LOG to benchmark a local Power.log.");
        return;
    };
    let corpus = fs::read(path).expect("read benchmark log");
    let mut group = c.benchmark_group("match_replay");
    group.throughput(Throughput::Bytes(corpus.len() as u64));
    group.bench_function("buffered_state_engine", |b| {
        b.iter(|| {
            let mut tracker = Tracker::default();
            for line in black_box(&corpus).split(|&byte| byte == b'\n') {
                tracker.ingest(line);
            }
            black_box(tracker.snapshot())
        });
    });
    group.finish();
}

fn combat(c: &mut Criterion) {
    let small: Scenario =
        serde_json::from_str(include_str!("../../examples/coin-flip.json")).unwrap();
    let settings = Settings::default();
    let mut group = c.benchmark_group("ten_thousand_trials");
    group.throughput(Throughput::Elements(u64::from(settings.iterations)));
    let warband = |heavy: bool| Warband {
        tavern_tier: 6,
        hero_health: 25,
        minions: (0..7)
            .map(|index| Minion {
                tribes: Vec::new(),
                tier: 1 + index % 5,
                attack: 12 + i32::from(index),
                health: 9 + 2 * i32::from(index),
                keywords: if index % 2 == 0 {
                    vec![Keyword::DivineShield]
                } else {
                    Vec::new()
                },
                reborn_attack: None,
                deathrattle_extra_triggers: 0,
                avenge: None,
                rally: None,
                start_of_combat: None,
                taunt_while_shielded: false,
                eternal_knight: None,
                deathrattle: heavy.then_some(Deathrattle {
                    summoned_knight: None,
                    friendly_effect: None,
                    destroy_killer: false,
                    tribes: Vec::new(),
                    tier: 1,
                    attack: 4,
                    health: 3,
                    count: 2,
                    keywords: Vec::new(),
                    friendly_attack_buff: 0,
                    summoned_deathrattle: None,
                    attack_immediately: false,
                }),
                ..Minion::default()
            })
            .collect(),
        ..Default::default()
    };
    let medium = Scenario {
        friendly: warband(false),
        opponent: warband(false),
        damage_cap: None,
    };
    let heavy = Scenario {
        friendly: warband(true),
        opponent: warband(true),
        damage_cap: None,
    };
    let chained_warband = || {
        let mut board = warband(true);
        for minion in &mut board.minions[..6] {
            minion.deathrattle.as_mut().unwrap().summoned_deathrattle =
                Some(Box::new(Deathrattle {
                    attack: 2,
                    health: 3,
                    keywords: vec![Keyword::Taunt],
                    ..Deathrattle::default()
                }));
        }
        board.minions[6].deathrattle = None;
        board.minions[6].deathrattle_extra_triggers = 2;
        board
    };
    let chained = Scenario {
        friendly: chained_warband(),
        opponent: chained_warband(),
        damage_cap: None,
    };
    for (label, scenario) in [
        ("small", small),
        ("seven_on_seven", medium),
        ("summon_heavy", heavy),
        ("chained_deathrattles", chained),
    ] {
        group.bench_function(label, |b| {
            b.iter(|| black_box(simulate(black_box(&scenario), settings).unwrap()))
        });
    }
    let team = || DuoTeam {
        effective_health: 25,
        warbands: [warband(false), warband(true)].map(|board| DuoWarband {
            blood_gem: board.blood_gem,
            undead_attack_bonus: board.undead_attack_bonus,
            tavern_tier: board.tavern_tier,
            minions: board.minions,
        }),
    };
    let duos = DuoScenario {
        friendly: team(),
        opponent: team(),
        damage_cap: Some(15),
    };
    group.bench_function("duos_four_full_warbands", |b| {
        b.iter(|| black_box(simulate_duos(black_box(&duos), settings).unwrap()))
    });
    group.finish();
}

criterion_group!(benches, replay, combat);
criterion_main!(benches);
