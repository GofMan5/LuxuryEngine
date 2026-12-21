# Contributing to LuxuryEngine

Thank you for your interest in contributing. Before opening a PR, please read [AGENTS.md](AGENTS.md), [docs/project/ROADMAP.md](docs/project/ROADMAP.md), and [docs/project/STATUS.md](docs/project/STATUS.md). Issues and explanations may be written in English or Russian; code and identifiers are in English.

## Prerequisites

- **OS:** Windows x64 (`Vulkan` primary, `DX12` fallback per [ADR-022](docs/architecture/ADR.md); 2D game gate deferred post-1.0 per [ADR-023](docs/architecture/ADR.md)).
- **Toolchain:** Rust `1.99.0` (`edition = 2024`, pinned in [rust-toolchain.toml](rust-toolchain.toml)) with `rustfmt` and `clippy`.
- **Shell:** PowerShell 5.1+ (or `pwsh` 7+).
- **Linker:** MSVC build tools.

## Quick Verification

Always run Cargo through `./tools/build.ps1` so the local `target/` cache is measured before and after every build:

```powershell
./tools/build.ps1 -Action verify   # fmt --check + check + clippy -D warnings + test (12 crates) + luxury-headless
./tools/build.ps1 -Action report   # measure target/ size without building
./tools/check-docs.ps1             # validate local Markdown links and JSON blocks
```

Disk cache policy (`target/`):
- **8 GiB** — warning threshold.
- **12 GiB** — stop before the next heavy build; coordinate before running targeted `cargo clean -p <crate>`. Never create extra `target_*` directories.

## Running Hardware GPU Tests

GitHub Actions CI runs on GPU-less `windows-latest` runners and intentionally skips `#[ignore]` GPU tests. When modifying `luxury-render`, `apps/player`, or `apps/editor`, run locally on real hardware (both Vulkan and DX12 when possible):

```powershell
./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites

$env:LUXURY_TEST_BACKEND = 'vulkan' # repeat with 'dx12'
cargo test --offline --locked -p luxury-render --lib -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-render --test ssao_diff_gpu -- --ignored --test-threads=1
cargo test --offline --locked -p luxury-player --test openworld_gpu -- --ignored --test-threads=1
```

Performance benchmarks must be measured in `--release` (`lto = "thin"`), recording GPU model, driver version, and external GPU load (`nvidia-smi`).

## Architectural & Code Invariants

- **Dependency direction:** `luxury-core` is `std`-only (no GPU, windows, ECS, editor, MCP, or OS API). `luxury-runtime` never depends on editor or MCP. `luxury-render` never depends on `luxury-scene`, `luxury-runtime`, `egui`, or IO.
- **Safety:** `[workspace.lints.rust] unsafe_code = "forbid"`. No `unwrap()`, `expect()`, `todo!()`, `unimplemented!()`, or `panic!()` in production `runtime`/`render` paths; return `Result` with context.
- **Hot-path budget:** avoid steady-state heap allocations, collection growth, clones of scene data, and mutex/rwlock contention inside `update`/`render`. Reuse existing arenas (`SlotArena`, `ByteArena`, `ScratchPool`).
- **Anti-monolith contract:** target **~600** production lines per file, hard ceiling **1000** production lines (excluding extracted `tests.rs` and docs). Do not add new functionality to a file over `1000` prod lines — extract a cohesive domain submodule first. No `include!`, no `pub use module::*;`.
- **Dependencies:** adding or upgrading a crate requires checking version, features, MSRV (`1.99`), and license compatibility; update [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md).
- **Authoring vs. Play:** never mutate authoring state from a play session or bypass `CommandGateway` validation.

## Licensing

LuxuryEngine is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) (Copyright (c) 2026 GofMan5). Contributions submitted for inclusion in this repository are licensed under the same dual terms unless explicitly stated otherwise. See [docs/architecture/THIRD_PARTY_NOTICES.md](docs/architecture/THIRD_PARTY_NOTICES.md) for the inventory of all 20 direct external crates and 205 Windows dependency-closure crates.

## Security & Bug Reports

- Never post exploits, secrets, or private project files in public issues. See [SECURITY.md](SECURITY.md) and [docs/mcp/SECURITY.md](docs/mcp/SECURITY.md).
- For bugs, use `.github/ISSUE_TEMPLATE/bug_report.yml` and attach `build-manifest.json` metadata, GPU/driver info, backend (`vulkan`/`dx12`), exact CLI command, and redacted `stderr`.
