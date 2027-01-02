# WiskBot `v0.1.0-beta.1` — Windows Beta Release Notes

- **Release label:** `v0.1.0-beta.1` (Windows package version `0.1.0`, required numeric `MAJOR.MINOR.PATCH` for MSI)
- **License:** MIT (`LICENSE` included at repository root and bundled in installers)
- **Platform:** Windows 10 / 11 (x64)
- **Publisher:** WiskBot — `Copyright © 2027 WiskBot`
- **Signing status:** **Unsigned beta build.** Windows Defender SmartScreen will show an "Unknown publisher" warning until code signing is configured.

---

## What's Included in Beta 1

- **Local-first 3-pane desktop workspace:** Fast Rust + Tauri v2 shell where every bot lives as transparent, editable files on disk (`config.json`, `SKILL.md`, `MEMORY.md`, `history.jsonl`, `audit.jsonl`).
- **Cloud-first BYOK model routing:** First-run onboarding prioritizes Cloud API / BYOK (Google AI Studio, OpenRouter, Groq, OpenAI, Anthropic, DeepSeek, Mistral, xAI). API keys are stored only in Windows Credential Manager—never in bot folders, `onboarding.json`, logs, or release artifacts.
- **Optional local models & always-on daemon:** Run offline models via Ollama or LM Studio per bot, and optionally run `wiskbot-daemon` on an always-on host (see [daemon-setup.md](daemon-setup.md)).
- **Durable multi-agent workflows & rooms:** Rust-owned autonomous workflow execution with crash recovery, explicit approval gates, and room handoffs (including `Wisk → Research` rendering both replies in the same room).
- **Approval-gated interactive browser:** Isolated WebView2 browser with `Stop`, `Take over`, `Hand back`, `Resume task` (preserving rejections), mixed-content form handling, live DOM upload verification, URL-change approval expiry with metadata refresh, verified workspace downloads, and session privacy gates (see [browser-automation.md](browser-automation.md)).
- **Ready-to-run workflows:** Research Assistant (with source URL citation matching), File Organizer (offline deterministic `By Type` / `By Date` with non-clobbering moves), Inbox Assistant (Gmail draft review with explicit send approval), and Morning Briefing routines.

---

## System Requirements & Installation

- **OS:** Windows 10 (64-bit) or Windows 11 (64-bit)
- **Runtime:** Microsoft Edge WebView2 Evergreen Runtime (automatically installed by the bootstrapper if missing; requires internet access only during first install if WebView2 is absent)
- **Installers:**
  - **NSIS (`WiskBot_0.1.0_x64-setup.exe`) — Recommended:** Installs per-user (`currentUser`), no administrator rights required, smooth in-place upgrades.
  - **MSI (`WiskBot_0.1.0_x64_en-US.msi`):** Standard Windows Installer package with a pinned `upgradeCode` (`7d8c2a64-3e91-4b5f-9c12-6a4f8b2d5e01`) for in-place upgrades across future releases.

---

## Upgrades, Backup & Uninstall

### Where your data lives
- **Workspace & bot folders:** `%LOCALAPPDATA%\com.wiskbot.desktop\`
  - `bots\<bot_id>\` (`config.json`, `SKILL.md`, `MEMORY.md`, `history.jsonl`, `audit.jsonl`)
  - `rooms\`, `providers.json`, `workspace_model.json`, `onboarding.json`, `connectors.json`, `mcp_servers.json`
- **Credentials & tokens:** Windows Credential Manager under target service **`com.wiskbot.desktop`** (`provider:<id>`, `web:tavily_api_key`, `mcp:<server>:<key>`, and OAuth tokens).

### Upgrading
Install the new NSIS `.exe` or MSI `.msi` over the existing version. Because `identifier` (`com.wiskbot.desktop`), `KEYRING_SERVICE`, and the WiX `upgradeCode` stay fixed:
- All workspaces, bots, rooms, history, `SKILL.md`, `MEMORY.md`, provider settings, and saved credentials are preserved.
- Existing users skip first-run onboarding and keep their configured default model and per-bot overrides.

### Backing up your data
1. Close WiskBot completely (exit from the system tray, not just closing the window).
2. Copy `%LOCALAPPDATA%\com.wiskbot.desktop\` to a safe backup location (or version-control individual `bots\<bot_id>\` folders—credentials are never stored there).
3. To restore on another PC, copy the folder back and re-enter your API keys in **Settings → Providers** (keys remain safely inside each machine's OS keyring).

### Uninstall behavior
Uninstalling WiskBot via **Windows Settings → Apps** removes the application binaries only. Your workspace data (`%LOCALAPPDATA%\com.wiskbot.desktop\`) and Windows Credential Manager entries (`com.wiskbot.desktop`) are **preserved** so reinstalling or upgrading restores your setup. To remove everything manually after uninstalling, delete `%LOCALAPPDATA%\com.wiskbot.desktop\` and remove `com.wiskbot.desktop` entries in **Windows Credential Manager → Windows Credentials**.

---

## Known Beta Limitations

- **Unsigned installers:** Windows Defender SmartScreen displays an "Unknown publisher" warning until Authenticode / Azure Trusted Signing is configured.
- **Windows-only desktop in v1:** `wiskbot-core` and `wiskbot-daemon` remain portable, but the desktop app currently targets Windows x64 only.
- **Manual CAPTCHA / login / payment handling:** WiskBot never bypasses CAPTCHAs, MFA, or payment flows; use **Take over** / **Hand back**.
- **Remote room sync:** Full bidirectional desktop-to-VPS room synchronization is deferred; desktop and daemon currently maintain separate defaults.
- **Google.fr promo dismissal:** `"Ne pas utiliser Chrome"` is intentionally excluded from generic exact-match popup dismissal to avoid site-specific hardcoding.
- **Model/provider quirks:** Free-tier cloud models may hit rate limits (`HTTP 429`) or return malformed/batched tool calls (WiskBot safely defers batched browser calls to the next turn).
