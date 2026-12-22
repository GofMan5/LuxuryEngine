use super::{
    runtime::StoryRuntime,
    schema::{InteractionDef, InteractionRole, QuestDef, StoryDocument},
};
use luxury_runtime::{
    GameStatus, TriggerEvent3D, TriggerEventKind3D, World3D, play3d::GameHooks3D,
};
use luxury_scene::Uuid;

fn sample_story() -> (StoryDocument, Uuid, Uuid, Uuid, Uuid, Uuid) {
    let log_t = Uuid::from_u128(1);
    let c1_t = Uuid::from_u128(2);
    let c2_t = Uuid::from_u128(3);
    let c3_t = Uuid::from_u128(4);
    let fin_t = Uuid::from_u128(5);
    let doc = StoryDocument {
        title: "TEST BEACON".to_owned(),
        opening_line: "OPEN".to_owned(),
        opening_duration_secs: 5.0,
        quests: vec![
            QuestDef {
                id: "q1".to_owned(),
                header: "Q1".to_owned(),
                objective: "LOG".to_owned(),
            },
            QuestDef {
                id: "q2".to_owned(),
                header: "Q2".to_owned(),
                objective: "CELLS".to_owned(),
            },
            QuestDef {
                id: "q3".to_owned(),
                header: "Q3".to_owned(),
                objective: "FINALE".to_owned(),
            },
        ],
        interactions: vec![
            InteractionDef {
                id: "log".to_owned(),
                trigger_id: log_t,
                role: InteractionRole::Log,
                prompt: "[E] LOG".to_owned(),
                locked_prompt: None,
                locked_line: None,
                line: "LOG READ".to_owned(),
                line_duration_secs: 4.0,
                activate_bodies: vec![],
                deactivate_bodies: vec![],
                light_updates: vec![],
                set_atmosphere: None,
                set_light_direction: None,
            },
            InteractionDef {
                id: "c1".to_owned(),
                trigger_id: c1_t,
                role: InteractionRole::Cell,
                prompt: "[E] C1".to_owned(),
                locked_prompt: None,
                locked_line: None,
                line: "C1 ON".to_owned(),
                line_duration_secs: 4.0,
                activate_bodies: vec![],
                deactivate_bodies: vec![],
                light_updates: vec![],
                set_atmosphere: None,
                set_light_direction: None,
            },
            InteractionDef {
                id: "c2".to_owned(),
                trigger_id: c2_t,
                role: InteractionRole::Cell,
                prompt: "[E] C2".to_owned(),
                locked_prompt: None,
                locked_line: None,
                line: "C2 ON".to_owned(),
                line_duration_secs: 4.0,
                activate_bodies: vec![],
                deactivate_bodies: vec![],
                light_updates: vec![],
                set_atmosphere: None,
                set_light_direction: None,
            },
            InteractionDef {
                id: "c3".to_owned(),
                trigger_id: c3_t,
                role: InteractionRole::Cell,
                prompt: "[E] C3".to_owned(),
                locked_prompt: None,
                locked_line: None,
                line: "C3 ON".to_owned(),
                line_duration_secs: 4.0,
                activate_bodies: vec![],
                deactivate_bodies: vec![],
                light_updates: vec![],
                set_atmosphere: None,
                set_light_direction: None,
            },
            InteractionDef {
                id: "fin".to_owned(),
                trigger_id: fin_t,
                role: InteractionRole::Finale,
                prompt: "[E] LIGHT".to_owned(),
                locked_prompt: Some("LOCKED".to_owned()),
                locked_line: Some("NEED 3".to_owned()),
                line: "LIT".to_owned(),
                line_duration_secs: 4.0,
                activate_bodies: vec![],
                deactivate_bodies: vec![],
                light_updates: vec![],
                set_atmosphere: None,
                set_light_direction: None,
            },
        ],
        finale_spot_light_id: None,
        finale_spot_speed_deg: 30.0,
    };
    (doc, log_t, c1_t, c2_t, c3_t, fin_t)
}

fn fire(story: &mut StoryRuntime, world: &mut World3D, id: Uuid, kind: TriggerEventKind3D) {
    story.on_trigger(
        world,
        TriggerEvent3D {
            trigger_id: id,
            kind: luxury_runtime::TriggerKind3D::Interactive,
            event: kind,
        },
    );
}

#[test]
fn story_enforces_lock_order_independence_dedup_win_and_restart() {
    let (doc, log_t, c1_t, c2_t, c3_t, fin_t) = sample_story();
    doc.validate().expect("valid story");
    let mut story = StoryRuntime::new(doc);
    let mut world = World3D::new();

    assert_eq!(story.stage(), 0);
    // Finale refuses before 3 cells.
    fire(
        &mut story,
        &mut world,
        fin_t,
        TriggerEventKind3D::OnInteract,
    );
    assert!(!story.is_won());
    assert_eq!(story.locked_attempts, 1);

    // Log read moves to stage 1.
    fire(
        &mut story,
        &mut world,
        log_t,
        TriggerEventKind3D::OnInteract,
    );
    assert_eq!(story.stage(), 1);

    // Cells taken out of order; duplicate press doesn't inflate counter.
    fire(&mut story, &mut world, c3_t, TriggerEventKind3D::OnInteract);
    fire(&mut story, &mut world, c3_t, TriggerEventKind3D::OnInteract);
    assert_eq!(story.cells_collected(), 1);
    assert_eq!(story.duplicate_attempts, 1);

    fire(&mut story, &mut world, c1_t, TriggerEventKind3D::OnInteract);
    assert_eq!(story.cells_collected(), 2);
    fire(
        &mut story,
        &mut world,
        fin_t,
        TriggerEventKind3D::OnInteract,
    );
    assert!(!story.is_won());
    assert_eq!(story.locked_attempts, 2);

    fire(&mut story, &mut world, c2_t, TriggerEventKind3D::OnInteract);
    assert_eq!(story.stage(), 2);
    assert_eq!(story.cells_collected(), 3);

    fire(
        &mut story,
        &mut world,
        fin_t,
        TriggerEventKind3D::OnInteract,
    );
    assert!(story.is_won());
    assert_eq!(story.stage(), 3);
    assert_eq!(world.game_status(), GameStatus::Won);

    story.on_restart(&mut world);
    assert_eq!(story.stage(), 0);
    assert_eq!(story.cells_collected(), 0);
    assert!(!story.is_won());
    assert!(!story.is_log_read());
}
