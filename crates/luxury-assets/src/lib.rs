//! Asset importers as pure CPU code (no GPU, window or OS API): a binary
//! format becomes typed, validated data that a renderer or runtime can use.
//!
//! Today this is the documented subset of glTF 2.0: meshes with positions,
//! normals and one UV set, the node transform hierarchy, a base-color
//! texture reference, skins (bind pose, ≤ 64 joints) and LINEAR animation
//! clips with sampling and pose blending. Everything outside the subset is
//! **diagnosed, never silently dropped**: Draco compression, a non-triangle
//! primitive, a STEP/CUBICSPLINE sampler or an unknown accessor layout is an
//! error naming the offending field, so an author learns at import time that
//! the asset will not look the way it was authored.
mod gltf;
pub mod luxpak;
pub mod mesh_opt;
mod wav;

pub use gltf::{
    Animation, Channel, ChannelValues, CompressedChannel, CompressedClip, CompressedQuat16,
    CompressedValues, GltfError, Image, Interpolation, Mesh, Node, NodeTrs, Primitive, Skin,
    SkinWeights, StaticModel, TrsPath, blend_poses, load_gltf, load_gltf_with,
};
pub use luxpak::{
    LUXPAK_MAGIC, LUXPAK_PAGE_SIZE, LuxPakEntryKind, LuxPakInput, LuxPakReader, LuxPakTocEntry,
    MAX_DECOMPRESSED_ENTRY_BYTES, compress_lz_block, decompress_lz_block, write_luxpak,
};
pub use mesh_opt::{
    OptimizedMesh, PackedGpuVertex, compute_acmr, decode_f16, decode_oct_normal_i16,
    deduplicate_vertices, encode_f16, encode_oct_normal_i16, generate_lod_chain,
    optimize_vertex_cache, pack_vertex,
};
pub use wav::{MAX_WAV_BYTES, WavAsset, WavError, load_wav, load_wav_from_bytes};
