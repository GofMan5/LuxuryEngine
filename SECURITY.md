# Security Policy

## Supported Scope

LuxuryEngine is currently pre-1.0 (`0.1.0-rc2`, unsigned release candidate, `publish = false`). Only the latest release candidate on Windows x64 is actively reviewed for security fixes.

## Threat Model & MCP Boundaries

For the full threat model, trust boundaries, capability-scoped filesystem rules, and negative test matrix, see [docs/mcp/SECURITY.md](docs/mcp/SECURITY.md) and [docs/mcp/SPEC.md](docs/mcp/SPEC.md).

Key guarantees of the current implementation:

- **Read-only MCP by default:** `luxury-player --mcp-stdio --project <root>` exposes **11** read-only tools and zero arbitrary shell, eval, install, or network tools.
- **Capability-scoped I/O:** project access uses `cap-std` / `cap-fs-ext` handle-relative checks, rejecting path traversal (`../`, `..\`), absolute/UNC/device paths, NTFS ADS (`:stream`), reserved Windows device names, trailing dots/spaces, and symlink/reparse escapes.
- **Untrusted data:** asset contents, scene metadata, logs, and MCP responses are treated strictly as data — prompt-injection strings in entity/asset names never acquire grants or trigger side effects.
- **Protocol hygiene:** `stdout` in `--mcp-stdio` emits strictly JSON-RPC 2.0 frames; diagnostics go to `stderr`.
- **Workspace memory safety:** `[workspace.lints.rust] unsafe_code = "forbid"` applies to all 12 workspace crates.

## Non-Goals / Known Limits

- `stdio` MCP is **not** an OS sandbox; do not run the host executable elevated/as administrator.
- `cargo-audit` / online CVE scanning and code signing have **not** been executed in the offline environment (`EXTERNAL / NOT RUN`).
- Release archives (`0.1.0-rc*`) are unsigned; `SHA256SUMS.txt` verifies integrity only, not cryptographic publisher identity.

## Reporting a Vulnerability

Do **not** open a public GitHub issue with exploit payloads, secrets, or private project data.

There is currently **no dedicated public security email or bug bounty program**. Report suspected vulnerabilities privately to the repository maintainer before public disclosure, including:

- Affected component (`luxury-mcp`, `luxury-scene`, `luxury-assets`, `luxury-net`, `luxury-player`, `luxury-editor`, `luxury-server`) and version / `cargo_lock_sha256` from `build-manifest.json`;
- Minimal reproduction steps with redacted personal paths;
- Expected boundary vs. observed behavior.
