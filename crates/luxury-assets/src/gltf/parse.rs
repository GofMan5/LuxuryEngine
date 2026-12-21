//! glTF 2.0 bounded buffer, PNG image, and dense accessor readers.
use super::schema::{
    FLOAT, JsonAccessor, JsonBufferView, JsonIndex, UNSIGNED_BYTE, UNSIGNED_INT, UNSIGNED_SHORT,
    malformed,
};
use super::{GltfError, Image, MAX_BUFFER_BYTES};
use glam::{Mat4, Vec3};
use std::{io, path::Path};

// ------------------------------------------------------------------- buffers

pub(super) type Reader<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, GltfError>;

/// A buffer or image `uri` as this subset accepts it: strictly portable,
/// relative to the glTF document, with `/` separators only, no traversal,
/// no Windows drive/root/UNC/device/ADS syntax, no reserved device names,
/// no trailing dots/spaces, and no scheme.
/// Data URIs and GLB chunks are diagnosed separately.
fn check_relative_uri(uri: &str) -> Result<(), GltfError> {
    if uri.is_empty()
        || uri.len() > 240
        || uri.contains("://")
        || uri.starts_with("data:")
        || uri
            .chars()
            .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
    {
        return Err(GltfError::Unsupported("uri (must be a relative path)"));
    }
    for component in uri.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with(['.', ' '])
        {
            return Err(GltfError::Unsupported("uri (must be a relative path)"));
        }
        let stem = component
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(*prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
        if reserved {
            return Err(GltfError::Unsupported("uri (must be a relative path)"));
        }
    }
    let path = Path::new(uri);
    if path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(GltfError::Unsupported("uri (must be a relative path)"));
    }
    Ok(())
}

pub(super) fn load_buffers(index: &JsonIndex, read: Reader<'_>) -> Result<Vec<Vec<u8>>, GltfError> {
    let mut out = Vec::with_capacity(index.buffers.len());
    for (i, buffer) in index.buffers.iter().enumerate() {
        if buffer.byte_length > MAX_BUFFER_BYTES {
            return Err(GltfError::TooLarge("buffers[].byteLength"));
        }
        let Some(uri) = buffer.uri.as_deref() else {
            return Err(GltfError::Unsupported(
                "buffers[] without uri (GLB binary chunks are not imported)",
            ));
        };
        if uri.starts_with("data:") {
            return Err(GltfError::Unsupported(
                "buffers[].uri data: (embedded base64)",
            ));
        }
        check_relative_uri(uri)?;
        let bytes = read(uri).map_err(|e| GltfError::Io(format!("buffers[{i}] {e}")))?;
        if bytes.len() < buffer.byte_length {
            return Err(malformed("buffers[].byteLength exceeds the file"));
        }
        out.push(bytes);
    }
    Ok(out)
}
/// Reads at most `limit` bytes, refusing a larger file instead of loading it.
pub(super) fn read_bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    use io::Read;
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("file exceeds the import limit"));
    }
    Ok(bytes)
}

pub(super) fn slice_of<'a>(
    buffers: &'a [Vec<u8>],
    view: &JsonBufferView,
) -> Result<&'a [u8], GltfError> {
    let buffer = buffers
        .get(view.buffer)
        .ok_or_else(|| malformed("bufferViews[].buffer"))?;
    let end = view
        .byte_offset
        .checked_add(view.byte_length)
        .ok_or_else(|| malformed("bufferViews[] byte range overflow"))?;
    if end > buffer.len() {
        return Err(malformed("bufferViews[] lies outside its buffer"));
    }
    Ok(&buffer[view.byte_offset..end])
}

// -------------------------------------------------------------------- images

pub(super) fn load_images(
    index: &JsonIndex,
    views: &[&[u8]],
    read: Reader<'_>,
) -> Result<Vec<Image>, GltfError> {
    index
        .images
        .iter()
        .enumerate()
        .map(|(i, image)| {
            let bytes: Vec<u8> = if let Some(uri) = image.uri.as_deref() {
                if uri.starts_with("data:") {
                    return Err(GltfError::Unsupported("images[].uri data:"));
                }
                check_relative_uri(uri)?;
                read(uri).map_err(|e| GltfError::Io(format!("images[{i}] {e}")))?
            } else if let Some(view) = image.buffer_view {
                views
                    .get(view)
                    .ok_or_else(|| malformed("images[].bufferView"))?
                    .to_vec()
            } else {
                return Err(GltfError::Unsupported("images[] without uri or bufferView"));
            };
            if image
                .mime_type
                .as_deref()
                .is_some_and(|mime| mime != "image/png")
            {
                return Err(GltfError::Unsupported("images (only image/png)"));
            }
            // PNG only, the same decoder the 2D texture catalog relies on.
            // The signature is checked first so the two failures stay
            // distinct: a corrupt PNG is malformed data, a JPEG (or any other
            // recognised format) is an unsupported feature.
            const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
                if image::guess_format(&bytes).is_ok() {
                    return Err(GltfError::Unsupported("images (only PNG is decoded)"));
                }
                return Err(malformed("images[] is not a valid PNG"));
            }
            let decoded = image::load_from_memory(&bytes)
                .map_err(|_| malformed("images[] is not a valid PNG"))?;
            let rgba = decoded.to_rgba8();
            let (width, height) = rgba.dimensions();
            Ok(Image {
                width,
                height,
                rgba: rgba.into_raw(),
            })
        })
        .collect()
}

// ------------------------------------------------------------------ accessors

/// Bounds a dense accessor against its view and returns both.
fn dense<'a>(
    accessors: &'a [JsonAccessor],
    views: &[&'a [u8]],
    index: usize,
) -> Result<(&'a JsonAccessor, &'a [u8]), GltfError> {
    let accessor = accessors
        .get(index)
        .ok_or_else(|| malformed("accessor index out of range"))?;
    if accessor.sparse.is_some() {
        return Err(GltfError::Unsupported("accessors[].sparse"));
    }
    let view = views
        .get(
            accessor
                .buffer_view
                .ok_or_else(|| malformed("accessors[].bufferView"))?,
        )
        .ok_or_else(|| malformed("accessors[].bufferView out of range"))?;
    if accessor.byte_offset > view.len() {
        return Err(malformed("accessor reads past its bufferView"));
    }
    Ok((accessor, view))
}

fn component_count(kind: &str) -> Option<usize> {
    match kind {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" => Some(4),
        _ => None,
    }
}

/// Reads `count × components` little-endian FLOATs from a dense accessor.
pub(super) fn read_floats(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
    components: usize,
) -> Result<Vec<f32>, GltfError> {
    let (accessor, view) = dense(accessors, views, index)?;
    if accessor.component_type != FLOAT {
        return Err(GltfError::Unsupported(
            "accessors (only FLOAT vertex attributes)",
        ));
    }
    if component_count(&accessor.kind) != Some(components) {
        return Err(malformed("accessors[].type does not match the attribute"));
    }
    let byte_len = 4usize
        .checked_mul(components)
        .and_then(|s| s.checked_mul(accessor.count))
        .ok_or(GltfError::TooLarge("accessor"))?;
    let needed = accessor
        .byte_offset
        .checked_add(byte_len)
        .ok_or(GltfError::TooLarge("accessor"))?;
    if needed > view.len() {
        return Err(malformed("accessor reads past its bufferView"));
    }
    let (chunks, _) = view[accessor.byte_offset..needed].as_chunks::<4>();
    Ok(chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

pub(super) fn read_vec3(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<Vec3>, GltfError> {
    let flat = read_floats(accessors, views, index, 3)?;
    let (chunks, _) = flat.as_chunks::<3>();
    Ok(chunks.iter().map(|c| Vec3::new(c[0], c[1], c[2])).collect())
}

pub(super) fn read_vec2(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<[f32; 2]>, GltfError> {
    let flat = read_floats(accessors, views, index, 2)?;
    let (chunks, _) = flat.as_chunks::<2>();
    Ok(chunks.to_vec())
}

/// Reads `count` 4×4 column-major FLOAT matrices from a dense accessor.
pub(super) fn read_mat4(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<Mat4>, GltfError> {
    let (accessor, view) = dense(accessors, views, index)?;
    if accessor.component_type != FLOAT {
        return Err(GltfError::Unsupported("accessors (only FLOAT matrices)"));
    }
    if accessor.kind != "MAT4" {
        return Err(malformed("accessors[].type is not MAT4 for a matrix"));
    }
    let byte_len = 64usize
        .checked_mul(accessor.count)
        .ok_or(GltfError::TooLarge("matrix accessor"))?;
    let needed = accessor
        .byte_offset
        .checked_add(byte_len)
        .ok_or(GltfError::TooLarge("matrix accessor"))?;
    if needed > view.len() {
        return Err(malformed("accessor reads past its bufferView"));
    }
    let (scalars, _) = view[accessor.byte_offset..needed].as_chunks::<4>();
    let (matrices, _) = scalars.as_chunks::<16>();
    Ok(matrices
        .iter()
        .map(|c| {
            let mut columns = [0f32; 16];
            for (slot, raw) in columns.iter_mut().zip(c) {
                *slot = f32::from_le_bytes(*raw);
            }
            Mat4::from_cols_array(&columns)
        })
        .collect())
}

/// Reads `count × 4` unsigned byte or short joint indices (`JOINTS_0`).
pub(super) fn read_joints(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<[u8; 4]>, GltfError> {
    let (accessor, view) = dense(accessors, views, index)?;
    let size: usize = match accessor.component_type {
        UNSIGNED_BYTE => 1,
        UNSIGNED_SHORT => 2,
        _ => {
            return Err(GltfError::Unsupported(
                "accessors[].componentType (JOINTS_0: UNSIGNED_BYTE or UNSIGNED_SHORT)",
            ));
        }
    };
    if accessor.kind != "VEC4" {
        return Err(malformed("accessors[].type is not VEC4 for JOINTS_0"));
    }
    let byte_len = size
        .checked_mul(4)
        .and_then(|s| s.checked_mul(accessor.count))
        .ok_or(GltfError::TooLarge("joints accessor"))?;
    let needed = accessor
        .byte_offset
        .checked_add(byte_len)
        .ok_or(GltfError::TooLarge("joints accessor"))?;
    if needed > view.len() {
        return Err(malformed("accessor reads past its bufferView"));
    }
    let bytes = &view[accessor.byte_offset..needed];
    let mut out = Vec::with_capacity(accessor.count);
    for step in bytes.chunks_exact(4 * size) {
        let mut joints = [0u8; 4];
        for (slot, raw) in joints.iter_mut().zip(step.chunks_exact(size)) {
            let value = if size == 1 {
                u16::from(raw[0])
            } else {
                u16::from_le_bytes([raw[0], raw[1]])
            };
            // A joint index above 255 cannot name one of ≤ 64 joints.
            *slot = u8::try_from(value).map_err(|_| malformed("JOINTS_0 index out of range"))?;
        }
        out.push(joints);
    }
    Ok(out)
}

pub(super) fn read_vec4(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<[f32; 4]>, GltfError> {
    let flat = read_floats(accessors, views, index, 4)?;
    let (chunks, _) = flat.as_chunks::<4>();
    Ok(chunks.to_vec())
}

pub(super) fn read_indices(
    accessors: &[JsonAccessor],
    views: &[&[u8]],
    index: usize,
) -> Result<Vec<u32>, GltfError> {
    let (accessor, view) = dense(accessors, views, index)?;
    if accessor.kind != "SCALAR" {
        return Err(malformed("indices accessor is not SCALAR"));
    }
    let size: usize = match accessor.component_type {
        UNSIGNED_SHORT => 2,
        UNSIGNED_INT => 4,
        FLOAT => {
            return Err(GltfError::Unsupported(
                "accessors (only UNSIGNED_SHORT/UNSIGNED_INT indices)",
            ));
        }
        _ => {
            return Err(GltfError::Unsupported(
                "accessors[].componentType (indices)",
            ));
        }
    };
    let byte_len = size
        .checked_mul(accessor.count)
        .ok_or(GltfError::TooLarge("indices accessor"))?;
    let needed = accessor
        .byte_offset
        .checked_add(byte_len)
        .ok_or(GltfError::TooLarge("indices accessor"))?;
    if needed > view.len() {
        return Err(malformed("indices accessor reads past its bufferView"));
    }
    let bytes = &view[accessor.byte_offset..needed];
    Ok(match accessor.component_type {
        UNSIGNED_SHORT => {
            let (chunks, _) = bytes.as_chunks::<2>();
            chunks
                .iter()
                .map(|c| u32::from(u16::from_le_bytes(*c)))
                .collect()
        }
        _ => {
            let (chunks, _) = bytes.as_chunks::<4>();
            chunks.iter().map(|c| u32::from_le_bytes(*c)).collect()
        }
    })
}
