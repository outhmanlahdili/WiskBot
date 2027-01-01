import type { ReactNode } from "react";
import { motion } from "motion/react";
import {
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

const JELLY_SPRING = {
  type: "spring" as const,
  stiffness: 420,
  damping: 26,
  mass: 0.75,
};

function RailActivePill() {
  return (
    <motion.span
      layoutId="icon-rail-active"
      transition={JELLY_SPRING}
      aria-hidden="true"
      style={{
        position: "absolute",
        inset: 0,
        borderRadius: "999px",
        background: "var(--control-gray, var(--hover))",
        boxShadow: "var(--shadow-stage-item, none), var(--hairline-inset, none)",
        pointerEvents: "none",
        zIndex: 0,
      }}
    />
  );
}

interface IconRailProps {
  theme: "light" | "dark";
  sidebarOpen: boolean;
  daemonOnline: boolean;
  pendingCount: number;
  inbox: ReactNode;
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
  inbox,
  settingsOpen,
  activeSettingsSection,
  onToggleSidebar,
  onOpenSettings,
  onToggleTheme,
}: IconRailProps) {
  const botsActive = !settingsOpen && sidebarOpen;
  const providersActive = settingsOpen && activeSettingsSection === "providers";
  const daemonActive = settingsOpen && activeSettingsSection === "daemon";
  const workspaceActive = settingsOpen && activeSettingsSection === "workspace";
  const settingsActive =
    settingsOpen &&
    (activeSettingsSection === "general" ||
      activeSettingsSection === "appearance" ||
      activeSettingsSection === "shortcuts" ||
      activeSettingsSection === "about");

  return (
    <nav className="icon-rail" aria-label="Workspace navigation">
      <div className="icon-rail__top">
        <div className="icon-rail__brand-slot">
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className="icon-rail__brand jelly-pressable jelly-mascot"
                style={{ position: "relative", borderRadius: "999px" }}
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
                {pendingCount > 0 && (
                  <span
                    className="jx-badge-action jx-mono jx-tabular"
                    aria-hidden="true"
                    style={{
                      position: "absolute",
                      top: -2,
                      right: -2,
                      minWidth: 16,
                      height: 16,
                      padding: "0 4px",
                      fontSize: 10,
                      lineHeight: "16px",
                      fontWeight: 700,
                      borderRadius: "999px",
                      background: "var(--action, #ff466a)",
                      color: "var(--action-ink, #ffffff)",
                      boxShadow: "0 0 0 2px var(--paper, #ffffff)",
                      display: "inline-flex",
                      alignItems: "center",
                      justifyContent: "center",
                    }}
                  >
                    {pendingCount > 9 ? "9+" : pendingCount}
                  </span>
                )}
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
                className={`rail-btn jelly-pressable ${botsActive ? "rail-btn--active" : ""}`}
                style={botsActive ? { background: "transparent", boxShadow: "none" } : undefined}
                onClick={onToggleSidebar}
                aria-label="Bots and chats"
              >
                {botsActive && <RailActivePill />}
                <PanelLeft size={18} aria-hidden="true" style={{ position: "relative", zIndex: 1 }} />
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">Bots &amp; Chats</TooltipContent>
          </Tooltip>

          {inbox}

          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn jelly-pressable ${providersActive ? "rail-btn--active" : ""}`}
                style={providersActive ? { background: "transparent", boxShadow: "none" } : undefined}
                onClick={() => onOpenSettings("providers")}
                aria-label="Providers and API keys"
              >
                {providersActive && <RailActivePill />}
                <Plug size={18} aria-hidden="true" style={{ position: "relative", zIndex: 1 }} />
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">Providers &amp; API Keys</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                className={`rail-btn jelly-pressable ${daemonActive ? "rail-btn--active" : ""}`}
                style={daemonActive ? { background: "transparent", boxShadow: "none" } : undefined}
                onClick={() => onOpenSettings("daemon")}
                aria-label="24/7 Daemon settings"
              >
                {daemonActive && <RailActivePill />}
                <Server size={18} aria-hidden="true" style={{ position: "relative", zIndex: 1 }} />
                {daemonOnline && (
                  <span
                    className="rail-btn__dot rail-btn__dot--online"
                    style={{ zIndex: 2 }}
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
                className={`rail-btn jelly-pressable ${workspaceActive ? "rail-btn--active" : ""}`}
                style={workspaceActive ? { background: "transparent", boxShadow: "none" } : undefined}
                onClick={() => onOpenSettings("workspace")}
                aria-label="Workspace and safety"
              >
                {workspaceActive && <RailActivePill />}
                <ShieldCheck size={18} aria-hidden="true" style={{ position: "relative", zIndex: 1 }} />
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
              className="rail-btn jelly-pressable"
              style={{ borderRadius: "999px" }}
              onClick={onToggleTheme}
              aria-label={theme === "light" ? "Switch to dark theme" : "Switch to light theme"}
            >
              {theme === "light" ? (
                <Moon size={18} aria-hidden="true" />
              ) : (
                <Sun size={18} aria-hidden="true" />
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
              className={`rail-btn jelly-pressable ${settingsActive ? "rail-btn--active" : ""}`}
              style={settingsActive ? { background: "transparent", boxShadow: "none" } : undefined}
              onClick={() => onOpenSettings("general")}
              aria-label="Open Settings"
            >
              {settingsActive && <RailActivePill />}
              <Settings size={18} aria-hidden="true" style={{ position: "relative", zIndex: 1 }} />
            </button>
          </TooltipTrigger>
          <TooltipContent side="right">Settings (Ctrl+,)</TooltipContent>
        </Tooltip>
      </div>
    </nav>
  );
}
