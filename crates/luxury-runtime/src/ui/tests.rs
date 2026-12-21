use super::*;
use glam::{Mat4, Vec3};

#[test]
fn flexbox_grid_9slice_dpi_and_keyboard_focus_work_deterministically() {
    let root = UiNode {
        id: 1,
        style: UiStyle {
            direction: FlexDirection::Row,
            padding: 10.0,
            gap: 10.0,
            ..Default::default()
        },
        focusable: false,
        accessible_label: "HUD Root".into(),
        children: vec![
            UiNode {
                id: 2,
                style: UiStyle {
                    width: Some(100.0),
                    height: Some(40.0),
                    ..Default::default()
                },
                focusable: true,
                accessible_label: "Inventory".into(),
                children: vec![],
            },
            UiNode {
                id: 3,
                style: UiStyle {
                    flex_grow: 1.0,
                    height: Some(40.0),
                    ..Default::default()
                },
                focusable: true,
                accessible_label: "Map".into(),
                children: vec![],
            },
        ],
    };
    let rects = compute_flex_layout(&root, UiRect::new(0.0, 0.0, 1000.0, 200.0), 1.5);
    // Pad 10*1.5=15, fixed=100*1.5=150, gap=10*1.5=15 -> grow width = 1000 - 30 - 150 - 15 = 805!
    assert_eq!(rects[&2].w, 150.0);
    assert_eq!(rects[&3].w, 805.0);

    let grid = compute_grid_layout(UiRect::new(0.0, 0.0, 210.0, 100.0), 2, 2, 10.0);
    assert_eq!(grid.len(), 4);
    assert_eq!(grid[0].w, 100.0);

    let ns = compute_nine_slice(UiRect::new(0.0, 0.0, 100.0, 80.0), 12.0);
    assert_eq!(ns.patches[4], UiRect::new(12.0, 12.0, 76.0, 56.0));

    let mut focus = FocusNavigator::default();
    focus.rebuild(&root);
    assert_eq!(focus.focused_id(), Some(2));
    assert_eq!(focus.advance_focus(), Some(3));
    assert_eq!(focus.retreat_focus(), Some(2));
}

#[test]
fn inventory_drag_drop_radial_scroll_world_marker_and_localization_work() {
    let mut inv = InventoryGrid::new(3, 2);
    inv.slots[0] = InventorySlot {
        item_id: Some("bandage".into()),
        count: 2,
    };
    inv.slots[3] = InventorySlot {
        item_id: Some("bandage".into()),
        count: 3,
    };
    assert!(inv.drag_drop(0, 3));
    assert_eq!(inv.slots[3].count, 5);
    assert!(inv.slots[0].item_id.is_none());

    let wheel = RadialWheel {
        slices: vec!["East".into(), "South".into(), "West".into(), "North".into()],
    };
    assert_eq!(wheel.select_slice([0.2, 0.0], 1.0), None);
    assert_eq!(wheel.select_slice([5.0, 0.1], 1.0), Some(0));

    let scroll = ScrollListState {
        total_items: 100,
        item_height: 20.0,
        viewport_height: 100.0,
        scroll_offset: 40.0,
    };
    assert_eq!(scroll.visible_range(), 2..8);

    let vp = Mat4::perspective_rh(60f32.to_radians(), 16.0 / 9.0, 0.1, 100.0)
        * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
    let px = world_to_screen(Vec3::ZERO, vp, 1280.0, 720.0).unwrap();
    assert!((px[0] - 640.0).abs() < 1.0 && (px[1] - 360.0).abs() < 1.0);
    assert!(world_to_screen(Vec3::new(0.0, 0.0, 20.0), vp, 1280.0, 720.0).is_none());

    let mp = minimap_project(
        Vec3::new(50.0, 0.0, 0.0),
        [0.0, 0.0],
        100.0,
        UiRect::new(0.0, 0.0, 200.0, 200.0),
    );
    assert!((mp[0] - 150.0).abs() < 1e-4 && (mp[1] - 100.0).abs() < 1e-4);

    let mut loc = LocalizationTable::new("en");
    loc.insert("en", "pickup_ammo", "Picked up {qty} rounds");
    loc.insert("ru", "pickup_ammo", "Подобрано {qty} патронов");
    assert_eq!(
        loc.format("ru", "pickup_ammo", &[("qty", "30")]),
        "Подобрано 30 патронов"
    );
    assert_eq!(
        loc.format("fr", "pickup_ammo", &[("qty", "12")]),
        "Picked up 12 rounds"
    );
}
