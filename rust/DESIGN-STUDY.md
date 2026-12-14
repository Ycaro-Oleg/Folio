# Folio Studio design study
The priority is an expressive Windows workspace. Evaluate the interaction before committing to a framework migration. Rust with eframe and egui draws the interface directly. The Windows copy of Maestri includes Electron. Its interaction design is the reference. Keep original artwork and implementation.

## Evidence from the supplied screen recording
- 00:03–00:22. A centered illustration changes in stages. Teaching one idea per step leaves room to follow the movement. Folio reuses real card rendering in the tour, with an optional skip and reduced motion.
- 00:40–01:40. Dense configuration overlays cover work. Keep Folio's inspector anchored at the edge, and update the actual card during edits.
- 02:00–03:20. Tools stay compact and two terminals become a spatial conversation. Keep links visible as cards move. Distinguish a local link preview from a real agent run.

## Design review references
Downloaded for local reference under build/references, outside version control. No third-party scripts or global skills installed.
- [Emil Kowalski, Review Animations](https://github.com/emilkowalski/skills/blob/main/skills/review-animations/SKILL.md) guides response speed, easing, interruption and reduced motion. Test a second click mid-transition.
- [Interface Design](https://github.com/Dammyjay93/interface-design/blob/main/.claude/skills/interface-design/SKILL.md) guides surface separation, contrast, and repeated spacing. Give work more contrast than application chrome.
- [Impeccable, animate](https://github.com/pbakaus/impeccable/blob/main/plugin/skills/impeccable/reference/animate.md) guides motion hierarchy. Reserve longer gestures for teaching and link traversal. Let the board rest when idle.

## Acceptance
Check a new launch, return visit, editing without a popup, dragging, pen input, zoom, linking and duplicate removal. Verify keyboard access, reduced motion, DPI and clipping at the minimum width. Keep background work idle. Report measured memory with environment and workload. A small binary alone does not establish performance.
