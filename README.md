<div align="center">
  <img src="docs/assets/hero-banner.jpg" alt="WiskBot — Your AI team. On your computer. Under your control." width="100%" />

  <br />
  <br />

  <p>
    <strong>An MIT-licensed, local-first desktop AI agent workspace for Windows.</strong><br />
    Built with Rust + Tauri v2. Plain files on your disk. Explicit approvals before sensitive actions.
  </p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-4d9f46?style=flat-square" alt="MIT License" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-1a1a1d?style=flat-square" alt="Windows 10/11 x64" />
    <img src="https://img.shields.io/badge/stack-Rust%20%2B%20Tauri%20v2-1a1a1d?style=flat-square" alt="Rust + Tauri v2" />
    <img src="https://img.shields.io/badge/status-v0.1.0--beta.1-2a6925?style=flat-square" alt="Status: v0.1.0-beta.1" />
  </p>

  <p>
    <a href="#screenshots">Screenshots</a> ·
    <a href="#folder-as-a-bot">Architecture</a> ·
    <a href="#features">Features</a> ·
    <a href="#development">Development</a> ·
    <a href="docs/assets/wiskbot-launch-video.mp4">Watch Teaser</a> ·
    <a href="CONTRIBUTING.md">Contributing</a>
  </p>
</div>

---

> **Status:** Early Windows beta (`v0.1.0-beta.1`, unsigned installers). Review [Known Beta Limitations](#known-beta-limitations) before using it for critical workflows.

## Screenshots

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/workspace-dark.png" alt="WiskBot 3-pane workspace in dark mode" />
      <br /><sub><strong>Workspace — Dark</strong></sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/workspace-light.png" alt="WiskBot 3-pane workspace in light mode" />
      <br /><sub><strong>Workspace — Light</strong></sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/settings-dark.png" alt="WiskBot settings in dark mode" />
      <br /><sub><strong>Settings — Dark</strong></sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/settings-light.png" alt="WiskBot settings in light mode" />
      <br /><sub><strong>Settings — Light</strong></sub>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/assets/create-bot-dark.png" alt="Create new bot modal with plush mascot picker" width="76%" />
  <br /><sub><strong>Bot Creator</strong> — pick a mascot, name your agent, and configure local or 24/7 daemon execution</sub>
</p>

---

## Why WiskBot?

- **MIT-licensed for personal & commercial use** — free to use, modify, and ship for freelancers, teams, and agencies ([LICENSE](LICENSE)).
- **Human-in-the-loop by default** — file edits, shell commands, downloads/uploads, sensitive browser submissions, and email sends wait behind explicit inline **Approve / Reject** gates and are logged to `audit.jsonl`.
- **Cloud-first BYOK + CLI subscriptions + offline local models** — bring your own API keys (Google AI Studio, OpenRouter, Groq, OpenAI, Anthropic, DeepSeek, Mistral, xAI) stored in Windows Credential Manager, reuse installed CLI logins via **ACP** (Claude Code, Codex, Gemini, OpenCode), or run offline models per bot via **Ollama** or **LM Studio**.
- **Optional 24/7 headless worker** — run `wiskbot-daemon` on a home PC or VPS so routines stay active when your laptop sleeps, with an optional allowlisted **Telegram approval & chat bridge**.
- **Zero lock-in** — no mandatory WiskBot cloud account, no proprietary database, no Docker required for everyday use.

---

## Folder-as-a-Bot

Every agent lives on disk as a portable, human-readable directory you can inspect, edit, back up, or version-control. Both the desktop app and the headless `wiskbot-daemon` share the same `wiskbot-core` Rust crate.

<p align="center">
  <img src="docs/assets/folder-as-a-bot.jpg" alt="Folder-as-a-Bot architecture diagram" width="100%" />
</p>

```text
bots/<bot_id>/
├── config.json     # Name, role, model routing, permissions, routines
├── SKILL.md        # Instructions, persona, and reusable workflows
├── MEMORY.md       # Persistent local memory read and updated over time
├── history.jsonl   # Local chat history
└── audit.jsonl     # Append-only action audit log
```

---

## Features

| Area | What ships today |
|---|---|
| **Multi-Agent Rooms & Workflows** | Rust-owned durable execution, checkpoints, crash recovery, cancellation, and strict room privacy isolation. |
| **Proactive Assistant** | Natural-language chat reminders, compound follow-ups with draft preservation, Daily Check-in, and opt-in Teammate Initiative with quiet hours & nudge caps. |
| **Ready-to-Run Workflows** | **Research Assistant** (citation URL matching + gated Markdown export), **File Organizer** (deterministic offline `By Type` / `By Date` non-clobbering moves), **Inbox Assistant** (Gmail watcher + draft review + send approval), and **Morning Briefing**. |
| **Browser Automation** | Isolated per-bot WebView2 sessions with lock-free **Stop / Take over / Hand back**, popup dismissal, stale-element recovery, verified downloads, live DOM upload verification, and manual takeover for login/MFA/CAPTCHA ([docs](docs/browser-automation.md)). |
| **Browser Companion Extension** | Opt-in MV3 Chrome & Edge extension (`extensions/wiskbot-companion`) with a localhost token bridge to send active tab text or selections to any bot. |
| **MCP Servers** | Both **remote Streamable HTTP / SSE** and **local stdio** Model Context Protocol servers with curated 1-click presets and OS keyring secret storage. |
| **24/7 Daemon & Telegram** | Optional headless Rust daemon (`wiskbot-daemon`) plus an allowlisted Telegram bridge for remote status, `/run`, and action approvals ([docs](docs/daemon-setup.md)). |
| **Linux Sandbox (Optional)** | Per-bot isolated Docker container workspace with explicit file & shell approval gates ([docs](docs/docker-computer.md)). |

---

## Repository Layout

| Path | Description |
|---|---|
| `crates/wiskbot-core/` | Portable Rust core: bot folders, routing, approvals, workflows, scheduler, organizer, MCP, ACP, audit, browser policy |
| `crates/wiskbot-daemon/` | Optional headless Rust worker (`wiskbot-daemon`) and Telegram bridge for always-on hosts |
| `src-tauri/` | Windows Tauri v2 desktop shell, OS keyring, WebView2 interactive browser, IPC commands, system tray |
| `src/` | React 19 + TypeScript + Vite frontend (Tailwind CSS v4, Radix / shadcn/ui, Made of Jelly icons) |
| `extensions/wiskbot-companion/` | Opt-in MV3 Chrome & Edge companion extension |
| `docs/` | Guides, release notes, launch checklist, and visual assets (`docs/assets/`) |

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
npx tsc --noEmit
node --experimental-strip-types --test src/lib/researchCitations.test.ts src/lib/browserUiHelpers.test.ts src/lib/onboardingFlow.test.ts src/lib/proactiveHelpers.test.ts
cargo test -p wiskbot-core
cargo test -p wiskbot-daemon
cargo test -p wiskbot-desktop --lib
```

---

## Data, Backup & Uninstall (Windows)

- **Workspace data:** `%LOCALAPPDATA%\com.wiskbot.desktop\`
- **Secrets & API keys:** Windows Credential Manager under target **`com.wiskbot.desktop`** (never stored inside bot folders, logs, or exports).
- **Backup:** Exit WiskBot from the system tray and copy `%LOCALAPPDATA%\com.wiskbot.desktop\`.
- **Uninstall:** Removes app binaries only; workspace data and Credential Manager entries remain preserved unless you remove them manually.

---

## Known Beta Limitations

- **Unsigned Windows installers:** SmartScreen displays "Unknown publisher" until code signing is configured.
- **Windows-only desktop in v1:** macOS and Linux desktop builds are not yet shipped (`wiskbot-core` and `wiskbot-daemon` build on Linux).
- **No bidirectional desktop ↔ daemon room sync:** Remote daemon routines and desktop rooms currently maintain separate defaults.
- **Docker required for Linux sandbox:** Optional isolated container computer requires Docker Desktop ([docs/docker-computer.md](docs/docker-computer.md)).

---

## Documentation

- [Launch Teaser Video (`MP4`)](docs/assets/wiskbot-launch-video.mp4)
- [Beta Release Notes](docs/beta-release-notes.md)
- [Launch Checklist](docs/launch-checklist.md)
- [Browser Automation](docs/browser-automation.md)
- [Daemon Setup](docs/daemon-setup.md)
- [Docker Sandbox](docs/docker-computer.md)
- [Security Policy](SECURITY.md)
- [Contributing Guide](CONTRIBUTING.md)

## License

<p align="left">
  <a href="docs/assets/logo.jpg"><img src="docs/assets/logo.jpg" alt="WiskBot logo" width="28" align="absmiddle" /></a>
  &nbsp;Released under the <a href="LICENSE">MIT License</a> — Copyright © 2027 WiskBot.
</p>
