import { useCallback, useEffect, useState } from "react";
import { Check, Copy, KeyRound, RefreshCw, SolidPlug } from "@/components/icons";
import {
  formatBackendError,
  getExtensionBridgeStatus,
  revealExtensionBridgeToken,
  rotateExtensionBridgeToken,
  setExtensionBridgeEnabled,
} from "@/api/bots";
import type { ExtensionBridgeStatus } from "@/types/bot";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Switch } from "@/components/ui/switch";

export function ExtensionBridgeCard() {
  const [status, setStatus] = useState<ExtensionBridgeStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [tokenNotice, setTokenNotice] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const next = await getExtensionBridgeStatus();
      setStatus(next);
      setError(next.error ?? null);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const handleToggle = async (enabled: boolean) => {
    setBusy(true);
    setError(null);
    setTokenNotice(null);
    try {
      const next = await setExtensionBridgeEnabled(enabled, status?.port);
      setStatus(next);
      setError(next.error ?? null);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCopyToken = async () => {
    setBusy(true);
    setError(null);
    setTokenNotice(null);
    try {
      const token = await revealExtensionBridgeToken();
      await navigator.clipboard.writeText(token);
      setCopied(true);
      setTokenNotice("Pairing token copied to clipboard.");
      setStatus((prev) => (prev ? { ...prev, has_token: true } : prev));
      window.setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRotateToken = async () => {
    setBusy(true);
    setError(null);
    setTokenNotice(null);
    try {
      const token = await rotateExtensionBridgeToken();
      await navigator.clipboard.writeText(token).catch(() => {});
      setCopied(true);
      setTokenNotice("Token rotated and copied. Previous tokens are revoked immediately.");
      setStatus((prev) => (prev ? { ...prev, has_token: true } : prev));
      window.setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  };

  const isRunning = Boolean(status?.running);
  const isEnabled = Boolean(status?.enabled);
  const port = status?.port ?? 47835;

  return (
    <div className="settings-group">
      <div className="settings-group__head">
        <h4 className="settings-group__heading">Browser companion extension</h4>
        <span className="settings-group__meta">127.0.0.1:{port} · MV3</span>
      </div>
      <div className="settings-card">
        <div className="settings-row">
          <div className="settings-row__lead min-w-0">
            <span className="settings-row__leading" aria-hidden="true">
              <SolidPlug size={17} />
            </span>
            <div className="settings-row__info min-w-0">
              <span className="settings-row__label">
                Chrome &amp; Edge companion bridge
              </span>
              <span className="settings-row__hint">
                Opt-in localhost bridge for sending active tab text or selections. Disabled by default.
              </span>
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <span
              className={`settings-status-pill ${
                isRunning ? "is-ok" : "is-muted"
              }`}
            >
              {loading ? "Loading" : isRunning ? "Listening" : "Off"}
            </span>
            <Switch
              checked={isEnabled}
              disabled={busy || loading}
              onCheckedChange={(checked) => void handleToggle(checked)}
              aria-label="Enable browser companion extension bridge"
            />
          </div>
        </div>

        <div
          className="settings-row"
          style={{ borderTop: "1px solid var(--border-subtle)" }}
        >
          <div className="settings-row__lead min-w-0">
            <span className="settings-row__leading" aria-hidden="true">
              <KeyRound size={17} />
            </span>
            <div className="settings-row__info min-w-0">
              <span className="settings-row__label">Pairing token</span>
              <span className="settings-row__hint">
                Stored in OS Keyring. Paste it into the extension Setup panel.
              </span>
            </div>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <ActionButton
              type="button"
              variant="secondary"
              size="sm"
              disabled={busy || loading}
              onClick={() => void handleCopyToken()}
            >
              {copied ? <Check size={13} strokeWidth={1.6} /> : <Copy size={13} strokeWidth={1.5} />}
              {copied ? "Copied" : "Copy token"}
            </ActionButton>
            <ActionButton
              type="button"
              variant="secondary"
              size="sm"
              disabled={busy || loading}
              onClick={() => void handleRotateToken()}
            >
              <RefreshCw size={13} strokeWidth={1.5} />
              Rotate
            </ActionButton>
          </div>
        </div>

        <div
          className="px-4 py-2.5 text-[11.5px]"
          style={{
            borderTop: "1px solid var(--border-subtle)",
            color: "var(--text-muted)",
          }}
        >
          Load unpacked from{" "}
          <span style={{ color: "var(--text-secondary)" }}>
            extensions/wiskbot-companion
          </span>{" "}
          in chrome://extensions or edge://extensions.
        </div>

        {tokenNotice && (
          <div
            className="px-4 pb-2.5 text-[12px]"
            style={{ color: "var(--brand-emerald-ink)" }}
            role="status"
          >
            {tokenNotice}
          </div>
        )}

        {error && (
          <div
            className="px-4 pb-2.5 text-[12px]"
            style={{ color: "var(--danger-text)" }}
            role="alert"
          >
            {error}
          </div>
        )}
      </div>
    </div>
  );
}
