//! Headless unit tests for editor UI submodules: shortcuts, outliner filter,
//! command palette fuzzy search, drag Undo coalescing, layout JSON persistence,
//! and play-active mutation guards.

use super::*;
use crate::picking3d::GizmoMode;
use crate::ui::command_palette::{PaletteTarget, build_palette_items, fuzzy_score};
use crate::ui::console::{ConsoleLog, LogLevel};
use crate::ui::drag_undo::{DragField, DragUndoCoalescer};
use crate::ui::layout::{BottomTab, EditorLayout};
use crate::ui::outliner::{OutlinerFilter, collect_entries};
use crate::ui::shortcuts::dispatch_shortcuts;
use luxury_scene::{LoadedProject, ProjectManifest, Scene};

fn sample_gateway() -> (CommandGateway, Uuid, Uuid) {
    let manifest = ProjectManifest::parse(include_bytes!(
        "../../../../samples/sprite-project/luxury.project.json"
    ))
    .unwrap();
    let scene = Scene::parse(
        include_bytes!("../../../../samples/sprite-project/main.scene.json"),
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
    let root = Uuid::from_u128(10);
    let child = Uuid::from_u128(20);
    loaded.scene.entities = vec![
        luxury_scene::Entity {
            id: root,
            parent: None,
            name: "PlayerRoot".into(),
            ..base.clone()
        },
        luxury_scene::Entity {
            id: child,
            parent: Some(root),
            name: "WeaponChild".into(),
            ..base
        },
    ];
    loaded.scene.gameplay = None;
    let session = Uuid::from_u128(777);
    let scene_id = loaded.scene.id;
    (
        CommandGateway::in_memory(loaded, session),
        session,
        scene_id,
    )
}

fn input_with_key(key: egui::Key, modifiers: egui::Modifiers) -> egui::InputState {
    let mut raw = egui::RawInput::default();
    raw.events.push(egui::Event::ModifiersChanged(modifiers));
    raw.events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    let state = egui::InputState::default();
    state.begin_pass(raw, false, 1.0, egui::InputOptions::default())
}

#[test]
fn shortcuts_dispatch_tools_and_suppress_when_text_focused() {
    let none = egui::Modifiers::NONE;
    let cmd = egui::Modifiers::COMMAND;
    let cmd_shift = egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    };

    assert_eq!(
        dispatch_shortcuts(&input_with_key(egui::Key::Q, none), false).set_gizmo,
        Some(GizmoMode::Select)
    );
    assert_eq!(
        dispatch_shortcuts(&input_with_key(egui::Key::W, none), false).set_gizmo,
        Some(GizmoMode::Translate)
    );
    assert_eq!(
        dispatch_shortcuts(&input_with_key(egui::Key::E, none), false).set_gizmo,
        Some(GizmoMode::Rotate)
    );
    assert_eq!(
        dispatch_shortcuts(&input_with_key(egui::Key::R, none), false).set_gizmo,
        Some(GizmoMode::Scale)
    );
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::F, none), false).focus);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::F2, none), false).rename);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::Delete, none), false).delete);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::Z, cmd), false).undo);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::Y, cmd), false).redo);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::Z, cmd_shift), false).redo);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::D, cmd), false).duplicate);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::K, cmd), false).toggle_palette);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::P, cmd), false).toggle_palette);
    let play_pause = dispatch_shortcuts(&input_with_key(egui::Key::P, cmd_shift), false);
    assert!(play_pause.toggle_play_pause);
    assert!(!play_pause.toggle_palette);

    // When a text field owns focus, authoring/tool keys are suppressed; Save & Palette stay active.
    assert_eq!(
        dispatch_shortcuts(&input_with_key(egui::Key::W, none), true).set_gizmo,
        None
    );
    assert!(!dispatch_shortcuts(&input_with_key(egui::Key::Delete, none), true).delete);
    assert!(!dispatch_shortcuts(&input_with_key(egui::Key::Z, cmd), true).undo);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::S, cmd), true).save);
    assert!(dispatch_shortcuts(&input_with_key(egui::Key::K, cmd), true).toggle_palette);
}

#[test]
fn outliner_filters_and_preserves_parent_depth() {
    let (gateway, _, _) = sample_gateway();
    let all = collect_entries(&gateway, "", OutlinerFilter::All);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].name, "PlayerRoot");
    assert_eq!(all[0].depth, 0);
    assert_eq!(all[1].name, "WeaponChild");
    assert_eq!(all[1].depth, 1);

    let filtered = collect_entries(&gateway, "weapon", OutlinerFilter::Entities);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].name, "WeaponChild");

    let empty = collect_entries(&gateway, "", OutlinerFilter::Bodies);
    assert!(empty.is_empty());
}

#[test]
fn command_palette_fuzzy_search_ranks_and_finds_objects() {
    let (gateway, _, _) = sample_gateway();
    assert!(fuzzy_score("Rotate Tool [E]", "rot").unwrap() > 50);
    assert!(fuzzy_score("PlayerRoot", "prt").is_some());
    assert!(fuzzy_score("PlayerRoot", "zzz").is_none());

    let items = build_palette_items(&gateway, "weapon");
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].target,
        PaletteTarget::SelectEntity(Uuid::from_u128(20))
    );
}

#[test]
fn drag_undo_coalescer_emits_single_undo_entry_for_ten_deltas() {
    let (mut gateway, session, scene_id) = sample_gateway();
    let entity_id = Uuid::from_u128(10);
    let mut coalescer = DragUndoCoalescer::default();
    let mut ui = UiModel::new();

    coalescer.begin(entity_id, DragField::EntityTranslation, [0.0, 0.0, 0.0]);
    for step in 1..=10 {
        let x = step as f32 * 0.5;
        coalescer.update(entity_id, DragField::EntityTranslation, [x, 0.0, 0.0]);
        assert_eq!(
            coalescer.preview(entity_id, DragField::EntityTranslation),
            Some([x, 0.0, 0.0])
        );
    }
    let committed = coalescer.commit().expect("single committed action");
    assert!(!coalescer.is_active());
    assert_eq!(
        committed,
        UiAction::SetTransform {
            entity: entity_id,
            translation: [5.0, 0.0, 0.0]
        }
    );

    ui.apply(&mut gateway, session, scene_id, &[(1, committed)])
        .unwrap();
    assert_eq!(gateway.undo_depth(), 1);
    assert_eq!(gateway.scene().entities[0].transform.translation[0], 5.0);

    // No-op drag emits nothing.
    coalescer.begin(entity_id, DragField::EntityTranslation, [5.0, 0.0, 0.0]);
    coalescer.update(entity_id, DragField::EntityTranslation, [5.0, 0.0, 0.0]);
    assert!(coalescer.commit().is_none());
}

#[test]
fn layout_json_round_trips_and_falls_back_on_corrupt_files() {
    let original = EditorLayout {
        left_width: 245.5,
        right_width: 340.0,
        bottom_height: 190.0,
        left_collapsed: false,
        right_collapsed: true,
        bottom_collapsed: false,
        bottom_tab: BottomTab::Console,
        ui_scale: 1.25,
        camera_speed: 18.5,
        show_stats_hud: false,
    };
    let json = original.to_json();
    let parsed = EditorLayout::parse_json(&json).expect("valid layout JSON");
    assert_eq!(parsed, original);

    let root = std::env::temp_dir().join(format!("luxury-layout-test-{}", Uuid::new_v4()));
    let path = root.join("editor-layout.json");
    original.save_to_path(&path).unwrap();
    assert_eq!(EditorLayout::load_from_path(&path), original);

    std::fs::write(&path, "{broken json").unwrap();
    assert_eq!(EditorLayout::load_from_path(&path), EditorLayout::default());

    assert!(EditorLayout::parse_json("{\"left_width\": NaN}").is_err());
    assert!(EditorLayout::parse_json("{}").is_err());
    let clamped = EditorLayout::parse_json("{\"left_width\": 9999, \"ui_scale\": 0.1}").unwrap();
    assert_eq!(clamped.left_width, 420.0);
    assert_eq!(clamped.ui_scale, 0.75);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn console_log_counts_and_caps_entries() {
    let mut log = ConsoleLog::default();
    log.info("ready");
    log.warn("slow frame");
    log.error("save failed");
    assert_eq!(log.count_by_level(LogLevel::Info), 1);
    assert_eq!(log.count_by_level(LogLevel::Warn), 1);
    assert_eq!(log.count_by_level(LogLevel::Error), 1);
    assert!(log.all_text().contains("[ERR] save failed"));
    for i in 0..250 {
        log.info(format!("line {i}"));
    }
    assert_eq!(log.iter().count(), 200);
}
