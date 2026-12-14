# Folio V2 design direction

Folio should feel like a quiet desk: paper for work, ink for structure, one green accent for action.
The board gets the most space and the most contrast. Chrome stays low, warm and readable, and moves only when it explains something.

## What we take from the references (ideas only, no assets)
- **Zed / Warp**: keyboard first. A command palette (Ctrl+K) reaches every action. Fuzzy matching highlights the matched letters. Each row shows its shortcut, so the palette also teaches the keys.
- **Linear**: a short ladder of surfaces (board, surface, raised, sunken) instead of heavy borders. Hover is a light tint, the selected row has a solid indicator, and toasts stay small and get out of the way.
- **Rerun viewer (egui)**: tokens live in one place (`theme.rs`), and widgets read them through accessors, never through ad hoc hex values. Theme switching then means swapping one struct.
- **tldraw**: one compact floating tool dock at the bottom, grouped by intent (tools, create, view), a persistent active-tool indicator, and a `?` shortcuts sheet. Tooltips name the tool and its key.
- **Miro**: a minimap for orientation on big boards that hides itself when everything already fits.
- **Maestri**: agents are visible collaborators. The empty state teaches the core loop in three steps: sketch, add an agent, link them.

## Tokens (rust/src/theme.rs)
- `Theme` holds the surfaces (`paper`, `surface`, `raised`, `sunken`), text (`ink`, `muted`, `faint`), lines (`line`, `line_soft`), the accent (`accent`, `accent_hover`, `accent_ink`, `accent_soft`), status colors (`danger`, `warning`, `success`, `info` plus their soft fills), and the board colors (`dot`, `note`, `sheet`, `terminal`, `shadow`, `veil`).
- **Paper** (light): cream grain, warm ink, forest green. **Night paper** (dark): warm charcoal (#23211E) rather than black, warm off-white ink, and a lifted mint green so the accent keeps its contrast. In Night paper, cards and sketches go dark too, with light strokes; exported PNGs stay on Paper. Modules that still paint with the legacy Paper constants are recolored after each frame (`theme::remap_legacy`), so the whole window follows the theme until each module reads `t()`.
- Spacing runs 4, 8, 12, 16, 24, 32. Radius runs 6, 10, 14, 20 and pill. Type runs 11 caps, 12, 13, 14 body, 15 heading, 19 title, 22 brand.
- Elevation uses real blurred shadows at three levels: `e1` for the dock and cards, `e2` for popovers and toasts, `e3` for dialogs.

## Motion (rust/src/motion.rs)
- Most transitions run 90 to 220 ms with an ease-out cubic curve. Dialogs scale from 0.96 to 1 while fading in over 160 ms and close in 120 ms. The veil fades with them.
- Every animation can be interrupted, and the board repaints only while something is moving.
- `reduced_motion(ctx)` follows the Windows "Animation effects" setting (SPI_GETCLIENTAREAANIMATION) unless Settings overrides it. When it is on, transitions jump to their end state and toasts drop their progress animation.

## Components
- The **top bar** holds the brand, a project breadcrumb, the folder target pill, a search button, the theme toggle, settings and the primary New terminal button.
- The **dock** has tool groups with separators. One accent pill slides to the active tool. Tooltips show the shortcut keycaps.
- **Toasts** stack above the dock (info, success, error). Each has an icon, auto-dismisses with a progress line, pauses on hover and closes on click.
- **Overlays**: the command palette, the shortcuts sheet (`?` or F1), the settings popover, and the minimap at the bottom right.
- The **empty state** shows a three-step onboarding card on empty boards. Steps you have already completed show a check.

## Acceptance
Review every capture mode at 1220x770, at 820x580 (`<mode> narrow`) and in Night paper (`<mode> night`): paper, night, palette, help, toasts, welcome, settings, dialog, hover, tools, picker, links, bundle.
Check clipping, alignment, contrast in both themes, focus rings during keyboard navigation, and that the board idles once animations settle.
