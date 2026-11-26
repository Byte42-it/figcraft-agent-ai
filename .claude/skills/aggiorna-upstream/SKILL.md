---
name: aggiorna-upstream
description: Bring this fork (Byte42-it/figcraft-agent-ai) up to date with the original repo storytold/figcraft, always assessing first the impact on our own changes, then rebuild and reinstall the app in C:\Users\ballu\Apps\FigCraft. Use when the user says "aggiorna FigCraft", "aggiorna da upstream", "aggiornamenti del repo originale", "sync con storytold", "ci sono novità su figcraft?".
---

# Updating from upstream (storytold/figcraft)

Our fork = upstream + our commits on top (today: none beyond upstream, except work waiting for a
PR). Agents use upstream's MCP: `figcraft --control 7979` (the desktop shortcut) plus
`figcraft-cli mcp --attach 7979` (registered in Claude Code and Claude Desktop). The old in-app
MCP panel is kept only in the `mcp-panel` tag.

## 1. Assess (read-only, always)
Run `bash .claude/skills/aggiorna-upstream/check.sh`. It fetches `upstream`, computes our changes
as the files changed since the common base, and reports overlaps, a simulated merge (conflicts)
and the upstream commits that touch our files.

Give the user a short summary in Italian:
- how many new upstream commits, and the notable ones (fixes/features) in plain words;
- impact on our changes: none / conflicts to resolve (which files, and why) / upstream API changes
  our code uses that could break the build without textual conflicts;
- whether the MCP attach mode (`figcraft-cli mcp`, `--attach`, the control channel) changed;
- a recommendation: merge now, or wait.

**Stop and ask** before going ahead.

## 2. Merge (only after the OK)
1. `git switch -c sync/upstream-<date>` from `main`; `git merge upstream/main`; resolve keeping
   their behaviour plus our changes.
2. Light check (personal use): `cargo check -p figcraft -p figcraft-cli`, the tests of the crates
   we changed, then launch the app with `--control` and draw one shape through
   `figcraft-cli mcp --attach` (screenshot via `ui.screenshot`).
3. Full `cargo xtask ci` only before a PR to upstream. Known Windows-only noise there: the
   `figcraft_collab_net` test `a_share_on_every_interface_names_an_address_others_reach` hangs
   behind the firewall (skip it), `crates/text` `web_catalog_packs_fonts_and_native_keeps_original_bytes`
   fails on `\` paths, and `flatpak_updates.exe` triggers a UAC prompt (installer heuristic).
4. Fast-forward `main`, push to `origin` only (push to `upstream` is disabled), delete the branch.

## 3. Reinstall
Close FigCraft first. `cargo build --release -p figcraft -p figcraft-cli`, then copy both exes over
`C:\Users\ballu\Apps\FigCraft\`. The shortcuts (desktop, Start menu) and the MCP registrations
point there and stay as they are.

## Rules
- Our code stays in separate files where possible; in shared files keep only minimal hooks.
- Never `push --force` to `main`, never rebase already-published commits.
- Ignore the app's "new version available" prompt: it points at upstream's releases.
