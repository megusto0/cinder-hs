use serde_json::Value;
use std::{io::Write, process::Command};

const FIGHT: &str = include_str!("../../examples/combat-demo.log");

fn audit(log: &str) -> Value {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(log.as_bytes()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tavern-trace-bg"))
        .arg("verify-combat")
        .arg(file.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn audit_distinguishes_an_unobserved_result_from_a_damage_mismatch() {
    let matched = audit(FIGHT);
    assert_eq!(matched["rounds"][0]["result"]["status"], "compared");
    assert_eq!(matched["matching_damage"], 1);
    let comparison = &matched["rounds"][0]["result"]["comparison"];
    assert_eq!(comparison["damage_trial_count"], 1);
    assert_eq!(comparison["damage_trial_fraction"], 1.0);

    let unmatched =
        audit(&FIGHT.replace("Entity=11 tag=ARMOR value=1", "Entity=11 tag=ARMOR value=2"));
    assert_eq!(unmatched["rounds"][0]["result"]["status"], "compared");
    assert_eq!(unmatched["compared"], 1);
    assert_eq!(unmatched["matching_damage"], 0);
    let comparison = &unmatched["rounds"][0]["result"]["comparison"];
    assert_eq!(comparison["outcome_trial_fraction"], 1.0);
    assert_eq!(comparison["damage_trial_count"], 0);
    assert_eq!(comparison["damage_trial_fraction"], 0.0);

    let unobserved =
        audit(&FIGHT.replace("Entity=11 tag=ARMOR value=1", "Entity=11 tag=ARMOR value=6"));
    assert_eq!(
        unobserved["rounds"][0]["result"]["status"],
        "no_observed_damage"
    );
    assert_eq!(unobserved["compared"], 0);

    let stalled = audit(
        &FIGHT
            .replace("tag=ATK value=7", "tag=ATK value=0")
            .replace("tag=ATK value=2", "tag=ATK value=0"),
    );
    assert_eq!(
        stalled["rounds"][0]["result"]["status"],
        "no_resolved_trials"
    );
    assert_eq!(stalled["compared"], 0);

    let unavailable = audit(&FIGHT.replace("tag=TECH_LEVEL value=4", "tag=TECH_LEVEL value=0"));
    assert_eq!(
        unavailable["rounds"][0]["result"]["status"],
        "estimate_unavailable"
    );
    assert_eq!(unavailable["estimated"], 0);
}

#[test]
fn replay_reports_the_frequency_of_observed_damage_in_mixed_trials() {
    let result = audit(include_str!(
        "../../bg-sim-core/tests/corpus/leeroy-late-board.log"
    ));
    let comparison = &result["rounds"][0]["result"]["comparison"];
    let exact = comparison["damage_trial_fraction"].as_f64().unwrap();
    let outcome = comparison["outcome_trial_fraction"].as_f64().unwrap();
    assert!(exact > 0.0 && exact < 1.0);
    assert!(outcome >= exact && outcome <= 1.0);
}

/// The packaged fight with real card IDs that have no combat text, so nothing is unsupported.
fn plain_fight() -> String {
    FIGHT
        .replace("DEMO_FRIENDLY_HERO", "TB_BaconShop_HERO_01")
        .replace("DEMO_OPPONENT_HERO", "TB_BaconShop_HERO_02")
        .replace("DEMO_FRIENDLY_MINION", "BG22_001t2")
        .replace("DEMO_OPPONENT_MINION", "BG22_HERO_305t")
}

const PLAIN_CARDS: &str = r#"[
 {"id":"TB_BaconShop_HERO_01","dbfId":1,"name":"Edwin VanCleef","type":"HERO","set":"BATTLEGROUNDS"},
 {"id":"TB_BaconShop_HERO_02","dbfId":2,"name":"Galakrond","type":"HERO","set":"BATTLEGROUNDS"},
 {"id":"BG22_001t2","dbfId":3,"name":"Devilsaur","type":"MINION","set":"BATTLEGROUNDS","techLevel":4,"attack":7,"health":4},
 {"id":"BG22_HERO_305t","dbfId":4,"name":"Onyxian Whelp","type":"MINION","set":"BATTLEGROUNDS","techLevel":2,"attack":2,"health":3}
]"#;

fn gate(logs: &[String]) -> (bool, String) {
    let directory = tempfile::tempdir().unwrap();
    let cards = directory.path().join("cards.json");
    std::fs::write(&cards, PLAIN_CARDS).unwrap();
    // Logs sit in session folders, as Hearthstone writes them.
    for (index, log) in logs.iter().enumerate() {
        let session = directory.path().join(format!("Hearthstone_{index}"));
        std::fs::create_dir(&session).unwrap();
        let filename = if index == 0 {
            "Power.log"
        } else {
            "Power_old.log"
        };
        std::fs::write(session.join(filename), log).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_tavern-trace-bg"))
        .arg("audit-combat")
        .arg(&cards)
        .arg(directory.path())
        .arg(directory.path().join("Hearthstone_0/Power.log"))
        .args(["--iterations", "1000"])
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

#[test]
fn auditor_gate_passes_matching_fights_and_fails_on_a_contradiction() {
    let (passed, report) = gate(&[plain_fight()]);
    assert!(passed, "{report}");
    assert!(report.contains("1 checked without unsupported effects: 1 agree, 0 contradictions"));
    assert!(report.contains("GATE: PASS"));

    // One more point of armor means the logged damage was 4, which the board cannot deal.
    let wrong = plain_fight().replace("Entity=11 tag=ARMOR value=1", "Entity=11 tag=ARMOR value=2");
    let (passed, report) = gate(&[plain_fight(), wrong]);
    assert!(!passed, "{report}");
    assert!(report.contains("CONTRADICTION"), "{report}");
    assert!(
        report.contains("real damage +4 never simulated"),
        "{report}"
    );
    // The failing fight is printed with its heroes and boards.
    assert!(
        report.contains("Edwin VanCleef [TB_BaconShop_HERO_01]"),
        "{report}"
    );
    assert!(report.contains("Devilsaur [BG22_001t2] 7/4"), "{report}");
    assert!(report.contains("GATE: FAIL"));
}

#[test]
fn auditor_does_not_gate_fights_with_unsupported_effects() {
    // Eternal Knight has combat text the simulator does not model from this log.
    let unsupported = plain_fight()
        .replace("Entity=11 tag=ARMOR value=1", "Entity=11 tag=ARMOR value=2")
        .replace("BG22_001t2", "BG25_008");
    let (passed, report) = gate(&[unsupported]);
    assert!(passed, "{report}");
    assert!(
        report.contains("0 checked without unsupported effects"),
        "{report}"
    );
    assert!(report.contains("(not gated:"), "{report}");
}
