# Folio

AGENTS.md is the single source for working rules, the module map, checks, capture modes and worktree rules; it is imported below. DESIGN.md holds the owner's design requirements.

The rules that matter most:
- Check `git status --short`, `git diff` and untracked files first, and preserve unfinished work.
- No publishing, pushing, releases or paid agent calls without the owner's consent. Never send a real prompt to a paid model from tests or captures.
- The repository is public: keep `data/`, `build/`, `dist/`, credentials, real boards, user names, home paths and the owner's other project names out of Git.
- Run the tests (`rust\cargo.ps1 test --release --locked`) and look at the capture modes for anything you change in the UI.
- Before `git worktree remove`, delete the worktree's `build\` junctions with `cmd /c rmdir`: git follows junctions and deletes their targets.

@AGENTS.md
