//! Headless CPU UI, command-gateway, 3D inspector, and CLI parser tests.
use crate::ui::harness::*;
use crate::ui::{
    PLAY_ACTIVE_MESSAGE, SAVE_CONFLICT_MESSAGE, UNSAVED_CHANGES_MESSAGE, UiAction, UiModel,
};
use crate::{CliCommand, parse_cli_args};
use egui::Context;
use luxury_scene::{
    CommandGateway, Entity, GatewayError, LoadedProject, ProjectManifest, Scene, Uuid,
};

fn fresh_context() -> Context {
    let ctx = Context::default();
    ctx.set_fonts(egui::FontDefinitions::default());
    ctx
}

fn ui_frame(
    ui: &mut UiModel,
    ctx: &Context,
    input: egui::RawInput,
    gateway: &CommandGateway,
) -> (Vec<(u64, UiAction)>, egui::FullOutput) {
    let (actions, mut output) = ui.frame(ctx, input, gateway);
    output.textures_delta.clear();
    (actions, output)
}

const ROOT: Uuid = Uuid::from_u128(1);
const CHILD: Uuid = Uuid::from_u128(2);

fn gateway() -> (CommandGateway, Uuid, Uuid) {
    let manifest = ProjectManifest::parse(include_bytes!(
        "../../../samples/sprite-project/luxury.project.json"
    ))
    .unwrap();
    let scene = Scene::parse(
        include_bytes!("../../../samples/sprite-project/main.scene.json"),
        &manifest,
    )
    .unwrap();
    let mut loaded = LoadedProject {
        manifest,
        scene,
        models: Vec::new(),
        audio: Vec::new(),
    };
    let base = loaded.scene.entities[0].clone();
    loaded.scene.entities = vec![
        Entity {
            id: ROOT,
            parent: None,
            name: "Root".into(),
            ..base.clone()
        },
        Entity {
            id: CHILD,
            parent: Some(ROOT),
            name: "Child".into(),
            ..base
        },
    ];
    loaded.scene.gameplay = None;
    let session = Uuid::from_u128(900);
    let scene_id = loaded.scene.id;
    (
        CommandGateway::in_memory(loaded, session),
        session,
        scene_id,
    )
}

#[test]
fn hierarchy_click_selects_and_rename_commits_through_the_gateway() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let child = text_center(&shapes.shapes, "Child").expect("Child row drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(child), &gateway);
    assert!(
        actions.is_empty(),
        "selection is not a command: {actions:?}"
    );
    assert_eq!(ui.selected, Some(CHILD));
    assert_eq!(ui.name_buffer, "Child");
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let field =
        text_center_right_of(&shapes.shapes, "Child", SCREEN.0 / 2.0).expect("name field drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(field), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(
        &mut ui,
        &ctx,
        select_all_type_and_commit("Renamed"),
        &gateway,
    );
    assert_eq!(
        actions,
        vec![(
            1,
            UiAction::Rename {
                entity: CHILD,
                name: "Renamed".into()
            }
        )]
    );
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].name, "Renamed");
    assert_eq!(gateway.revision(), 1);
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let undo = text_center(&shapes.shapes, "Undo").expect("undo button drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(undo), &gateway);
    assert_eq!(
        actions,
        vec![(
            2,
            UiAction::Undo {
                id: gateway.top_undo_id().unwrap(),
                revision: 1
            }
        )]
    );
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].name, "Child");
    assert_eq!(gateway.revision(), 2);
}

#[test]
fn two_undo_clicks_restore_names_after_revision_advances() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    for (key, name) in [(100, "First"), (101, "Second")] {
        ui.apply(
            &mut gateway,
            session,
            scene_id,
            &[(
                key,
                UiAction::Rename {
                    entity: CHILD,
                    name: name.into(),
                },
            )],
        )
        .unwrap();
    }
    ui.load_entity(&gateway, CHILD);
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    for (revision, expected) in [(3, "First"), (4, "Child")] {
        let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
        let undo = text_center(&shapes.shapes, "Undo").unwrap();
        let (actions, _) = ui_frame(&mut ui, &ctx, click(undo), &gateway);
        assert_eq!(actions.len(), 1);
        ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
        assert_eq!(gateway.revision(), revision);
        assert_eq!(gateway.scene().entities[1].name, expected);
        assert_eq!(ui.selected, Some(CHILD));
        assert_eq!(ui.name_buffer, expected);
    }
    assert_eq!(gateway.undo_depth(), 0);
}

#[test]
fn translation_edit_commits_a_set_transform_and_rejects_non_numeric() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    ui.selected = Some(CHILD);
    ui.load_entity(&gateway, CHILD);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let before = gateway.scene().entities[1].transform.translation;
    let x_text = before[0].to_string();
    let field =
        text_center_right_of(&shapes.shapes, &x_text, SCREEN.0 / 2.0).expect("x field drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(field), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, select_all_type_and_commit("50"), &gateway);
    assert_eq!(
        actions,
        vec![(
            1,
            UiAction::SetTransform {
                entity: CHILD,
                translation: [50.0, before[1], before[2]]
            }
        )],
        "a focused numeric field commits exactly one SetTransform"
    );
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].transform.translation[0], 50.0);
    assert_eq!(gateway.revision(), 1);
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let field = text_center_right_of(&shapes.shapes, "50", SCREEN.0 / 2.0).expect("x field drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(field), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, type_and_commit("abc"), &gateway);
    assert!(
        actions.is_empty(),
        "non-numeric never becomes a command: {actions:?}"
    );
}

#[cfg(windows)]
#[test]
fn ui_save_reopen_round_trips_through_the_owner_lock() {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-editor-save-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json", "checker.png"] {
        std::fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let session = Uuid::from_u128(900);
    let ctx = fresh_context();
    let mut ui = UiModel::new();

    let mut gateway = luxury_scene::ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene_id = gateway.scene_id();
    let entity = gateway.scene().entities[0].id;
    assert!(luxury_scene::ProjectOwner::try_acquire(&root).is_err());
    ui.selected = Some(entity);
    ui.load_entity(&gateway, entity);
    let (actions, _) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let field = text_center_right_of(&shapes.shapes, &ui.name_buffer.clone(), SCREEN.0 / 2.0)
        .expect("name field drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(field), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let (actions, _) = ui_frame(
        &mut ui,
        &ctx,
        select_all_type_and_commit("Saved name"),
        &gateway,
    );
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0].1, UiAction::Rename { .. }));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert!(gateway.dirty());

    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    let save = text_center(&shapes.shapes, "Save").expect("save button drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(save), &gateway);
    assert_eq!(actions, vec![(2, UiAction::Save)]);
    let path = root.join("main.scene.json");
    let baseline = std::fs::read(&path).unwrap();
    let mut external = luxury_scene::Scene::parse(&baseline, gateway.manifest()).unwrap();
    external.entities[0].name = "External name".into();
    let external = external.to_json(gateway.manifest()).unwrap();
    std::fs::write(&path, &external).unwrap();
    let history = (
        gateway.revision(),
        gateway.persisted_revision(),
        gateway.undo_depth(),
    );
    assert_eq!(
        ui.apply(&mut gateway, session, scene_id, &actions),
        Err(GatewayError::FileConflict)
    );
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    assert!(text_center(&shapes.shapes, UNSAVED_CHANGES_MESSAGE).is_some());
    assert!(text_center(&shapes.shapes, SAVE_CONFLICT_MESSAGE).is_some());
    assert_eq!(ui.selected, Some(entity));
    assert_eq!(ui.name_buffer, "Saved name");
    assert_eq!(gateway.scene().entities[0].name, "Saved name");
    assert!(gateway.dirty());
    assert_eq!(
        (
            gateway.revision(),
            gateway.persisted_revision(),
            gateway.undo_depth()
        ),
        history
    );
    assert_eq!(std::fs::read(&path).unwrap(), external);

    std::fs::write(&path, baseline).unwrap();
    let save = text_center(&shapes.shapes, "Save").expect("save still available");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(save), &gateway);
    assert_eq!(actions, vec![(3, UiAction::Save)]);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert!(!gateway.dirty(), "save clears dirty");
    assert_eq!(gateway.persisted_revision(), gateway.revision());

    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    assert!(text_center(&shapes.shapes, UNSAVED_CHANGES_MESSAGE).is_none());
    assert!(text_center(&shapes.shapes, SAVE_CONFLICT_MESSAGE).is_none());
    let save = text_center(&shapes.shapes, "Save").expect("save button drawn");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(save), &gateway);
    assert!(actions.is_empty(), "nothing to save: {actions:?}");

    drop(gateway);
    let reopened = luxury_scene::ProjectOwner::try_acquire(&root)
        .expect("lock released on drop")
        .into_gateway(session)
        .unwrap();
    assert!(!reopened.dirty());
    assert_eq!(reopened.revision(), 0);
    assert_eq!(
        reopened
            .scene()
            .entities
            .iter()
            .find(|e| e.id == entity)
            .map(|e| e.name.as_str()),
        Some("Saved name")
    );
}

#[test]
fn nothing_selected_and_play_active_produce_no_commands() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    let (actions, _) = ui_frame(&mut ui, &ctx, type_and_commit("x"), &gateway);
    assert!(actions.is_empty(), "no selection, no command");
    ui.apply(
        &mut gateway,
        session,
        scene_id,
        &[(
            1,
            UiAction::Rename {
                entity: ROOT,
                name: "BeforePlay".into(),
            },
        )],
    )
    .unwrap();
    ui.load_entity(&gateway, ROOT);
    gateway.set_play_active(true);
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    assert!(text_center(&shapes.shapes, PLAY_ACTIVE_MESSAGE).is_some());
    for label in [
        "Undo",
        "Redo",
        "Save",
        "+ New Entity",
        "Delete",
        "Cook Cache",
    ] {
        let pos = text_center(&shapes.shapes, label).expect(label);
        let (actions, _) = ui_frame(&mut ui, &ctx, click(pos), &gateway);
        assert!(
            actions.is_empty(),
            "{label} must remain disabled during play: {actions:?}"
        );
    }
    assert_eq!(
        ui.apply(
            &mut gateway,
            session,
            scene_id,
            &[(
                2,
                UiAction::Rename {
                    entity: ROOT,
                    name: "Blocked".into()
                }
            )]
        ),
        Err(GatewayError::PlayActive)
    );
}

#[test]
fn redo_restores_undone_edit_and_syncs_inspector() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    ui.load_entity(&gateway, CHILD);
    ui.apply(
        &mut gateway,
        session,
        scene_id,
        &[(
            1,
            UiAction::Rename {
                entity: CHILD,
                name: "Renamed".into(),
            },
        )],
    )
    .unwrap();
    ui.load_entity(&gateway, CHILD);
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let undo = text_center(&shapes.shapes, "Undo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(undo), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].name, "Child");
    assert_eq!(ui.name_buffer, "Child");

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let redo = text_center(&shapes.shapes, "Redo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(redo), &gateway);
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0].1, UiAction::Redo { revision: 2 }));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.revision(), 3);
    assert_eq!(gateway.scene().entities[1].name, "Renamed");
    assert_eq!(ui.name_buffer, "Renamed");
    assert_eq!(gateway.redo_depth(), 0);
}

#[test]
fn create_delete_undo_redo_updates_hierarchy_and_selection() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let new_btn = text_center(&shapes.shapes, "+ New Entity").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(new_btn), &gateway);
    assert_eq!(actions.len(), 1);
    let created_id = match &actions[0].1 {
        UiAction::Create { entity_id, name } => {
            assert_eq!(name, "Entity 1");
            *entity_id
        }
        other => panic!("unexpected action: {other:?}"),
    };
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities.len(), 3);
    assert_eq!(ui.selected, Some(created_id));
    assert_eq!(ui.name_buffer, "Entity 1");

    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(text_center(&shapes.shapes, UNSAVED_CHANGES_MESSAGE).is_some());
    let del_btn = text_center(&shapes.shapes, "Delete").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(del_btn), &gateway);
    assert_eq!(actions.len(), 1);
    assert!(matches!(
        actions[0].1,
        UiAction::Delete { entity } if entity == created_id
    ));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities.len(), 2);
    assert_eq!(ui.selected, None);
    assert!(ui.name_buffer.is_empty());

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(text_center(&shapes.shapes, "nothing selected").is_some());
    let undo = text_center(&shapes.shapes, "Undo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(undo), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities.len(), 3);
    assert!(gateway.scene().entities.iter().any(|e| e.id == created_id));

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let redo = text_center(&shapes.shapes, "Redo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(redo), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities.len(), 2);
}

#[test]
fn play_stop_toggle_blocks_and_restores_authoring_edits() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let play_btn = text_center(&shapes.shapes, "Play").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(play_btn), &gateway);
    assert!(matches!(
        actions.as_slice(),
        [(_, UiAction::SetPlay { active: true })]
    ));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert!(gateway.play_active());

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(text_center(&shapes.shapes, PLAY_ACTIVE_MESSAGE).is_some());
    let stop_btn = text_center(&shapes.shapes, "Stop").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(stop_btn), &gateway);
    assert!(matches!(
        actions.as_slice(),
        [(_, UiAction::SetPlay { active: false })]
    ));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert!(!gateway.play_active());
}

#[test]
fn keyboard_shortcuts_and_zoom_scale_drive_gateway_and_egui() {
    let (mut gateway, session, scene_id) = gateway();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    ui.apply(
        &mut gateway,
        session,
        scene_id,
        &[(
            1,
            UiAction::Rename {
                entity: CHILD,
                name: "ShortcutRenamed".into(),
            },
        )],
    )
    .unwrap();
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let zoom_in = text_center(&shapes.shapes, "Zoom +").unwrap();
    let _ = ui_frame(&mut ui, &ctx, click(zoom_in), &gateway);
    assert_eq!(ui.ui_scale, 1.25);
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert_eq!(ctx.zoom_factor(), 1.25);

    let mut undo_input = base_input();
    undo_input
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    undo_input.events.push(egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let (actions, _) = ui_frame(&mut ui, &ctx, undo_input, &gateway);
    assert!(matches!(actions.as_slice(), [(_, UiAction::Undo { .. })]));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].name, "Child");

    let mut redo_input = base_input();
    redo_input
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    redo_input.events.push(egui::Event::Key {
        key: egui::Key::Y,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let (actions, _) = ui_frame(&mut ui, &ctx, redo_input, &gateway);
    assert!(matches!(actions.as_slice(), [(_, UiAction::Redo { .. })]));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().entities[1].name, "ShortcutRenamed");
}

#[test]
fn scene3d_body_and_light_inspector_edits_commit_and_undo_through_gateway() {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!("luxury-editor-3d-{}", Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    for file in ["luxury.project.json", "main.scene.json"] {
        std::fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let session = Uuid::from_u128(1);
    let mut gateway = luxury_scene::ProjectOwner::try_acquire(&root)
        .unwrap()
        .into_gateway(session)
        .unwrap();
    let scene_id = gateway.scene_id();
    let first_body = gateway.scene().scene3d.as_ref().unwrap().bodies[0].clone();
    let ctx = fresh_context();
    let mut ui = UiModel::new();
    let _ = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let new_btn = text_center(&shapes.shapes, "+ New Entity").unwrap();
    let (no_create, _) = ui_frame(&mut ui, &ctx, click(new_btn), &gateway);
    assert!(
        no_create.is_empty(),
        "3D scene must disable + New Entity so it cannot mix 2D/3D"
    );
    let body_label = text_center(&shapes.shapes, first_body.name.as_str()).unwrap();
    let _ = ui_frame(&mut ui, &ctx, click(body_label), &gateway);
    assert_eq!(ui.selected_body3d, Some(first_body.id));
    assert_eq!(ui.name_buffer, first_body.name);

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let light_pos = text_center(&shapes.shapes, "3D Light").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(light_pos), &gateway);
    assert!(matches!(
        actions.as_slice(),
        [(_, UiAction::SetLight3D { .. })]
    ));
    let had_light = gateway.scene().scene3d.as_ref().unwrap().light.is_some();
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().light.is_some(),
        !had_light
    );

    let (_, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    let undo = text_center(&shapes.shapes, "Undo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, click(undo), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().light.is_some(),
        had_light
    );

    // Schema 10 SI Physics Inspector edits: material preset + scene air_density + Undo.
    let tall_input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 900.0),
        )),
        ..base_input()
    };
    let tall_click = |pos: egui::Pos2| {
        let mut input = tall_input();
        input.events.push(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        input
    };
    let (_, shapes) = ui_frame(&mut ui, &ctx, tall_input(), &gateway);
    let steel_btn = text_center(&shapes.shapes, "Steel").expect("Steel preset rendered");
    let (actions, _) = ui_frame(&mut ui, &ctx, tall_click(steel_btn), &gateway);
    assert!(matches!(
        actions.as_slice(),
        [(
            _,
            UiAction::SetBody3DPhysics {
                material: Some(Some(luxury_scene::PhysicsMaterialPreset::Steel)),
                ..
            }
        )]
    ));
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().bodies[0].material,
        Some(luxury_scene::PhysicsMaterialPreset::Steel)
    );

    let (_, shapes) = ui_frame(&mut ui, &ctx, tall_input(), &gateway);
    let vacuum_btn = text_center(&shapes.shapes, "Vacuum").expect("Vacuum button rendered");
    let (actions, _) = ui_frame(&mut ui, &ctx, tall_click(vacuum_btn), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(
        gateway.scene().scene3d.as_ref().unwrap().air_density,
        Some(0.0)
    );

    let (_, shapes) = ui_frame(&mut ui, &ctx, tall_input(), &gateway);
    let undo = text_center(&shapes.shapes, "Undo").unwrap();
    let (actions, _) = ui_frame(&mut ui, &ctx, tall_click(undo), &gateway);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(gateway.scene().scene3d.as_ref().unwrap().air_density, None);
}

#[test]
fn cli_args_parse_headless_window_and_mcp_modes_and_reject_conflicts() {
    let args = |items: &[&str]| {
        items
            .iter()
            .map(std::ffi::OsString::from)
            .collect::<Vec<_>>()
    };
    assert!(matches!(parse_cli_args(args(&[])), Ok(CliCommand::Help)));
    assert!(matches!(
        parse_cli_args(args(&["--help"])),
        Ok(CliCommand::Help)
    ));
    assert!(matches!(
        parse_cli_args(args(&["--headless-check", "--project", "p"])),
        Ok(CliCommand::HeadlessCheck(ref root)) if root == std::path::Path::new("p")
    ));
    assert!(matches!(
        parse_cli_args(args(&[
            "--project",
            "p",
            "--backend",
            "dx12",
            "--smoke",
            "--mcp-stdio",
            "--mcp-allow-write"
        ])),
        Ok(CliCommand::Window(ref opts))
            if opts.smoke
                && opts.mcp_stdio
                && opts.mcp_grants.scene_write
                && !opts.mcp_grants.project_save
                && opts.project == std::path::Path::new("p")
                && opts.backends == luxury_render::Backends::DX12
    ));
    for bad in [
        &["--smoke"][..],
        &["--mcp-allow-write", "--project", "p"][..],
        &["--headless-check", "--project", "p", "--smoke"][..],
        &["--headless-check", "--project", "p", "--mcp-stdio"][..],
        &["--headless-check", "--project", "p", "--backend", "dx12"][..],
        &["--project", "p", "--backend", "metal"][..],
        &["--project", "--smoke"][..],
    ] {
        assert!(parse_cli_args(args(bad)).is_err(), "accepted {bad:?}");
    }
}

#[test]
fn ui_sculpt_terrain_action_updates_and_undoes_transactional_terrain() {
    let (mut gateway, session, scene_id) = gateway();
    let gui = luxury_scene::Actor::Gui;
    let hero = Uuid::from_u128(0xABCD_0000);
    gateway
        .apply(
            gui,
            session,
            scene_id,
            gateway.revision(),
            Uuid::from_u128(0xABCD_0100),
            &[
                luxury_scene::Operation::Delete { entity_id: CHILD },
                luxury_scene::Operation::Delete { entity_id: ROOT },
                luxury_scene::Operation::SetScene3D {
                    character: Some(hero),
                    speed: Some(5.0),
                    gravity: Some(9.81),
                    camera: None,
                    light: None,
                    air_density: None,
                },
                luxury_scene::Operation::CreateBody3D(luxury_scene::Body3DInput {
                    body_id: hero,
                    name: "Hero".into(),
                    dynamic: true,
                    shape: luxury_scene::ColliderShape3D::Capsule,
                    active: true,
                    half_extents: [0.4, 0.9, 0.4],
                    center: [0.0, 2.0, 0.0],
                    rotation_xyzw: luxury_scene::default_identity_quat(),
                    scale: luxury_scene::default_unit_scale(),
                    tags: Vec::new(),
                    mover: None,
                    asset: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                }),
            ],
        )
        .unwrap();

    let terrain = luxury_scene::TerrainDocument {
        id: Uuid::from_u128(0xABCD_0001),
        name: "SculptTest".into(),
        origin: [-8.0, 0.0, -8.0],
        grid_width: 9,
        grid_depth: 9,
        cell_size_m: 2.0,
        height_scale_m: 16.0,
        heights_u16: vec![4096; 81],
        splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 81],
        hole_mask: Vec::new(),
        layers: vec![luxury_scene::TerrainLayerMaterial {
            name: "Grass".into(),
            albedo: [0.2, 0.4, 0.2],
            roughness: 0.85,
            metallic: 0.0,
            uv_scale: 0.25,
            height_contrast: 2.5,
            slope_rock_weight: 0.0,
        }],
    };
    gateway
        .apply(
            gui,
            session,
            scene_id,
            gateway.revision(),
            Uuid::from_u128(0xABCD_0101),
            &[luxury_scene::Operation::SetTerrain3D(Some(Box::new(
                terrain.clone(),
            )))],
        )
        .unwrap();

    let mut ui_model = UiModel::new();
    let mut sculpted = terrain.clone();
    crate::world_tools::apply_terrain_brush(
        &mut sculpted,
        [0.0, 0.0],
        6.0,
        2.0,
        crate::world_tools::TerrainBrushKind::Raise,
    );
    let center_before = terrain.heights_u16[4 * 9 + 4];
    let center_after = sculpted.heights_u16[4 * 9 + 4];
    assert!(center_after > center_before);

    ui_model
        .apply(
            &mut gateway,
            session,
            scene_id,
            &[(1, UiAction::SetTerrain3D(Some(Box::new(sculpted))))],
        )
        .unwrap();
    assert_eq!(
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .terrain
            .as_ref()
            .unwrap()
            .heights_u16[4 * 9 + 4],
        center_after
    );

    let last_undo = gateway.top_undo_id().expect("undo entry created");
    gateway
        .undo(
            gui,
            session,
            scene_id,
            gateway.revision(),
            Uuid::from_u128(0xABCD_0102),
            last_undo,
        )
        .unwrap();
    assert_eq!(
        gateway
            .scene()
            .scene3d
            .as_ref()
            .unwrap()
            .terrain
            .as_ref()
            .unwrap()
            .heights_u16[4 * 9 + 4],
        center_before
    );
}

#[test]
fn ui_schema_upgrade_button_migrates_old_scene_via_gateway() {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let loaded = luxury_scene::load_project(&source).unwrap();
    assert_eq!(loaded.scene.schema_version, 5);
    let session = Uuid::from_u128(911);
    let scene_id = loaded.scene.id;
    let mut gateway = CommandGateway::in_memory(loaded, session);
    let ctx = fresh_context();
    let mut ui = UiModel::new();

    let (actions, shapes) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(actions.is_empty());
    assert!(text_center(&shapes.shapes, "Schema v5").is_some());
    let btn = text_center(
        &shapes.shapes,
        &format!("Upgrade -> v{}", luxury_scene::SCENE_SCHEMA_VERSION),
    )
    .expect("upgrade button drawn for old schema");
    let (actions, _) = ui_frame(&mut ui, &ctx, click(btn), &gateway);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].1, UiAction::MigrateSchema);

    gateway.set_play_active(true);
    assert_eq!(
        ui.apply(&mut gateway, session, scene_id, &actions),
        Err(GatewayError::PlayActive)
    );
    assert_eq!(gateway.scene().schema_version, 5);

    gateway.set_play_active(false);
    ui.apply(&mut gateway, session, scene_id, &actions).unwrap();
    assert_eq!(
        gateway.scene().schema_version,
        luxury_scene::SCENE_SCHEMA_VERSION
    );
    assert!(gateway.dirty());
    assert_eq!(gateway.revision(), 1);

    let (_, shapes_after) = ui_frame(&mut ui, &ctx, base_input(), &gateway);
    assert!(
        text_center(
            &shapes_after.shapes,
            &format!("Upgrade -> v{}", luxury_scene::SCENE_SCHEMA_VERSION)
        )
        .is_none()
    );
}
