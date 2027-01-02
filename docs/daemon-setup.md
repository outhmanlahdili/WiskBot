# WiskBot Daemon Model Routing & Credentials Guide

The headless worker (`wiskbot-daemon`) resolves models and credentials **strictly on the daemon host**. Desktop API keys and the desktop workspace default are **never** synced to the daemon.

## 1. Where the daemon stores `providers.json`

Unless you pass `--data-dir <path>`, `wiskbot-daemon` reads `providers.json` from:

- **Linux:** `$XDG_DATA_HOME/com.wiskbot.desktop/providers.json` (default: `~/.local/share/com.wiskbot.desktop/providers.json`)
- **Windows:** `%LOCALAPPDATA%\com.wiskbot.desktop\providers.json`
- **Custom:** `<data-dir>/providers.json` when launched with `wiskbot-daemon --data-dir <data-dir>`

## 2. Set the daemon's cloud workspace default

Bots with `"inherit_workspace_default": true` in `config.json` resolve against `default_model` in the daemon host's `providers.json`. The default must be a **cloud** (non-loopback) provider — `ollama`, `lmstudio`, and loopback endpoints are rejected.

Example `providers.json`:

```json
{
  "schema_version": 1,
  "local_base_urls": {},
  "custom_providers": [],
  "default_model": {
    "provider": "google_ai_studio",
    "model_id": "gemini-2.5-flash"
  }
}
```

Never put API keys inside `providers.json` or any bot folder (`bots/<id>/config.json`).

## 3. Provision provider credentials on the daemon host

`wiskbot-daemon` checks the daemon host's OS keyring first (service `com.wiskbot.desktop`, account `provider:<provider_id>`), then falls back to environment variables:

| Provider ID | Environment variable(s) |
| :--- | :--- |
| `google_ai_studio` | `GEMINI_API_KEY` / `GOOGLE_API_KEY` |
| `openrouter` | `OPENROUTER_API_KEY` |
| `groq` | `GROQ_API_KEY` |
| `openai` | `OPENAI_API_KEY` |
| `anthropic` | `ANTHROPIC_API_KEY` |
| `deepseek` | `DEEPSEEK_API_KEY` |
| `mistral` | `MISTRAL_API_KEY` |
| `xai` | `XAI_API_KEY` |
| `together` | `TOGETHER_API_KEY` |

For headless Linux/VPS deployments (systemd, Docker, etc.), pass the key as an environment variable or via your host's secret manager. If a credential is missing on the daemon host, the run fails closed with a daemon-specific error before sending any provider request.

## 4. Verify the daemon configuration

1. Start the daemon (or run a single check):
   ```sh
   wiskbot-daemon --data-dir /path/to/data --once
   ```
2. Query `GET /status` with the daemon bearer token and verify the non-secret `default_model` field matches your configured cloud provider and model:
   ```sh
   curl -H "Authorization: Bearer $WISKBOT_DAEMON_TOKEN" http://127.0.0.1:47831/status
   ```
   The desktop UI reads this same field to display the daemon's inherited default (and reports **unknown** when the daemon is offline).

## 5. Telegram Approval & Chat Bridge (Optional)

Receive 24/7 daemon approval cards on your phone and tap **Approve / Reject** without opening the desktop app. The bridge uses outbound long-polling (`getUpdates`) only — no public ports or webhooks are required.

1. Create a bot with `@BotFather` in Telegram and copy the bot token.
2. Find your numeric Telegram User ID (must be a positive integer).
3. Configure the bridge in **Settings → Always-On → Telegram approval bridge** (stores the token in Windows Credential Manager under `bridge:telegram_bot_token`), or on a headless Linux/VPS host set:
   ```sh
   export WISKBOT_TELEGRAM_BOT_TOKEN="<your-bot-token>"
   ```
   and configure non-secret settings in `<data-dir>/telegram_bridge.json`:
   ```json
   {
     "enabled": true,
     "allowed_user_ids": [123456789],
     "notify_approvals": true,
     "notify_completions": true,
     "allow_chat_trigger": true
   }
   ```
4. Send `/start` to your bot from your allowlisted private DM so it records your `chat_id`. Supported commands: `/status`, `/approvals`, `/run <bot_id> <prompt>`.

Security notes:
- Disabled by default and fails closed if `allowed_user_ids` is empty.
- Only private DM messages/taps from allowlisted numeric user IDs are accepted; group chats and other users are ignored silently.
- Every inline Approve/Reject button carries a SHA-256 tag bound to the exact pending `request_id`, `bot_id`, tool name, and arguments preview. Tampered or replayed taps are rejected.
