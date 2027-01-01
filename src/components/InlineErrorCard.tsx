import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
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

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;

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

  const isDanger = classified.tone === "danger";

  return (
    <motion.section
      initial={{ opacity: 0, y: 8, scale: 0.96 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ type: "spring", stiffness: 420, damping: 26, mass: 0.75 }}
      role="alert"
      className="inline-error-card jx-face"
      data-tone={classified.tone}
      style={{
        borderRadius: 20,
        background: "var(--paper)",
        boxShadow: "var(--shadow-stage-item), var(--hairline-inset)",
      }}
    >
      <div className="inline-error-card__head">
        <span
          className={`inline-error-card__glyph inline-error-card__glyph--${classified.tone} jx-icon shrink-0`}
          style={{
            width: 30,
            height: 30,
            borderRadius: "50%",
            display: "inline-flex",
            alignItems: "center",
            justifyContent: "center",
            background: isDanger
              ? "var(--action)"
              : "var(--warning-bg)",
            color: isDanger ? "var(--action-ink, #ffffff)" : "var(--warning-text)",
          }}
          aria-hidden="true"
        >
          <Icon size={14} strokeWidth={1.7} />
        </span>

        <div className="inline-error-card__copy">
          <p className="inline-error-card__title" style={{ fontWeight: 600, letterSpacing: "-0.02em" }}>
            {classified.title}
          </p>
          <p className="inline-error-card__desc">{classified.guidance}</p>
        </div>

        {hasSeparateDetails && (
          <button
            type="button"
            className="inline-error-card__details-toggle jelly-pressable"
            aria-expanded={showDetails}
            onClick={() => setShowDetails((prev) => !prev)}
            style={{
              borderRadius: 999,
              padding: "4px 10px",
              background: "var(--control-gray)",
              fontWeight: 560,
            }}
          >
            <span>Details</span>
            <motion.span
              animate={{ rotate: showDetails ? 90 : 0 }}
              transition={CHEVRON_SPRING}
              style={{ display: "inline-flex", alignItems: "center" }}
              aria-hidden="true"
            >
              <ChevronRight size={12} strokeWidth={1.6} />
            </motion.span>
          </button>
        )}
        <button
          type="button"
          className="inline-error-card__close jelly-pressable"
          onClick={onDismiss}
          aria-label="Dismiss error"
          title="Dismiss"
          style={{ borderRadius: "50%", background: "var(--control-gray)" }}
        >
          <X size={13} strokeWidth={1.6} aria-hidden="true" />
        </button>
      </div>

      <AnimatePresence initial={false}>
        {onSwitchModel && showPicker && (
          <motion.div
            key="error-picker-fold"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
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
          </motion.div>
        )}
      </AnimatePresence>

      <div className="inline-error-card__actions">
        {onSwitchModel && (
          <button
            type="button"
            className="inline-error-card__link jelly-pressable"
            aria-expanded={showPicker}
            onClick={() => setShowPicker((open) => !open)}
            style={{
              borderRadius: 999,
              background: "var(--control-gray)",
              color: "var(--ink)",
              fontWeight: 560,
            }}
          >
            Change model
          </button>
        )}
        {(showDetails || !hasSeparateDetails || classified.title === "API key required") && (
          <button
            type="button"
            className="inline-error-card__link jelly-pressable"
            onClick={onOpenProviderSettings}
            style={{
              borderRadius: 999,
              background: "var(--control-gray)",
              color: "var(--ink)",
              fontWeight: 560,
            }}
          >
            <SlidersHorizontal size={13} strokeWidth={1.5} aria-hidden="true" />
            <span>Providers &amp; keys</span>
          </button>
        )}
        {canRetry && (
          <button
            type="button"
            className="inline-error-card__retry jelly-pressable"
            disabled={busy}
            onClick={onRetry}
            style={{
              borderRadius: 999,
              background: "var(--action)",
              color: "var(--action-ink, #ffffff)",
              fontWeight: 600,
            }}
          >
            <RefreshCw size={13} strokeWidth={1.6} aria-hidden="true" />
            <span>Try again</span>
          </button>
        )}
      </div>

      <AnimatePresence initial={false}>
        {showDetails && hasSeparateDetails && (
          <motion.div
            key="error-details-fold"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
            <pre
              className="inline-error-card__details jx-mono"
              style={{
                fontFamily: "var(--font-mono)",
                borderRadius: 14,
                background: "var(--faint)",
                boxShadow: "var(--hairline-inset)",
              }}
            >
              <code>{trimmedMsg}</code>
            </pre>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.section>
  );
}
