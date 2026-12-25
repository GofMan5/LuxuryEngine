//! Bounded PNG texture catalog for referenced sprite assets; no ECS, world transforms or GPU.
use super::{LoadedProject, MAX_SOURCE_BYTES, Uuid, invalid, load_project, read_document, resolve};
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, Cursor},
    path::Path,
};

const MAX_DIMENSION: u32 = 2048;
const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

/// Decoded textures plus persistent asset UUID -> texture-table index. World-space sprite
/// quads are owned by `luxury-runtime`, which is authoritative for runtime transforms.
#[derive(Debug)]
pub struct TextureCatalog {
    pub textures: Vec<TexturePixels>,
    indices: BTreeMap<Uuid, usize>,
}

impl TextureCatalog {
    pub fn index(&self, texture: Uuid) -> Option<usize> {
        self.indices.get(&texture).copied()
    }
}

/// Top-to-bottom rows of straight-alpha RGBA8, interpreted as sRGB by the renderer.
#[derive(Debug)]
pub struct TexturePixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Loads and decodes PNGs referenced by sprite entities; returns no quads or world matrices.
/// Retains at most 64 MiB RGBA. Decoder allocations have a best-effort 64 MiB budget in
/// addition to retained pixels and bounded compressed input. Same quiescent-project/TOCTOU
/// limitations as `load_project`; not an MCP sandbox.
pub fn load_texture_catalog(root: &Path) -> io::Result<TextureCatalog> {
    let project = load_project(root)?;
    texture_catalog(&project, root)
}

/// Decodes textures for an already loaded project. `root` is canonicalized for reads.
pub fn texture_catalog(project: &LoadedProject, root: &Path) -> io::Result<TextureCatalog> {
    let root = root.canonicalize()?;
    let assets: HashMap<_, _> = project
        .manifest
        .assets
        .iter()
        .map(|asset| (asset.id, &asset.path))
        .collect();
    let mut catalog = TextureCatalog {
        textures: Vec::new(),
        indices: BTreeMap::new(),
    };
    let mut used_bytes = 0;
    for entity in &project.scene.entities {
        let Some(sprite) = &entity.sprite else {
            continue;
        };
        if catalog.indices.contains_key(&sprite.texture) {
            continue;
        }
        let relative = assets
            .get(&sprite.texture)
            .ok_or_else(|| invalid("Missing sprite asset"))?;
        let bytes = read_document(&resolve(&root, relative)?, MAX_SOURCE_BYTES as usize)?;
        let texture = decode_png(&bytes, MAX_RGBA_BYTES - used_bytes)?;
        used_bytes += texture.rgba.len();
        let index = catalog.textures.len();
        catalog.textures.push(texture);
        catalog.indices.insert(sprite.texture, index);
    }
    Ok(catalog)
}

fn rgba_size(width: u32, height: u32, remaining: usize) -> io::Result<usize> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(invalid("PNG dimensions must be within 1..2048"));
    }
    let size = width as usize * height as usize * 4;
    if size > remaining {
        return Err(invalid("Presentation exceeds 64 MiB RGBA budget"));
    }
    Ok(size)
}

pub(crate) fn decode_png_bounded(bytes: &[u8], rel: &str) -> io::Result<TexturePixels> {
    decode_png(bytes, MAX_RGBA_BYTES).map_err(|e| invalid(format!("PNG '{rel}': {e}")))
}

fn decode_png(bytes: &[u8], remaining: usize) -> io::Result<TexturePixels> {
    if bytes.len() > MAX_SOURCE_BYTES as usize {
        return Err(invalid("PNG input exceeds 16 MiB"));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_RGBA_BYTES as u64);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| invalid("Invalid PNG header or decode limits"))?;
    let (width, height) = decoder.dimensions();
    let expected = rgba_size(width, height, remaining)?;
    // Explicitly reserve the output allocation, as ImageReader::decode does.
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(
        (MAX_RGBA_BYTES as u64)
            .checked_sub(decoder.total_bytes())
            .ok_or_else(|| invalid("PNG decoded storage exceeds decoder budget"))?,
    );
    decoder
        .set_limits(limits)
        .map_err(|_| invalid("PNG decoder limits rejected"))?;
    let rgba = image::DynamicImage::from_decoder(decoder)
        .map_err(|_| invalid("Invalid or truncated PNG pixels"))?
        .into_rgba8()
        .into_raw();
    if rgba.len() != expected {
        return Err(invalid("PNG decoded RGBA size mismatch"));
    }
    Ok(TexturePixels {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(
                &vec![255; width as usize * height as usize * 4],
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn fixture_decodes_texture_catalog_without_world_quads() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
        let project = load_project(&root).unwrap();
        let catalog = texture_catalog(&project, &root).unwrap();
        assert_eq!(catalog.textures.len(), 1);
        let texture = &catalog.textures[0];
        assert_eq!(
            catalog.index(project.manifest.assets[0].id),
            Some(0),
            "sprite asset UUID must resolve to the decoded texture"
        );
        assert_eq!(catalog.index(Uuid::from_u128(1)), None);
        assert_eq!(
            texture.rgba.len(),
            texture.width as usize * texture.height as usize * 4
        );
        assert!(
            texture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }

    #[test]
    fn png_limits_and_failures() {
        let bytes = png(2, 2);
        assert_eq!(decode_png(&bytes, 16).unwrap().rgba, vec![255; 16]);
        assert!(decode_png(&bytes, 15).is_err());
        assert!(decode_png(b"not PNG", MAX_RGBA_BYTES).is_err());
        assert!(decode_png(&bytes[..bytes.len() / 2], MAX_RGBA_BYTES).is_err());
        assert!(decode_png(&png(2049, 1), MAX_RGBA_BYTES).is_err());
        assert!(decode_png(&vec![0; MAX_SOURCE_BYTES as usize + 1], MAX_RGBA_BYTES).is_err());
        assert!(rgba_size(0, 1, MAX_RGBA_BYTES).is_err());
        let one = rgba_size(2048, 2048, MAX_RGBA_BYTES).unwrap();
        let mut remaining = MAX_RGBA_BYTES;
        for _ in 0..4 {
            remaining -= rgba_size(2048, 2048, remaining).unwrap();
        }
        assert_eq!(one * 4, MAX_RGBA_BYTES);
        assert!(rgba_size(1, 1, remaining).is_err());
    }
}
