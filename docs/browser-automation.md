# WiskBot Browser Automation

WiskBot separates **interactive desktop browsing** (Windows WebView2, foreground-only) from **portable headless browsing** (`web_search`, `web_fetch`, and `web_browse` across desktop and `wiskbot-daemon`).

## Windows Interactive Browser (`browser` tool)

- **Availability:** Foreground local desktop chats only (`execution_target == "local"`, `permissions.network == true`). Always denied in group rooms, background routines, and `wiskbot-daemon`.
- **Network isolation:** Per-session HTTPS CONNECT proxy bound to loopback enforces public HTTPS on port 443 and blocks loopback/private/link-local/CGNAT IPs. Blocked navigations and redirects are recorded and surfaced in the control bar.
- **Sessions:** Ephemeral incognito by default (`persist_browser_session: false`). Opting into **Save browser session** in *Details → Permissions* persists WebView2 profile data strictly under `<data_dir>/browser-profiles/<bot_id>/`. **Clear saved session** closes the window and removes only that bot's directory, reporting exact locked filenames if WebView2 still holds locks on Windows.
- **User control:**
  - **Stop** and **Take over** immediately cancel the active chat stream, invalidate every pending browser approval ticket, and block further actions.
  - If a sensitive action (submit, publish, delete, payment) was already sent to the website when interrupted or timed out, WiskBot records an **uncertain outcome** lockout. **Hand back** and a fresh snapshot never clear it — the user must inspect the page and explicitly click **I checked the page — allow resume**.
  - **Hand back** captures a fresh snapshot before automation resumes (when privacy checks allow).
- **Downloads:** Saved inside `<allowed_root>/downloads/` via a temporary `.part` file, using sanitized filenames (blocking traversal and Windows reserved names), atomic non-clobber naming (`file (1).ext`), SHA-256 + byte-count verification, and automatic `.part` cleanup on interruption or error. Downloaded files are never executed automatically.
- **Uploads:** Require `read_files: true`, an `allowed_root` workspace file (`<= 10 MiB`), and explicit approval of the exact file (name, size, SHA-256 prefix), target `<input type="file">`, and destination URL. Immediately before `DataTransfer`, WiskBot re-verifies permissions, containment, and SHA-256. File bytes are never included in prompts, history, or audit logs. Attaching only stages the file on the form — website receipt is only confirmed after submitting and checking the page. If checks or attachment verification fail, control hands back to the user.
- **Privacy & untrusted data:** Page text is always framed as untrusted data and can never grant permissions or authorize actions. Once a session is persisted or handed back after user interaction, page content cannot be sent to a cloud model unless **Allow cloud models** is explicitly enabled in *Settings → Connectors* (or the bot uses a verified local Ollama/LM Studio model).

## Portable Headless & Daemon Capabilities

These remain available on both Windows desktop and Linux/Windows `wiskbot-daemon`:
- `web_search` — public web search (DuckDuckGo HTML / Tavily).
- `web_fetch` — SSRF-guarded HTTP/HTML fetch and readability extraction.
- `web_browse` — headless Chromium/Edge DOM rendering in a disposable temporary profile behind an ephemeral SSRF-guarded proxy (`web_proxy.rs`).
