import { useCallback, useEffect, useState } from "react";
import {
  formatBackendError,
  getTelegramBridgeSettings,
  saveTelegramBridgeSettings,
  testTelegramBridge,
} from "../api/bots";
import type { TelegramBridgeConfig } from "../types/bot";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch";

const DEFAULT_CONFIG: TelegramBridgeConfig = {
  enabled: false,
  allowed_user_ids: [],
  chat_id: null,
  notify_approvals: true,
  notify_completions: true,
  allow_chat_trigger: true,
  last_update_id: 0,
  notified_approval_ids: [],
};

interface TelegramBridgeSectionProps {
  busy: boolean;
}

export function TelegramBridgeSection({ busy }: TelegramBridgeSectionProps) {
  const [cfg, setCfg] = useState<TelegramBridgeConfig>(DEFAULT_CONFIG);
  const [hasToken, setHasToken] = useState(false);
  const [tokenSource, setTokenSource] = useState("none");
  const [tokenDraft, setTokenDraft] = useState("");
  const [userIdsDraft, setUserIdsDraft] = useState("");
  const [chatIdDraft, setChatIdDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [notice, setNotice] = useState<{ tone: "ok" | "error"; text: string } | null>(null);

  const load = useCallback(async () => {
    try {
      const summary = await getTelegramBridgeSettings();
      setCfg(summary.config);
      setHasToken(summary.has_token);
      setTokenSource(summary.token_source);
      setUserIdsDraft(summary.config.allowed_user_ids.join(", "));
      setChatIdDraft(summary.config.chat_id ? String(summary.config.chat_id) : "");
    } catch {
      // Non-fatal outside desktop shell.
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  function parseUserIds(): number[] | null {
    const trimmed = userIdsDraft.trim();
    if (!trimmed) return [];
    const parts = trimmed.split(/[\s,]+/).filter(Boolean);
    const ids: number[] = [];
    for (const p of parts) {
      if (!/^\d+$/.test(p)) return null;
      const n = Number(p);
      if (!Number.isSafeInteger(n) || n <= 0) return null;
      if (!ids.includes(n)) ids.push(n);
    }
    return ids;
  }

  function parseChatId(): number | null | "invalid" {
    const trimmed = chatIdDraft.trim();
    if (!trimmed) return null;
    if (!/^-?\d+$/.test(trimmed)) return "invalid";
    const n = Number(trimmed);
    return Number.isSafeInteger(n) ? n : "invalid";
  }

  async function handleSave(clearToken = false) {
    const ids = parseUserIds();
    if (ids === null) {
      setNotice({ tone: "error", text: "Allowed User IDs must be positive numbers separated by commas." });
      return;
    }
    const chatId = parseChatId();
    if (chatId === "invalid") {
      setNotice({ tone: "error", text: "Chat ID must be a valid integer (or leave blank to auto-detect on /start)." });
      return;
    }
    if (cfg.enabled && ids.length === 0) {
      setNotice({ tone: "error", text: "Add at least one numeric Telegram User ID before enabling." });
      return;
    }
    setSaving(true);
    setNotice(null);
    try {
      const next: TelegramBridgeConfig = {
        ...cfg,
        allowed_user_ids: ids,
        chat_id: chatId,
      };
      const summary = await saveTelegramBridgeSettings(
        next,
        clearToken ? null : tokenDraft.trim() || null,
        clearToken,
      );
      setCfg(summary.config);
      setHasToken(summary.has_token);
      setTokenSource(summary.token_source);
      setTokenDraft("");
      setNotice({
        tone: "ok",
        text: clearToken ? "Telegram bot token cleared." : "Telegram bridge settings saved.",
      });
    } catch (err) {
      setNotice({ tone: "error", text: formatBackendError(err) });
    } finally {
      setSaving(false);
    }
  }

  async function handleTest() {
    const chatId = parseChatId();
    if (chatId === "invalid") {
      setNotice({ tone: "error", text: "Chat ID must be a valid integer." });
      return;
    }
    setTesting(true);
    setNotice(null);
    try {
      const res = await testTelegramBridge(tokenDraft.trim() || null, chatId);
      setNotice({ tone: res.ok ? "ok" : "error", text: res.message });
    } catch (err) {
      setNotice({ tone: "error", text: formatBackendError(err) });
    } finally {
      setTesting(false);
    }
  }

  return (
    <div className="settings-group">
      <div className="settings-group__head flex-wrap">
        <h4 className="settings-group__heading">Telegram approval bridge</h4>
        <span className="settings-group__meta">
          Long-polling · Private DM allowlist
        </span>
      </div>

      <div className="settings-card">
        <div className="settings-row">
          <div className="settings-row__info">
            <span className="settings-row__label">Enable Telegram bridge</span>
            <span className="settings-row__hint">
              Approve or reject 24/7 daemon actions from your phone
            </span>
          </div>
          <Switch
            checked={cfg.enabled}
            disabled={busy || saving}
            onCheckedChange={(checked) => setCfg((prev) => ({ ...prev, enabled: checked }))}
            aria-label="Enable Telegram approval bridge"
          />
        </div>

        <div className="settings-row settings-row--stack">
          <label className="settings-row__label" htmlFor="tg-token-input">
            Bot token
          </label>
          <div className="flex items-center gap-2 w-full">
            <Input
              id="tg-token-input"
              type="password"
              autoComplete="off"
              value={tokenDraft}
              onChange={(e) => setTokenDraft(e.target.value)}
              placeholder={
                hasToken
                  ? `Saved (${tokenSource}) — paste new token to replace`
                  : "Paste token from @BotFather"
              }
              className="flex-1"
            />
            {hasToken && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy || saving}
                onClick={() => void handleSave(true)}
              >
                Clear
              </Button>
            )}
          </div>
        </div>

        <div className="settings-row settings-row--stack">
          <label className="settings-row__label" htmlFor="tg-users-input">
            Allowed Telegram User IDs
          </label>
          <Input
            id="tg-users-input"
            value={userIdsDraft}
            onChange={(e) => setUserIdsDraft(e.target.value)}
            placeholder="e.g. 123456789 (required — everyone else is ignored)"
          />
        </div>

        <div className="settings-row settings-row--stack">
          <label className="settings-row__label" htmlFor="tg-chat-input">
            Private chat ID (optional)
          </label>
          <Input
            id="tg-chat-input"
            value={chatIdDraft}
            onChange={(e) => setChatIdDraft(e.target.value)}
            placeholder="Auto-detected when you send /start to your bot"
          />
          <p className="field__hint">
            On Linux VPS, set WISKBOT_TELEGRAM_BOT_TOKEN instead of using a desktop keyring.
          </p>
        </div>

        <div className="settings-row">
          <div className="settings-row__info">
            <span className="settings-row__label">Approval notifications</span>
          </div>
          <Switch
            checked={cfg.notify_approvals}
            disabled={busy || saving}
            onCheckedChange={(checked) => setCfg((prev) => ({ ...prev, notify_approvals: checked }))}
            aria-label="Notify on pending approvals"
          />
        </div>

        <div className="settings-row">
          <div className="settings-row__info">
            <span className="settings-row__label">Allow /run commands</span>
          </div>
          <Switch
            checked={cfg.allow_chat_trigger}
            disabled={busy || saving}
            onCheckedChange={(checked) => setCfg((prev) => ({ ...prev, allow_chat_trigger: checked }))}
            aria-label="Allow /run commands from Telegram"
          />
        </div>

        {notice && (
          <div className="settings-row">
            <p
              className="text-[12px] leading-relaxed"
              style={{ color: notice.tone === "ok" ? "var(--brand-emerald-ink)" : "var(--danger-text)" }}
            >
              {notice.text}
            </p>
          </div>
        )}

        <div className="settings-row justify-end gap-2">
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={busy || testing || (!hasToken && !tokenDraft.trim())}
            onClick={() => void handleTest()}
          >
            {testing ? "Testing…" : "Test connection"}
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={busy || saving}
            onClick={() => void handleSave(false)}
          >
            {saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </div>
    </div>
  );
}
