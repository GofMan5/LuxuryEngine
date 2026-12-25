//! Content-addressed binary asset cache under `<project_root>/.luxury/cache/`.
//!
//! Stores decoded [`StaticModel`] blobs keyed by asset UUID with a SHA-256
//! digest of the source `.gltf` and all referenced `.bin`/`.png` files so
//! startup avoids re-parsing JSON, re-decompressing PNGs, and regenerating
//! vertex tangents when source assets are unchanged. Corrupt, truncated,
//! mismatched, or symlinked/reparse cache entries are safely ignored or rejected.

use crate::{MANIFEST_FILE, MAX_MANIFEST_BYTES, MAX_SOURCE_BYTES, ProjectManifest, Uuid, invalid};
#[cfg(windows)]
use cap_fs_ext::OsMetadataExt as _;
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use glam::{Mat4, Quat, Vec3};
use luxury_assets::{
    Animation, Channel, ChannelValues, GltfError, Image, Mesh, Node, Primitive, Skin, SkinWeights,
    StaticModel, TrsPath, load_gltf_with,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"LUXCOOK1";
const FORMAT_VERSION: u32 = 3;
const MAX_COOKED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_COOKED_VERTICES: usize = 1_000_000;
const MAX_COOKED_INDICES: usize = 3_000_000;
const MAX_COOKED_JOINTS: usize = 64;
const MAX_COOKED_ANIMATIONS: usize = 16;
const MAX_COOKED_KEYS: usize = 100_000;
const CACHE_SUBDIR: &str = ".luxury/cache";

/// Summary returned by [`cook_project_cache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookSummary {
    pub total_models: usize,
    pub cooked: usize,
    pub up_to_date: usize,
    pub total_cache_bytes: u64,
}

/// Computes content-addressed cache digest for a `.gltf` and all referenced
/// local resource slices in deterministic path order.
pub(crate) fn compute_source_hash(
    asset_path: &str,
    gltf_bytes: &[u8],
    deps: &BTreeMap<String, Vec<u8>>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(FORMAT_VERSION.to_le_bytes());
    hasher.update(asset_path.as_bytes());
    hasher.update((gltf_bytes.len() as u64).to_le_bytes());
    hasher.update(gltf_bytes);
    for (uri, bytes) in deps {
        hasher.update((uri.len() as u32).to_le_bytes());
        hasher.update(uri.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
    hasher.finalize().into()
}

/// Attempts to decode a pre-cooked cache entry inside `<root>/.luxury/cache/<id>.bin`.
/// Returns `Ok(None)` if missing, outdated (`source_hash` mismatch), corrupt,
/// or rejected by link/bounds checks so callers fall back cleanly to raw glTF.
pub(crate) fn try_load_cached_model_from_dir(
    root_dir: &Dir,
    asset_id: Uuid,
    expected_hash: &[u8; 32],
) -> Option<StaticModel> {
    let cache_dir = open_cache_dir(root_dir, false).ok()??;
    let file_name = format!("{asset_id}.bin");
    let mut opts = OpenOptions::new();
    opts.read(true);
    opts.follow(FollowSymlinks::No);
    let file = cache_dir.open_with(&file_name, &opts).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || is_reparse(&meta) || meta.len() > MAX_COOKED_BYTES {
        return None;
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_COOKED_BYTES + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > MAX_COOKED_BYTES {
        return None;
    }
    decode_cooked_model(&buf, expected_hash).ok()
}

#[derive(serde::Deserialize)]
struct MinimalGltfUris {
    #[serde(default)]
    buffers: Vec<MinimalUri>,
    #[serde(default)]
    images: Vec<MinimalUri>,
}

#[derive(serde::Deserialize)]
struct MinimalUri {
    uri: Option<String>,
}

/// Loads a `.gltf` asset using `<root>/.luxury/cache/<asset_id>.bin` when the
/// content-addressed SHA-256 of `.gltf` + all referenced `.bin`/`.png` matches;
/// falls back cleanly to raw `load_gltf_with` without re-reading already-fetched files.
pub(crate) fn load_gltf_or_cached_from_dir(
    root_dir: &Dir,
    asset_id: Uuid,
    asset_path: &str,
    gltf_bytes: &[u8],
) -> io::Result<StaticModel> {
    let parent_rel = Path::new(asset_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(""));
    let mut deps: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let has_cache_dir = open_cache_dir(root_dir, false).ok().flatten().is_some();
    if has_cache_dir && let Ok(parsed) = serde_json::from_slice::<MinimalGltfUris>(gltf_bytes) {
        let mut all_deps_ok = true;
        for entry in parsed.buffers.into_iter().chain(parsed.images) {
            let Some(uri) = entry.uri else { continue };
            if crate::validate_relative_path(&uri).is_err() {
                all_deps_ok = false;
                break;
            }
            if let std::collections::btree_map::Entry::Vacant(e) = deps.entry(uri) {
                let rel = parent_rel.join(e.key());
                match read_regular_bounded(root_dir, &rel, MAX_SOURCE_BYTES) {
                    Ok(bytes) => {
                        e.insert(bytes);
                    }
                    Err(_) => {
                        all_deps_ok = false;
                        break;
                    }
                }
            }
        }
        if all_deps_ok {
            let hash = compute_source_hash(asset_path, gltf_bytes, &deps);
            if let Some(model) = try_load_cached_model_from_dir(root_dir, asset_id, &hash) {
                return Ok(model);
            }
        }
    }
    load_gltf_with(gltf_bytes, |uri| {
        if let Some(bytes) = deps.get(uri) {
            return Ok(bytes.clone());
        }
        read_regular_bounded(root_dir, &parent_rel.join(uri), MAX_SOURCE_BYTES)
            .map_err(|e| GltfError::Io(e.to_string()))
    })
    .map_err(|e| invalid(format!("Asset {asset_path} is not importable: {e}")))
}

/// Cooks all `.gltf` assets declared in `luxury.project.json` under `root` into
/// `<root>/.luxury/cache/<asset_id>.bin` using atomic temp+rename replacement
/// and rejecting symlinks/reparse points.
pub fn cook_project_cache(root: &Path) -> io::Result<CookSummary> {
    crate::reject_links(root)?;
    let canonical = root.canonicalize()?;
    if !canonical.is_dir() {
        return Err(invalid("Project root must be a directory"));
    }
    let root_dir = Dir::open_ambient_dir(&canonical, cap_std::ambient_authority())?;
    let manifest_bytes = read_regular_bounded(
        &root_dir,
        Path::new(MANIFEST_FILE),
        MAX_MANIFEST_BYTES as u64,
    )?;
    let manifest = ProjectManifest::parse(&manifest_bytes)?;
    let cache_dir = open_cache_dir(&root_dir, true)?
        .ok_or_else(|| invalid("Failed to open .luxury/cache directory"))?;

    let mut summary = CookSummary {
        total_models: 0,
        cooked: 0,
        up_to_date: 0,
        total_cache_bytes: 0,
    };

    for asset in &manifest.assets {
        if !Path::new(&asset.path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gltf"))
        {
            continue;
        }
        summary.total_models += 1;
        let gltf_bytes = read_regular_bounded(&root_dir, Path::new(&asset.path), MAX_SOURCE_BYTES)?;
        let parent_rel = Path::new(&asset.path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(""));
        let deps = std::sync::Mutex::new(BTreeMap::new());
        let model = load_gltf_with(&gltf_bytes, |uri| {
            let rel = parent_rel.join(uri);
            let data = read_regular_bounded(&root_dir, &rel, MAX_SOURCE_BYTES)
                .map_err(|e| GltfError::Io(e.to_string()))?;
            if let Ok(mut guard) = deps.lock() {
                guard.insert(uri.to_owned(), data.clone());
            }
            Ok(data)
        })
        .map_err(|e| invalid(format!("Asset {} is not importable: {e}", asset.path)))?;

        let deps = deps.into_inner().unwrap_or_default();
        let source_hash = compute_source_hash(&asset.path, &gltf_bytes, &deps);
        let cache_name = format!("{}.bin", asset.id);
        let up_to_date =
            try_load_cached_model_from_dir(&root_dir, asset.id, &source_hash).is_some();
        if up_to_date {
            if let Ok(meta) = cache_dir.symlink_metadata(&cache_name) {
                summary.total_cache_bytes += meta.len();
            }
            summary.up_to_date += 1;
            continue;
        }

        let encoded = encode_cooked_model(&model, &source_hash)?;
        let tmp_name = format!("{}.tmp", asset.id);
        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        opts.follow(FollowSymlinks::No);
        {
            let mut f = cache_dir.open_with(&tmp_name, &opts)?;
            f.write_all(&encoded)?;
            f.flush()?;
        }
        match cache_dir.symlink_metadata(&cache_name) {
            Ok(meta) if meta.is_file() && !is_reparse(&meta) => {
                cache_dir.remove_file(&cache_name)?;
            }
            Ok(_) => return Err(invalid("Refusing unsafe existing .luxury/cache target")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        cache_dir.rename(&tmp_name, &cache_dir, &cache_name)?;
        summary.cooked += 1;
        summary.total_cache_bytes += encoded.len() as u64;
    }

    Ok(summary)
}

fn open_cache_dir(root_dir: &Dir, create: bool) -> io::Result<Option<Dir>> {
    let mut cur = root_dir.try_clone()?;
    for component in [".luxury", "cache"] {
        match cur.open_dir(component) {
            Ok(next) => {
                let meta = cur.symlink_metadata(component)?;
                if is_reparse(&meta) {
                    return Err(invalid("Refusing reparse point inside .luxury/cache"));
                }
                cur = next;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !create {
                    return Ok(None);
                }
                cur.create_dir(component)?;
                let next = cur.open_dir(component)?;
                let meta = cur.symlink_metadata(component)?;
                if is_reparse(&meta) {
                    return Err(invalid("Refusing reparse point inside .luxury/cache"));
                }
                cur = next;
            }
            Err(e) => return Err(e),
        }
    }
    let _ = CACHE_SUBDIR;
    Ok(Some(cur))
}

pub(crate) fn read_regular_bounded(
    root_dir: &Dir,
    relative: &Path,
    limit: u64,
) -> io::Result<Vec<u8>> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    opts.follow(FollowSymlinks::No);
    let file = root_dir.open_with(relative, &opts)?;
    let meta = file.metadata()?;
    if !meta.is_file() || is_reparse(&meta) || meta.len() > limit {
        return Err(invalid(
            "File must be regular, non-linked, and within size budget",
        ));
    }
    let mut out = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut out)?;
    if out.len() as u64 > limit {
        return Err(invalid("File exceeds byte budget"));
    }
    Ok(out)
}

pub(crate) fn is_reparse_entry(meta: &cap_std::fs::Metadata) -> bool {
    is_reparse(meta)
}

fn is_reparse(meta: &cap_std::fs::Metadata) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let _ = meta;
    #[cfg(windows)]
    {
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Checks if a standard path has a reparse point (for std callers).
pub(crate) fn path_root_dir(root: &Path) -> io::Result<Dir> {
    let _ = fs::metadata(root)?;
    Dir::open_ambient_dir(root, cap_std::ambient_authority())
}

// ---------------------------------------------------------------------------
// Deterministic binary codec (LUXCOOK1 v2)
// ---------------------------------------------------------------------------

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(64 * 1024),
        }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, slice: &[u8]) {
        self.u32(slice.len() as u32);
        self.buf.extend_from_slice(slice);
    }
    fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(v) => {
                self.u8(1);
                self.bytes(v.as_bytes());
            }
            None => self.u8(0),
        }
    }
    fn opt_u32(&mut self, v: Option<usize>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u32(x as u32);
            }
            None => self.u8(0),
        }
    }
    fn mat4(&mut self, m: &Mat4) {
        for v in m.to_cols_array() {
            self.f32(v);
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| invalid("Cooked asset overflow"))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| invalid("Truncated cooked asset"))?;
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> io::Result<u32> {
        let b: [u8; 4] = self.take(4)?.try_into().map_err(|_| invalid("bad u32"))?;
        Ok(u32::from_le_bytes(b))
    }
    fn f32(&mut self) -> io::Result<f32> {
        let b: [u8; 4] = self.take(4)?.try_into().map_err(|_| invalid("bad f32"))?;
        let v = f32::from_le_bytes(b);
        if !v.is_finite() {
            return Err(invalid("Non-finite float in cooked cache"));
        }
        Ok(v)
    }
    fn bytes(&mut self, max_len: usize) -> io::Result<&'a [u8]> {
        let len = self.u32()? as usize;
        if len > max_len {
            return Err(invalid("Cooked slice exceeds limit"));
        }
        self.take(len)
    }
    fn opt_str(&mut self) -> io::Result<Option<String>> {
        match self.u8()? {
            0 => Ok(None),
            1 => {
                let raw = self.bytes(1024)?;
                let s = String::from_utf8(raw.to_vec())
                    .map_err(|_| invalid("Invalid UTF-8 in cooked cache"))?;
                Ok(Some(s))
            }
            _ => Err(invalid("Invalid bool tag in cooked cache")),
        }
    }
    fn opt_u32(&mut self) -> io::Result<Option<usize>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.u32()? as usize)),
            _ => Err(invalid("Invalid opt_u32 tag in cooked cache")),
        }
    }
    fn mat4(&mut self) -> io::Result<Mat4> {
        let mut arr = [0.0f32; 16];
        for slot in &mut arr {
            *slot = self.f32()?;
        }
        Ok(Mat4::from_cols_array(&arr))
    }
}

pub(crate) fn encode_cooked_model(
    model: &StaticModel,
    source_hash: &[u8; 32],
) -> io::Result<Vec<u8>> {
    let mut w = Writer::new();
    w.buf.extend_from_slice(MAGIC);
    w.u32(FORMAT_VERSION);
    w.buf.extend_from_slice(source_hash);

    w.u32(model.meshes.len() as u32);
    for mesh in &model.meshes {
        w.opt_str(&mesh.name);
        w.u32(mesh.primitives.len() as u32);
        for p in &mesh.primitives {
            w.u32(p.positions.len() as u32);
            for v in &p.positions {
                w.f32(v.x);
                w.f32(v.y);
                w.f32(v.z);
            }
            for n in &p.normals {
                w.f32(n.x);
                w.f32(n.y);
                w.f32(n.z);
            }
            for t in &p.tangents {
                for x in t {
                    w.f32(*x);
                }
            }
            for uv in &p.uvs {
                w.f32(uv[0]);
                w.f32(uv[1]);
            }
            w.u32(p.indices.len() as u32);
            for &idx in &p.indices {
                w.u32(idx);
            }
            w.opt_u32(p.base_color);
            w.opt_u32(p.normal_texture);
            w.f32(p.normal_scale);
            w.opt_u32(p.metallic_roughness_texture);
            w.opt_u32(p.occlusion_texture);
            w.f32(p.occlusion_strength);
            w.opt_u32(p.emissive_texture);
            for v in p.emissive_factor {
                w.f32(v);
            }
            for v in p.base_color_factor {
                w.f32(v);
            }
            w.f32(p.metallic);
            w.f32(p.roughness);
            match &p.skin {
                Some(sw) => {
                    w.u8(1);
                    for j in &sw.joints {
                        w.buf.extend_from_slice(j);
                    }
                    for wg in &sw.weights {
                        for x in wg {
                            w.f32(*x);
                        }
                    }
                }
                None => w.u8(0),
            }
        }
    }

    w.u32(model.nodes.len() as u32);
    for n in &model.nodes {
        w.opt_str(&n.name);
        w.opt_u32(n.mesh);
        w.mat4(&n.local);
        w.u32(n.children.len() as u32);
        for &c in &n.children {
            w.u32(c as u32);
        }
    }
    w.u32(model.world.len() as u32);
    for m in &model.world {
        w.mat4(m);
    }
    w.u32(model.roots.len() as u32);
    for &r in &model.roots {
        w.u32(r as u32);
    }
    w.u32(model.images.len() as u32);
    for img in &model.images {
        w.u32(img.width);
        w.u32(img.height);
        w.bytes(&img.rgba);
    }
    w.u32(model.skins.len() as u32);
    for skin in &model.skins {
        w.opt_str(&skin.name);
        w.u32(skin.joints.len() as u32);
        for &j in &skin.joints {
            w.u32(j as u32);
        }
        w.u32(skin.inverse_bind.len() as u32);
        for m in &skin.inverse_bind {
            w.mat4(m);
        }
    }
    w.u32(model.node_skins.len() as u32);
    for &ns in &model.node_skins {
        w.opt_u32(ns);
    }
    w.u32(model.parents.len() as u32);
    for &pa in &model.parents {
        w.opt_u32(pa);
    }
    w.u32(model.animations.len() as u32);
    for anim in &model.animations {
        w.opt_str(&anim.name);
        w.u32(anim.channels.len() as u32);
        for ch in &anim.channels {
            w.u32(ch.node as u32);
            w.u8(match ch.path {
                TrsPath::Translation => 0,
                TrsPath::Rotation => 1,
                TrsPath::Scale => 2,
            });
            w.u8(match ch.interpolation {
                luxury_assets::Interpolation::Linear => 0,
                luxury_assets::Interpolation::Step => 1,
                luxury_assets::Interpolation::CubicSpline => 2,
            });
            w.u32(ch.times.len() as u32);
            for &t in &ch.times {
                w.f32(t);
            }
            match &ch.values {
                ChannelValues::Translations(vals) | ChannelValues::Scales(vals) => {
                    for v in vals {
                        w.f32(v.x);
                        w.f32(v.y);
                        w.f32(v.z);
                    }
                }
                ChannelValues::Rotations(vals) => {
                    for q in vals {
                        w.f32(q.x);
                        w.f32(q.y);
                        w.f32(q.z);
                        w.f32(q.w);
                    }
                }
            }
        }
    }

    if w.buf.len() as u64 > MAX_COOKED_BYTES {
        return Err(invalid("Cooked model exceeds byte budget"));
    }
    Ok(w.buf)
}

pub(crate) fn decode_cooked_model(
    data: &[u8],
    expected_hash: &[u8; 32],
) -> io::Result<StaticModel> {
    let mut r = Reader::new(data);
    if r.take(8)? != MAGIC {
        return Err(invalid("Cooked asset magic mismatch"));
    }
    if r.u32()? != FORMAT_VERSION {
        return Err(invalid("Cooked asset version mismatch"));
    }
    if r.take(32)? != expected_hash {
        return Err(invalid("Cooked asset source hash mismatch"));
    }

    let mesh_count = r.u32()? as usize;
    if mesh_count > 4096 {
        return Err(invalid("Too many cooked meshes"));
    }
    let mut meshes = Vec::with_capacity(mesh_count);
    for _ in 0..mesh_count {
        let name = r.opt_str()?;
        let prim_count = r.u32()? as usize;
        if prim_count > 4096 {
            return Err(invalid("Too many cooked primitives"));
        }
        let mut primitives = Vec::with_capacity(prim_count);
        for _ in 0..prim_count {
            let vcount = r.u32()? as usize;
            if vcount > MAX_COOKED_VERTICES {
                return Err(invalid("Too many cooked vertices"));
            }
            let mut positions = Vec::with_capacity(vcount);
            for _ in 0..vcount {
                positions.push(Vec3::new(r.f32()?, r.f32()?, r.f32()?));
            }
            let mut normals = Vec::with_capacity(vcount);
            for _ in 0..vcount {
                normals.push(Vec3::new(r.f32()?, r.f32()?, r.f32()?));
            }
            let mut tangents = Vec::with_capacity(vcount);
            for _ in 0..vcount {
                tangents.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
            }
            let mut uvs = Vec::with_capacity(vcount);
            for _ in 0..vcount {
                uvs.push([r.f32()?, r.f32()?]);
            }
            let icount = r.u32()? as usize;
            if icount > MAX_COOKED_INDICES {
                return Err(invalid("Too many cooked indices"));
            }
            let mut indices = Vec::with_capacity(icount);
            for _ in 0..icount {
                indices.push(r.u32()?);
            }
            let base_color = r.opt_u32()?;
            let normal_texture = r.opt_u32()?;
            let normal_scale = r.f32()?;
            let metallic_roughness_texture = r.opt_u32()?;
            let occlusion_texture = r.opt_u32()?;
            let occlusion_strength = r.f32()?;
            let emissive_texture = r.opt_u32()?;
            let emissive_factor = [r.f32()?, r.f32()?, r.f32()?];
            let base_color_factor = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
            let metallic = r.f32()?;
            let roughness = r.f32()?;
            let skin = match r.u8()? {
                0 => None,
                1 => {
                    let mut joints = Vec::with_capacity(vcount);
                    for _ in 0..vcount {
                        let b: [u8; 4] = r.take(4)?.try_into().map_err(|_| invalid("joints"))?;
                        joints.push(b);
                    }
                    let mut weights = Vec::with_capacity(vcount);
                    for _ in 0..vcount {
                        weights.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
                    }
                    Some(SkinWeights { joints, weights })
                }
                _ => return Err(invalid("Invalid skin tag in cooked cache")),
            };
            primitives.push(Primitive {
                positions,
                normals,
                tangents,
                uvs,
                indices,
                base_color,
                normal_texture,
                normal_scale,
                metallic_roughness_texture,
                occlusion_texture,
                occlusion_strength,
                emissive_texture,
                emissive_factor,
                base_color_factor,
                metallic,
                roughness,
                skin,
            });
        }
        meshes.push(Mesh { name, primitives });
    }

    let node_count = r.u32()? as usize;
    if node_count > 16_384 {
        return Err(invalid("Too many cooked nodes"));
    }
    let mut nodes = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let name = r.opt_str()?;
        let mesh = r.opt_u32()?;
        let local = r.mat4()?;
        let ccount = r.u32()? as usize;
        if ccount > node_count {
            return Err(invalid("Invalid child count in cooked cache"));
        }
        let mut children = Vec::with_capacity(ccount);
        for _ in 0..ccount {
            children.push(r.u32()? as usize);
        }
        nodes.push(Node {
            name,
            mesh,
            local,
            children,
        });
    }
    let wcount = r.u32()? as usize;
    if wcount != node_count {
        return Err(invalid("Cooked world count mismatch"));
    }
    let mut world = Vec::with_capacity(wcount);
    for _ in 0..wcount {
        world.push(r.mat4()?);
    }
    let rcount = r.u32()? as usize;
    if rcount > node_count {
        return Err(invalid("Cooked roots exceed node count"));
    }
    let mut roots = Vec::with_capacity(rcount);
    for _ in 0..rcount {
        roots.push(r.u32()? as usize);
    }
    let icount = r.u32()? as usize;
    if icount > 1024 {
        return Err(invalid("Too many cooked images"));
    }
    let mut images = Vec::with_capacity(icount);
    for _ in 0..icount {
        let width = r.u32()?;
        let height = r.u32()?;
        let rgba = r.bytes(MAX_COOKED_BYTES as usize)?.to_vec();
        if u64::from(width) * u64::from(height) * 4 != rgba.len() as u64 {
            return Err(invalid("Cooked image byte length mismatch"));
        }
        images.push(Image {
            width,
            height,
            rgba,
        });
    }
    let scount = r.u32()? as usize;
    if scount > 64 {
        return Err(invalid("Too many cooked skins"));
    }
    let mut skins = Vec::with_capacity(scount);
    for _ in 0..scount {
        let name = r.opt_str()?;
        let jcount = r.u32()? as usize;
        if jcount > MAX_COOKED_JOINTS {
            return Err(invalid("Too many cooked joints"));
        }
        let mut joints = Vec::with_capacity(jcount);
        for _ in 0..jcount {
            joints.push(r.u32()? as usize);
        }
        let bcount = r.u32()? as usize;
        if bcount != jcount {
            return Err(invalid("Cooked inverse_bind mismatch"));
        }
        let mut inverse_bind = Vec::with_capacity(bcount);
        for _ in 0..bcount {
            inverse_bind.push(r.mat4()?);
        }
        skins.push(Skin {
            name,
            joints,
            inverse_bind,
        });
    }
    let nscount = r.u32()? as usize;
    if nscount != node_count {
        return Err(invalid("Cooked node_skins count mismatch"));
    }
    let mut node_skins = Vec::with_capacity(nscount);
    for _ in 0..nscount {
        node_skins.push(r.opt_u32()?);
    }
    let pcount = r.u32()? as usize;
    if pcount != node_count {
        return Err(invalid("Cooked parents count mismatch"));
    }
    let mut parents = Vec::with_capacity(pcount);
    for _ in 0..pcount {
        parents.push(r.opt_u32()?);
    }
    let acount = r.u32()? as usize;
    if acount > MAX_COOKED_ANIMATIONS {
        return Err(invalid("Too many cooked animations"));
    }
    let mut animations = Vec::with_capacity(acount);
    for _ in 0..acount {
        let name = r.opt_str()?;
        let ch_count = r.u32()? as usize;
        if ch_count > 1024 {
            return Err(invalid("Too many cooked channels"));
        }
        let mut channels = Vec::with_capacity(ch_count);
        for _ in 0..ch_count {
            let node = r.u32()? as usize;
            let path = match r.u8()? {
                0 => TrsPath::Translation,
                1 => TrsPath::Rotation,
                2 => TrsPath::Scale,
                _ => return Err(invalid("Invalid cooked TrsPath")),
            };
            let interpolation = match r.u8()? {
                0 => luxury_assets::Interpolation::Linear,
                1 => luxury_assets::Interpolation::Step,
                2 => luxury_assets::Interpolation::CubicSpline,
                _ => return Err(invalid("Invalid cooked Interpolation")),
            };
            let kcount = r.u32()? as usize;
            if kcount > MAX_COOKED_KEYS {
                return Err(invalid("Too many cooked animation keys"));
            }
            let mut times = Vec::with_capacity(kcount);
            for _ in 0..kcount {
                times.push(r.f32()?);
            }
            let vcount = if interpolation == luxury_assets::Interpolation::CubicSpline {
                kcount * 3
            } else {
                kcount
            };
            let values = match path {
                TrsPath::Translation => {
                    let mut v = Vec::with_capacity(vcount);
                    for _ in 0..vcount {
                        v.push(Vec3::new(r.f32()?, r.f32()?, r.f32()?));
                    }
                    ChannelValues::Translations(v)
                }
                TrsPath::Scale => {
                    let mut v = Vec::with_capacity(vcount);
                    for _ in 0..vcount {
                        v.push(Vec3::new(r.f32()?, r.f32()?, r.f32()?));
                    }
                    ChannelValues::Scales(v)
                }
                TrsPath::Rotation => {
                    let mut v = Vec::with_capacity(vcount);
                    for _ in 0..vcount {
                        v.push(Quat::from_xyzw(r.f32()?, r.f32()?, r.f32()?, r.f32()?));
                    }
                    ChannelValues::Rotations(v)
                }
            };
            channels.push(Channel {
                node,
                path,
                interpolation,
                times,
                values,
            });
        }
        animations.push(Animation { name, channels });
    }
    if r.pos != data.len() {
        return Err(invalid("Trailing bytes in cooked cache"));
    }

    Ok(StaticModel {
        meshes,
        nodes,
        world,
        roots,
        images,
        skins,
        node_skins,
        parents,
        animations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooks_and_reloads_polygon3d_with_exact_model_equality_and_rejects_corruption() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/polygon3d-project");
        let tmp = std::env::temp_dir().join(format!("luxury-cook-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("assets")).unwrap();
        for name in ["luxury.project.json", "main.scene.json"] {
            fs::copy(src.join(name), tmp.join(name)).unwrap();
        }
        for entry in fs::read_dir(src.join("assets")).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), tmp.join("assets").join(entry.file_name())).unwrap();
            }
        }

        let uncached = crate::load_project(&tmp).unwrap();
        let summary = cook_project_cache(&tmp).unwrap();
        assert_eq!(summary.total_models, uncached.models.len());
        assert_eq!(summary.cooked, uncached.models.len());
        assert_eq!(summary.up_to_date, 0);
        assert!(summary.total_cache_bytes > 0);

        let summary2 = cook_project_cache(&tmp).unwrap();
        assert_eq!(summary2.cooked, 0);
        assert_eq!(summary2.up_to_date, uncached.models.len());

        let cached = crate::load_project(&tmp).unwrap();
        assert_eq!(uncached.models.len(), cached.models.len());
        for (a, b) in uncached.models.iter().zip(&cached.models) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.path, b.path);
            assert_eq!(a.model, b.model);
        }

        // Corrupt a cache file: loader must fall back cleanly to raw glTF without failing.
        let first_id = uncached.models[0].id;
        let cache_file = tmp.join(format!(".luxury/cache/{first_id}.bin"));
        fs::write(&cache_file, b"CORRUPTED").unwrap();
        let fallback = crate::load_project(&tmp).unwrap();
        assert_eq!(uncached.models.len(), fallback.models.len());
        for (a, b) in uncached.models.iter().zip(&fallback.models) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.model, b.model);
        }

        let _ = fs::remove_dir_all(&tmp);
    }
}
