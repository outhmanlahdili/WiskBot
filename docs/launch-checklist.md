# WiskBot `v0.1.0-beta.1` — Launch Checklist (`WiskBot.com`)

Status: **Build & automated verification in progress — NOT publicly released yet.**

---

## 1. Packaging & Build Verification
- [x] MIT `LICENSE` file present at repository root (`Copyright (c) 2027 WiskBot`) and referenced via `bundle.licenseFile`
- [x] Numeric Windows package version synced (`0.1.0` in `Cargo.toml`, `package.json`, `src-tauri/tauri.conf.json`)
- [x] Stable installation identity (`com.wiskbot.desktop`) matches Windows Credential Manager `KEYRING_SERVICE`
- [x] Pinned WiX `upgradeCode` (`7d8c2a64-3e91-4b5f-9c12-6a4f8b2d5e01`) and NSIS `installMode: "currentUser"`
- [x] WebView2 Evergreen prerequisite configured (`webviewInstallMode: { "type": "downloadBootstrapper" }`)
- [x] All bundled icons present (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.ico`)
- [x] Both NSIS (`.exe`) and MSI (`.msi`) release installers built and SHA-256 checksums recorded (unsigned beta)
- [x] Verified no `.env`, API keys, or local `bots/` data are bundled in `dist/`

### Verified Beta Artifacts (`v0.1.0-beta.1`, x64, `NotSigned`)
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/WiskBot_0.1.0_x64-setup.exe` | `6.84 MiB` (`7,171,471` B) | `D3E9548932D2D8208222DA0FEA738388FD57AC08288B85C4EDF297787835032B` |
| `target/release/bundle/msi/WiskBot_0.1.0_x64_en-US.msi` | `9.89 MiB` (`10,375,168` B) | `A5F766100D2BA12284110CAC3FEA0DDABE27150C79AEB2841117F9775D75E9A4` |
| `target/release/wiskbot-desktop.exe` | `29.51 MiB` (`30,943,744` B) | `A1F7271D6D2025765CC212F92DB2943D7B4D24A893845AA53ADA646039A5B820` |

---

## 2. Owner Action Items (Before Public Distribution)
- [ ] **Code signing:** Provision an Authenticode EV/OV certificate or **Azure Trusted Signing** profile, set `bundle.windows.certificateThumbprint` + `timestampUrl` (or CI signing secrets), rebuild, and verify signature with `signtool verify /pa`.
- [ ] **Host beta installers & checksums:** Upload signed (or explicitly marked unsigned beta) NSIS `.exe`, MSI `.msi`, and `SHA256SUMS.txt` to a GitHub Release tagged `v0.1.0-beta.1`.
- [ ] **Update `WiskBot.com`:**
  - Wire primary Windows download button to the NSIS `.exe` installer and secondary link to MSI `.msi`.
  - Publish exact SHA-256 checksums, file sizes, Windows 10/11 x64 requirement, and SmartScreen note (if unsigned).
  - Link [beta-release-notes.md](beta-release-notes.md), MIT license, privacy disclosure (local-first storage + BYOK cloud calls leave the PC to the chosen provider), and [daemon-setup.md](daemon-setup.md) / [browser-automation.md](browser-automation.md).
- [ ] **Support & issue channel:** Add a public GitHub Issues / feedback link for beta bug reports (include reminder never to attach API keys or private `history.jsonl`).
- [ ] **Auto-updater (post-beta):** Configure signed Tauri updater endpoints in a future release after beta stability is validated.

---

## 3. Pending Manual Desktop QA Checklist (Owner)
> Mark each check **Passed** only after testing on a real Windows 10/11 x64 machine. All items start **Pending**.

- [ ] **Pending — Clean install:** Run `WiskBot_0.1.0_x64-setup.exe` (and optionally `WiskBot_0.1.0_x64_en-US.msi`) on a clean Windows profile without existing `%LOCALAPPDATA%\com.wiskbot.desktop\`. Confirm launch, icons, and WebView2 rendering.
- [ ] **Pending — Upgrade over existing data:** Install over an existing WiskBot setup. Confirm bots, rooms, history, `SKILL.md`, `MEMORY.md`, `providers.json`, and saved Windows Credential Manager keys remain intact and onboarding is skipped.
- [ ] **Pending — Cloud-first onboarding & first chat:** On a fresh profile, confirm **Cloud API** is preselected, empty-key **Test** shows an actionable error, valid key loads models, finishing sets the workspace cloud default immediately, and the first chat uses that exact provider and model.
- [ ] **Pending — Invalid key / quota / local fallback UX:** Confirm clear recovery hints for invalid key, rate limit (`HTTP 429`), unavailable model, and optional Ollama/LM Studio/daemon setup (never silently switching from local to cloud).
- [ ] **Pending — Browser approval, privacy & rejection:** Trigger a browser action (approve one safe step, reject `Submit`), confirm `BrowserControls` clears `Waiting for approval`, `Take over → Hand back` hides `Resume task` after rejection, and live upload verification catches any mismatch.
- [ ] **Pending — Room workflow (`Wisk → Research`):** Run a two-bot room workflow and confirm both replies render in the same room without switching chats and without leaking private bot history.
