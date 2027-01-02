# WiskBot Companion (Chrome / Edge MV3)

Send the active tab's visible text or highlighted selection directly to your local WiskBot desktop app.

- **Local only:** talks exclusively to `http://127.0.0.1:47835/*` with a 256-bit pairing token.
- **Minimal permissions:** `activeTab`, `scripting`, `storage` — no `<all_urls>`, no `cookies`, no background tracking.
- **Safe by default:** never reads `<input>`, `<textarea>`, password fields, cookies, or `localStorage`. Shared text is marked as untrusted web content inside WiskBot.

## Install (Unpacked)

1. Open **WiskBot → Settings → MCP & Browser**, toggle **Browser Companion Extension** on, and copy the **Pairing token**.
2. Open `chrome://extensions` (Chrome) or `edge://extensions` (Edge) and enable **Developer mode**.
3. Click **Load unpacked** and select this folder: `extensions/wiskbot-companion`.
4. Click the **WiskBot Companion** toolbar icon, paste your pairing token into **Setup**, and click **Save & connect**.

## Use

- **Send tab:** attaches the active tab as a dismissible chip above WiskBot's composer.
- **Ask bot:** attaches the tab and sends it with your optional prompt to the selected bot.

To revoke access immediately, click **Rotate token** in **Settings → MCP & Browser** or disable the bridge toggle.
