use bg_plugin_host::{EventKind, MatchPhase, Observation, PluginHost};

const GUEST_TEMPLATE: &str = r#"
(component
    __IMPORT__
    (type $phase (enum "lobby" "hero-select" "recruit" "combat" "game-over"))
    (export $match-phase "match-phase" (type $phase))
    (type $kind (enum "match-start" "phase-change" "shop-update" "combat-observed"
        "opponent-seen" "opponent-triple" "match-end" "action-submitted"))
    (export $event-kind "event-kind" (type $kind))
    (type $observation (record
        (field "kind" $event-kind)
        (field "match-number" u32)
        (field "round" u32)
        (field "friendly-minions" u8)
        (field "action-count" u32)
        (field "phase" $match-phase)))
    (export $observation-type "observation" (type $observation))
    (type $badge (record (field "label" string) (field "value" u32)))
    (export $badge-type "badge" (type $badge))
    (type $callback (func (param "event" $observation-type) (result (list $badge-type))))
    (core module $guest
        (memory (export "memory") __PAGES__)
        (data (i32.const 0) "\08\00\00\00\01\00\00\00\20\00\00\00\07\00\00\00")
        (data (i32.const 32) "Actions")
        (func (export "on-event") (param i32 i32 i32 i32 i32 i32) (result i32)
            __BODY__
            (i32.store (i32.const 16) (local.get 4))
            (i32.const 0)
        )
    )
    (core instance $instance (instantiate $guest))
    (alias core export $instance "memory" (core memory $memory))
    (alias core export $instance "on-event" (core func $render))
    (func $on-event (type $callback) (canon lift (core func $render) (memory $memory)))
    (export "on-event" (func $on-event))
)
"#;

fn wasm(pages: u32, import: &str, body: &str) -> Vec<u8> {
    wat::parse_str(
        GUEST_TEMPLATE
            .replace("__PAGES__", &pages.to_string())
            .replace("__IMPORT__", import)
            .replace("__BODY__", body),
    )
    .unwrap()
}

fn event() -> Observation {
    Observation {
        kind: EventKind::ShopUpdate,
        match_number: 1,
        round: 4,
        friendly_minions: 7,
        action_count: 62,
        phase: MatchPhase::Recruit,
    }
}

#[test]
fn accepts_a_bounded_typed_badge() {
    let host = PluginHost::new().unwrap();
    let mut plugin = host.load(&wasm(1, "", "")).unwrap();
    let badges = plugin.dispatch(event()).unwrap();
    assert_eq!(badges.len(), 1);
    assert_eq!(badges[0].label, "Actions");
    assert_eq!(badges[0].value, 62);
}

#[test]
fn denies_imports_and_over_limit_memory() {
    let host = PluginHost::new().unwrap();
    assert!(
        host.load(&wasm(1, r#"(import "external" (func))"#, ""))
            .is_err()
    );
    assert!(host.load(&wasm(257, "", "")).is_err());
}

#[test]
fn fuel_exhaustion_disables_only_the_trapping_instance() {
    let host = PluginHost::new().unwrap();
    let mut looping = host.load(&wasm(1, "", "(loop (br 0))")).unwrap();
    let mut healthy = host.load(&wasm(1, "", "")).unwrap();
    assert!(looping.dispatch(event()).is_err());
    assert!(
        looping
            .dispatch(event())
            .unwrap_err()
            .to_string()
            .contains("disabled")
    );
    assert!(healthy.dispatch(event()).is_ok());
}

#[test]
fn rejects_excess_badges() {
    let host = PluginHost::new().unwrap();
    let mut guest = host
        .load(&wasm(
            1,
            "",
            "(i32.store (i32.const 0) (i32.const 1024)) (i32.store (i32.const 4) (i32.const 17))",
        ))
        .unwrap();
    let error = guest.dispatch(event()).unwrap_err();
    assert!(
        error.to_string().contains("more than 16 badges"),
        "{error:#}"
    );
}

#[test]
fn storage_import_persists_by_component_and_rolls_back_a_trap() {
    const SOURCE: &str = include_str!("../examples/storage-counter.wat");
    let source = SOURCE.replace(
        "(i32.store (i32.const 16) (local.get $count))",
        "(if (i32.eq (local.get 4) (i32.const 99)) (then unreachable))
         (i32.store (i32.const 16) (local.get $count))",
    );
    assert_ne!(source, SOURCE);
    let binary = wat::parse_str(&source).unwrap();
    let other = wat::parse_str(source.replace("Events", "Rounds")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("storage.sqlite3");
    {
        let host = PluginHost::with_storage(path.clone()).unwrap();
        let mut plugin = host.load(&binary).unwrap();
        assert_eq!(plugin.dispatch(event()).unwrap()[0].value, 1);
        let mut trap = event();
        trap.action_count = 99;
        assert!(plugin.dispatch(trap).is_err());
        assert_eq!(
            host.load(&other).unwrap().dispatch(event()).unwrap()[0].value,
            1
        );
    }
    let host = PluginHost::with_storage(path).unwrap();
    assert_eq!(
        host.load(&binary).unwrap().dispatch(event()).unwrap()[0].value,
        2
    );
    assert_eq!(
        host.load(&other).unwrap().dispatch(event()).unwrap()[0].value,
        2
    );
    let replay = PluginHost::new().unwrap();
    assert_eq!(
        replay.load(&binary).unwrap().dispatch(event()).unwrap()[0].value,
        1
    );
    assert_eq!(
        host.load(&binary).unwrap().dispatch(event()).unwrap()[0].value,
        3
    );
}
