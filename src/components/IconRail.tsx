import {
  Inbox,
  Moon,
  PanelLeft,
  Plug,
  Server,
  Settings,
  ShieldCheck,
  Sun,
} from "@/components/icons";
import type { SettingsSection } from "./SettingsModal";
import { BotAvatar } from "./BotAvatar";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

interface IconRailProps {
  theme: "light" | "dark";
  sidebarOpen: boolean;
  daemonOnline: boolean;
  pendingCount: number;
  settingsOpen: boolean;
  activeSettingsSection: SettingsSection;
  onToggleSidebar: () => void;
  onOpenSettings: (section: SettingsSection) => void;
  onToggleTheme: () => void;
}

export function IconRail({
  theme,
  sidebarOpen,
  daemonOnline,
  pendingCount,
  settingsOpen,
  activeSettingsSection,
  onToggleSidebar,
  onOpenSettings,
  onToggleTheme,
}: IconRailProps) {
  return (
    <nav className="icon-rail" aria-label="Workspace navigation">
      <div className="icon-rail__top">
        <div className="icon-rail__brand-slot">
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className="icon-rail__brand"
                onClick={onToggleSidebar}
                aria-label={sidebarOpen ? "Hide bot sidebar" : "Show bot sidebar"}
                aria-pressed={sidebarOpen}
              >
                <BotAvatar
                  avatarId="wisk"
                  name="WiskBot"
                  size="sm"
                  mood={pendingCount > 0 ? "approval" : "idle"}
                  decorative
                />
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">
              {sidebarOpen ? "WiskBot — hide sidebar" : "WiskBot — show sidebar"}
            </TooltipContent>
          </Tooltip>
        </div>

        <div className="icon-rail__group">
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn ${!settingsOpen && sidebarOpen ? "rail-btn--active" : ""}`}
                onClick={onToggleSidebar}
                aria-label="Bots and chats"
              >
                {pendingCount > 0 ? (
                  <Inbox size={22} strokeWidth={2} aria-hidden="true" />
                ) : (
                  <PanelLeft size={22} strokeWidth={2} aria-hidden="true" />
                )}
                {pendingCount > 0 && (
                  <span className="rail-btn__badge" aria-label={`${pendingCount} awaiting approval`}>
                    {pendingCount > 9 ? "9+" : pendingCount}
                  </span>
                )}
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">Bots &amp; Chats</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn ${
                  settingsOpen && activeSettingsSection === "providers" ? "rail-btn--active" : ""
                }`}
                onClick={() => onOpenSettings("providers")}
                aria-label="Providers and API keys"
              >
                <Plug size={22} strokeWidth={2} aria-hidden="true" />
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">Providers &amp; API Keys</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn ${
                  settingsOpen && activeSettingsSection === "daemon" ? "rail-btn--active" : ""
                }`}
                onClick={() => onOpenSettings("daemon")}
                aria-label="24/7 Daemon settings"
              >
                <Server size={22} strokeWidth={2} aria-hidden="true" />
                {daemonOnline && (
                  <span
                    className="rail-btn__dot rail-btn__dot--online"
                    aria-hidden="true"
                  />
                )}
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">
              {daemonOnline ? "24/7 Daemon (Online)" : "24/7 Daemon (Offline)"}
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn ${
                  settingsOpen && activeSettingsSection === "workspace" ? "rail-btn--active" : ""
                }`}
                onClick={() => onOpenSettings("workspace")}
                aria-label="Workspace and safety"
              >
                <ShieldCheck size={22} strokeWidth={2} aria-hidden="true" />
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">Workspace &amp; Safety</TooltipContent>
          </Tooltip>
        </div>
      </div>

      <div className="icon-rail__bottom">
        <Tooltip>
          <TooltipTrigger asChild>
            <button
              type="button"
              className="rail-btn"
              onClick={onToggleTheme}
              aria-label={theme === "light" ? "Switch to dark theme" : "Switch to light theme"}
            >
              {theme === "light" ? (
                <Moon size={22} strokeWidth={2} aria-hidden="true" />
              ) : (
                <Sun size={22} strokeWidth={2} aria-hidden="true" />
              )}
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">
            {theme === "light" ? "Switch to dark theme" : "Switch to light theme"}
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <button
              type="button"
              className={`rail-btn ${
                settingsOpen &&
                (activeSettingsSection === "general" ||
                  activeSettingsSection === "appearance" ||
                  activeSettingsSection === "shortcuts" ||
                  activeSettingsSection === "about")
                  ? "rail-btn--active"
                  : ""
              }`}
              onClick={() => onOpenSettings("general")}
              aria-label="Open Settings"
            >
              <Settings size={22} strokeWidth={2} aria-hidden="true" />
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">Settings (Ctrl+,)</TooltipContent>
        </Tooltip>
      </div>
    </nav>
  );
}
