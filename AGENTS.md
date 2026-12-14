# Working on Folio

Folio is a native Windows infinite canvas (Rust, eframe/egui 0.31 with glow) where sketches, notes, images and live agent terminals (Claude Code, Codex, Gemini CLI, PowerShell and WSL Bash over ConPTY) share context through explicit links. It is Rust only: the Java prototype was retired in 2.0 and lives on in Git history. The repository is public.

## Before you edit

- Run `git status --short` and `git diff`, and look at untracked files. Preserve unfinished work; never overwrite or revert changes you did not make.
- Read HANDOFF.md (continuity log), DESIGN.md (owner design requirements), rust/README.md (feature guide) and rust/DESIGN-STUDY.md (tokens and components). Never assume access to another agent's chat.
- Claim one task in HANDOFF.md (owner, affected files, acceptance test, next action) before editing, unless the integrator assigned it to you. Coordinate before editing a file another active agent owns.
- Checkpoint after each working slice and before stopping: actual test results, blockers and the exact next command. If interrupted, compare the checkpoint with disk and rerun the checks.

## Owner rules

- No publishing, pushing, releases or paid agent calls without the owner's consent. Tests and captures may start the installed CLIs (startup screens only); never send a real prompt to a paid model.
- Private data stays out of Git. Never commit `data/`, `build/`, `dist/`, credentials, agent histories, screenshots of real boards, user names, home paths or the names of the owner's other projects. Captures for docs use sample boards and a fresh `FOLIO_HOME`; look at every image before committing it.
- Share only explicitly linked content. No hidden sharing, background forwarding or silent retries.
- UI/UX quality, smooth drawing, intentional motion and clear agent roles are acceptance criteria (see DESIGN.md). Verify visually and record unfinished design work honestly.

## Layout

- `rust/`: the `folio-studio` crate. `build.rs` embeds the app icon. `assets/` has the Lucide icon font, `codepoints.json` (icon names) and its license. `fixtures/` has old-format libraries for migration tests.
- `rust/*.ps1`: `cargo.ps1` (any cargo command), `build.ps1` (release build copied to `build/Folio Canvas.exe`), `release.ps1` (zip in `dist/`), `toolchain.ps1` (toolchain and target selection shared by the other three).
- `docs/screenshots/`: README images made from capture modes. `docs/release/README.txt`: the readme shipped in the zip.
- `.github/workflows/ci.yml`: Windows build and tests with `FOLIO_CI=1`, plus clippy as an advisory job.

## Module map (rust/src)

- **App shell**: `main.rs` (App struct, update loop, `main()` with capture modes, `App::headless` used by every test, `canvas_workflow`, `test_app` and `test_frame`), `icon.rs` (app icon from distance fields; std only because build.rs includes it).
- **Design layer**: `theme.rs` (tokens through `t()`, Paper and Night paper, `Btn`, drawing kit), `motion.rs` (easing, `reduced_motion(ctx)`, fades), `ux.rs` (prefs in data/settings.json, overlays, dialog motion, notices to toasts, global shortcuts), `toast.rs`, `palette.rs` (Ctrl+K), `help.rs` (shortcut sheet), `minimap.rs`, `welcome.rs` (empty-board onboarding), `settings.rs`, `chrome.rs` (top bar, zoom pill, dock, mode chip), `dialogs.rs`.
- **Board**: `model.rs` (Item kinds 0..=3 terminals, 4 SKETCH, 5 NOTE, 6 IMAGE, 7 RECT, 8 ELLIPSE, 9 ARROW, 10 TEXT, 11 DRAWING; `Book`), `canvas.rs` (`board()`: camera, cards, links, gestures), `ink.rs` (smoothing, tapered strokes), `shapes.rs`, `selection.rs` (Editor, snapping, glide), `history.rs` (snapshot undo), `tools.rs` (tools, shortcuts, style panel), `scene.rs` (the `ink` capture), `board_tests.rs`.
- **Library and files**: `library.rs` (sidebar tree, rename, drag and drop, trash, search), `storage.rs` (versioned library.json, autosave snapshots encoded on a save thread, backups, recovery, single-instance lock), `export.rs` (PNG and `.folio`).
- **Agents**: `terminal.rs` (ConPTY panes, `root()`, `wsl_mount()`, `pane()`), `providers.rs` (CLI discovery), `workspace.rs` (Windows and WSL targets, New terminal picker), `crew.rs` (roles, status chips, pane header, session lifecycle, data/crew.json), `flow.rs` (link particles, handoff history), `agent.rs` and `folio.mjs` (MCP canvas bridge, op validation, edit banner), `context.rs` (linked context gathering, review and staging), `clipboard.rs`.

## Build and check

PowerShell 5.1 is enough. From the repository root:

```powershell
$env:FOLIO_TARGET = 'U:\FolioBuild\target-<name>'   # parallel worktrees only
powershell -NoProfile -ExecutionPolicy Bypass -File rust\cargo.ps1 test --release --locked
powershell -NoProfile -ExecutionPolicy Bypass -File rust\build.ps1
```

- All tests must pass before each commit. The WSL test (`ubuntu_workspace`) is ignored by design; run it with `FOLIO_WSL_PROJECT=Distro:/path` and `-- --ignored`.
- Some tests start Claude Code, Codex and Gemini CLI (version and startup only). `FOLIO_CI=1` skips them, as CI does; without it a missing CLI fails those tests on purpose.
- Toolchain: the maintainer machine uses the portable toolchain in `U:\FolioBuild` (rustup plus WinLibs MinGW in `U:\FolioToolchain`). Elsewhere the scripts run `cargo` from PATH: stock rustup with MSVC, or GNU with a MinGW-w64 `bin` first on PATH (rustup's bundled GNU linker cannot build the Windows import libraries). `FOLIO_PORTABLE=0` forces PATH. Without the portable toolchain the target directory defaults to `rust\target`.
- `rust\release.ps1` builds with `FOLIO_RELEASE=1` (build.rs turns it into `cfg(folio_release)`, so `terminal::root` compiles in no checkout path) and local folders remapped out of panic locations, refuses an exe that still contains the checkout, target, cargo or home path, then writes `dist\Folio-<version>\` (Folio.exe, README.txt, LICENSE-THIRD-PARTY.txt), the zip and its `.sha256`. The version comes from `rust/Cargo.toml`.

## Open and test the program

Unit tests are not enough. `build\Folio Canvas.exe <mode>` renders a sample board for about 145 frames, writes `build\<mode>.png` under Folio's home and exits without touching the library or the single-instance lock. Never launch the exe without a capture mode argument unless you are doing a real launch with `FOLIO_HOME` pointing at a test folder: a normal launch takes the real library.

- Modes: paper, picker, shell, links, bundle, ink, narrow, library, search, rename, trash, export, install, agents, agents-edit, agents-roles, agents-narrow, picker-narrow, quit, night, palette, help, toasts, welcome, settings, dialog, hover, tools. Add `narrow` for the 820x580 minimum window and `night` for Night paper (`palette night narrow` writes `palette-night-narrow.png`).
- Run `paper` and `picker` before `links`, `bundle`, `night`, `palette` and `toasts`, which embed those PNGs. The `agents` modes start real Claude and Codex sessions in `build/terminal-qa` without sending a prompt.
- Start captures with `Start-Process -PassThru` and `WaitForExit(30000)`, one argument per mode word. Look at every PNG and critique alignment, spacing, contrast, clipping and hierarchy. Add capture modes for new features (extend the `matches!` list in `main()`).
- Interactions are tested headlessly by feeding egui `RawInput` events through `ctx.run` (see `canvas_workflow` and `board_tests.rs`). Keep `canvas_workflow` passing; it clicks by coordinates, so update them when you move UI.
- Captures for public docs: set `FOLIO_HOME` to a fresh folder under your worktree's `build/` and seed it only with sample data (the picker reads `data/library.json` from it; junction `build/runtime` and `build/providers` there when a capture needs the bundled Gemini). Terminal panes print their working folder, so check every pane for local paths before using an image.

## Where Folio keeps data

`terminal::root()` decides: `FOLIO_HOME` if set; the source checkout when the exe runs from `<repo>/build` or a cargo `target` folder (release builds only know the first); `%LOCALAPPDATA%\Folio` otherwise. Tests use the checkout unless `FOLIO_HOME` is set. Under it: `data/library.json` (format 2), `data/backups/`, `data/images/`, `data/Projects/<name>/`, `data/settings.json`, `data/crew.json`, `data/live/` (MCP bridge folders), optional `data/providers.json`, and `build/` (captures, bundled runtimes, test scratch such as `build/qa-local`).

## Code rules

- Colors come from `crate::theme::t()` so Night paper works; motion uses `crate::motion` (90 to 220 ms, eased, interruptible) and is skipped when `reduced_motion(ctx)` is on. Repaint only while something moves; the board idles at about 0% CPU.
- Every clickable control gets a pointer cursor, hover, press and keyboard focus feedback (`Btn` or an equivalent). No placeholder features, dead buttons or visible TODOs.
- New persisted fields carry `#[serde(default)]` so existing library.json files keep loading. A format change bumps `storage::VERSION` with a migration and a fixture test.
- Add new `App` fields to `App::headless` too. Keep modules readable: doc comments, small focused files, no sweeping rewrites of files another agent owns.

## Parallel worktrees

- Agents work in `git worktree`s under `.worktrees/` (ignored), one branch each, each with its own `FOLIO_TARGET` so cargo locks never collide. Scratch files go in the worktree's own `build/`.
- A worktree's `build/runtime`, `build/providers` and `build/linux-agents` are directory junctions to the main checkout's `build/`. **Before `git worktree remove`, delete those junctions with `cmd /c rmdir <path>`**: git follows junctions and deletes their targets, which wipes the shared runtimes. Never `Remove-Item -Recurse` a junction either.
- `develop` is the integration branch and `main` holds releases. Only the integrator merges and pushes.
