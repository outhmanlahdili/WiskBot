import { Moon, PanelRight, Plus, Sun } from "@/components/icons";
import type { BotSummary } from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { NAV_ITEMS, type SettingsSection } from "./SettingsModal";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";

interface CommandPaletteProps {
  open: boolean;
  bots: BotSummary[];
  selectedBotId: string | null;
  theme: "light" | "dark";
  onOpenChange: (open: boolean) => void;
  onSelectBot: (botId: string) => void;
  onOpenSettings: (section: SettingsSection) => void;
  onNewBot: () => void;
  onToggleInspector: () => void;
  onToggleTheme: () => void;
}

/** Ctrl+K quick switcher for bots, settings sections and common actions. */
export function CommandPalette({
  open,
  bots,
  selectedBotId,
  theme,
  onOpenChange,
  onSelectBot,
  onOpenSettings,
  onNewBot,
  onToggleInspector,
  onToggleTheme,
}: CommandPaletteProps) {
  function run(action: () => void) {
    onOpenChange(false);
    // Let the palette dialog release focus before opening another dialog.
    window.setTimeout(action, 0);
  }

  return (
    <CommandDialog
      open={open}
      onOpenChange={onOpenChange}
      title="Quick switcher"
      description="Jump to a bot, open a settings section, or run an action."
    >
      <CommandInput placeholder="Search bots, settings, actions..." />
      <CommandList>
        <CommandEmpty>No results found.</CommandEmpty>

        {bots.length > 0 && (
        <CommandGroup heading="Bots">
          {bots.map((bot) => (
            <CommandItem
              key={bot.id}
              className="jelly-snap jelly-pressable"
              value={`bot ${bot.name} ${bot.id} ${bot.role}`}
              onSelect={() => run(() => onSelectBot(bot.id))}
            >
              <BotAvatar
                avatarId={bot.avatar_id}
                name={bot.name}
                size="sm"
                animated={false}
                decorative
              />
              <span>{bot.name}</span>
              <span className="text-muted-foreground truncate text-xs">{bot.role}</span>
              {bot.id === selectedBotId && (
                <CommandShortcut className="jx-mono jx-tabular">Current</CommandShortcut>
              )}
            </CommandItem>
          ))}
        </CommandGroup>
        )}

        {bots.length > 0 && <CommandSeparator />}

        <CommandGroup heading="Actions">
          <CommandItem
            className="jelly-snap jelly-pressable"
            value="action new bot create"
            onSelect={() => run(onNewBot)}
          >
            <Plus />
            <span>New bot</span>
            <CommandShortcut className="jx-mono jx-tabular">Ctrl N</CommandShortcut>
          </CommandItem>
          <CommandItem
            className="jelly-snap jelly-pressable"
            value="action toggle inspector details files routines"
            onSelect={() => run(onToggleInspector)}
          >
            <PanelRight />
            <span>Toggle inspector</span>
            <CommandShortcut className="jx-mono jx-tabular">Ctrl \</CommandShortcut>
          </CommandItem>
          <CommandItem
            className="jelly-snap jelly-pressable"
            value="action toggle theme dark light"
            onSelect={() => run(onToggleTheme)}
          >
            {theme === "dark" ? <Sun /> : <Moon />}
            <span>Switch to {theme === "dark" ? "light" : "dark"} theme</span>
          </CommandItem>
        </CommandGroup>

        <CommandSeparator />

        <CommandGroup heading="Settings">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            return (
              <CommandItem
                key={item.id}
                className="jelly-snap jelly-pressable"
                value={`settings ${item.label} ${item.keywords}`}
                onSelect={() => run(() => onOpenSettings(item.id))}
              >
                <Icon />
                <span>{item.label}</span>
              </CommandItem>
            );
          })}
        </CommandGroup>
      </CommandList>
    </CommandDialog>
  );
}
