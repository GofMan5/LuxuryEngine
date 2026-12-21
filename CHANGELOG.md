# Changelog

All notable changes are recorded from verified project history in [docs/project/STATUS.md](docs/project/STATUS.md) and [docs/project/RELEASE_NOTES_0.1.0-rc2.md](docs/project/RELEASE_NOTES_0.1.0-rc2.md). Release candidates are unsigned pre-1.0 builds (`source_vcs: NO_GIT` prior to Git initialization).

## [Unreleased]

### Fixed
- **`ssao.wgsl` half-res integer alignment & `ssao_upsample.wgsl` sigma tuning:** fixed IEEE-754 boundary truncation where half-res texel centers landed on exact integer boundaries of the full-res depth texture (shifting normals, hash, and center samples by 1 pixel), and tightened `sigma_z` from `max(0.08, z * 0.03)` to `max(0.008, z * 0.003)`. In `ssao_diff_gpu`: `mae` `3.6743 -> 0.1873` (`19.6x`), `non_edge_mae` `3.5632 -> 0.0844`, `bias` `-1.5470 -> +0.0082`, `psnr_db` `31.88 -> 44.32 dB`, `edge_mae` `8.6266 -> 5.0811` (`96.6%` exact-zero pixels); `half_res_ssao` remains opt-in (`false`).
- **`task_graph::dag_runs_concurrent_readers_in_parallel_and_serializes_writer`:** replaced flaky `thread::sleep` synchronization with a deterministic timeout-guarded `Condvar` rendezvous (`100/100` passing iterations).

### Added
- **GitHub Security CI & Dependabot:** added `.github/workflows/audit.yml` (`cargo audit --deny warnings` via checksum-verified `taiki-e/install-action@v2.91.5`) and `.github/dependabot.yml` (weekly `cargo` and `github-actions` updates).
- **`tools/check-docs.ps1` gitignored-link guard:** rejects local Markdown links targeting paths matched by `git check-ignore` (UTF-8 LF stdin via `ProcessStartInfo`, PS 5.1 compatible) when inside a Git checkout.

### Changed
- Upgraded `.github/workflows/ci.yml` actions to `actions/checkout@v7.0.1` (Node.js 24 native), `dtolnay/rust-toolchain@v1`, and `Swatinem/rust-cache@v2.9.3`.
- Removed 8 verified-empty legacy directories under `crates/` (`luxury-audio`, `luxury-ecs`, `luxury-editor`, `luxury-input`, `luxury-math`, `luxury-physics`, `luxury-scripting`, `luxury-ui`).
- Captured clean `[IDLE]` (`nvidia-smi: 0%` before and after) Wave 4 GPU matrix on RTX 3060 (`mat_1024`: `1.743 / 2.697 ms`, `skin_1000`: `2.738 / 2.957 ms`, `res_4k_4x -> half_ssao`: `13.519 -> 11.295 ms` Vk / `17.802 -> 17.542 ms` DX12, `-45.8% / -46.2%` SSAO).

## [0.1.0-rc2] — 2026-12-21

### Added
- **Capability-gated Bindless Material Table** (`crates/luxury-render/src/cache/bindless.rs`, `mesh_bindless.wgsl`): `binding_array<texture_2d<f32>, 2048>` + `GpuBindlessMaterial` SSBO (`64 B`, `#[repr(C)]`), `material_idx` propagated via `gpu_cull.wgsl` (`draw_meta.w` -> `out_mat_indices`), explicit `textureSampleGrad`, automatic fallback to classic `Group 1`, and `mat_1024` benchmark tier. `mat_64 / mat_256 / mat_1024` collapse to `draws=4, indirect=4, pipes=5, bgs=7`.
- **Cross-bilateral depth-aware `half_res_ssao` upsample** (`crates/luxury-render/src/ssao_upsample.wgsl`): fast projective depth linearization with 2x2 depth-aware weights and nearest-depth fallback (`ssao_diff_gpu` passes on Vulkan & DX12; remains opt-in `false` by default because `edge_mae ~8.63 > 3.0`).
- **SSBO `BoneMat3x4` instanced skinning** (`48 B` matrices, `-25%` upload/VRAM, unified SSBO atlas, `skin_1000` tier): `skin_100 / 500 / 1000` batch into `draws=8, bgs=10`.
- **Dense `World3D` storage and cached BVH** (`crates/luxury-runtime/src/world3d/body_table.rs`, `solver_pgs.rs`, `solver_broadphase.rs`): eliminated `BTreeMap` copy-out/write-back in `step_world_post_character`, unified `SpatialIndex` onto `solver_scratch.bvh` with O(N) early-abort in `sync_bvh`, added `global_min_he` CCD early-out, parallel BVH broadphase for `>= 1 024` bodies, and `10 000`-body `cpu_scaling` tier (`5k`: `148.09 -> 12.09 -> 4.30 ms`, `10k`: `6.64 ms`).
- **Open-source repository infrastructure:** `.gitignore`, `.gitattributes`, Windows CI workflow (`.github/workflows/ci.yml`), issue/PR templates, `SECURITY.md`, `CHANGELOG.md`, and bilingual `README.md` (EN) / `README.ru.md` (RU).

### Changed
- Decomposed monoliths: `mesh.rs` -> `mesh/{mod,material,lighting,frustum}.rs`; `cache/encode.rs` -> `cache/{encode,prepass_encode,post_encode}.rs`; `world3d/solver.rs` -> `solver.rs` + `solver_pgs.rs` + `solver_broadphase.rs`.
- Gated `JobPool::parallel_map_into` with `effective_grain = min_grain.max(32_768)` to avoid Windows thread-spawn overhead on small slices (`16k`: `0.40x -> 0.96-1.11x`).
- Synchronized documentation to `12` workspace members, `Schema 1..=11`, `11` read-only MCP tools, and Windows x64 (`Vulkan > DX12`).
- Sanitized local user paths out of `tools/run-3d-suite.ps1`, `docs/project/STATUS.md`, and `.agents/skills/luxury-engine/SKILL.md`.

### Fixed
- Fixed pre-existing `half_res_ssao` UV bug in `mesh.wgsl:342` (and `mesh_bindless.wgsl:284`) where full-res `in.position.xy` was divided by half-res `textureDimensions(screen_ao_texture)`.
- Fixed `mesh_bindless.wgsl` unshadowed `fs_main` pipeline-layout reference by moving `directional_visibility` into `fs_shadowed`.
- Aligned `ssao.wgsl:62` hash to `floor(in.uv * vec2<f32>(dim))`.

### Verification (`0.1.0-rc2` artifacts in `dist/`, not committed to Git)
- `./tools/build.ps1 -Action verify` (12 crates, `fmt --check`, `clippy -D warnings`, `luxury-headless`): PASS.
- `test-archive.ps1` (Vulkan): `PassedCases=6` (including 3 tamper/missing-file refusals).
- `test-package.ps1` (relocated Unicode+spaces temp): Headless `17/17`, Vulkan `22/22`, DX12 `22/22`.
- `luxury-render --lib -- --ignored` (`12/12`), `ssao_diff_gpu`, `openworld_gpu`, `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites`: PASS.

## [0.1.0-rc1] — 2026-12-20

### Added
- Versioned Windows x64 RC packaging (`tools/release-rc.ps1`), separated user archive and PDB symbols zip, `build-manifest.json`, `SHA256SUMS.txt`, and `docs/project/RELEASE_NOTES_0.1.0-rc1.md`.
- Flagship 8-vector `stress_bench` / `cpu_scaling` suite with `adapter.limits()` checks, VRAM budget guard, and `overload_cliffs` (`8/8` PASS on Vulkan & DX12).
- Offline security audit (M8.4) and adversarial test suites across `luxury-assets`, `luxury-scene`, and `luxury-player` (`--mcp-stdio`).
- Named inventory of all `20` direct external crates (`205` Windows closure) in [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md).
- End-to-end scene schema migration (`1..=10 -> 11`) with atomic `.bak` backup (`--migrate-project` and editor `Upgrade -> v11`).
- Package fault and NTFS Deny-Write ACL read-only install matrix in `tools/test-package.ps1`.

### Fixed
- Hardened glTF relative URI checks (`check_relative_uri`) against Windows escapes (`\`, drive/root/UNC/ADS, reserved names, trailing `.`/` `).
- Removed raw `std::fs` fallback in `luxury-scene` after capability-scoped glTF loading.
- Added `validate_relative_path` pre-check in `luxury-scene/src/cook.rs`.
- Added path context to `load_project` / `capability::load_with_saver` errors.
- Fixed `UndoOp::RestoreScene3D` to restore `before_schema_version` (preventing lingering `dirty=true` after undoing schema-bumping edits).
