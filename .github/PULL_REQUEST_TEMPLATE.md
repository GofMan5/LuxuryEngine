## Summary

- What user-facing or engineering outcome does this PR deliver?
- Related issue / roadmap milestone (if any):

## Design & Scope

- Modules touched and single responsibility of each:
- Any schema, protocol, dependency, or ADR impact?

## Verification Checklist

- [ ] `./tools/build.ps1 -Action verify` passes (12 crates: `fmt --check`, `check`, `clippy -D warnings`, `test`, `luxury-headless`).
- [ ] `./tools/check-docs.ps1` passes (no broken relative links or invalid JSON examples).
- [ ] Anti-monolith budget respected (`~600` target, `<= 1000` prod hard ceiling; no new features added to files `> 1000` prod lines; no `include!` or `pub use module::*;`).
- [ ] Workspace safety lints respected (`unsafe_code = "forbid"`; no `unwrap()`/`expect()`/`todo!()`/`unimplemented!()`/`panic!()` in `runtime`/`render` production paths).
- [ ] Steady-state hot paths avoid heap allocations, clones, and locks; GPU benchmarks measured in `--release` (`lto = "thin"`).
- [ ] If rendering/GPU code changed: ran Vulkan and DX12 `--ignored` GPU suites locally and recorded hardware/driver + `[IDLE]` vs `[BUSY GPU]`.
- [ ] `target/` cache size checked via `./tools/build.ps1 -Action report` (`8 GiB` warn / `12 GiB` stop).
- [ ] Relevant docs updated (`docs/project/STATUS.md`, `CHANGELOG.md`, `docs/architecture/ADR.md`, `.agents/skills/luxury-engine/SKILL.md` as applicable).
