//! Headless egui harness helpers shared by editor UI unit tests.
use egui::epaint::ClippedShape;
use egui::{Pos2, RawInput, Shape};

pub const SCREEN: (f32, f32) = (800.0, 400.0);

pub fn base_input() -> RawInput {
    RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(SCREEN.0, SCREEN.1),
        )),
        ..Default::default()
    }
}

pub fn click(pos: Pos2) -> RawInput {
    let mut input = base_input();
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
}

pub fn type_and_commit(text: &str) -> RawInput {
    let mut input = base_input();
    input.events.push(egui::Event::Text(text.into()));
    input.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    input
}

pub fn select_all_type_and_commit(text: &str) -> RawInput {
    let mut input = base_input();
    input
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    input.events.push(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    input
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    input.events.push(egui::Event::Text(text.into()));
    input.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    input
}

pub fn text_center(shapes: &[ClippedShape], text: &str) -> Option<Pos2> {
    text_center_right_of(shapes, text, f32::NEG_INFINITY)
}

pub fn text_center_right_of(shapes: &[ClippedShape], text: &str, x_min: f32) -> Option<Pos2> {
    shapes.iter().find_map(|clipped| match &clipped.shape {
        Shape::Text(t) if t.galley.text() == text && t.pos.x >= x_min => {
            Some(t.pos + (t.galley.rect.center() - t.galley.rect.min))
        }
        _ => None,
    })
}
