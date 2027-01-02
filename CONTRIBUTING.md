# Contributing to WiskBot

Thanks for helping improve WiskBot! Every bot is a transparent local folder on disk, and every sensitive action is approval-gated—please keep those principles front and center in your PRs.

## Setup

1. Install **Rust** (stable, MSVC on Windows), **Node.js 20+**, and ensure **WebView2 Runtime** is installed on Windows 10/11.
2. Clone and run locally:
   ```bash
   npm install
   npm run tauri dev
   ```

## Checks Before Opening a PR

```bash
npx tsc --noEmit
node --experimental-strip-types --test src/lib/*.test.ts
npm run build
cargo test -p wiskbot-core
cargo test -p wiskbot-daemon
cargo test -p wiskbot-desktop --lib
```

## Guidelines

- **Keep changes small and focused** — avoid unrelated refactors or unnecessary dependencies.
- **Preserve user data & privacy** — never overwrite `config.json`, `SKILL.md`, or `MEMORY.md` silently; keep secrets strictly inside OS keyring / environment variables.
- **Preserve safety gates** — never weaken **Approve / Reject** gates for file writes, shell commands, browser submissions/uploads/downloads, or connector sends.
- **Follow the UI rules** in [AGENTS.md](AGENTS.md) — pure neutral surfaces + forest/emerald accents, `Figtree` & `Inter` only, and Made of Jelly icons via `src/components/icons.tsx`.
- **Commit messages** — use Conventional Commits (e.g., `feat:`, `fix:`, `style:`, `docs:`).

## Security Reports

Please review [SECURITY.md](SECURITY.md) before reporting vulnerabilities.
