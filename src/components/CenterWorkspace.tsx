import {
  AlertTriangle,
  Brain,
  Cpu,
  FileCode,
  FileText,
  Plus,
  RefreshCw,
  Send,
} from "lucide-react";
import type { BotDetails, InspectorTab } from "../types/bot";
import { BotAvatar } from "./BotAvatar";

interface CenterWorkspaceProps {
  bot: BotDetails | null;
  loading: boolean;
  runtimeWarning: string | null;
  onRefresh: () => void;
  onOpenNewBot: () => void;
  onOpenInspectorTab: (tab: InspectorTab) => void;
}

export function CenterWorkspace({
  bot,
  loading,
  runtimeWarning,
  onRefresh,
  onOpenNewBot,
  onOpenInspectorTab,
}: CenterWorkspaceProps) {
  if (!bot) {
    return (
      <main className="center-pane">
        <header className="center-pane__header">
          <div className="center-pane__identity">
            <h1 className="center-pane__title">Workspace</h1>
          </div>
          <div className="center-pane__actions">
            <button
              type="button"
              className="btn btn--icon"
              onClick={onRefresh}
              aria-label="Reload bots"
              title="Reload bots from disk"
            >
              <RefreshCw size={14} aria-hidden="true" />
            </button>
          </div>
        </header>

        <div className="center-pane__body">
          {runtimeWarning && (
            <div className="banner banner--warning" role="status">
              <div className="banner__content">
                <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
                <div>
                  <p className="banner__title">Browser preview mode</p>
                  <p className="banner__text">{runtimeWarning}</p>
                </div>
              </div>
            </div>
          )}

          <div className="stage-center">
            <BotAvatar avatarId="wisk" name="WiskBot" size="xl" decorative />
            <h2 className="stage-center__name">
              {loading ? "Loading local workspace..." : "No bot selected"}
            </h2>
            <p className="stage-center__desc">
              Every WiskBot agent lives as a plain local folder on disk containing{" "}
              <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
            </p>
            {!loading && (
              <div className="stage-center__cta">
                <button type="button" className="btn btn--primary" onClick={onOpenNewBot}>
                  <Plus size={15} aria-hidden="true" />
                  <span>Create Bot</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </main>
    );
  }

  const config = bot.config;
  const displayName = config?.name || bot.id;
  const displayRole = config?.role || "Configuration needs repair";
  const displayDesc =
    config?.description ||
    "Local folder-based agent. Edit instructions and persistent memory in the right inspector.";
  const avatarId = config?.avatar_id || "wisk";
  const executionTarget = config?.execution_target || "local";
  const modelLabel = config
    ? `${config.model.provider} · ${config.model.model_id}`
    : "Model unavailable";
  const configErrorMessage =
    bot.status.kind === "invalid_config" ? bot.status.message : null;
  const hasConfigError = configErrorMessage !== null;

  return (
    <main className="center-pane">
      <header className="center-pane__header">
        <div className="center-pane__identity">
          <BotAvatar avatarId={avatarId} name={displayName} size="md" decorative />
          <div className="center-pane__title-group">
            <div className="center-pane__title-row">
              <h1 className="center-pane__title">{displayName}</h1>
              <span
                className={`badge ${
                  executionTarget === "remote" ? "badge--remote" : "badge--local"
                }`}
              >
                {executionTarget === "remote" ? "24/7 Daemon" : "Local"}
              </span>
            </div>
            <p className="center-pane__role">{displayRole}</p>
          </div>
        </div>

        <div className="center-pane__actions">
          <span className="badge badge--mono badge--truncate" title={bot.folder_path}>
            <span>bots/{bot.id}/</span>
          </span>
          <button
            type="button"
            className="btn btn--icon"
            onClick={onRefresh}
            aria-label="Reload bot files from disk"
            title="Reload from disk"
          >
            <RefreshCw size={14} aria-hidden="true" />
          </button>
        </div>
      </header>

      <div className="center-pane__body">
        {runtimeWarning && (
          <div className="banner banner--warning" role="status">
            <div className="banner__content">
              <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
              <div>
                <p className="banner__title">Browser preview mode</p>
                <p className="banner__text">{runtimeWarning}</p>
              </div>
            </div>
          </div>
        )}

        {configErrorMessage && (
          <div className="banner banner--error" role="alert">
            <div className="banner__content">
              <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
              <div>
                <p className="banner__title">Invalid config.json preserved safely</p>
                <p className="banner__text">{configErrorMessage}</p>
              </div>
            </div>
            <button
              type="button"
              className="btn"
              onClick={() => onOpenInspectorTab("config")}
            >
              Fix JSON
            </button>
          </div>
        )}

        <section className="stage-center" aria-label="Bot workspace overview">
          <BotAvatar avatarId={avatarId} name={displayName} size="xl" decorative />
          <h2 className="stage-center__name">{displayName}</h2>
          <p className="stage-center__desc">{displayDesc}</p>

          <div className="file-strip" role="group" aria-label="Local bot files">
            <button
              type="button"
              className="file-chip"
              title={hasConfigError ? "config.json has errors — click to repair" : "config.json valid"}
              onClick={() => onOpenInspectorTab(hasConfigError ? "config" : "details")}
            >
              <span
                className={`status-dot ${hasConfigError ? "status-dot--error" : ""}`}
                aria-hidden="true"
              />
              <FileCode size={13} aria-hidden="true" />
              <span>config.json</span>
              <span className="sr-only">
                {hasConfigError ? "(invalid JSON)" : "(ready)"}
              </span>
            </button>

            <button
              type="button"
              className="file-chip"
              title={bot.has_skill_md ? "SKILL.md present" : "SKILL.md missing on disk — click to create"}
              onClick={() => onOpenInspectorTab("skill")}
            >
              <span
                className={`status-dot ${bot.has_skill_md ? "" : "status-dot--warn"}`}
                aria-hidden="true"
              />
              <FileText size={13} aria-hidden="true" />
              <span>SKILL.md</span>
              <span className="sr-only">
                {bot.has_skill_md ? "(ready)" : "(missing on disk)"}
              </span>
            </button>

            <button
              type="button"
              className="file-chip"
              title={bot.has_memory_md ? "MEMORY.md present" : "MEMORY.md missing on disk — click to create"}
              onClick={() => onOpenInspectorTab("memory")}
            >
              <span
                className={`status-dot ${bot.has_memory_md ? "" : "status-dot--warn"}`}
                aria-hidden="true"
              />
              <Brain size={13} aria-hidden="true" />
              <span>MEMORY.md</span>
              <span className="sr-only">
                {bot.has_memory_md ? "(ready)" : "(missing on disk)"}
              </span>
            </button>
          </div>

          <p className="stage-note">
            Local bot folder is active and ready. Model routing (Ollama, LM Studio, and BYOK APIs)
            and chat history will connect here in Phase 2.
          </p>
        </section>
      </div>

      <div className="composer-wrap">
        <div className="composer-box" aria-disabled="true">
          <textarea
            className="composer-box__input"
            rows={2}
            disabled
            aria-label="Prompt composer (available in Phase 2)"
            placeholder={`Message ${displayName} — chat execution arrives in Phase 2. Edit SKILL.md and MEMORY.md in the inspector.`}
          />
          <div className="composer-box__footer">
            <span className="badge badge--mono composer-box__model-badge" title={modelLabel}>
              <Cpu size={12} aria-hidden="true" />
              <span>{modelLabel}</span>
            </span>
            <button type="button" className="btn btn--primary" disabled>
              <Send size={13} aria-hidden="true" />
              <span>Phase 2</span>
            </button>
          </div>
        </div>
      </div>
    </main>
  );
}
