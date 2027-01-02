# WiskBot

**Your AI team. On your computer. Under your control.**

WiskBot is an **MIT-licensed, local-first desktop AI agent workspace for Windows** built with Rust and Tauri v2. Every agent lives as plain, editable files on your disk, sensitive actions require explicit approval before running, and you bring your own API keys or local models—with no mandatory cloud account.

> **Status:** Early Windows beta (`v0.1.0-beta.1`, unsigned installers). Expect rough edges and review [known limitations](#known-beta-limitations) before relying on it for critical work.

---

## Why WiskBot?

- **MIT-licensed for personal and commercial use** — no noncommercial license restrictions for freelancers, agencies, or work projects (see [LICENSE](LICENSE)).
- **Approval-gated by default** — file edits, shell commands, downloads/uploads, sensitive browser submits, and email sends are bound to explicit inline **Approve / Reject** checks and logged to `audit.jsonl`.
- **Transparent Folder-as-a-Bot storage** — every bot is a human-readable directory you can inspect, back up, or version-control without proprietary databases:
  ```text
  bots/<bot_id>/
  ├── config.json     # Name, role, model routing, tool permissions, routines
  ├── SKILL.md        # Instructions, persona, workflows
  ├── MEMORY.md       # Persistent notes read and updated over time
  ├── history.jsonl   # Local chat history
  └── audit.jsonl     # Append-only action audit log
  ```
- **Cloud-first BYOK + optional offline models** — connect your own API key (Google AI Studio, OpenRouter, Groq, OpenAI, Anthropic, DeepSeek, Mistral, xAI) stored in Windows Credential Manager, or run offline models per bot via **Ollama** or **LM Studio**.
- **Optional 24/7 headless worker** — `wiskbot-daemon` shares the same `wiskbot-core` Rust crate so routines can run on a home PC or VPS (see [docs/daemon-setup.md](docs/daemon-setup.md)).

---

## Core Capabilities

- **Durable multi-agent workflows & rooms:** Rust-owned execution, checkpoints, crash recovery, cancellation, and room privacy isolation.
- **Ready-to-run workflows:**
  - **Research Assistant** — real web search/browsing with collected URL citation matching and approval-gated Markdown saves.
  - **File Organizer** — deterministic offline `By Type` / `By Date` planning with non-clobbering moves, path/symlink containment, and exact-plan approval.
  - **Inbox Assistant** — Gmail watcher integration with editable draft replies and explicit send approval.
  - **Morning Briefing** — scheduled routine summaries with wake/startup catch-up.
- **Hardened WebView2 browser automation:** Isolated per-bot sessions, lock-free **Stop / Take over / Hand back**, popup dismissal, stale-element recovery, verified workspace downloads, live DOM upload verification, and manual takeover for login/MFA/CAPTCHA (see [docs/browser-automation.md](docs/browser-automation.md)).
- **Local stdio MCP support:** Connect local Model Context Protocol servers per bot (untrusted server annotations never bypass approval gates).

---

## Repository Layout

| Path | Description |
|---|---|
| `crates/wiskbot-core/` | Portable Rust core: bot folders, routing, approvals, workflows, scheduler, organizer, MCP, audit, browser policy |
| `crates/wiskbot-daemon/` | Optional headless Rust worker (`wiskbot-daemon`) for always-on hosts |
| `src-tauri/` | Windows Tauri v2 desktop shell, OS keyring, WebView2 interactive browser, IPC commands, system tray |
| `src/` | React 19 + TypeScript + Vite frontend (Tailwind CSS v4 + Radix / shadcn/ui) |
| `docs/` | Setup, browser, daemon, Docker sandbox, beta release notes, and launch checklist |

---

## Development

### Prerequisites
- **Rust** (stable toolchain, MSVC on Windows)
- **Node.js** (20+ recommended) + `npm`
- **Windows 10/11 x64** with **WebView2 Runtime** (for the desktop app; `wiskbot-core` and `wiskbot-daemon` also build on Linux)

### Run & Build
```bash
npm install
npm run tauri dev          # Desktop dev mode
npm run build              # Type-check + Vite production build
npm run tauri build        # Build Windows NSIS & MSI installers
```

### Tests
```bash
node --test src/lib/researchCitations.test.ts src/lib/browserUiHelpers.test.ts src/lib/onboardingFlow.test.ts
npx tsc --noEmit
cargo test -p wiskbot-core
cargo test -p wiskbot-daemon
cargo test -p wiskbot-desktop --lib
```

---

## Data, Backup & Uninstall (Windows)

- **Workspace data:** `%LOCALAPPDATA%\com.wiskbot.desktop\`
- **Secrets & API keys:** Windows Credential Manager under target **`com.wiskbot.desktop`** (never stored inside bot folders, logs, or exports).
- **Backup:** Exit WiskBot from the system tray and copy `%LOCALAPPDATA%\com.wiskbot.desktop\`.
- **Uninstall:** Removes app binaries only; workspace data and Credential Manager entries are preserved unless you delete them manually.

---

## Known Beta Limitations

- **Unsigned Windows installers:** SmartScreen warns "Unknown publisher" until code signing is configured.
- **Windows-only desktop in v1:** macOS and Linux desktop builds are not yet shipped.
- **No CLI subscription bridge (ACP) yet:** Cloud inference currently uses BYOK API keys (local Ollama / LM Studio supported).
- **No mobile / messaging approval bridge yet:** Approvals happen inside the desktop app.
- **Local `stdio` MCP only:** Remote Streamable HTTP / SSE MCP servers and a curated catalog are planned.
- **Docker required for isolated container sandbox:** Optional Linux sandbox requires Docker Desktop (see [docs/docker-computer.md](docs/docker-computer.md)).
- **No bidirectional desktop ↔ daemon room sync:** Remote daemon routines and desktop rooms maintain separate defaults.

---

## Documentation

- [Beta Release Notes](docs/beta-release-notes.md)
- [Launch Checklist](docs/launch-checklist.md)
- [Browser Automation](docs/browser-automation.md)
- [Daemon Setup](docs/daemon-setup.md)
- [Docker Sandbox](docs/docker-computer.md)
- [Security Policy](SECURITY.md)

## License

[MIT](LICENSE) — `Copyright (c) 2027 WiskBot`
