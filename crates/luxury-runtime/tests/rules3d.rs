use luxury_runtime::{
    GameHooks3D, RulesRuntime, TriggerEvent3D, TriggerEventKind3D, TriggerKind3D, World3D,
};
use luxury_scene::{
    MAX_ACTIONS_PER_TICK, RULES_SCHEMA_VERSION, RuleAction, RuleDef, RuleTrigger, RulesDocument,
    Uuid, load_project,
};
use std::{path::Path, time::Instant};

fn quiet_bay_world() -> (World3D, Uuid, Uuid, Uuid, Uuid) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/quiet-bay-beacon");
    let project = load_project(&root).unwrap();
    let scene = project.scene.scene3d.as_ref().unwrap();
    let world = World3D::from_scene(scene).unwrap();
    let trigger_id = Uuid::parse_str("d1936152-3821-5c6e-8cac-44aa4ca054f6").unwrap();
    let free_light = Uuid::parse_str("4ad6a7a2-2394-5370-8677-696a6af98bf0").unwrap();
    let free_light_2 = Uuid::parse_str("23649501-669e-55f2-a77d-3d69b687aa34").unwrap();
    let free_body = Uuid::parse_str("78171f8c-2fdc-5947-9e59-904d7bfed9bd").unwrap();
    (world, trigger_id, free_light, free_light_2, free_body)
}

fn interact_event(trigger_id: Uuid) -> TriggerEvent3D {
    TriggerEvent3D {
        trigger_id,
        kind: TriggerKind3D::Interactive,
        event: TriggerEventKind3D::OnInteract,
    }
}

#[test]
fn rule_atomicity_does_not_partially_execute_or_consume_once_or_cooldown() {
    let (mut world, trig, light1, light2, body) = quiet_bay_world();
    let orig_int_2 = world
        .scene_lights()
        .iter()
        .find(|l| l.id == light2)
        .unwrap()
        .intensity;

    // 4 rules × 7 actions = 28 actions fit; 5th rule has 6 actions (28+6 = 34 > 32) -> MUST defer cleanly.
    let mut rules = Vec::new();
    for i in 0..4 {
        rules.push(RuleDef {
            id: format!("fill_{i}"),
            enabled: true,
            once: false,
            cooldown_secs: 0.0,
            trigger: RuleTrigger::OnInteract { trigger_id: trig },
            actions: vec![
                RuleAction::SetLight {
                    light_id: light1,
                    color: [1.0, 0.5, 0.2],
                    intensity: 10.0 + i as f32,
                    radius: 15.0,
                };
                7
            ],
        });
    }
    rules.push(RuleDef {
        id: "deferred_atomic".to_owned(),
        enabled: true,
        once: true,
        cooldown_secs: 5.0,
        trigger: RuleTrigger::OnInteract { trigger_id: trig },
        actions: vec![
            RuleAction::SetLight {
                light_id: light2,
                color: [0.1, 0.9, 1.0],
                intensity: 99.0,
                radius: 40.0,
            },
            RuleAction::SetBodyActive {
                body_id: body,
                active: false,
            },
            RuleAction::SetBodyActive {
                body_id: body,
                active: false,
            },
            RuleAction::SetBodyActive {
                body_id: body,
                active: false,
            },
            RuleAction::SetBodyActive {
                body_id: body,
                active: false,
            },
            RuleAction::SetBodyActive {
                body_id: body,
                active: false,
            },
        ],
    });

    let mut rt = RulesRuntime::new(RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: rules.clone(),
    });
    let ev = interact_event(trig);
    rt.on_trigger(&mut world, ev);
    rt.on_tick(&mut world, &[ev], 0.01);

    assert_eq!(rt.last_tick_actions, 28);
    assert_eq!(rt.last_tick_deferred, 1);
    assert!(rt.last_tick_actions <= MAX_ACTIONS_PER_TICK);
    // Deferred rule must NOT have executed ANY action or consumed once/cooldown.
    assert_eq!(
        world
            .scene_lights()
            .iter()
            .find(|l| l.id == light2)
            .unwrap()
            .intensity,
        orig_int_2
    );
    assert!(world.body(body).unwrap().active);
    assert_eq!(rt.rule_state("deferred_atomic"), Some((false, 0.0)));

    // After disabling filler rules via swap, the unconsumed rule runs in full!
    for r in &mut rules[..4] {
        r.enabled = false;
    }
    rt.swap_document(RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules,
    });
    assert_eq!(rt.rule_state("deferred_atomic"), Some((false, 0.0)));
    rt.on_trigger(&mut world, ev);
    rt.on_tick(&mut world, &[ev], 0.01);
    assert_eq!(rt.last_tick_actions, 6);
    assert_eq!(rt.last_tick_deferred, 0);
    assert_eq!(
        world
            .scene_lights()
            .iter()
            .find(|l| l.id == light2)
            .unwrap()
            .intensity,
        99.0
    );
    assert!(!world.body(body).unwrap().active);
    assert_eq!(rt.rule_state("deferred_atomic"), Some((true, 5.0)));
}

#[test]
fn hot_reload_preserves_unchanged_state_resets_changed_and_restart_clears_all() {
    let (mut world, trig, light1, light2, _body) = quiet_bay_world();
    let doc_v1 = RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: vec![
            RuleDef {
                id: "stay_same".to_owned(),
                enabled: true,
                once: true,
                cooldown_secs: 2.0,
                trigger: RuleTrigger::OnInteract { trigger_id: trig },
                actions: vec![RuleAction::SetLight {
                    light_id: light1,
                    color: [1.0, 0.2, 0.2],
                    intensity: 50.0,
                    radius: 20.0,
                }],
            },
            RuleDef {
                id: "will_change".to_owned(),
                enabled: true,
                once: true,
                cooldown_secs: 2.0,
                trigger: RuleTrigger::OnInteract { trigger_id: trig },
                actions: vec![RuleAction::SetLight {
                    light_id: light2,
                    color: [0.2, 0.2, 1.0],
                    intensity: 30.0,
                    radius: 15.0,
                }],
            },
        ],
    };

    let mut rt = RulesRuntime::new(doc_v1.clone());
    let ev = interact_event(trig);
    rt.on_trigger(&mut world, ev);
    rt.on_tick(&mut world, &[ev], 0.5);
    assert_eq!(rt.rule_state("stay_same"), Some((true, 2.0)));
    assert_eq!(rt.rule_state("will_change"), Some((true, 2.0)));

    // One more tick decrements cooldowns by 0.5 s.
    rt.on_tick(&mut world, &[], 0.5);
    assert_eq!(rt.rule_state("stay_same"), Some((true, 1.5)));

    // Reload: `stay_same` identical (keeps once=true, cooldown=1.5); `will_change` modified (resets!).
    let mut doc_v2 = doc_v1;
    doc_v2.rules[1].actions[0] = RuleAction::SetLight {
        light_id: light2,
        color: [0.1, 1.0, 0.3],
        intensity: 80.0,
        radius: 25.0,
    };
    rt.swap_document(doc_v2);
    assert_eq!(rt.rule_state("stay_same"), Some((true, 1.5)));
    assert_eq!(rt.rule_state("will_change"), Some((false, 0.0)));

    // Next interact fires ONLY `will_change`, updating light2 to 80.0.
    rt.on_trigger(&mut world, ev);
    rt.on_tick(&mut world, &[ev], 0.01);
    assert_eq!(rt.last_tick_actions, 1);
    assert_eq!(
        world
            .scene_lights()
            .iter()
            .find(|l| l.id == light2)
            .unwrap()
            .intensity,
        80.0
    );

    // Removing a rule does NOT roll back light2 intensity.
    rt.swap_document(RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: vec![],
    });
    assert_eq!(
        world
            .scene_lights()
            .iter()
            .find(|l| l.id == light2)
            .unwrap()
            .intensity,
        80.0
    );

    // Restart clears state completely.
    let mut rt2 = RulesRuntime::new(RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules: vec![RuleDef {
            id: "r1".to_owned(),
            enabled: true,
            once: true,
            cooldown_secs: 3.0,
            trigger: RuleTrigger::OnInteract { trigger_id: trig },
            actions: vec![RuleAction::SetLight {
                light_id: light1,
                color: [1.0, 1.0, 1.0],
                intensity: 10.0,
                radius: 10.0,
            }],
        }],
    });
    rt2.on_trigger(&mut world, ev);
    rt2.on_restart(&mut world);
    assert_eq!(rt2.rule_state("r1"), Some((false, 0.0)));
    assert_eq!(rt2.total_rules_fired, 0);
}

#[test]
#[ignore = "run in --release for < 0.5 ms/tick budget verification"]
fn rules_tick_budget_64_rules_32_actions_release() {
    let (mut world, trig, light1, _light2, _body) = quiet_bay_world();
    let other_trig = Uuid::from_u128(0xdead_beef_cafe_babe_0000_0000_0000_0002);
    let mut rules = Vec::with_capacity(64);
    for i in 0..64 {
        rules.push(RuleDef {
            id: format!("r{i:02}"),
            enabled: true,
            once: false,
            cooldown_secs: 0.0,
            trigger: RuleTrigger::OnInteract {
                trigger_id: if i < 32 { trig } else { other_trig },
            },
            actions: vec![RuleAction::SetLight {
                light_id: light1,
                color: [1.0, 0.6, 0.2],
                intensity: 10.0 + (i % 10) as f32,
                radius: 20.0,
            }],
        });
    }
    let mut rt = RulesRuntime::new(RulesDocument {
        schema_version: RULES_SCHEMA_VERSION,
        rules,
    });
    let ev = interact_event(trig);

    // Warmup
    for _ in 0..100 {
        rt.on_trigger(&mut world, ev);
        rt.on_tick(&mut world, &[ev], 0.01);
        assert_eq!(rt.last_tick_actions, 32);
    }

    let n = 10_000usize;
    let mut active_ms = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        rt.on_trigger(&mut world, ev);
        rt.on_tick(&mut world, &[ev], 0.01);
        active_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        debug_assert_eq!(rt.last_tick_actions, 32);
    }
    let mut idle_ms = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        rt.on_tick(&mut world, &[], 0.01);
        idle_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    active_ms.sort_by(f64::total_cmp);
    idle_ms.sort_by(f64::total_cmp);
    let pct = |s: &[f64], p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
    println!(
        "RULES_ACTIVE n={n} actions=32 p50={:.6}ms p95={:.6}ms p99={:.6}ms max={:.6}ms",
        pct(&active_ms, 0.50),
        pct(&active_ms, 0.95),
        pct(&active_ms, 0.99),
        active_ms[n - 1]
    );
    println!(
        "RULES_IDLE n={n} actions=0 p50={:.6}ms p95={:.6}ms p99={:.6}ms max={:.6}ms",
        pct(&idle_ms, 0.50),
        pct(&idle_ms, 0.95),
        pct(&idle_ms, 0.99),
        idle_ms[n - 1]
    );
    assert!(pct(&active_ms, 0.99) < 0.5, "exceeded 0.5 ms/tick budget");
}
