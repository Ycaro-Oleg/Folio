Folio {version}
==============

Folio is a native Windows canvas where sketches, notes, images and live AI agent
terminals (Claude Code, Codex, Gemini CLI, PowerShell, WSL Bash) work side by side and
share context only through links you draw.

Run
---
Double-click Folio.exe. It needs 64-bit Windows 10 (1809 or later) or Windows 11.
The build is not code-signed yet, so SmartScreen may ask once: More info, Run anyway.
Only one Folio window can be open at a time.

Your boards
-----------
Folio stores everything in %LOCALAPPDATA%\Folio (set FOLIO_HOME to use another folder):
  data\library.json   all projects and folders, saved a moment after each edit
  data\backups\       20 rolling backups plus one each time Folio closes
  data\images\        copies of the images you import
To update, close Folio and replace Folio.exe. Your boards are not touched.

Agents
------
Folio starts the agent CLIs you have installed, under your own accounts. It does not
bundle or proxy any AI service. Install the ones you want:
  Claude Code   irm https://claude.ai/install.ps1 | iex
  Codex         npm install -g @openai/codex
  Gemini CLI    npm install -g @google/gemini-cli
Then choose New terminal. Sign-in and approvals happen inside each CLI.

Privacy
-------
Folio itself makes no network requests and collects nothing. Context reaches an agent
only along links you draw, after a review that shows the destination folder and every
item. Agents run as real processes with your permissions in the folder you choose.

Keys
----
Ctrl+K command palette, ? or F1 all shortcuts, V select, P pen, L link, N note,
S sketch, Ctrl+Z undo, Shift+1 fit the board.

More: https://github.com/Ycaro-Oleg/Folio
Third-party licenses: LICENSE-THIRD-PARTY.txt
