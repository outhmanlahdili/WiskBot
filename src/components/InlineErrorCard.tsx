import { useState } from "react";
import {
  AlertTriangle,
  ChevronRight,
  Clock,
  RefreshCw,
  ShieldAlert,
  SlidersHorizontal,
  X,
} from "@/components/icons";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { GlassSelect } from "@/components/liquid-glass/glass-select";
import type { ProviderSettingsSummary } from "../types/bot";
import { defaultModelFor, providerOptions } from "../utils/providers";
import { ProviderLogo } from "./ProviderLogo";

type ErrorTone = "danger" | "warning";

interface ClassifiedError {
  title: string;
  guidance: string;
  tone: ErrorTone;
  icon: typeof AlertTriangle;
}

function classifyError(message: string, botName: string): ClassifiedError {
  const m = message.toLowerCase();
  if (/401|403|api.?key|unauthoriz|invalid.?key|authentication|credential/i.test(m)) {
    return {
      title: "API key required",
      guidance: "Add or update your key in Providers & keys, or switch to another provider below.",
      tone: "warning",
      icon: ShieldAlert,
    };
  }
  if (/rate.?limit|\b429\b|quota|too many requests/.test(m)) {
    return {
      title: "Rate limit reached",
      guidance: "Wait a moment and retry, or switch to another model.",
      tone: "warning",
      icon: Clock,
    };
  }
  if (/context|token limit|too long|maximum length|prompt is too/.test(m)) {
    return {
      title: "Context window full",
      guidance: "Switch to a model with a larger context window or start a fresh chat.",
      tone: "warning",
      icon: AlertTriangle,
    };
  }
  if (/safety|content.?filter|blocked|withheld|moderat/.test(m)) {
    return {
      title: "Reply withheld",
      guidance: "The provider filtered this reply. Rephrase your message and try again.",
      tone: "warning",
      icon: ShieldAlert,
    };
  }
  if (/timeout|timed out|offline|refused|network|connect|unreachable|fetch|econn/.test(m)) {
    return {
      title: "Connection failed",
      guidance: "Check that the provider is running and reachable, then retry.",
      tone: "danger",
      icon: AlertTriangle,
    };
  }
  return {
    title: `${botName} couldn't finish`,
    guidance: "Retry the message or pick a different provider or model below.",
    tone: "danger",
    icon: AlertTriangle,
  };
}

interface InlineErrorCardProps {
  botName: string;
  message: string;
  busy: boolean;
  canRetry: boolean;
  providers?: ProviderSettingsSummary[];
  activeProvider: string;
  activeModel: string;
  modelChoices: string[];
  onRetry: () => void;
  onDismiss: () => void;
  onSwitchModel?: (provider: string, modelId: string) => void;
  onOpenProviderSettings: () => void;
}

/**
 * Native WiskBot inline recovery card inspired by AppuBot's FixCard and DuskBot's ChatErrorCard.
 * One unified hairline surface with inline provider/model recovery and collapsible raw details.
 */
export function InlineErrorCard({
  botName,
  message,
  busy,
  canRetry,
  providers,
  activeProvider,
  activeModel,
  modelChoices,
  onRetry,
  onDismiss,
  onSwitchModel,
  onOpenProviderSettings,
}: InlineErrorCardProps) {
  const [showDetails, setShowDetails] = useState(false);
  const classified = classifyError(message, botName);
  const Icon = classified.icon;
  const allProviders = providerOptions(providers);
  const trimmedMsg = message.trim();
  const hasSeparateDetails = trimmedMsg.length > 0 && trimmedMsg !== classified.guidance;

  return (
    <section
      role="alert"
      className="inline-error-card"
      data-tone={classified.tone}
    >
      <div className="inline-error-card__head">
        <span
          className={`inline-error-card__glyph inline-error-card__glyph--${classified.tone}`}
          aria-hidden="true"
        >
          <Icon size={13} strokeWidth={1.5} />
        </span>

        <div className="inline-error-card__copy">
          <p className="inline-error-card__title">{classified.title}</p>
          <p className="inline-error-card__desc">{classified.guidance}</p>
        </div>

        <button
          type="button"
          className="inline-error-card__close"
          onClick={onDismiss}
          aria-label="Dismiss error"
          title="Dismiss"
        >
          <X size={14} strokeWidth={1.5} aria-hidden="true" />
        </button>
      </div>

      {onSwitchModel && <div className="inline-error-card__picker">
        <div className="min-w-[150px] flex-[0.85]">
          <GlassSelect
            label="Provider"
            placeholder="Switch provider"
            className="w-full min-w-0"
            tempo="quick"
            disabled={busy}
            value={activeProvider}
            onValueChange={(nextProvider) => {
              if (nextProvider) {
                onSwitchModel(nextProvider, defaultModelFor(providers, nextProvider));
              }
            }}
            options={[
              ...allProviders.map((opt) => ({
                value: opt.value,
                label: (
                  <span className="provider-option-row">
                    <ProviderLogo provider={opt.value} size={14} />
                    <span className="truncate">{opt.label}</span>
                  </span>
                ),
              })),
              ...(!allProviders.some((p) => p.value === activeProvider)
                ? [
                    {
                      value: activeProvider,
                      label: (
                        <span className="provider-option-row">
                          <ProviderLogo provider={activeProvider} size={14} />
                          <span className="truncate">{activeProvider}</span>
                        </span>
                      ),
                    },
                  ]
                : []),
            ]}
          />
        </div>
        <div className="min-w-[200px] flex-[1.5]">
          <GlassSelect
            label="Model"
            placeholder="Switch model"
            className="w-full min-w-0"
            tempo="quick"
            disabled={busy}
            value={activeModel}
            onValueChange={(v) => {
              if (v) onSwitchModel(activeProvider, v);
            }}
            options={modelChoices.map((m) => ({
              value: m,
              label: <span className="block max-w-full truncate">{m}</span>,
            }))}
          />
        </div>
      </div>}

      <div className="inline-error-card__footer">
        <div className="inline-error-card__actions">
          {canRetry && (
            <ActionButton
              type="button"
              variant="primary"
              size="md"
              disabled={busy}
              icon={<RefreshCw size={13} strokeWidth={1.5} />}
              onClick={onRetry}
            >
              Try again
            </ActionButton>
          )}
          <ActionButton
            type="button"
            variant="secondary"
            size="md"
            icon={<SlidersHorizontal size={13} strokeWidth={1.5} />}
            onClick={onOpenProviderSettings}
          >
            Providers &amp; keys
          </ActionButton>
        </div>

        {hasSeparateDetails && (
          <button
            type="button"
            className="inline-error-card__details-toggle"
            aria-expanded={showDetails}
            onClick={() => setShowDetails((prev) => !prev)}
          >
            <span>Details</span>
            <ChevronRight
              size={13}
              strokeWidth={1.5}
              className={showDetails ? "inline-error-card__chev--open" : undefined}
              aria-hidden="true"
            />
          </button>
        )}
      </div>

      {showDetails && hasSeparateDetails && (
        <pre className="inline-error-card__details">
          <code>{trimmedMsg}</code>
        </pre>
      )}
    </section>
  );
}
