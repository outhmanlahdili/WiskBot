import { useState } from "react";
import { motion } from "motion/react";
import {
  AlertTriangle,
  ChevronRight,
  Clock,
  RefreshCw,
  ShieldAlert,
  SlidersHorizontal,
  X,
} from "@/components/icons";
import { ModelPickerField } from "./ModelPickerField";
import type { ProviderSettingsSummary } from "../types/bot";
import { defaultModelFor } from "../utils/providers";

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
      guidance: "Update your key in Providers & keys, or switch providers.",
      tone: "warning",
      icon: ShieldAlert,
    };
  }
  if (/rate.?limit|\b429\b|quota|too many requests/.test(m)) {
    return {
      title: "Rate limit reached",
      guidance: "Wait a moment and retry, or switch models.",
      tone: "warning",
      icon: Clock,
    };
  }
  if (/context|token limit|too long|maximum length|prompt is too/.test(m)) {
    return {
      title: "Context window full",
      guidance: "Switch to a larger model or start a fresh chat.",
      tone: "warning",
      icon: AlertTriangle,
    };
  }
  if (/safety|content.?filter|blocked|withheld|moderat/.test(m)) {
    return {
      title: "Reply withheld",
      guidance: "The provider filtered this reply. Rephrase and retry.",
      tone: "warning",
      icon: ShieldAlert,
    };
  }
  if (/timeout|timed out|spent over \d+s thinking/i.test(m)) {
    return {
      title: "Response timed out",
      guidance: "The model took too long to respond. Retry, lower thinking effort, or switch models.",
      tone: "warning",
      icon: Clock,
    };
  }
  if (/\b50[0234]\b|overloaded|unavailable|bad gateway|internal error/i.test(m)) {
    return {
      title: "Provider temporarily unavailable",
      guidance: "The provider had a temporary outage. Retry in a moment or switch models.",
      tone: "warning",
      icon: AlertTriangle,
    };
  }
  if (/could not connect|offline|refused|network|unreachable|econn|enotfound|dns|tls|ssl|broken pipe|connection reset|stream interrupted/i.test(m)) {
    return {
      title: "Connection failed",
      guidance: "Could not reach the provider. Check your internet connection or retry.",
      tone: "danger",
      icon: AlertTriangle,
    };
  }
  return {
    title: `${botName} couldn't finish`,
    guidance: "Retry the message or switch models.",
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
 * Compact, flat-tonal inline recovery card matching WiskBot's pure neutral palette.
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
  const [showPicker, setShowPicker] = useState(false);
  const classified = classifyError(message, botName);
  const Icon = classified.icon;
  const trimmedMsg = message.trim();
  const hasSeparateDetails = trimmedMsg.length > 0 && trimmedMsg !== classified.guidance;

  return (
    <motion.section
      initial={{ opacity: 0, y: 6, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ type: "spring", stiffness: 420, damping: 26, mass: 0.75 }}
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

        {hasSeparateDetails && (
          <button
            type="button"
            className="inline-error-card__details-toggle jelly-pressable"
            aria-expanded={showDetails}
            onClick={() => setShowDetails((prev) => !prev)}
          >
            <span>Details</span>
            <ChevronRight
              size={12}
              strokeWidth={1.5}
              className={`jelly-spring${showDetails ? " inline-error-card__chev--open" : ""}`}
              aria-hidden="true"
            />
          </button>
        )}
        <button
          type="button"
          className="inline-error-card__close jelly-pressable"
          onClick={onDismiss}
          aria-label="Dismiss error"
          title="Dismiss"
        >
          <X size={13} strokeWidth={1.5} aria-hidden="true" />
        </button>
      </div>

      {onSwitchModel && showPicker && (
        <div className="inline-error-card__picker">
          <div className="min-w-[145px] flex-[0.9]">
            <ModelPickerField
              compact
              label="Provider"
              providers={providers}
              disabled={busy}
              value={activeProvider}
              onValueChange={(next) => onSwitchModel(next, defaultModelFor(providers, next))}
            />
          </div>
          <div className="min-w-[185px] flex-[1.35]">
            <ModelPickerField
              compact
              label="Model"
              models={modelChoices}
              disabled={busy}
              value={activeModel}
              onValueChange={(next) => onSwitchModel(activeProvider, next)}
            />
          </div>
        </div>
      )}

      <div className="inline-error-card__actions">
        {onSwitchModel && <button
          type="button"
          className="inline-error-card__link jelly-pressable"
          aria-expanded={showPicker}
          onClick={() => setShowPicker(open => !open)}
        >
          Change model
        </button>}
        {(showDetails || !hasSeparateDetails || classified.title === "API key required") && <button
          type="button"
          className="inline-error-card__link jelly-pressable"
          onClick={onOpenProviderSettings}
        >
          <SlidersHorizontal size={13} strokeWidth={1.5} aria-hidden="true" />
          <span>Providers &amp; keys</span>
        </button>}
        {canRetry && (
          <button
            type="button"
            className="inline-error-card__retry jelly-pressable"
            disabled={busy}
            onClick={onRetry}
          >
            <RefreshCw size={13} strokeWidth={1.5} aria-hidden="true" />
            <span>Try again</span>
          </button>
        )}
      </div>

      {showDetails && hasSeparateDetails && (
        <pre className="inline-error-card__details">
          <code>{trimmedMsg}</code>
        </pre>
      )}
    </motion.section>
  );
}
