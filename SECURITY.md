# Security Policy

WiskBot handles local files, shell commands, browser sessions, and third-party API credentials. We treat security and explicit user control as core product requirements.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report issues privately using **GitHub Security Advisories** on the repository (`Security` → `Report a vulnerability`) with:
- A clear description of the issue and affected version/commit.
- Reproduction steps or a minimal proof of concept.
- The security boundary affected (e.g., approval gate bypass, path traversal, keyring/secret exposure, room isolation, WebView2 session leak).

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.

---

## Security Model & Boundaries

- **Credentials:** API keys, OAuth tokens, and sensitive MCP env values are stored in the OS keyring (`com.wiskbot.desktop` on Windows Credential Manager), never written to bot folders, `onboarding.json`, chat history, or `audit.jsonl`.
- **Approval Gates:** File modifications, shell commands, File Organizer move plans, downloads/uploads, sensitive browser actions (submit/publish/delete/payment), and email sends require explicit **Approve / Reject** confirmation bound to the exact reviewed action and context.
- **Untrusted Input:** External web pages, emails, and MCP tool annotations (e.g., `read_only_hint`) are treated as untrusted and cannot grant permissions or bypass approvals.
- **Room & Session Isolation:** Private bot memory, history, and connector data are isolated from shared rooms. Browser sessions are isolated per bot and ephemeral by default.
- **Local-First Privacy Gates:** Private connector signals (Gmail, Calendar, Notion) are blocked from cloud inference unless explicitly allowed by user policy, evaluated against the actual effective/pinned inference route.
- **Auditability:** Executed, rejected, and failed gated actions are recorded in each bot's append-only `audit.jsonl`.

## Current Beta Caveats

- **Unsigned binaries:** `v0.1.0-beta.1` Windows installers are not yet Authenticode-signed. Verify SHA-256 checksums before installing builds you download.
- **Local `stdio` MCP servers:** Any MCP server you explicitly configure runs as a local process under your user account. Only add servers you trust.
- **Scope:** WiskBot has not yet undergone an independent third-party security audit.
