import { useEffect, useRef, useState } from "react";
import { Check, KeyRound, RefreshCw, ShieldAlert, X } from "lucide-react";
import type { ProviderHealth, ProviderSettingsSummary } from "../types/bot";

interface ProviderSettingsModalProps {
  open: boolean;
  providers: ProviderSettingsSummary[];
  healthByProvider: Record<string, ProviderHealth | undefined>;
  busy: boolean;
  onClose: () => void;
  onSaveProvider: (
    provider: string,
    baseUrl: string | null,
    apiKey: string | null,
  ) => Promise<void>;
  onTestProvider: (provider: string, baseUrl?: string | null) => Promise<void>;
}

const PROVIDER_META: Record<string, { label: string; envHint: string; placeholderUrl: string }> = {
  ollama: {
    label: "Ollama (Local)",
    envHint: "No API key needed",
    placeholderUrl: "http://localhost:11434",
  },
  lmstudio: {
    label: "LM Studio (Local)",
    envHint: "No API key needed",
    placeholderUrl: "http://localhost:1234/v1",
  },
  google_ai_studio: {
    label: "Google AI Studio (Gemini)",
    envHint: "Env fallback: GEMINI_API_KEY",
    placeholderUrl: "https://generativelanguage.googleapis.com/v1beta",
  },
  groq: {
    label: "Groq",
    envHint: "Env fallback: GROQ_API_KEY",
    placeholderUrl: "https://api.groq.com/openai/v1",
  },
  openrouter: {
    label: "OpenRouter",
    envHint: "Env fallback: OPENROUTER_API_KEY",
    placeholderUrl: "https://openrouter.ai/api/v1",
  },
};

export function ProviderSettingsModal({
  open,
  providers,
  healthByProvider,
  busy,
  onClose,
  onSaveProvider,
  onTestProvider,
}: ProviderSettingsModalProps) {
  const [urlDrafts, setUrlDrafts] = useState<Record<string, string>>({});
  const [keyDrafts, setKeyDrafts] = useState<Record<string, string>>({});
  const [testingProvider, setTestingProvider] = useState<string | null>(null);

  const modalRef = useRef<HTMLDivElement>(null);
  const closeBtnRef = useRef<HTMLButtonElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);

  // Hydrate drafts ONLY on open transition; immediately scrub unsaved key drafts on close.
  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      prevFocusRef.current = document.activeElement as HTMLElement | null;
      const urls: Record<string, string> = {};
      for (const item of providers) {
        urls[item.provider] = item.base_url;
      }
      setUrlDrafts(urls);
      setKeyDrafts({});
      const timer = window.setTimeout(() => {
        const firstInput = modalRef.current?.querySelector<HTMLElement>("input");
        (firstInput ?? closeBtnRef.current)?.focus();
      }, 20);
      return () => window.clearTimeout(timer);
    }

    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      setKeyDrafts({});
      prevFocusRef.current?.focus();
    }
  }, [open, providers]);

  // Scrub key drafts on unmount as defense-in-depth.
  useEffect(() => {
    return () => setKeyDrafts({});
  }, []);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !busy) {
        onClose();
        return;
      }
      if (e.key === "Tab" && modalRef.current) {
        const focusables = modalRef.current.querySelectorAll<HTMLElement>(
          'button:not([disabled]):not([tabindex="-1"]), input:not([disabled]), select:not([disabled])',
        );
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, busy, onClose]);

  if (!open) return null;

  async function handleSaveRow(provider: string) {
    const baseUrl = urlDrafts[provider] ?? "";
    const keyInput = keyDrafts[provider];
    await onSaveProvider(
      provider,
      baseUrl,
      keyInput !== undefined ? keyInput : null,
    );
    setKeyDrafts((prev) => {
      const next = { ...prev };
      delete next[provider];
      return next;
    });
  }

  async function handleClearKey(provider: string) {
    await onSaveProvider(provider, null, "");
    setKeyDrafts((prev) => {
      const next = { ...prev };
      delete next[provider];
      return next;
    });
  }

  async function handleTestRow(provider: string) {
    setTestingProvider(provider);
    try {
      // If the user typed a key into this row, save it first before testing so Test uses it.
      const pendingKey = keyDrafts[provider];
      if (pendingKey !== undefined && pendingKey.trim().length > 0) {
        await handleSaveRow(provider);
      } else {
        await onTestProvider(provider, urlDrafts[provider] ?? null);
      }
    } finally {
      setTestingProvider(null);
    }
  }

  return (
    <div
      className="modal-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      <div
        ref={modalRef}
        className="modal modal--wide"
        role="dialog"
        aria-modal="true"
        aria-labelledby="provider-settings-title"
      >
        <header className="modal__header">
          <h2 id="provider-settings-title" className="modal__title">
            Model Providers & Keys
          </h2>
          <button
            ref={closeBtnRef}
            type="button"
            className="btn btn--icon"
            disabled={busy}
            onClick={onClose}
            aria-label="Close provider settings"
          >
            <X size={15} aria-hidden="true" />
          </button>
        </header>

        <div className="modal__body">
          <div className="banner banner--warning" role="note">
            <div className="banner__content">
              <ShieldAlert size={15} aria-hidden="true" className="banner__icon" />
              <p className="banner__text">
                Phase 2 stores API keys in session memory only (never written to{" "}
                <code>config.json</code> or <code>history.jsonl</code>). Hosted BYOK keys are
                host-pinned to official endpoints. OS keyring persistence arrives in Phase 3.
              </p>
            </div>
          </div>

          {providers.length === 0 ? (
            <p className="field__hint">
              Provider settings are available when running inside the Tauri desktop app (
              <code>npm run tauri dev</code>).
            </p>
          ) : (
            <div className="provider-list">
              {providers.map((item) => {
                const meta = PROVIDER_META[item.provider] ?? {
                  label: item.provider,
                  envHint: "",
                  placeholderUrl: item.base_url,
                };
                const health = healthByProvider[item.provider];
                const isTesting = testingProvider === item.provider;

                return (
                  <form
                    key={item.provider}
                    className="provider-row"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleSaveRow(item.provider);
                    }}
                  >
                    <div className="provider-row__top">
                      <div className="provider-row__heading">
                        <strong>{meta.label}</strong>
                        {item.requires_api_key && (
                          <span
                            className={`badge ${
                              item.has_api_key ? "badge--local" : "badge--error"
                            }`}
                          >
                            <KeyRound size={10} aria-hidden="true" />
                            {item.key_source === "memory"
                              ? "Key in memory"
                              : item.key_source === "env"
                                ? "From env"
                                : "Key needed"}
                          </span>
                        )}
                        {health && (
                          <span
                            className={`badge ${
                              health.available ? "badge--local" : "badge--error"
                            }`}
                          >
                            {health.available
                              ? "Online"
                              : health.auth_error
                                ? "Auth error"
                                : "Offline"}
                          </span>
                        )}
                      </div>
                    </div>

                    <div className="provider-row__fields">
                      <div className="field">
                        <label className="field__label" htmlFor={`url-${item.provider}`}>
                          Base URL
                        </label>
                        <input
                          id={`url-${item.provider}`}
                          className="input"
                          value={urlDrafts[item.provider] ?? item.base_url}
                          onChange={(e) =>
                            setUrlDrafts((prev) => ({
                              ...prev,
                              [item.provider]: e.target.value,
                            }))
                          }
                          placeholder={meta.placeholderUrl}
                        />
                      </div>

                      {item.requires_api_key && (
                        <div className="field">
                          <label className="field__label" htmlFor={`key-${item.provider}`}>
                            API Key ({meta.envHint})
                          </label>
                          <div className="key-input-row">
                            <input
                              id={`key-${item.provider}`}
                              type="password"
                              autoComplete="off"
                              className="input"
                              value={keyDrafts[item.provider] ?? ""}
                              onChange={(e) =>
                                setKeyDrafts((prev) => ({
                                  ...prev,
                                  [item.provider]: e.target.value,
                                }))
                              }
                              placeholder={
                                item.has_api_key
                                  ? "•••••••• (leave blank to keep current)"
                                  : "Paste API key..."
                              }
                            />
                            {item.key_source === "memory" && (
                              <button
                                type="button"
                                className="btn btn--sm"
                                disabled={busy}
                                onClick={() => void handleClearKey(item.provider)}
                              >
                                Clear
                              </button>
                            )}
                          </div>
                        </div>
                      )}
                    </div>

                    <div className="provider-row__footer">
                      {health ? (
                        <p className="provider-row__status">
                          {health.status_message}
                          {health.models.length > 0 && (
                            <>
                              {" — "}
                              <code>{health.models.slice(0, 4).join(", ")}</code>
                              {health.models.length > 4 && ` +${health.models.length - 4} more`}
                            </>
                          )}
                        </p>
                      ) : (
                        <span className="field__hint">{meta.envHint}</span>
                      )}

                      <div className="provider-row__actions">
                        <button
                          type="button"
                          className="btn btn--sm"
                          disabled={busy || isTesting}
                          onClick={() => void handleTestRow(item.provider)}
                        >
                          <RefreshCw size={12} aria-hidden="true" />
                          <span>{isTesting ? "Checking..." : "Test"}</span>
                        </button>
                        <button
                          type="submit"
                          className="btn btn--primary btn--sm"
                          disabled={busy}
                        >
                          <Check size={12} aria-hidden="true" />
                          <span>Save</span>
                        </button>
                      </div>
                    </div>
                  </form>
                );
              })}
            </div>
          )}
        </div>

        <footer className="modal__footer">
          <button type="button" className="btn" disabled={busy} onClick={onClose}>
            Done
          </button>
        </footer>
      </div>
    </div>
  );
}
