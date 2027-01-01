# AGENTS.md — WiskBot Project Rules & Architecture

## 1. Project Identity & Vision
- **Project Name:** WiskBot (`WiskBot.com`)
- **Core Positioning:** A **0 DH, open, local-first desktop alternative to Grok Bot** (and multi-agent workspaces like dusk bot and AppuBot), built with **Rust + Tauri v2**.
- **Why WiskBot vs. Proprietary Cloud Bots:** Instead of locking your bots, memory, and routines inside a proprietary cloud platform or paid subscription, WiskBot gives you a fast, native desktop multi-agent workspace where every bot runs locally on your machine—and every bot's brain lives as transparent, editable files on your disk.
- **Zero Lock-In:** Users run local models (via **Ollama**, LM Studio, etc.) or bring their own free-tier API keys (Google AI Studio, Groq, OpenRouter) using their own credentials. No paid cloud backend, rented VMs, or proprietary database is required.
- **Hybrid Execution (Local + Optional 24/7 Always-On Worker):**
  - **Local Mode (Default 0 DH):** Runs directly inside the Tauri desktop app on the user's machine when powered on, with automatic **Startup / Wake Catch-Up** to detect and safely queue scheduled tasks missed while the laptop was asleep or off.
  - **Always-On Worker Mode (`wiskbot-daemon`):** Because every bot is a portable folder on disk, users can optionally run the headless Rust worker (`wiskbot-daemon`) on an always-on host (free-tier cloud VM, VPS, or home PC/server) so bots stay active 24/7 even when the laptop is off, syncing state back to the desktop app.
- **Folder-as-a-Bot Architecture:** Unlike black-box cloud bots, every WiskBot agent is stored on disk inside a human-readable folder (`bots/<bot_id>/`) containing:
  - `config.json` — Bot ID, name, role, execution target (`local` or `remote`), model/provider routing, tool permissions, and schedule/`last_run_at` state.
  - `SKILL.md` — Custom instructions, persona, and modular workflows in plain Markdown.
  - `MEMORY.md` — Persistent local memory, notes, and context read and updated over time.
- **Starter Presets + Full User Control:** Seed 2–3 starter template bots (`Wisk`, `Code`, `Research`) on first launch so the workspace starts useful out of the box, while letting the user create (`+ New Bot`), rename, customize, or delete any bot freely.
- **Human-in-the-Loop Safety:** Sensitive local or remote actions (file edits, shell commands, and caught-up write/shell routines) must always pass through an explicit inline **Approve / Reject** gate before executing.

## 2. UX & Product Inspirations
- **Grok Bot / dusk bot / AppuBot:** Multi-agent workspace feel with specialized bots, group rooms/handoffs, scheduled routines, and explicit approval cards before high-impact actions—reimagined as an open, local-first desktop app.
- **Discord / Slack:** Fast sidebar switching between bots, clear status indicators, last-message previews, and group collaboration rooms.
- **Obsidian:** Plain Markdown and JSON files on disk (`SKILL.md`, `MEMORY.md`, `config.json`) that users own, inspect, edit, and back up easily.
- **Cursor / Claude Code:** Agentic workspace with inline tool/file chips, action approval cards, and a right-side inspector.
- **Linear / Raycast:** Native Rust + Tauri v2 speed, keyboard-first ergonomics, high-contrast minimalism, crisp 1px borders, and generous whitespace.

## 3. Visual & UI Constraints
- **Brand Palette (Pure Neutrals + Green Accents):** Keep all neutral surfaces, borders, and gray text **pure neutral** — crisp paper in Light (`#ffffff` / `#f4f4f6`) and pure charcoal/graphite in Dark (`#0e0e0f` / `#111113` / `#151517`), never tinted green. Reserve forest green (`#063d00`) and emerald (`#4d9f46` / `#5cc26c`) strictly for brand accents, primary buttons, active switches/focus rings, Wisk's avatar, and user bubbles (when set to `Bot color`).
- **Tonal Layering Over Outlines:** Inside chat messages and Settings, prefer calm tonal surface separation over heavy outer `1px` borders or boxed cages. Match Settings surfaces directly to the workspace palette (`--bg-sidebar` nav, `--bg-canvas` main pane, `--bg-surface`/`--bg-sidebar` grouped cards).
- **Layout (3-Pane Desktop Workspace):**
  1. **Left Sidebar:** Workspace header, search, `+ New Bot` button, optional group rooms, and bot switcher list with mascot avatars, role/mode badges (`Local` / `24/7`), and status previews.
  2. **Center Workspace:** Clean chat/task thread, wake/catch-up or background status banner, file/code chips, and inline **Approve / Reject** cards above a clean prompt composer with model selector.
  3. **Right Inspector:** Bot avatar and tabbed sections (`Details`, `Files`, `Routines`) with live access to `config.json`, `SKILL.md`, and `MEMORY.md`.
- **Minimalism Rule:** Keep generous whitespace, clear hierarchy, and avoid decorative clutter or unnecessary widgets.
- **Typography (Strict 2-Font Rule):** Use **only `Figtree`** (headings/display) and **`Inter`** (body, UI controls, shortcuts, paths, and code) via bundled `@fontsource-variable/figtree` and `@fontsource-variable/inter`. Never introduce additional system or monospace fonts.
- **Icons (Made of Jelly):** Use **Made of Jelly** (`madeofjelly` through `src/components/icons.tsx`) across the app, themed monochrome via `currentColor` (`cutout` enabled for crisp cutouts, with `JellyAgent` visor/eyes adapting to Light and Dark themes) — do **not** wrap Settings row icons in colored square badges. Never install or import `lucide-react` or `@hugeicons/*`. Keep real provider/connector brand logos (`ProviderLogo.tsx`, `ConnectorLogo.tsx`).
- **Frontend UI Stack & Verbatim Boundaries:** Build on Tailwind CSS v4 + `shadcn/ui` (`components.json`, Radix). Keep installed **Liquid Glass UI** files (`src/components/liquid-glass/`) and **affectUI** `-clean` files (`src/components/ui/*-clean.tsx`, themed via `--aui-*` tokens in `src/styles/shadcn.css`) verbatim. Use **native WiskBot components** for tool calls (`ToolCallBlock.tsx`), approvals (`ApprovalCard.tsx`), inline errors (`InlineErrorCard.tsx`), and thinking states (`ThinkingStatus.tsx`). Always render assistant replies inside rounded `.chat-bubble--assistant` bubbles (never unbox them), and avoid harsh rectangular focus boxes inside pill/glass inputs.
- **UI/UX Design Toolkit:** Use installed skills (`ui-ux-pro-max`, `impeccable`, `affectui`, `unslop`, and Taste skills) for frontend design/polish guidance only; do not run untrusted skill scripts or add unexpected dependencies without explicit user approval.

## 4. Tech Stack & Engineering Standards
- **Desktop Shell:** Rust + Tauri v2 (`src-tauri/`) with a clean React + TypeScript (Vite) frontend.
- **Target Platform (v1):** Windows-only for the desktop app in v1 (keep `wiskbot-core` portable so `wiskbot-daemon` can run on Linux VPSs or Windows hosts).
- **Shared Core Crate (`wiskbot-core`):** Keep bot folder discovery, `config.json` / `SKILL.md` / `MEMORY.md` parsing and persistence, and agent/schedule types inside a shared Rust crate so both the Tauri app and `wiskbot-daemon` share the same core logic.
- **File I/O Safety:** Store bot folders in a deterministic local workspace/data directory (`app_local_data_dir()/bots/` or a user-configured workspace directory). Never hardcode OS-specific user paths.
- **Error Handling:** Return structured errors from Rust to the UI; never panic (`unwrap()`) on user file reads/writes or malformed user edits.

## 5. Phased Development Roadmap (Follow Strictly)
- **Phase 1 (Foundation & Local Bot Folders):** Tauri v2 shell, shared `wiskbot-core` crate, 3-pane workspace UI, `bots/<bot_id>/` folder CRUD (`config.json`, `SKILL.md`, `MEMORY.md`), and starter preset seeding (`Wisk`, `Code`, `Research`).
- **Phase 2 (Core Chat & Local / Free Model Routing):** Connect local model runners (Ollama / LM Studio) and free/BYOK APIs, with `SKILL.md` and `MEMORY.md` context injection, context-window tracking/compaction, and local chat history persistence (`bots/<bot_id>/history.jsonl`).
- **Phase 3 (Safe Local Actions & Approval Gate):** Scoped per-bot working directories, file/shell tools (plus optional MCP server extensibility) gated behind inline **Approve / Reject** UI cards, an append-only action audit log (`bots/<bot_id>/audit.jsonl`), and secure OS keyring credential storage.
- **Phase 4 (Routines, Catch-Up & Multi-Bot Workflows):** Scheduled routines, system tray background presence with **Startup / Wake Catch-Up**, group room / multi-bot task handoffs, and headless `wiskbot-daemon` 24/7 worker support.
- **Phase 5 (Polish, Packaging & Launch):** UI/theme refinement, Windows desktop installers (NSIS / MSI), daemon setup helper, and `WiskBot.com` launch readiness.

## 6. Agent Working Rules
- **Stay in Scope:** Only implement features for the active phase unless explicitly instructed otherwise.
- **Plan Before Coding:** Propose folder structure, files, and schemas first, and wait for approval before writing broad implementation code.
- **Preserve User Files:** Never silently overwrite or wipe user edits in `config.json`, `SKILL.md`, or `MEMORY.md`; handle invalid JSON or edits safely with clear feedback.
- **Keep Code Modular:** Avoid dumping everything into one giant file; organize backend modules and UI components cleanly.
- **Always Commit & Push:** After completing and verifying changes (`tsc` / `npm run build` / `cargo test` as applicable), check `git status`, stage clean project files (never secrets, `.env*`, `bots/`, `target/`, or untracked `Microsoft/`), commit with a concise Conventional Commit message, and push to `origin main` automatically.
- **Graphify First:** When `graphify-out/graph.json` exists, query it first for codebase/architecture questions (`graphify query`, `callers`, `callees`, `chain`, `outline`, `explain`) instead of reading large files raw, and run `graphify update .` after code edits (AST-only, zero LLM cost).
- **Ponytail Mode (Always On):** Apply the `ponytail` skill (`full` by default) on every coding task: smallest complete change, reuse existing code/stdlib/installed deps first, no unrequested abstractions or bloat, and end coding replies with 1–2 lines noting what was skipped/unchecked and any key risk.