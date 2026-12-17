import type { RefObject } from "react";
import { AlertTriangle, Folder, Moon, Plus, Search, Sun } from "lucide-react";
import type { BotSummary, WorkspaceInfo } from "../types/bot";
import { BotAvatar } from "./BotAvatar";

interface SidebarProps {
  bots: BotSummary[];
  selectedBotId: string | null;
  streamingBotIds: string[];
  pendingApprovalBotIds: string[];
  searchQuery: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  theme: "light" | "dark";
  workspaceInfo: WorkspaceInfo | null;
  onSearchChange: (value: string) => void;
  onSelectBot: (botId: string) => void;
  onOpenNewBot: () => void;
  onToggleTheme: () => void;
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
  onSearchChange,
  onSelectBot,
  onOpenNewBot,
  onToggleTheme,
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
                          title="Waiting for approval"
                          aria-label="Waiting for approval"
                        />
                      ) : isBotStreaming ? (
                        <span
                          className="sidebar__stream-dot"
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

      <footer className="sidebar__footer" title={workspaceInfo?.bots_dir || "Local bots workspace"}>
        <Folder size={13} aria-hidden="true" className="sidebar__footer-icon" />
        <span className="sidebar__footer-path">
          {workspaceInfo ? workspaceInfo.bots_dir : "Local workspace"}
        </span>
      </footer>
    </aside>
  );
}
