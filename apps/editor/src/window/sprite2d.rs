//! 2D sprite extraction helpers bridging `RuntimeWorld` and `CommandGateway`
//! into `luxury_render::SpriteScene`.
use luxury_render::{SpriteCamera, SpriteQuad};
#[cfg(not(test))]
use luxury_render::{SpriteScene, SpriteTexture};
use luxury_runtime::RuntimeWorld;
use luxury_scene::{CommandGateway, TextureCatalog};
use std::error::Error;

pub(super) fn extract_2d_quads_and_camera(
    gateway: &CommandGateway,
    catalog: &TextureCatalog,
) -> Result<(Vec<SpriteQuad>, SpriteCamera), Box<dyn Error>> {
    let runtime = RuntimeWorld::from_documents(gateway.manifest(), gateway.scene())?;
    extract_2d_from_runtime(&runtime, catalog)
}

pub(super) fn extract_2d_from_runtime(
    runtime: &RuntimeWorld,
    catalog: &TextureCatalog,
) -> Result<(Vec<SpriteQuad>, SpriteCamera), Box<dyn Error>> {
    let camera = runtime
        .camera_view()?
        .map(|view| SpriteCamera {
            center: view.center,
            vertical_span: view.vertical_span,
        })
        .unwrap_or_default();
    let quads = runtime
        .sprite_instances()?
        .into_iter()
        .map(|instance| {
            let texture_index = catalog
                .index(instance.texture_id)
                .ok_or("Runtime sprite texture is missing from the presentation catalog")?;
            Ok(SpriteQuad {
                texture_index,
                corners: instance.corners,
                tint: instance.tint,
            })
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    Ok((quads, camera))
}

#[cfg(not(test))]
pub(super) fn build_sprite_scene(
    gateway: &CommandGateway,
    catalog: &TextureCatalog,
) -> Result<(SpriteScene, SpriteCamera), Box<dyn Error>> {
    let (quads, camera) = extract_2d_quads_and_camera(gateway, catalog)?;
    let textures = catalog
        .textures
        .iter()
        .map(|texture| SpriteTexture {
            width: texture.width,
            height: texture.height,
            rgba: texture.rgba.clone(),
        })
        .collect();
    let scene = SpriteScene { textures, quads };
    scene.validate()?;
    Ok((scene, camera))
}
