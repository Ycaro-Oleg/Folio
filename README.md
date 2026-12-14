# Folio Paper

Open build/Folio Workspace.exe. See [Paper guide](rust/README.md) for the current Rust app. Everything below is archived Java documentation.

# Folio
A personal Windows whiteboard with explicit agent handoffs. Open Launch.cmd or Folio.exe inside the latest packaged build. Keep the surrounding runtime and folder structure intact. No browser or separate runtime install needed.

## Try it without an account
Select Project brief with Move, choose Run chain and review the route. Both sample agents use Offline echo. They repeat their input so you can inspect exactly how it travels. Double-click a card for full text, instructions and provider selection. A real provider may consume credits and send content externally.

Drag the background to pan, roll the wheel to zoom, or choose Fit. Use Pen for freehand ink and Erase for whole strokes. Ctrl+Z undoes recent changes on the current board. Move selects and drags cards. Delete removes the selected card. Escape resets the tool. Link takes two clicks, source then destination. Repeat the same pair to unlink.

Each agent gets its own role, instructions and direct incoming notes or last outputs. A note is static. Start at a note or agent to run downstream agents once in dependency order. Loops are blocked. Unlinked cards are excluded from prompt assembly. Check saved upstream results for stale or sensitive text. The latest response replaces the previous one. Stop cancels the running process. There is no persistent terminal, independent memory sync or automatic model failover.

## Real programs
Codex uses the locally installed npm CLI with read-only sandbox and ephemeral execution. Claude uses the local CLI in print mode with tools disabled. Sign in separately. CLI configuration, network behavior, inherited environment, account access and logs are controlled by each program. These integrations do not embed desktop windows or import chats. Each card has its own working folder under data/sessions. These directories do not enforce isolation. Never put secrets in cards or arguments.

Providers registers a trusted local executable. Supply the full path on the first line without quotes, followed by one argument per line. The process must read UTF-8 stdin, write a UTF-8 answer to stdout and exit successfully. Use a wrapper for interactive tools or web services. Registered programs run with your permissions. To remove one, close Folio and move its .provider file outside data.

## Storage and development
Folders are logical groups in data/boards.bin. Merge folders moves boards and suffixes duplicate names. It does not merge filesystem repositories or sync changes between copies. Back up data while closed. previous.bin holds the preceding save. Data is private to this installation, unencrypted, and ignored by Git. Never load untrusted data files.
Use PowerShell 7 and JDK 17 in the project root. Run ./build.ps1 for checks or ./build.ps1 -Package for a fresh bundled build and updated Launch.cmd. Packaging keeps previous builds. For source debugging run java -cp build/classes Board from the root after compiling. Do not launch two copies.
See HANDOFF.md for continuity.



