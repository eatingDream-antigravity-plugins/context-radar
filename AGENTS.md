# AGENTS.md

Guidance for AI coding agents working in `context-radar-mcp` (runtime workflows: [skills/context-radar/SKILL.md](skills/context-radar/SKILL.md), plugin rule: [rules/AGENTS.md](rules/AGENTS.md), humans: [README.md](README.md)).

## Build, Test & Security Gates (run before every PR)

```sh
npm --prefix panel run typecheck && npm --prefix panel run build && npm --prefix panel test
cargo test --locked
./scripts/check_sanitized.sh
```

Release build (remap local paths out of binary):

```sh
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --locked
```

## Invariants

- Open external Antigravity SQLite/state files strictly read-only (`SQLITE_OPEN_READ_ONLY`); write plugin state only under `--data-dir` with `0600`/`0700` permissions.
- Keep `rules/AGENTS.md` plain markdown `<= 24,000 B` and detailed workflows in `skills/context-radar/SKILL.md`.
- Keep `src/acp/` decoupled from `engine::telemetry` and `engine::grants` (enforced by `tests/core_tests.rs`).
- Never commit personal paths, tokens, emails, or real conversation IDs (`./scripts/check_sanitized.sh` must exit 0).
