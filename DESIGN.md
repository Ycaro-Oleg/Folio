# Folio design requirements

These are the owner's requirements. Treat visual design and interaction quality as acceptance criteria for every feature, not as polish for later. Tokens, components and motion values are specified in [rust/DESIGN-STUDY.md](rust/DESIGN-STUDY.md) and implemented in `rust/src/theme.rs` and `rust/src/motion.rs`.

## Identity

- **Paper** is the chosen direction: cream grain, warm ink, one forest-green accent, Lucide icons (bundled font, names in `rust/assets/codepoints.json`). **Night paper** is its dark variant: warm charcoal, warm off-white ink, a lifted mint accent. Every color comes from the theme so both work everywhere.
- References, for ideas only: [Maestri](https://www.themaestri.app) for a visible team of agents with specialized roles and handoffs, tldraw for drawing, Miro for spatial organization, Zed, Warp and Linear for keyboard-first chrome. Keep an original identity; never copy assets.
- Leave most of the window to the work. Deliberate type hierarchy, consistent spacing (4, 8, 12, 16, 24, 32), restrained accents, readable contrast and real content. No generic dashboard templates, gratuitous gradients or decoration.

## Layout

- The board fills the window. Chrome stays low and warm: a top bar (brand, project breadcrumb, folder target, search, theme, settings, New terminal), a floating tool dock at the bottom grouped by intent with one sliding accent for the active tool, the style panel at the top right only when a drawing tool or shape is active, the minimap at the bottom right only when the board is larger than the window, toasts above the dock.
- The library sidebar can sit on either side or hide. It never covers the board.
- No pinned agent forms or OS-style inspectors that hide the canvas. Agents are real embedded terminal panes; creation uses compact dialogs. The New terminal picker follows the compact dark Maestri reference: quick starts with readiness, Details, Appearance and Agent tabs, native Browse, Windows or WSL, and a saved project folder.
- Everything must work at the 820x580 minimum window.

## Interaction

- Every clickable control has a pointer cursor, hover, press and visible keyboard focus. Active tools keep persistent feedback. Tooltips name the action and its key.
- Dragging is immediate and direct. Ink is smooth and tapered. Text stays sharp at every zoom.
- Motion is brief and purposeful: 90 to 220 ms, eased, interruptible, used on click, pickup, open and close. It is skipped when reduced motion is on (the Windows animation setting, or Settings). The board repaints only while something moves.
- The keyboard reaches everything: the command palette (Ctrl+K), the shortcut sheet (? or F1), tool keys, and focus that never leaks from a terminal or text field to the board.

## Agents and sharing

- Show each agent's provider, role, live status (Starting, Working, Waiting for input, Idle, Exited), errors, the direction of every handoff, and how to cancel or restart.
- Context moves only along links the user drew. Before sending, show the destination folder and the exact notes, images and screen snapshots that will be sent. No hidden sharing, background forwarding or silent retries.
- Agent edits to the board are visible as one step with Undo and Review.

## Verification

- Review rendered captures at 1220x770, at 820x580 (`<mode> narrow`) and in Night paper (`<mode> night`) before claiming polish: alignment, spacing rhythm, contrast in both themes, clipping, hierarchy, focus rings.
- Exercise hover, drag, click, zoom, drawing, restart and keyboard paths, with headless egui tests where possible.
- Check that the board idles once animations settle, and record remaining gaps honestly in HANDOFF.md.
