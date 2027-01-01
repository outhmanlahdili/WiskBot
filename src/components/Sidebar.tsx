import { useEffect, useState, type KeyboardEvent, type RefObject } from "react";
import { motion } from "motion/react";
import {
  AlertTriangle,
  Command as CommandIcon,
  Laptop,
  MoreHorizontal,
  PencilEdit,
  Plug,
  Plus,
  Power,
  Search,
  Server,
  Trash2,
  X,
} from "@/components/icons";
import type {
  BotSummary,
  DaemonConnectionSummary,
  DaemonStatusResponse,
  Room,
} from "../types/bot";
import type { MoodFor } from "./bot-avatar/moods";
import { BotAvatar } from "./BotAvatar";
import {
  GlassMenu,
  GlassMenuContent,
  GlassMenuItem,
  GlassMenuSeparator,
  GlassMenuShortcut,
  GlassMenuTrigger,
} from "@/components/liquid-glass/glass-menu";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Kbd } from "@/components/ui/kbd-clean";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

type SidebarFilter = "all" | "remote";

const JELLY_SPRING = {
  type: "spring" as const,
  stiffness: 420,
  damping: 26,
  mass: 0.75,
};

function formatHost(url?: string | null): string {
  const trimmed = (url ?? "").trim();
  if (!trimmed) return "remote host";
  try {
    return new URL(trimmed).host || trimmed;
  } catch {
    return trimmed;
  }
}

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
  onUpdateRoom?: (roomId: string, name: string, members: string[]) => Promise<string | null>;
  onDeleteRoom?: (roomId: string) => Promise<string | null>;
  moodFor: MoodFor;
  bots: BotSummary[];
  selectedBotId: string | null;
  streamingBotIds: string[];
  pendingApprovalBotIds: string[];
  lastPreviewByBot: Record<string, string | undefined>;
  searchQuery: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  daemonStatus: DaemonStatusResponse | null;
  daemonConnection?: DaemonConnectionSummary | null;
  daemonBusy: boolean;
  onSearchChange: (value: string) => void;
  onSelectBot: (botId: string) => void;
  onOpenNewBot: () => void;
  onOpenCommandPalette: () => void;
  onOpenProviderSettings: () => void;
  onToggleDaemon: () => void;
}

export function Sidebar({
  rooms,
  roomId,
  onRoom,
  onNewRoom,
  onUpdateRoom,
  onDeleteRoom,
  moodFor,
  bots,
  selectedBotId,
  streamingBotIds,
  pendingApprovalBotIds,
  lastPreviewByBot,
  searchQuery,
  searchInputRef,
  daemonStatus,
  daemonConnection,
  daemonBusy,
  onSearchChange,
  onSelectBot,
  onOpenNewBot,
  onOpenCommandPalette,
  onOpenProviderSettings,
  onToggleDaemon,
}: SidebarProps) {
  const [filter, setFilter] = useState<SidebarFilter>("all");
  const [editingRoom, setEditingRoom] = useState<Room | null>(null);
  const [editRoomName, setEditRoomName] = useState("");
  const [editRoomMembers, setEditRoomMembers] = useState<string[]>([]);
  const [editRoomError, setEditRoomError] = useState("");
  const [editRoomSaving, setEditRoomSaving] = useState(false);
  const [deletingRoom, setDeletingRoom] = useState<Room | null>(null);
  const [deleteRoomError, setDeleteRoomError] = useState("");
  const [deleteRoomBusy, setDeleteRoomBusy] = useState(false);

  useEffect(() => {
    if (!editingRoom) return;
    setEditRoomName(editingRoom.name);
    setEditRoomMembers(editingRoom.members);
    setEditRoomError("");
    setEditRoomSaving(false);
  }, [editingRoom]);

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
  const isRemoteMode = daemonConnection?.mode === "remote";
  const remoteHost = formatHost(daemonConnection?.remote_url);
  const daemonTooltip = isRemoteMode
    ? daemonOnline && daemonStatus
      ? `Remote daemon (${remoteHost}) · uptime ${formatUptime(daemonStatus.uptime_secs)} · ${daemonStatus.active_bots.length} active 24/7 bot(s)`
      : `Remote daemon (${remoteHost}) offline — open Settings to check connection or sync`
    : daemonOnline && daemonStatus
      ? `wiskbot-daemon on 127.0.0.1:${daemonStatus.port} · uptime ${formatUptime(daemonStatus.uptime_secs)} · ${daemonStatus.active_bots.length} active 24/7 bot(s)`
      : "wiskbot-daemon offline — start locally for 24/7 scheduled bots";

  const validBotIds = new Set(bots.filter((b) => b.status.kind === "ok").map((b) => b.id));
  const missingEditMembers = editRoomMembers.filter((id) => !bots.some((b) => b.id === id));
  const validSelectedEditCount = editRoomMembers.filter((id) => validBotIds.has(id)).length;

  async function submitRoomEdit() {
    if (!editingRoom || !onUpdateRoom || editRoomSaving) return;
    const trimmed = editRoomName.trim();
    const cleanedMembers = editRoomMembers.filter((id) => validBotIds.has(id));
    if (!trimmed) {
      setEditRoomError("Room name is required.");
      return;
    }
    if (cleanedMembers.length < 2) {
      setEditRoomError("Select at least 2 active bots.");
      return;
    }
    setEditRoomSaving(true);
    setEditRoomError("");
    const err = await onUpdateRoom(editingRoom.id, trimmed, cleanedMembers);
    if (err) {
      setEditRoomError(err);
      setEditRoomSaving(false);
    } else {
      setEditingRoom(null);
      setEditRoomSaving(false);
    }
  }

  async function confirmRoomDelete() {
    if (!deletingRoom || !onDeleteRoom || deleteRoomBusy) return;
    setDeleteRoomBusy(true);
    setDeleteRoomError("");
    const err = await onDeleteRoom(deletingRoom.id);
    if (err) {
      setDeleteRoomError(err);
      setDeleteRoomBusy(false);
    } else {
      setDeletingRoom(null);
      setDeleteRoomBusy(false);
    }
  }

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
              className="sidebar__search-clear jelly-pressable"
              onClick={() => {
                onSearchChange("");
                searchInputRef.current?.focus();
              }}
              aria-label="Clear search"
            >
              <X size={13} strokeWidth={1.5} aria-hidden="true" />
            </button>
          ) : (
            <span className="jx-mono jx-tabular shrink-0">
              <Kbd keys={["mod", "K"]} size="sm" />
            </span>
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
        <div
          className="sidebar__filter-pills"
          role="tablist"
          aria-label="Filter bots"
          style={{
            borderRadius: "999px",
            padding: 3,
            gap: 2,
            background: "var(--control-gray, var(--faint))",
            boxShadow: "var(--hairline-inset, none)",
            border: "none",
          }}
        >
          <button
            type="button"
            role="tab"
            aria-selected={filter === "all"}
            className={`filter-pill jelly-pressable ${filter === "all" ? "filter-pill--active" : ""}`}
            style={{
              position: "relative",
              borderRadius: "999px",
              border: "none",
              ...(filter === "all" ? { background: "transparent", boxShadow: "none" } : null),
            }}
            onClick={() => setFilter("all")}
          >
            {filter === "all" && (
              <motion.span
                layoutId="sidebar-filter-active"
                transition={JELLY_SPRING}
                aria-hidden="true"
                style={{
                  position: "absolute",
                  inset: 0,
                  borderRadius: "999px",
                  background: "var(--paper, var(--bg-surface))",
                  boxShadow: "var(--shadow-stage-item, none), var(--hairline-inset, none)",
                  pointerEvents: "none",
                  zIndex: 0,
                }}
              />
            )}
            <span style={{ position: "relative", zIndex: 1 }}>All</span>
            <span
              className="filter-pill__count jx-mono jx-tabular"
              style={{ position: "relative", zIndex: 1 }}
            >
              {bots.length}
            </span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === "remote"}
            className={`filter-pill jelly-pressable ${filter === "remote" ? "filter-pill--active" : ""}`}
            style={{
              position: "relative",
              borderRadius: "999px",
              border: "none",
              ...(filter === "remote" ? { background: "transparent", boxShadow: "none" } : null),
            }}
            onClick={() => setFilter("remote")}
          >
            {filter === "remote" && (
              <motion.span
                layoutId="sidebar-filter-active"
                transition={JELLY_SPRING}
                aria-hidden="true"
                style={{
                  position: "absolute",
                  inset: 0,
                  borderRadius: "999px",
                  background: "var(--paper, var(--bg-surface))",
                  boxShadow: "var(--shadow-stage-item, none), var(--hairline-inset, none)",
                  pointerEvents: "none",
                  zIndex: 0,
                }}
              />
            )}
            <span style={{ position: "relative", zIndex: 1 }}>24/7</span>
            <span
              className="filter-pill__count jx-mono jx-tabular"
              style={{ position: "relative", zIndex: 1 }}
            >
              {remoteCount}
            </span>
          </button>
        </div>
      )}

      <ScrollArea className="min-h-0 flex-1">
        {filter === "all" && (
          <nav aria-label="Rooms" className="room-nav">
            <div className="room-nav__title">
              Rooms
              <button type="button" className="jelly-pressable" onClick={onNewRoom}><Plus size={14} /> New room</button>
            </div>
            {rooms.filter((room) => room.name.toLowerCase().includes(query)).map((room) => {
              const key = "room:" + room.id;
              const status = pendingApprovalBotIds.includes(key) ? "Approval" :
                streamingBotIds.includes(key) ? "Working…" : null;
              const missingCount = room.members.filter((id) => !bots.some((b) => b.id === id)).length;
              const roomTitle = missingCount > 0
                ? `${room.name} · ${room.members.length} members (${missingCount} deleted)`
                : `${room.name} · ${room.members.length} members`;
              return (
                <div key={room.id} className="group flex items-center gap-0.5">
                  <button
                    type="button"
                    className="room-nav__row jelly-pressable min-w-0 flex-1"
                    title={roomTitle}
                    aria-current={room.id === roomId ? "page" : undefined}
                    onClick={() => onRoom(room)}
                  >
                    <span className="room-avatars" aria-hidden="true">
                      {room.members.slice(0, 4).map((id) => {
                        const bot = bots.find((b) => b.id === id);
                        const mood = moodFor(key, id);
                        return bot ? (
                          <BotAvatar key={id} avatarId={bot.avatar_id} name={bot.name}
                            size="xs" mood={mood} animated={mood !== "idle"} decorative />
                        ) : <span key={id} className="room-avatars__badge" title={`Deleted bot (@${id})`}>?</span>;
                      })}
                      {room.members.length > 4 && (
                        <span className="room-avatars__badge jx-mono jx-tabular">+{room.members.length - 4}</span>
                      )}
                    </span>
                    <span className="truncate">{room.name}</span>
                    <span className="sr-only">{room.members.length} members</span>
                    {status ? <small>{status}</small> : missingCount > 0 ? (
                      <small title="Contains deleted bot(s) — edit room to clean up">Repair</small>
                    ) : null}
                  </button>
                  {(onUpdateRoom || onDeleteRoom) && (
                    <GlassMenu tempo="quick">
                      <GlassMenuTrigger
                        className="icon-btn shrink-0 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 data-[state=open]:opacity-100"
                        aria-label={`Manage room ${room.name}`}
                        title={`Manage ${room.name}`}
                      >
                        <MoreHorizontal size={14} strokeWidth={1.75} aria-hidden="true" />
                      </GlassMenuTrigger>
                      <GlassMenuContent
                        side="right"
                        align="start"
                        sideOffset={6}
                        className="wisk-glass-menu"
                      >
                        {onUpdateRoom && (
                          <GlassMenuItem
                            className="wisk-glass-menu__item"
                            onSelect={() => setEditingRoom(room)}
                          >
                            <PencilEdit size={14} strokeWidth={1.5} aria-hidden="true" />
                            <span>Edit room</span>
                          </GlassMenuItem>
                        )}
                        {onUpdateRoom && onDeleteRoom && (
                          <GlassMenuSeparator className="wisk-glass-menu__sep" />
                        )}
                        {onDeleteRoom && (
                          <GlassMenuItem
                            className="wisk-glass-menu__item"
                            style={{ color: "var(--danger-text)" }}
                            onSelect={() => {
                              setDeleteRoomError("");
                              setDeletingRoom(room);
                            }}
                          >
                            <Trash2 size={14} strokeWidth={1.5} aria-hidden="true" />
                            <span>Delete room</span>
                          </GlassMenuItem>
                        )}
                      </GlassMenuContent>
                    </GlassMenu>
                  )}
                </div>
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
                return (
                  <button
                    key={bot.id}
                    type="button"
                    className={`bot-row jelly-pressable ${isSelected ? "bot-row--active" : ""}`}
                    onClick={() => onSelectBot(bot.id)}
                    onKeyDown={(e) => handleListKeyDown(e, bot.id)}
                    aria-current={isSelected ? "page" : undefined}
                  >
                    <span className="bot-row__avatar-wrap jelly-mascot">
                      <BotAvatar
                        avatarId={bot.avatar_id}
                        name={bot.name}
                        size="md"
                        mood={errorMessage ? "error" : moodFor(bot.id)}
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
        <div className={`daemon-pill jx-face ${daemonOnline ? "daemon-pill--online" : ""}`}>
          <div className="daemon-pill__info" title={daemonTooltip}>
            <span
              className={`daemon-pill__dot ${daemonOnline ? "daemon-pill__dot--online" : ""}`}
              aria-hidden="true"
            />
            <span className="daemon-pill__label">
              {isRemoteMode
                ? daemonOnline
                  ? `Remote · ${remoteHost}`
                  : `Remote offline · ${remoteHost}`
                : daemonOnline
                  ? "24/7 Daemon"
                  : "Daemon offline"}
            </span>
            {(daemonStatus?.total_pending_approvals ?? 0) > 0 && (
              <span
                className="daemon-pill__pending jx-badge-action jx-mono jx-tabular"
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
                className={`daemon-pill__btn jelly-pressable ${!isRemoteMode && daemonOnline ? "daemon-pill__btn--stop" : ""}`}
                disabled={daemonBusy}
                aria-busy={daemonBusy}
                onClick={onToggleDaemon}
                aria-label={
                  isRemoteMode
                    ? `Manage remote daemon (${daemonTooltip})`
                    : daemonOnline
                      ? `Stop local 24/7 daemon (${daemonTooltip})`
                      : `Start local 24/7 daemon (${daemonTooltip})`
                }
              >
                {isRemoteMode ? (
                  <>
                    <Server size={15} strokeWidth={1.8} aria-hidden="true" />
                    <span>Remote</span>
                  </>
                ) : (
                  <>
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
                  </>
                )}
              </button>
            </TooltipTrigger>
            <TooltipContent side="top" className="max-w-64">
              {daemonTooltip}
            </TooltipContent>
          </Tooltip>
        </div>
      </div>

      {editingRoom && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open && !editRoomSaving) setEditingRoom(null);
          }}
        >
          <DialogContent className="room-dialog">
            <DialogHeader>
              <DialogTitle>Edit room</DialogTitle>
              <DialogDescription>
                Rename this room or update its participating bots.
              </DialogDescription>
            </DialogHeader>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void submitRoomEdit();
              }}
            >
              <label className="field">
                Room name
                <Input
                  autoFocus
                  value={editRoomName}
                  maxLength={80}
                  disabled={editRoomSaving}
                  onChange={(e) => setEditRoomName(e.target.value)}
                  required
                />
              </label>

              {missingEditMembers.length > 0 && (
                <div
                  className="rounded-lg px-3 py-2 text-[12px] space-y-1.5"
                  style={{
                    background: "var(--warning-bg)",
                    color: "var(--warning-text)",
                  }}
                  role="status"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium">
                      {missingEditMembers.length} deleted {missingEditMembers.length === 1 ? "bot" : "bots"} in this room
                    </span>
                    <button
                      type="button"
                      className="underline font-medium"
                      disabled={editRoomSaving}
                      onClick={() =>
                        setEditRoomMembers((prev) =>
                          prev.filter((id) => !missingEditMembers.includes(id)),
                        )
                      }
                    >
                      Remove missing
                    </button>
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {missingEditMembers.map((missingId) => (
                      <span
                        key={missingId}
                        className="jx-mono inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px]"
                        style={{ background: "var(--bg-surface)", color: "var(--text-secondary)" }}
                      >
                        @{missingId}
                        <button
                          type="button"
                          aria-label={`Remove deleted bot ${missingId}`}
                          disabled={editRoomSaving}
                          onClick={() =>
                            setEditRoomMembers((prev) => prev.filter((id) => id !== missingId))
                          }
                        >
                          <X size={11} aria-hidden="true" />
                        </button>
                      </span>
                    ))}
                  </div>
                </div>
              )}

              <fieldset>
                <legend>Members · {validSelectedEditCount} active selected</legend>
                <div className="room-picker">
                  {bots.map((bot) => {
                    const checked = editRoomMembers.includes(bot.id);
                    return (
                      <label key={bot.id}>
                        <BotAvatar avatarId={bot.avatar_id} name={bot.name} size="sm" decorative />
                        <span className="truncate">
                          {bot.name} <small className="jx-mono">@{bot.id}</small>
                        </span>
                        {bot.status.kind !== "ok" && <small>Repair config</small>}
                        <input
                          type="checkbox"
                          checked={checked}
                          disabled={editRoomSaving || bot.status.kind !== "ok"}
                          onChange={(e) =>
                            setEditRoomMembers((prev) =>
                              e.target.checked
                                ? [...prev, bot.id]
                                : prev.filter((id) => id !== bot.id),
                            )
                          }
                        />
                      </label>
                    );
                  })}
                </div>
              </fieldset>

              {editRoomError && (
                <p role="alert" className="field__hint--error">
                  {editRoomError}
                </p>
              )}
              <div className="room-dialog__actions">
                <Button
                  type="button"
                  variant="ghost"
                  disabled={editRoomSaving}
                  onClick={() => setEditingRoom(null)}
                >
                  Cancel
                </Button>
                <Button
                  type="submit"
                  disabled={editRoomSaving || !editRoomName.trim() || validSelectedEditCount < 2}
                >
                  {editRoomSaving ? "Saving…" : "Save changes"}
                </Button>
              </div>
            </form>
          </DialogContent>
        </Dialog>
      )}

      {deletingRoom && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open && !deleteRoomBusy) setDeletingRoom(null);
          }}
        >
          <DialogContent className="sm:max-w-md">
            <DialogHeader>
              <DialogTitle>Delete room &ldquo;{deletingRoom.name}&rdquo;?</DialogTitle>
              <DialogDescription>
                This permanently removes the room and its shared chat history. Individual bots and their private files are untouched.
              </DialogDescription>
            </DialogHeader>
            {deleteRoomError && (
              <p role="alert" className="field__hint--error">
                {deleteRoomError}
              </p>
            )}
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={deleteRoomBusy}
                onClick={() => setDeletingRoom(null)}
              >
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={deleteRoomBusy}
                onClick={() => void confirmRoomDelete()}
              >
                {deleteRoomBusy ? "Deleting…" : "Delete room"}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </aside>
  );
}
