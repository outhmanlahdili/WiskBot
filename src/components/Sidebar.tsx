import type { RefObject } from "react";
import { AlertTriangle, Folder, Moon, Plus, Power, Search, Sun } from "lucide-react";
import type { BotSummary, DaemonStatusResponse, WorkspaceInfo } from "../types/bot";
import { BotAvatar } from "./BotAvatar";

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}h ${remMins}m` : `${hrs}h`;
}

interface SidebarProps {
  bots: BotSummary[];
  selectedBotId: string | null;
  streamingBotIds: string[];
  pendingApprovalBotIds: string[];
  searchQuery: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  theme: "light" | "dark";
  workspaceInfo: WorkspaceInfo | null;
  daemonStatus: DaemonStatusResponse | null;
  daemonBusy: boolean;
  onSearchChange: (value: string) => void;
  onSelectBot: (botId: string) => void;
  onOpenNewBot: () => void;
  onToggleTheme: () => void;
  onToggleDaemon: () => void;
}

export function Sidebar({
  bots,
  selectedBotId,
  streamingBotIds,
  pendingApprovalBotIds,
  searchQuery,
  searchInputRef,
  theme,
  workspaceInfo,
  daemonStatus,
  daemonBusy,
  onSearchChange,
  onSelectBot,
  onOpenNewBot,
  onToggleTheme,
  onToggleDaemon,
}: SidebarProps) {
  const query = searchQuery.trim().toLowerCase();
  const filteredBots = query
    ? bots.filter(
        (bot) =>
          bot.name.toLowerCase().includes(query) ||
          bot.id.toLowerCase().includes(query) ||
          bot.role.toLowerCase().includes(query) ||
          bot.description.toLowerCase().includes(query),
      )
    : bots;

  const daemonOnline = Boolean(daemonStatus?.online);
  const daemonTooltip = daemonOnline && daemonStatus
    ? `wiskbot-daemon running on 127.0.0.1:${daemonStatus.port} · uptime ${formatUptime(daemonStatus.uptime_secs)} · ${daemonStatus.active_bots.length} active 24/7 bot(s)`
    : "wiskbot-daemon offline — start locally to run 24/7 scheduled bots";

  return (
    <aside className="sidebar" aria-label="Bot workspace sidebar">
      <header className="sidebar__header">
        <div className="sidebar__brand">
          <BotAvatar avatarId="wisk" name="WiskBot" size="sm" decorative />
          <span className="sidebar__brand-name">WiskBot</span>
        </div>

        <button
          type="button"
          className="btn btn--icon"
          onClick={onToggleTheme}
          aria-label={theme === "light" ? "Switch to dark theme" : "Switch to light theme"}
          title={theme === "light" ? "Dark mode" : "Light mode"}
        >
          {theme === "light" ? <Moon size={15} aria-hidden="true" /> : <Sun size={15} aria-hidden="true" />}
        </button>
      </header>

      <div className="sidebar__controls">
        <div className="search-box">
          <Search size={14} className="search-box__icon" aria-hidden="true" />
          <input
            ref={searchInputRef}
            type="search"
            className="search-box__input"
            placeholder="Search bots... (Ctrl+K)"
            aria-label="Search bots"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
          />
        </div>

        <button
          type="button"
          className="btn btn--primary btn--full"
          onClick={onOpenNewBot}
        >
          <Plus size={15} aria-hidden="true" />
          <span>New Bot</span>
        </button>
      </div>

      <div className="sidebar__list-header">
        <span>Bots</span>
        <span>{filteredBots.length}</span>
      </div>

      <nav className="sidebar__list" aria-label="Bot list">
        {filteredBots.length === 0 ? (
          <div className="sidebar__empty">
            {bots.length === 0 ? "No bots yet. Create one to get started." : "No bots match your search."}
          </div>
        ) : (
          filteredBots.map((bot) => {
            const isSelected = bot.id === selectedBotId;
            const isBotStreaming = streamingBotIds.includes(bot.id);
            const needsApproval = pendingApprovalBotIds.includes(bot.id);
            const errorMessage =
              bot.status.kind === "invalid_config" ? bot.status.message : null;

            return (
              <button
                key={bot.id}
                type="button"
                className={`bot-item ${isSelected ? "bot-item--active" : ""}`}
                onClick={() => onSelectBot(bot.id)}
                aria-current={isSelected ? "page" : undefined}
              >
                <BotAvatar avatarId={bot.avatar_id} name={bot.name} size="md" decorative />
                <div className="bot-item__body">
                  <div className="bot-item__top">
                    <span className="bot-item__name">
                      {bot.name}
                      {needsApproval ? (
                        <span
                          className="sidebar__approval-dot"
                          role="img"
                          title="Waiting for approval"
                          aria-label="Waiting for approval"
                        />
                      ) : isBotStreaming ? (
                        <span
                          className="sidebar__stream-dot"
                          role="img"
                          title="Generating response"
                          aria-label="Generating response"
                        />
                      ) : null}
                    </span>
                    {errorMessage ? (
                      <span className="badge badge--error" title={errorMessage}>
                        <AlertTriangle size={10} aria-hidden="true" />
                        Error
                      </span>
                    ) : (
                      <span
                        className={`badge ${
                          bot.execution_target === "remote" ? "badge--remote" : "badge--local"
                        }`}
                      >
                        {bot.execution_target === "remote" ? "24/7" : "Local"}
                      </span>
                    )}
                  </div>
                  <span className="bot-item__preview">
                    {bot.role || bot.description || `bots/${bot.id}/`}
                  </span>
                </div>
              </button>
            );
          })
        )}
      </nav>

      <div className="sidebar__daemon-bar" title={daemonTooltip}>
        <div className="sidebar__daemon-status">
          <span
            className={`status-dot ${daemonOnline ? "" : "status-dot--muted"}`}
            aria-hidden="true"
          />
          <span className="sidebar__daemon-label">
            {daemonOnline ? "Daemon Online" : "Daemon Offline"}
          </span>
          {(daemonStatus?.total_pending_approvals ?? 0) > 0 && (
            <span
              className="badge badge--warn"
              title={`${daemonStatus?.total_pending_approvals} queued headless approval(s) awaiting review`}
            >
              {daemonStatus?.total_pending_approvals}
            </span>
          )}
        </div>
        <button
          type="button"
          className="sidebar__daemon-btn"
          disabled={daemonBusy}
          aria-busy={daemonBusy}
          onClick={onToggleDaemon}
          aria-label={
            daemonOnline
              ? `Stop local 24/7 daemon (${daemonTooltip})`
              : `Start local 24/7 daemon (${daemonTooltip})`
          }
          title={daemonTooltip}
        >
          <Power size={11} aria-hidden="true" />
          <span>
            {daemonBusy
              ? daemonOnline
                ? "Stopping..."
                : "Starting..."
              : daemonOnline
                ? "Stop"
                : "Start"}
          </span>
        </button>
      </div>

      <footer className="sidebar__footer" title={workspaceInfo?.bots_dir || "Local bots workspace"}>
        <Folder size={13} aria-hidden="true" className="sidebar__footer-icon" />
        <span className="sidebar__footer-path">
          {workspaceInfo ? workspaceInfo.bots_dir : "Local workspace"}
        </span>
      </footer>
    </aside>
  );
}
