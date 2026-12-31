# Project Instructions for AI Agents

This file provides instructions and context for AI coding agents working on this project.

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:cdcea925 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for durable project facts — not per-tool memory files, which fragment across accounts; keep per-operator preferences in your harness's own memory

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md for details and anti-patterns.

## Agent Context Profiles

The managed Beads block is task-tracking guidance, not permission to override repository, user, or orchestrator instructions.

- **Conservative (default)**: Use `bd` for task tracking. Do not run git commits, git pushes, or Dolt remote sync unless explicitly asked. At handoff, report changed files, validation, and suggested next commands.
- **Minimal**: Keep tool instruction files as pointers to `bd prime`; use the same conservative git policy unless active instructions say otherwise.
- **Team-maintainer**: Only when the repository explicitly opts in, agents may close beads, run quality gates, commit, and push as part of session close. A current "do not commit" or "do not push" instruction still wins.

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git/sync by active profile**:
   ```bash
   # Conservative/minimal/default: report status and proposed commands; wait for approval.
   git status

   # Team-maintainer opt-in only, unless current instructions forbid it:
   git pull --rebase
   git push
   git status
   ```
5. **Hand off** - Summarize changes, validation, issue status, and any blocked sync/commit/push step

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit or push without clear authority from the active profile or the current user request.
- If a required sync or push is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->


## Build & Test

Run all quality gates from the workspace root (`RocketViewerV8/`):

```powershell
# Full verification suite (Windows)
./scripts/test-all.ps1

# Individual checks
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p rv-ui-rune --features rune-ui --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test -p rv-ui-rune --features rune-ui
cargo run -p rv-ui-rune -- --self-test

# Launch the native Rune desktop UI
cargo run -p rv-ui-rune --features rune-ui -- "C:\Path\To\Photo.jpg"
```

## Architecture Overview

Strict 9-crate Hexagonal (Ports & Adapters) + MVU + Non-Destructive Edit Stack workspace:

- `rv-domain`: Zero-dependency domain entities, `EditStack` (with exact `compose_uv_transform`), `ZoomState`, `NavigationGuard`, `natural_cmp`, and all 9 port traits.
- `rv-logging`: Non-blocking daily rolling file logger with shared live reloader and panic hook.
- `rv-i18n`: Embedded Project Fluent bundles (`en-US`, `de-DE`, `fr-FR`, `es-ES`) and locale-aware formatters.
- `rv-codecs`: Still/animated decoders (PNG/APNG, JPEG, WebP, GIF, BMP, TIFF, TGA, QOI, ICO, HDR, PNM, SVG, RAW embedded JPEG preview, FFmpeg CLI video), ICC Display P3/Adobe RGB/Linear RGB to sRGB normalization, SIMD resize, atomic file I/O, and Rec.709 histograms.
- `rv-store`: SQLite WAL v2 favorites & monotonic LRU thumbnail cache plus sanitized atomic TOML config store.
- `rv-platform`: Natural-sorted `FsDirectoryNavigator`, reactive `DirectoryWatcher`, and Windows 11 / Linux `SystemPlatformShell` + `MockPlatformShell`.
- `rv-render-wgpu`: WGSL viewport, compute histogram, and BT.709 YUV shaders, 50 MP tiled texture planner/LRU, and `SoftwareReferenceRenderer`.
- `rv-app`: Pure MVU `reduce`, `SessionController`, fingerprint-validated `LruImageCache` + `PrefetchCoordinator`, `LibraryState`, and `VideoTransportState`.
- `rv-ui-rune`: Desktop binary, `clap` CLI, XDG/Windows `AppPaths`, 12-stage `--self-test`, SVG icon catalog (`icons.rs`), and isolated pinned `anomalyco/rune` (`#df5f7f73`) UI shell (`rune_compat.rs`).

## Conventions & Patterns

- Keep `rv-domain` free of UI, OS, GPU, SQLite, and codec dependencies.
- Confine all `rune` / `rune-kit` API usage strictly inside `crates/rv-ui-rune/src/rune_compat.rs` and `crates/rv-ui-rune/src/icons.rs`.
- Workspace enforces `unsafe_code = "warn"`, `missing_debug_implementations = "warn"`, and `clippy::all = "warn"` with `-D warnings` in CI and test scripts.
- All four `.ftl` locale bundles must maintain exact key and placeholder parity.
