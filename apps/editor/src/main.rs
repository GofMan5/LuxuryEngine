//! LuxuryEngine Editor (`luxury-editor`): native 3D/2D authoring editor with
//! `egui` inspector/hierarchy, 3D raycast picking & gizmos, cooked `.luxury/cache`,
//! and optional host-granted `--mcp-stdio` integration over one shared `CommandGateway`.

mod gpu;
mod hot_reload;
mod picking3d;
mod project_export;
#[cfg(test)]
mod tests;
mod ui;
#[cfg(test)]
mod ui_harness;
mod ui_panels;
mod ui_physics3d;
mod viewport_cam;
mod window;
mod world_tools;

use luxury_mcp::McpWriteGrants;
#[cfg(not(test))]
use {
    egui::{Context, RawInput},
    luxury_scene::Uuid,
    ui::{UiAction, UiModel},
};

const USAGE: &str = "Usage:\n  luxury-editor --headless-check --project <root>\n  luxury-editor --project <root> [--backend auto|dx12|vulkan] [--smoke] [--mcp-stdio [--mcp-allow-write] [--mcp-allow-delete] [--mcp-allow-save]]";

#[cfg(not(test))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_cli_args(std::env::args_os().skip(1)) {
        Ok(CliCommand::Help) => {
            println!("{USAGE}");
            Ok(())
        }
        Ok(CliCommand::HeadlessCheck(root)) => check_project(&root),
        Ok(CliCommand::Window(opts)) => window::run_editor(opts),
        Err(msg) => Err(msg.into()),
    }
}

#[derive(Debug)]
pub(crate) enum CliCommand {
    Help,
    HeadlessCheck(std::path::PathBuf),
    Window(window::EditorOptions),
}

pub(crate) fn parse_cli_args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<CliCommand, String> {
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return Ok(CliCommand::Help);
    };
    if first == std::ffi::OsStr::new("--help") {
        if iter.next().is_some() {
            return Err(USAGE.to_owned());
        }
        return Ok(CliCommand::Help);
    }
    let mut headless_check = false;
    let mut smoke = false;
    let mut mcp_stdio = false;
    let mut grants = McpWriteGrants::default();
    let mut backend: Option<String> = None;
    let mut project: Option<std::path::PathBuf> = None;
    let mut iter = std::iter::once(first).chain(iter);
    while let Some(arg) = iter.next() {
        match arg.to_str() {
            Some("--headless-check") if !headless_check => headless_check = true,
            Some("--smoke") if !smoke => smoke = true,
            Some("--mcp-stdio") if !mcp_stdio => mcp_stdio = true,
            Some("--mcp-allow-write") => grants.scene_write = true,
            Some("--mcp-allow-delete") => grants.scene_delete = true,
            Some("--mcp-allow-save") => grants.project_save = true,
            Some("--project") if project.is_none() => {
                let path = iter.next().ok_or_else(|| USAGE.to_owned())?;
                if path.is_empty() || path.to_str().is_some_and(|s| s.starts_with("--")) {
                    return Err(USAGE.to_owned());
                }
                project = Some(path.into());
            }
            Some("--backend") if backend.is_none() => {
                let value = iter
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .ok_or_else(|| USAGE.to_owned())?;
                backend = Some(value);
            }
            _ => return Err(USAGE.to_owned()),
        }
    }
    let project = project.ok_or_else(|| USAGE.to_owned())?;
    let has_grants = grants.scene_write || grants.scene_delete || grants.project_save;
    if has_grants && !mcp_stdio {
        return Err(USAGE.to_owned());
    }
    if headless_check {
        if smoke || backend.is_some() || mcp_stdio {
            return Err(USAGE.to_owned());
        }
        return Ok(CliCommand::HeadlessCheck(project));
    }
    let backends = window::parse_backends(backend.as_deref())?;
    Ok(CliCommand::Window(window::EditorOptions {
        project,
        backends,
        smoke,
        mcp_stdio,
        mcp_grants: grants,
    }))
}

#[cfg(not(test))]
fn next_headless_name(current: &str) -> String {
    if current == "Headless check" {
        "Headless check (edited)".into()
    } else {
        "Headless check".into()
    }
}

#[cfg(not(test))]
fn check_project(root: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let session = Uuid::from_u128(1);
    let mut gateway = luxury_scene::ProjectOwner::try_acquire(root)?.into_gateway(session)?;
    let scene = gateway.scene_id();
    let baseline = gateway.scene().clone();
    let mut ui = UiModel::new();
    let original_name = if let Some(entity) = baseline.entities.first() {
        let name = next_headless_name(&entity.name);
        ui.load_entity(&gateway, entity.id);
        ui.apply(
            &mut gateway,
            session,
            scene,
            &[(
                1_000,
                UiAction::Rename {
                    entity: entity.id,
                    name: name.clone(),
                },
            )],
        )
        .map_err(|error| format!("headless edit failed: {error:?}"))?;
        if !gateway.dirty() || gateway.scene().entities[0].name != name {
            return Err("headless editor did not apply the in-memory edit".into());
        }
        entity.name.as_str()
    } else if let Some(body) = baseline
        .scene3d
        .as_ref()
        .and_then(|scene3d| scene3d.bodies.first())
    {
        let name = next_headless_name(&body.name);
        ui.load_body3d(&gateway, body.id);
        ui.apply(
            &mut gateway,
            session,
            scene,
            &[(
                1_000,
                UiAction::SetBody3D {
                    body_id: body.id,
                    name: Some(name.clone()),
                    center: None,
                    half_extents: None,
                    dynamic: None,
                    rotation_xyzw: None,
                    scale: None,
                    shape: None,
                },
            )],
        )
        .map_err(|error| format!("headless 3D edit failed: {error:?}"))?;
        let edited = gateway
            .scene()
            .scene3d
            .as_ref()
            .and_then(|scene3d| scene3d.bodies.first())
            .map(|b| b.name.as_str());
        if !gateway.dirty() || edited != Some(name.as_str()) {
            return Err("headless editor did not apply the in-memory 3D edit".into());
        }
        body.name.as_str()
    } else {
        return Err("headless check requires a 2D entity or 3D body".into());
    };
    let ctx = Context::default();
    ctx.set_fonts(egui::FontDefinitions::default());
    let (_, mut warmup) = ui.frame(&ctx, RawInput::default(), &gateway);
    warmup.textures_delta.clear();
    let (_, mut output) = ui.frame(&ctx, RawInput::default(), &gateway);
    output.textures_delta.clear();
    let undo_center = output
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "Undo" => {
                Some(t.pos + (t.galley.rect.center() - t.galley.rect.min))
            }
            _ => None,
        })
        .ok_or("headless editor did not draw Undo")?;
    let mut click_input = RawInput::default();
    click_input
        .events
        .push(egui::Event::PointerMoved(undo_center));
    for pressed in [true, false] {
        click_input.events.push(egui::Event::PointerButton {
            pos: undo_center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    let (actions, mut click_out) = ui.frame(&ctx, click_input, &gateway);
    click_out.textures_delta.clear();
    if !matches!(actions.as_slice(), [(_, UiAction::Undo { .. })]) {
        return Err("headless editor did not emit exactly one Undo".into());
    }
    ui.apply(&mut gateway, session, scene, &actions)
        .map_err(|error| format!("headless Undo failed: {error:?}"))?;
    if gateway.dirty() || *gateway.scene() != baseline || ui.name_buffer != original_name {
        return Err("headless editor did not restore the baseline and inspector".into());
    }
    drop(gateway);
    println!("event=editor_headless_pass edit=true undo=true dirty=false");
    Ok(())
}
