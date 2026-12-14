# Folio

**A native Windows canvas where sketches, notes, images and live AI agent terminals work side by side, and share context only through links you draw.**

Draw a prototype, drop in screenshots, write the constraints on a note, then open Claude Code, Codex, Gemini CLI or a shell right on the board. Link the pieces that matter to the agent that should see them, review exactly what will be sent, and send it. Nothing moves between items without a link, and nothing leaves the board without your review.

![A note and two reference images linked to an agent terminal](docs/screenshots/links.png)

Folio is a single native executable (Rust, egui). No browser, no account, no telemetry. Your boards stay in a folder on your machine.

## Highlights

- **Infinite paper canvas.** Smooth, tapered ink with six warm colors and a highlighter, shapes, arrows, text, sticky notes, sketch sheets and images. Selection with snapping guides, undo and redo for everything.
- **Real agent terminals.** Claude Code, Codex, Gemini CLI, PowerShell and WSL Bash run in resizable ConPTY panes with full color, mouse support, selection and scrollback. Each agent has a role (Planner, Builder, Reviewer, Researcher or your own) and a live status: Starting, Working, Needs input, Idle or Exited.
- **Frames and find.** Group work into titled frames that carry their contents, jump between them with Shift+F, and find any note, label or terminal with Ctrl+F.
- **Agents that talk, with your approval.** Linked agents can message each other through Folio. Every message waits on a card in the receiving pane until you approve, edit or decline it, and Continue last conversation picks a session back up after a restart. New crew opens a Planner, Builder and Reviewer already linked.
- **Explicit links.** Context flows only along links. Before anything reaches an agent, a review sheet shows the destination folder, every note and image, and the task text. Particles travel along the links as context moves, and each agent keeps a handoff history.
- **Optional canvas access.** Turn it on for one agent and it can read the board and add notes, sketches and links through a local MCP server. Every agent edit applies as one step with a banner: Undo restores the board, Review highlights what changed.
- **A library that keeps up.** Projects in nested folders, search, inline rename, drag and drop, a recoverable trash, PNG and portable `.folio` export. Exports look exactly like the board, a selection can be exported alone, and Ctrl+Shift+C copies it as an image for chat or docs.
- **Keyboard first.** A command palette (Ctrl+K) reaches every action, a shortcut sheet (? or F1) teaches the keys, Tab moves through every control, and Paper and Night paper themes follow your preference. Interface scale goes from 90% to 125%, and motion respects the Windows animation setting.

## Feature tour

### Draw and organize

![Shapes, arrows, ink and a sketch sheet with a snapping guide](docs/screenshots/ink.png)

The dock holds Select, Hand, Pen, Eraser, shapes, Text, Link, notes, sketches and image import. Pen strokes are smoothed and taper with speed; inside a sketch sheet they belong to the sheet, elsewhere they become free drawings. Shapes take labels, arrows snap to 15° with Shift, and moving a selection snaps edges and centers to nearby items. The style panel picks ink, size, outline or fill.

### Connect and arrange

![Arrows bound to cards and shapes, labeled links and a multi-selection with its align toolbar](docs/screenshots/connect.png)

Arrows attach to the items they point at and follow them when they move; switch any arrow to a gentle curve. Links and arrows take labels. Select several items to align, distribute or lock them from the toolbar or with Alt keys, and resize a group in one drag.

### Frames

![A board organized into Research, Build and Review frames](docs/screenshots/frames.png)

Press F and drag to make a frame, or Ctrl+Alt+F to wrap the selection in one. Items inside a frame move with it, dropping an item in adopts it, and the library lists frames first so you can jump to any of them. Exports draw frames too:

![The same board exported as PNG](docs/screenshots/export.png)

### Start an agent

![The New terminal picker with Claude Code, Codex, Gemini and Shell](docs/screenshots/new-terminal.png)

New terminal shows which CLIs are ready on Windows or inside a WSL distribution, and offers the install command for any that are missing. Pick a role, a working directory and whether the agent may use the canvas. Sign-in, folder trust and tool approvals happen inside each CLI, exactly as they do in a normal terminal.

### Link, review, send

![The review sheet listing the linked note and image before sending to Codex](docs/screenshots/review.png)

Use Link (L) to connect two items; link the same pair again to remove it. Notes and images share context in both directions, so one note can describe several screenshots. When you send to an agent, Folio gathers everything reachable through links (each item once, other terminals act as boundaries), shows it for review, then writes a `folio-context-*` folder with `context.json`, the notes and PNGs into the agent's working directory and asks the CLI to read it.

### Library

<img src="docs/screenshots/library.png" alt="The project library with nested folders and a context menu" width="282" align="right">

Projects live in folders that nest to any depth. Double-click or F2 renames, drag moves, the … menu duplicates, exports or trashes, and the trash restores. Search projects with Ctrl+P. Each project remembers its working directory, and live sessions keep running when you switch projects; a green badge shows which projects have them.

The library autosaves a moment after you stop editing, writes atomically, keeps 20 rolling backups plus one each time Folio closes, and recovers from the newest good backup if the file is ever damaged. Only one Folio window owns the library at a time.

<br clear="right">

### Command palette and Night paper

![The command palette filtering commands for "new"](docs/screenshots/palette.png)

![The same board in Night paper](docs/screenshots/night.png)

### First run

![The empty-board onboarding card with three steps](docs/screenshots/welcome.png)

An empty board teaches the loop in three steps: sketch or drop images, add an agent, link them.

## Install

Folio runs on 64-bit Windows 10 (version 1809 or later, for ConPTY) and Windows 11, with any GPU driver that supports OpenGL.

1. Download `Folio-<version>.zip` from the [Releases](https://github.com/Ycaro-Oleg/Folio/releases) page. Optionally compare its SHA-256 with the `.sha256` file next to it (`Get-FileHash Folio-<version>.zip`).
2. Extract it anywhere, for example `%LOCALAPPDATA%\Programs\Folio`.
3. Run `Folio.exe`. The build is not code-signed yet, so Windows SmartScreen may ask for confirmation the first time (More info, then Run anyway).

To update, close Folio and replace `Folio.exe`; your boards are stored separately (see below). To uninstall, delete the folder, and `%LOCALAPPDATA%\Folio` if you also want to remove your boards.

## Agent providers

Folio does not bundle or proxy any AI service. It starts the CLIs you already use, under your own accounts. Install the ones you want; the New terminal picker shows each one as Ready or Not installed and has a Copy button for the install command.

| Provider | Install (PowerShell) | Notes |
| --- | --- | --- |
| Claude Code | `irm https://claude.ai/install.ps1 \| iex` | Also found when installed with npm. |
| Codex | `npm install -g @openai/codex` | Needs Node.js. |
| Gemini CLI | `npm install -g @google/gemini-cli` | Needs Node.js. |
| Shell | built in | Windows PowerShell, or Bash under WSL. |

Folio looks for each CLI in this order: an environment variable (`FOLIO_CLAUDE`, `FOLIO_CODEX`, `FOLIO_GEMINI`) holding the full path, `data\providers.json` (for example `{"gemini": "C:/tools/gemini.js"}`; `.js` runs with Node, `.cmd` with cmd.exe), then PATH and the usual install locations. Sign in once inside each CLI the first time you open it.

**WSL.** Choose WSL in New terminal, pick a distribution and a Linux folder (`~/project` or any absolute path). Folio runs `wsl.exe --cd <folder>` and starts the agent from the distribution's interactive Bash, so install the CLIs inside Linux as you normally would. Windows and WSL keep separate credentials. Context sent to a WSL agent is staged in its Linux folder.

## Where your data lives

Folio keeps everything in one home folder:

| How Folio was started | Home folder |
| --- | --- |
| `FOLIO_HOME` is set | that folder |
| From a source checkout (`build\` or a cargo `target\` folder inside it) | the checkout |
| Anywhere else, such as the release zip | `%LOCALAPPDATA%\Folio` |

Inside it:

- `data\library.json`: every project, folder and the trash (format version 2; older files are upgraded and the original is kept in `data\backups`).
- `data\backups\`: rolling and exit backups.
- `data\images\`: copies of images you import, so boards do not depend on the original files.
- `data\Projects\<name>\`: the default working directory for new projects' terminals.
- `data\settings.json` (theme, motion, minimap), `data\crew.json` (agent roles and handoff history), `data\live\` (per-session canvas bridge files), `data\providers.json` (optional).

Nothing in the home folder is encrypted. Back it up like any other documents folder. In a source checkout `data\` and `build\` are ignored by Git.

## Privacy and safety

- **Folio itself makes no network requests** and has no accounts, analytics or update checks. The CLIs you start talk to their own services under their own terms and may incur charges.
- **Agents are real processes** with your Windows (or WSL) user permissions in the working directory you pick. Folio does not sandbox them; use each CLI's own approval and sandbox settings.
- **No hidden sharing.** Context moves only along links you draw, only when you choose Send, after a review that shows the destination and the exact notes and images. Folio never forwards output in the background, never retries silently and never imports chat histories or home directories.
- **Know what a link includes.** A link from a terminal to an agent includes a snapshot of that terminal's visible screen at review time, which can contain sensitive text. Sent context is written as files into the agent's working directory and may appear in `git status`.
- **Canvas access is off by default** and can be paused from the agent's header. Agents with access cannot move, link or close other terminals, every request is validated and size-limited, and each edit can be undone in one step.
- **Exports are portable.** `.folio` bundles embed the board and its images and leave local folder paths out. Only import bundles you trust.

## Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Select, Hand, Pen, Eraser | V, H, P, E |
| Rectangle, Ellipse, Arrow, Text, Link, Frame | R, O, A, T, L, F |
| Frame selection, go to next frame | Ctrl+Alt+F, Shift+F |
| Find on canvas | Ctrl+F |
| Align left, right, top, bottom; distribute | Alt+A, Alt+D, Alt+W, Alt+S; Alt+Shift+H or V |
| Lock or unlock | Shift+L |
| Copy as image, export selection | Ctrl+Shift+C, Ctrl+Shift+E |
| Interface scale | Ctrl+=, Ctrl+-, Ctrl+0 |
| New note, New sketch | N, S |
| Command palette | Ctrl+K (Ctrl+Shift+P inside a terminal) |
| Search projects, rename | Ctrl+P, F2 |
| Undo, redo | Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y |
| Copy, cut, paste, duplicate, select all | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D, Ctrl+A |
| Delete, nudge (10 px with Shift) | Delete, arrow keys |
| Send to back, bring to front | [, ] |
| Zoom | Mouse wheel (Ctrl+wheel over a terminal) |
| Fit board, zoom to selection | Shift+1, Shift+2 |
| Pan | Space+drag, middle drag, or Hand |
| Toggle grid snapping | Ctrl+' |
| Shortcut sheet | ? or F1 |
| Cancel, deselect, back to Select | Esc |
| Terminal: copy, paste | Ctrl+Shift+C, Ctrl+Shift+V (Ctrl+C copies a selection, otherwise interrupts) |

Board shortcuts never reach the board while a terminal or text field has focus; click empty paper to give the board the keyboard again.

## Build from source

Requirements: Windows 10 or 11 (x64), PowerShell, and Rust stable from [rustup](https://rustup.rs). Either Windows toolchain works:

- **MSVC** (`stable-x86_64-pc-windows-msvc`, the rustup default): needs the Visual Studio Build Tools with "Desktop development with C++". This is what CI uses.
- **GNU** (`stable-x86_64-pc-windows-gnu`): no Visual Studio, but it needs a MinGW-w64 toolchain such as [WinLibs](https://winlibs.com) or MSYS2 with its `bin` folder first on PATH. rustup's bundled GNU linker alone stops at `windows-sys` with "failed to add native library ... kernel32.dll_imports.lib", because generating Windows import libraries needs MinGW's `dlltool` and `as`. MinGW's `windres` also gives the exe its file icon.

```powershell
git clone https://github.com/Ycaro-Oleg/Folio.git
cd Folio
powershell -ExecutionPolicy Bypass -File rust\build.ps1          # builds and copies build\Folio Canvas.exe
powershell -ExecutionPolicy Bypass -File rust\cargo.ps1 test --release --locked
powershell -ExecutionPolicy Bypass -File rust\release.ps1        # dist\Folio-<version>.zip
```

Plain `cargo build --release --locked` inside `rust\` works too. A copy started from `build\` keeps its data in the checkout's `data\` folder, so development never touches the library in `%LOCALAPPDATA%\Folio`.

Some tests start the installed Claude Code, Codex and Gemini CLIs (version and startup screens only, never a prompt). Set `FOLIO_CI=1` to skip those when the CLIs are not installed; CI does the same. The WSL test is ignored unless run explicitly with `FOLIO_WSL_PROJECT`.

`Folio Canvas.exe <mode>` renders a sample board, writes `build\<mode>.png` and exits without touching the library; it is how the screenshots here were made. See [rust/README.md](rust/README.md) for the full feature guide and the list of capture modes.

## Roadmap

- Per-pane session resume for Codex and Gemini (Claude already resumes its own pane's conversation).
- SVG export, and dash styles for shapes and arrows.
- Screen reader support.
- Signed releases and a simpler install and update path.
- More agent CLIs, with capability checks before linking.

## Contributing

Issues and pull requests are welcome. Before opening a pull request:

1. Run `rust\cargo.ps1 test --release --locked` (with `FOLIO_CI=1` if you do not have the agent CLIs) and `rust\build.ps1`.
2. For UI changes, render the affected capture modes, including `<mode> narrow` (820x580) and `<mode> night`, and look at them. Every control needs hover, press and keyboard focus feedback; motion stays short and respects reduced motion. See [DESIGN.md](DESIGN.md).
3. Keep personal data out of commits: no `data\`, no `build\`, no screenshots of real boards or paths.

The design direction is in [DESIGN.md](DESIGN.md) and [rust/DESIGN-STUDY.md](rust/DESIGN-STUDY.md); the code map and working rules are in [AGENTS.md](AGENTS.md).

## Credits

Icons: [Lucide](https://lucide.dev) (ISC license, see `rust/assets/LUCIDE-LICENSE`). Built with [egui](https://github.com/emilk/egui), [portable-pty](https://github.com/wez/wezterm/tree/main/pty), [vt100](https://crates.io/crates/vt100) and [tiny-skia](https://github.com/RazrFalcon/tiny-skia). Release zips include `LICENSE-THIRD-PARTY.txt` with every bundled crate and its license.

Folio's own source does not have a license file yet, so default copyright applies until one is added.
