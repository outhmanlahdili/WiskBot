import { useState, type KeyboardEvent, type RefObject } from "react";
import {
  AlertTriangle,
  Command as CommandIcon,
  Laptop,
  PencilEdit,
  Plug,
  Plus,
  Power,
  Search,
  Server,
  X,
} from "@/components/icons";
import type { BotSummary, DaemonStatusResponse, Room } from "../types/bot";
import { BotAvatar, type BotMood } from "./BotAvatar";
import {
  GlassMenu,
  GlassMenuContent,
  GlassMenuItem,
  GlassMenuSeparator,
  GlassMenuShortcut,
  GlassMenuTrigger,
} from "@/components/liquid-glass/glass-menu";
import { Kbd } from "@/components/ui/kbd-clean";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

type SidebarFilter = "all" | "remote";

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}h ${remMins}m` : `${hrs}h`;
}

interface SidebarProps {
  rooms: Room[];
  roomId?: string;
  onRoom: (room: Room) => void;
  onNewRoom: () => void;
  bots: BotSummary[];
  selectedBotId: string | null;
  streamingBotIds: string[];
  pendingApprovalBotIds: string[];
  lastPreviewByBot: Record<string, string | undefined>;
  searchQuery: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  daemonStatus: DaemonStatusResponse | null;
  daemonBusy: boolean;
  onSearchChange: (value: string) => void;
  onSelectBot: (botId: string) => void;
  onOpenNewBot: () => void;
  onOpenCommandPalette: () => void;
  onOpenProviderSettings: () => void;
  onToggleDaemon: () => void;
}

export function Sidebar({
  rooms, roomId, onRoom, onNewRoom,
  bots,
  selectedBotId,
  streamingBotIds,
  pendingApprovalBotIds,
  lastPreviewByBot,
  searchQuery,
  searchInputRef,
  daemonStatus,
  daemonBusy,
  onSearchChange,
  onSelectBot,
  onOpenNewBot,
  onOpenCommandPalette,
  onOpenProviderSettings,
  onToggleDaemon,
}: SidebarProps) {
  const [filter, setFilter] = useState<SidebarFilter>("all");

  const query = searchQuery.trim().toLowerCase();
  const remoteCount = bots.filter((b) => b.execution_target === "remote").length;

  const visibleBots = bots.filter((bot) => {
    if (filter === "remote" && bot.execution_target !== "remote") return false;
    if (!query) return true;
    return (
      bot.name.toLowerCase().includes(query) ||
      bot.id.toLowerCase().includes(query) ||
      bot.role.toLowerCase().includes(query) ||
      bot.description.toLowerCase().includes(query)
    );
  });

  const daemonOnline = Boolean(daemonStatus?.online);
  const daemonTooltip =
    daemonOnline && daemonStatus
      ? `wiskbot-daemon on 127.0.0.1:${daemonStatus.port} · uptime ${formatUptime(daemonStatus.uptime_secs)} · ${daemonStatus.active_bots.length} active 24/7 bot(s)`
      : "wiskbot-daemon offline — start locally for 24/7 scheduled bots";

  function handleListKeyDown(e: KeyboardEvent<HTMLElement>, botId: string) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const idx = visibleBots.findIndex((b) => b.id === botId);
    if (idx === -1) return;
    e.preventDefault();
    const nextIdx =
      e.key === "ArrowDown"
        ? (idx + 1) % visibleBots.length
        : (idx - 1 + visibleBots.length) % visibleBots.length;
    onSelectBot(visibleBots[nextIdx].id);
  }

  function renderBotPreview(bot: BotSummary, isStreaming: boolean, needsApproval: boolean): string {
    if (bot.status.kind === "invalid_config") {
      return "Config needs repair";
    }
    if (needsApproval) {
      return "Waiting for approval";
    }
    if (isStreaming) {
      return "Thinking...";
    }
    const last = lastPreviewByBot[bot.id];
    if (last && last.length > 0) {
      return last;
    }
    return bot.role || bot.description || `bots/${bot.id}/`;
  }

  return (
    <aside className="sidebar" aria-label="Bot workspace sidebar">
      <div className="sidebar__top-bar">
        <div className="sidebar__search-box">
          <Search
            size={17}
            strokeWidth={2}
            className="sidebar__search-icon shrink-0"
            aria-hidden="true"
          />
          <input
            ref={searchInputRef}
            type="search"
            className="sidebar__search-input"
            placeholder="Search"
            aria-label="Search bots"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
          />
          {searchQuery ? (
            <button
              type="button"
              className="sidebar__search-clear"
              onClick={() => {
                onSearchChange("");
                searchInputRef.current?.focus();
              }}
              aria-label="Clear search"
            >
              <X size={13} strokeWidth={1.5} aria-hidden="true" />
            </button>
          ) : (
            <Kbd keys={["mod", "K"]} size="sm" />
          )}
        </div>

        <GlassMenu tempo="quick">
          <GlassMenuTrigger
            className="wisk-glass-trigger wisk-glass-trigger--sm"
            aria-label="Create or quick actions"
            title="Create or jump"
          >
            <Plus size={18} strokeWidth={2} aria-hidden="true" />
          </GlassMenuTrigger>
          <GlassMenuContent
            side="bottom"
            align="end"
            sideOffset={8}
            className="wisk-glass-menu wisk-glass-menu--wide"
          >
            <GlassMenuItem className="wisk-glass-menu__item" onSelect={onOpenNewBot}>
              <PencilEdit size={15} strokeWidth={1.5} aria-hidden="true" />
              <span>New local bot</span>
              <GlassMenuShortcut className="wisk-glass-menu__shortcut">Ctrl+N</GlassMenuShortcut>
            </GlassMenuItem>
            <GlassMenuItem className="wisk-glass-menu__item" onSelect={onOpenCommandPalette}>
              <CommandIcon size={15} strokeWidth={1.5} aria-hidden="true" />
              <span>Quick switcher</span>
              <GlassMenuShortcut className="wisk-glass-menu__shortcut">Ctrl+K</GlassMenuShortcut>
            </GlassMenuItem>
            <GlassMenuSeparator className="wisk-glass-menu__sep" />
            <GlassMenuItem className="wisk-glass-menu__item" onSelect={onOpenProviderSettings}>
              <Plug size={15} strokeWidth={1.5} aria-hidden="true" />
              <span>Providers &amp; Keys</span>
            </GlassMenuItem>
          </GlassMenuContent>
        </GlassMenu>
      </div>

      {(remoteCount > 0 || filter === "remote") && (
        <div className="sidebar__filter-pills" role="tablist" aria-label="Filter bots">
          <button
            type="button"
            role="tab"
            aria-selected={filter === "all"}
            className={`filter-pill ${filter === "all" ? "filter-pill--active" : ""}`}
            onClick={() => setFilter("all")}
          >
            <span>All</span>
            <span className="filter-pill__count">{bots.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === "remote"}
            className={`filter-pill ${filter === "remote" ? "filter-pill--active" : ""}`}
            onClick={() => setFilter("remote")}
          >
            <span>24/7</span>
            <span className="filter-pill__count">{remoteCount}</span>
          </button>
        </div>
      )}

      <ScrollArea className="min-h-0 flex-1">
        {filter === "all" && (
          <nav aria-label="Rooms" className="room-nav">
            <div className="room-nav__title">
              Rooms
              <button type="button" onClick={onNewRoom}><Plus size={14} /> New room</button>
            </div>
            {rooms.filter((room) => room.name.toLowerCase().includes(query)).map((room) => {
              const key = "room:" + room.id;
              const status = pendingApprovalBotIds.includes(key) ? "Approval" :
                streamingBotIds.includes(key) ? "Working…" : null;
              return (
                <button type="button" className="room-nav__row" key={room.id}
                  title={room.name + " · " + room.members.length + " members"}
                  aria-current={room.id === roomId ? "page" : undefined}
                  onClick={() => onRoom(room)}>
                  <span className="room-avatars" aria-hidden="true">
                    {room.members.slice(0, 4).map((id) => {
                      const bot = bots.find((b) => b.id === id);
                      return bot ? (
                        <BotAvatar key={id} avatarId={bot.avatar_id} name={bot.name}
                          size="xs" animated={false} decorative />
                      ) : <span key={id} className="room-avatars__badge">?</span>;
                    })}
                    {room.members.length > 4 && (
                      <span className="room-avatars__badge">+{room.members.length - 4}</span>
                    )}
                  </span>
                  <span className="truncate">{room.name}</span>
                  <span className="sr-only">{room.members.length} members</span>
                  {status && <small>{status}</small>}
                </button>
              );
            })}
            <div className="room-nav__title">Bots</div>
          </nav>
        )}
        <nav className="sidebar__nav" aria-label="Bot list">
          <div className="sidebar__list">
            {visibleBots.length === 0 ? (
              <div className="sidebar__empty sidebar__empty--quiet">
                {bots.length === 0
                  ? "No bots yet — click + to create one"
                  : filter === "remote"
                    ? "No bots in 24/7 Daemon mode"
                    : "No bots match your search"}
              </div>
            ) : (
              visibleBots.map((bot) => {
                const isSelected = bot.id === selectedBotId;
                const isBotStreaming = streamingBotIds.includes(bot.id);
                const needsApproval = pendingApprovalBotIds.includes(bot.id);
                const errorMessage =
                  bot.status.kind === "invalid_config" ? bot.status.message : null;
                const previewText = renderBotPreview(bot, isBotStreaming, needsApproval);
                const botMood: BotMood = errorMessage
                  ? "error"
                  : needsApproval
                    ? "approval"
                    : isBotStreaming
                      ? "thinking"
                      : "idle";

                return (
                  <button
                    key={bot.id}
                    type="button"
                    className={`bot-row ${isSelected ? "bot-row--active" : ""}`}
                    onClick={() => onSelectBot(bot.id)}
                    onKeyDown={(e) => handleListKeyDown(e, bot.id)}
                    aria-current={isSelected ? "page" : undefined}
                  >
                    <span className="bot-row__avatar-wrap">
                      <BotAvatar
                        avatarId={bot.avatar_id}
                        name={bot.name}
                        size="md"
                        mood={botMood}
                        decorative
                      />
                    </span>

                    <div className="bot-row__body">
                      <div className="bot-row__top">
                        <span className="bot-row__name">{bot.name}</span>
                        {errorMessage ? (
                          <AlertTriangle
                            size={16}
                            strokeWidth={2}
                            className="bot-row__mode bot-row__mode--error"
                            aria-label={errorMessage}
                          />
                        ) : bot.execution_target === "remote" ? (
                          <Server
                            size={16}
                            strokeWidth={2}
                            className="bot-row__mode bot-row__mode--remote"
                            aria-label="24/7 Daemon"
                          />
                        ) : (
                          <Laptop
                            size={16}
                            strokeWidth={2}
                            className="bot-row__mode"
                            aria-label="Local"
                          />
                        )}
                      </div>
                      <span
                        className={`bot-row__preview ${
                          needsApproval
                            ? "bot-item__preview--warn"
                            : errorMessage
                              ? "bot-item__preview--error"
                              : ""
                        }`}
                      >
                        {previewText}
                      </span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </nav>
      </ScrollArea>

      <div className="sidebar__daemon-wrap">
        <div className={`daemon-pill ${daemonOnline ? "daemon-pill--online" : ""}`}>
          <div className="daemon-pill__info" title={daemonTooltip}>
            <span
              className={`daemon-pill__dot ${daemonOnline ? "daemon-pill__dot--online" : ""}`}
              aria-hidden="true"
            />
            <span className="daemon-pill__label">
              {daemonOnline ? "24/7 Daemon" : "Daemon offline"}
            </span>
            {(daemonStatus?.total_pending_approvals ?? 0) > 0 && (
              <span
                className="daemon-pill__pending"
                aria-label={`${daemonStatus?.total_pending_approvals} queued 24/7 approvals`}
                title={`${daemonStatus?.total_pending_approvals} queued 24/7 approval(s)`}
              >
                {daemonStatus?.total_pending_approvals}
              </span>
            )}
          </div>
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`daemon-pill__btn ${daemonOnline ? "daemon-pill__btn--stop" : ""}`}
                disabled={daemonBusy}
                aria-busy={daemonBusy}
                onClick={onToggleDaemon}
                aria-label={
                  daemonOnline
                    ? `Stop local 24/7 daemon (${daemonTooltip})`
                    : `Start local 24/7 daemon (${daemonTooltip})`
                }
              >
                <Power size={16} strokeWidth={2} aria-hidden="true" />
                <span>
                  {daemonBusy
                    ? daemonOnline
                      ? "Stopping"
                      : "Starting"
                    : daemonOnline
                      ? "Stop"
                      : "Start"}
                </span>
              </button>
            </TooltipTrigger>
            <TooltipContent side="top" className="max-w-64">
              {daemonTooltip}
            </TooltipContent>
          </Tooltip>
        </div>
      </div>
    </aside>
  );
}
