# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this repo is

The source of **Skill Backup**, an app (plus the older shell/PowerShell scripts) that backs
up and restores a user's Claude Code configuration. **Code only, meant to be public**: the
backed-up data lives in a separate private folder (the "data repo", default
`~/Skill Backup`). `claude-home/` and `claude-extra/` below are directories of that data
repo; they are gitignored here and must never be committed here. Keep personal data (real
home paths, keys, the user's backups) out of code, tests and docs; the author card
(`AuthorCard` in `app.slint`) and the README credits are the intended exception. The Slint
badge in the README is required by its royalty-free license: keep it.

## Architecture

The repo is built around a **mirror-and-sync** model between `~/.claude` and the data repo:

- **`claude-home/`** — a structural mirror of `~/.claude` containing only the
  allowlisted, worth-keeping files. This directory is *generated* by the backup
  script; treat it as data, not hand-edited source. Its layout mirrors `~/.claude`
  (`skills/`, `settings.json`, `DCR_statusline.sh`, `plugins/*.json`,
  `projects/<encoded-path>/memory/`), with one exception: in project folder names the
  encoded home prefix (e.g. `-Users-ana`) is stored as `@HOME`, and restore expands
  it to the target machine's encoded home (`$HOME` with non-alphanumerics ➜ `-`).

- **`claude-extra/`** — generated data that lives *outside* `~/.claude`:
  `mcp-servers.json` is the `mcpServers` block of `~/.claude.json` (user-scope MCP),
  with secret-looking `env`/`headers` values replaced by `<REDACTED>`. Restore merges
  it back into `~/.claude.json` (backup wins per server, local-only servers kept,
  `<REDACTED>` keeps the local value). The `.sh` scripts use `jq` for this; the
  `.ps1` scripts use native JSON cmdlets.

- **`scripts/`** — the two halves of the round trip:
  - `backup-claude.{sh,ps1}`: `~/.claude` ➜ `claude-home/`. Uses an **allowlist**
    (defined inline in the script) and auto-discovers everything matching it — so
    adding a new skill/agent/command requires no script changes. Stages changes with
    `git add` but never commits.
  - `restore-claude.{sh,ps1}`: `claude-home/` ➜ `~/.claude`. Before overwriting any
    file, it copies the existing one into `~/.claude/backups/pre-restore-<timestamp>/`
    (including `~/.claude.json` as `claude.json`), then re-applies `chmod +x` to
    root-level `*.sh` (the statusline must be executable) and warns about missing
    dependencies (`jq`; on Windows also `bash`).

Both scripts resolve paths relative to their own location (`scripts/..` = repo root),
so they work regardless of where the repo is cloned. The `.sh` and `.ps1` variants are
intended to stay behavior-equivalent — **edit both when changing backup/restore logic.**

## The Skill Backup app (Rust, v0.1)

A single-binary replacement for the four scripts, living at the repo root (`Cargo.toml`,
`src/`, `adapters/`, `tests/`). The scripts still work and stay the reference until `skill-backup`
has been run on Windows and Linux.

- `src/lib.rs` is the core; `src/main.rs` is only argument parsing and printing. Keep
  logic out of `main.rs` so a GUI can reuse the core later.
- `adapter.rs` — a tool is a TOML file (`adapters/*.toml`, embedded with `include_str!`;
  a data repo's own `adapters/*.toml` override by `id`). Paths are validated (relative,
  no `..`, `home` under `~/`).
- `engine.rs` — `plan_backup` / `plan_restore` build a `Plan` and touch nothing; `apply`
  executes it. `status` and `--dry-run` are just a plan that is printed.
- `sync.rs` — tree scan, exclude patterns, compare (size + mtime, then content), copy.
  Backup mirrors (deletes what left the source or is excluded); restore is additive.
- `json.rs` — the `mcpServers` extract/redact/merge that `jq` did. `serde_json` runs with
  `preserve_order` + `arbitrary_precision` so `~/.claude.json` keeps key order and numbers.

- `repo.rs` — finding the data repo (`--repo`, `SKILL_BACKUP_REPO`, cwd/exe ancestors, then the
  path saved by the GUI in the user config dir) and the `git add` of the mirror dirs.
- `diff.rs` — line diff of a planned `Change` (LCS on the differing middle, with context
  and size caps) for the GUI's review pane.

- `inventory.rs` — groups everything an adapter covers into modules (one skill, one memory,
  one config file) with a status; feeds the GUI's inventory tab and telemetry.

- `settings.rs` — GUI mode and destinations (`config.json` next to `repo.txt`). No secrets.
- `cloud.rs` — detects synced folders and mirrors the data repo into `<folder>/Skill Backup`.
  An absent or empty source never deletes the copy.
- `remote.rs` — git remote via the system `git` and `gh`: login, `connect_github` (uses the repo, or
  creates it private when `gh` says it does not exist), connect by URL, clone, fetch (`--ff-only`), send. `send` commits only the mirror dirs, never
  forces, and refuses a public GitHub repo. Credentials are never stored, and are stripped
  from any URL shown. The app commits/pushes only on the user's click or opt-in; the rule
  that Claude never commits or pushes in this repo still holds.

`gui/` is a second workspace crate, `skill-backup-gui` (Slint 1.19, winit backend, software
renderer). HUD look, always dark: `gui/ui/hud.slint` has the colours and the chamfered
parts, `gui/ui/app.slint` the window. No continuous animations, so idle CPU stays at 0%; `gui/src/main.rs` only wires
callbacks to the core and keeps the list of planned changes with their checkboxes. It has
no logic of its own — add behaviour to the core and call it from both front ends.

```bash
export PATH="$HOME/.cargo/bin:$PATH"   # cargo is installed but not on PATH here
cargo test                             # core: unit + end-to-end tests with a temp home
cargo build --release --workspace      # target/release/skill-backup and target/release/skill-backup-gui
SKILL_BACKUP_HOME=$(mktemp -d) target/release/skill-backup restore --repo . -n   # dry run, fake home

# GUI without a mouse: run scripted actions, save the window as BMP, then exit.
target/release/skill-backup-gui --repo . --page backup --script select=1,toggle=0 --snapshot /tmp/w.bmp
sips -s format png /tmp/w.bmp --out /tmp/w.png      # then Read the PNG
```

`packaging/macos/build.sh` builds both Apple targets, `lipo`s them into
`dist/Skill Backup.app` (GUI + CLI in `Contents/MacOS`), signs (ad-hoc unless
`ASSINATURA="Developer ID Application: …"` is set) and writes a `.dmg`. `dist/` is
gitignored. `AppIcon.icns` is generated from `icone.swift` when missing — delete the
`.icns` to redraw. Notarization is not scripted (it needs the user's Apple credentials).

Two modes: Simples (default) and Dev (`--mode simples|dev` overrides for one run). Network and
destination work runs in a thread via `start()` and returns through `job-done`.

On apply the GUI re-plans and keeps only the checked paths, because the plan on screen may
be hours old and `~/.claude.json` changes constantly.

`--script` steps: `module=N`, `filter=N`, `search=TEXT`, `select=N`, `toggle=N`, `all=0|1`, `apply`, `page=N`, `repo=<dir>`, `backup`, `restore`, `confirm`, `send`, `push`,
`connect=URL`, `clone=URL`, `add=<dir>`, `new`, `login`, `github=NAME`, `size=1040x720`, `mode=dev`.
`apply` really writes — point `--repo` and `SKILL_BACKUP_HOME` at scratch copies when using it.
The GUI has no automated tests; check it with snapshots after changing `app.slint`.

The allowlist now lives in **two** places that must agree: `adapters/claude.toml` and the
inline lists in the `.sh`/`.ps1` scripts. `skill-backup` intentionally differs
from the scripts in: skipping `.trash/`, `__pycache__/`, `*.pyc`; ignoring
`@HOME-Downloads-*` memories; UTC safety-dir names; rewriting only files that changed.
Windows and Linux builds are compile-checked only (`cargo check --target …`), not run;
for `skill-backup-gui` the Linux check cannot run from macOS (it needs the system `fontconfig`).
Not built yet: tray icon, folder picker, knowing which side of a changed file is newer.

## Two layers of "what gets backed up"

1. **Allowlist in the backup scripts** — the source of truth for what is copied.
   Single files: `settings.json`, `settings.local.json`, `keybindings.json`,
   `CLAUDE.md`, `CLAUDE.local.md`, `DCR_statusline.sh`, `DCR_state_hook.sh`. Whole dirs: `skills/`,
   `agents/`, `commands/`, `hooks/`, `output-styles/`, `rules/` (minus `skills/synced/`, the account-synced skills).
   Plugin config only: `plugins/installed_plugins.json`,
   `plugins/known_marketplaces.json`. Plus `projects/*/memory/` (only when non-empty)
   and the `mcpServers` block of `~/.claude.json` (➜ `claude-extra/`).
2. **`.gitignore`** — in this repo it blocks the data directories, keys and build output.

## Commands

```bash
# The scripts act on the folder that contains scripts/: run them from a copy in the data repo.
# Back up this machine's ~/.claude into claude-home/ (then commit/push manually)
./scripts/backup-claude.sh            # macOS/Linux
# .\scripts\backup-claude.ps1         # Windows PowerShell

# Restore claude-home/ onto this machine's ~/.claude
./scripts/restore-claude.sh           # macOS/Linux
# .\scripts\restore-claude.ps1        # Windows PowerShell
```

There is no build, lint or test suite. To test `restore-claude.sh` without touching the
real config, run it with a temp HOME:
`TMP=$(mktemp -d); HOME="$TMP" ./scripts/restore-claude.sh; find "$TMP/.claude" "$TMP/.claude.json"`.

`backup-claude.sh` always writes into its parent folder's `claude-home/` and `claude-extra/`, so
to exercise it against a fake `~/.claude`, copy `scripts/` into a scratch directory and
run that copy with a temp `HOME`. Syntax-check with `bash -n scripts/*.sh`.

## Key constraints

- **Plugin code is not versioned** — only the JSON config. After restore, plugins are
  reinstalled via `/plugin`; credentials are re-established by normal login.
- **The user always commits and pushes themselves.** Make changes and stop at a
  summary; never run `git commit`/`git push`. Pushing publishes machine-derived data
  (memories, `settings.json`, MCP config), so the user reviews it first.
- **Change the payload at the source, not in the mirror.** To edit a skill, the
  statusline or `settings.json`, edit it under `~/.claude` and re-run the backup;
  hand edits in `claude-home/` are overwritten (`rsync --delete`) on the next backup.
- **Restore is additive.** It overwrites and adds files but never deletes, so something
  removed at the source survives on machines that restored it earlier.
- **Memories only match by home-relative path.** `@HOME` makes them portable across
  users/OSes, but a project must sit at the same path relative to home on each machine.
- **The `.ps1` scripts cannot be run on the macOS dev machine** (no `pwsh`). Flag
  PowerShell changes as untested. The Windows form of the encoded home
  (`C:\Users\x` ➜ `C--Users-x`) is assumed, not verified.
- **`jq` is a runtime dependency** of the restored config (`DCR_statusline.sh`,
  `DCR_state_hook.sh`, wired to every hook event in `settings.json`) and of the `.sh`
  MCP extraction/merge. `DCR_statusline.sh` also uses BSD `date -r <epoch>`.

## Language

Skill and script text, README and script output are in Portuguese; keep that language
when editing them.
