# Copilot Instructions

Read [`AGENTS.md`](../AGENTS.md) at the repository root before making changes — it is the canonical guide to this codebase's architecture, Nix/Cargo build & test commands, fixture/game-data rules, and reverse-engineering workflow.

Also check [`GOALS.md`](../GOALS.md) for the milestone roadmap and [`MEMORY.md`](../MEMORY.md) for known bugs, open questions, environment quirks, and workflow conventions, and update them as milestones are reached or things are learned. Key guardrails:

- Never commit or stage changes unless explicitly asked; when committing, always split changes into smaller logical commits and include a `Co-Authored-By:` trailer crediting the AI agent.
- Never commit copyrighted retail game assets or hardcode discovered `anoxdata/` paths.
- Do not consider renderer/visual changes done until a rendered PNG screenshot is actually inspected; whenever a new milestone is reached, always save a numbered screenshot in `screenshots/` and update `README.md`.
- Edit `AGENTS.md` (not this file) for stable project guidance.
