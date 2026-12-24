import { useEffect, useState } from "react";
import { Check } from "@/components/icons";
import type { ProviderSettingsSummary, UpsertCustomProviderRequest } from "../../types/bot";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Switch } from "@/components/ui/switch-clean";
import { ProviderLogo } from "../ProviderLogo";

type ApiFormat = UpsertCustomProviderRequest["api_format"];

interface CustomProviderFormProps {
  /** Existing provider to edit; `null` creates a new one. */
  initial: ProviderSettingsSummary | null;
  busy: boolean;
  onSubmit: (request: UpsertCustomProviderRequest, apiKey: string | null) => Promise<boolean>;
  onCancel: () => void;
}

const FORMAT_PLACEHOLDERS: Record<ApiFormat, { url: string; model: string }> = {
  openai: { url: "https://api.example.com/v1", model: "gpt-4.1-mini" },
  anthropic: { url: "https://api.example.com/v1", model: "claude-sonnet-4-5-20250929" },
};

function parseModelList(raw: string): string[] {
  return raw
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function CustomProviderForm({ initial, busy, onSubmit, onCancel }: CustomProviderFormProps) {
  const [name, setName] = useState("");
  const [apiFormat, setApiFormat] = useState<ApiFormat>("openai");
  const [baseUrl, setBaseUrl] = useState("");
  const [defaultModel, setDefaultModel] = useState("");
  const [extraModels, setExtraModels] = useState("");
  const [requiresKey, setRequiresKey] = useState(true);
  const [apiKey, setApiKey] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setName(initial?.name ?? "");
    setApiFormat(initial?.api_format === "anthropic" ? "anthropic" : "openai");
    setBaseUrl(initial?.base_url ?? "");
    setDefaultModel(initial?.default_model ?? "");
    setExtraModels(
      (initial?.models ?? []).filter((m) => m !== initial?.default_model).join(", "),
    );
    setRequiresKey(initial ? initial.requires_api_key : true);
    setApiKey("");
    setError(null);
  }, [initial]);

  // Never keep a typed secret around after the form unmounts.
  useEffect(() => () => setApiKey(""), []);

  const placeholders = FORMAT_PLACEHOLDERS[apiFormat];
  const canSubmit = name.trim() && baseUrl.trim() && defaultModel.trim() && !busy;

  async function handleSubmit() {
    if (!canSubmit) {
      setError("Name, base URL and default model are required.");
      return;
    }
    setError(null);
    const trimmedKey = apiKey.trim();
    const ok = await onSubmit(
      {
        id: initial?.provider ?? null,
        name: name.trim(),
        api_format: apiFormat,
        base_url: baseUrl.trim(),
        default_model: defaultModel.trim(),
        models: parseModelList(extraModels),
        requires_api_key: requiresKey,
      },
      requiresKey && trimmedKey.length > 0 ? trimmedKey : null,
    );
    if (ok) setApiKey("");
  }

  return (
    <form
      className="custom-provider-form"
      onSubmit={(e) => {
        e.preventDefault();
        void handleSubmit();
      }}
    >
      <div className="custom-provider-form__head">
        <ProviderLogo provider={initial?.provider ?? "custom"} size={14} tile />
        <div className="custom-provider-form__titles">
          <span className="custom-provider-form__title">
            {initial ? `Edit ${initial.name}` : "Add custom provider"}
          </span>
          <span className="custom-provider-form__sub">
            Any OpenAI- or Anthropic-compatible endpoint. Keys stay in Windows Credential Manager
          </span>
        </div>
      </div>

      <div className="field-row">
        <div className="field">
          <label className="field__label" htmlFor="custom-provider-name">
            Display name
          </label>
          <Input
            id="custom-provider-name"
            className="settings-input"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="My gateway"
            maxLength={80}
            autoFocus
          />
        </div>
        <div className="field">
          <span className="field__label" id="custom-provider-format-label">
            API format
          </span>
          <SegmentedControl<ApiFormat>
            aria-labelledby="custom-provider-format-label"
            variant="tray"
            size="sm"
            value={apiFormat}
            onChange={setApiFormat}
            options={[
              { value: "openai", label: "OpenAI" },
              { value: "anthropic", label: "Anthropic" },
            ]}
          />
        </div>
      </div>

      <div className="field">
        <label className="field__label" htmlFor="custom-provider-url">
          Base URL
        </label>
        <Input
          id="custom-provider-url"
          className="settings-input"
          value={baseUrl}
          onChange={(e) => setBaseUrl(e.target.value)}
          placeholder={placeholders.url}
          spellCheck={false}
        />
        <span className="field__hint">https:// for remote hosts, http:// only for localhost</span>
      </div>

      <div className="field-row">
        <div className="field">
          <label className="field__label" htmlFor="custom-provider-model">
            Default model
          </label>
          <Input
            id="custom-provider-model"
            className="settings-input"
            value={defaultModel}
            onChange={(e) => setDefaultModel(e.target.value)}
            placeholder={placeholders.model}
            spellCheck={false}
          />
        </div>
        <div className="field">
          <label className="field__label" htmlFor="custom-provider-models">
            More model IDs
          </label>
          <Input
            id="custom-provider-models"
            className="settings-input"
            value={extraModels}
            onChange={(e) => setExtraModels(e.target.value)}
            placeholder="Comma separated (optional)"
            spellCheck={false}
          />
        </div>
      </div>

      <Switch
        checked={requiresKey}
        onChange={(e) => setRequiresKey(e.target.checked)}
        label="Requires an API key"
        size="sm"
      />

      {requiresKey && (
        <div className="field">
          <label className="field__label" htmlFor="custom-provider-key">
            API key
          </label>
          <Input
            id="custom-provider-key"
            className="settings-input"
            type="password"
            autoComplete="off"
            value={apiKey}
            onChange={(e) => setApiKey(e.target.value)}
            placeholder={initial?.has_api_key ? "Saved · paste to replace" : "Paste API key"}
          />
        </div>
      )}

      {error && <p className="provider-acc-message">{error}</p>}

      <div className="custom-provider-form__actions">
        <ActionButton type="button" variant="ghost" size="lg" disabled={busy} onClick={onCancel}>
          Cancel
        </ActionButton>
        <ActionButton
          type="submit"
          variant="primary"
          size="lg"
          loading={busy}
          disabled={!canSubmit}
          icon={<Check size={16} strokeWidth={1.5} />}
        >
          {initial ? "Save changes" : "Add provider"}
        </ActionButton>
      </div>
    </form>
  );
}
