import { HugeiconsIcon, type HugeiconsIconProps, type IconSvgElement } from "@hugeicons/react";
import {
  Add01Icon,
  Alert02Icon,
  ArrowDown01Icon,
  ArrowDown02Icon,
  ArrowRight01Icon,
  ArrowUp01Icon,
  ArrowUp02Icon,
  BotIcon,
  BrainIcon,
  Cancel01Icon,
  CircleIcon as HugeCircleIcon,
  Clock01Icon,
  CommandIcon,
  ComputerTerminal01Icon,
  Copy01Icon,
  Csv02Icon,
  Delete02Icon,
  DiceFaces05Icon,
  File02Icon,
  FloppyDiskIcon,
  FolderOpenIcon,
  InboxIcon,
  Key01Icon,
  KeyboardIcon,
  LaptopIcon,
  Message01Icon,
  Moon02Icon,
  MoreHorizontalIcon,
  PencilEdit02Icon,
  PlayIcon,
  Plug01Icon,
  PreferenceHorizontalIcon,
  RefreshIcon,
  Search01Icon,
  SecurityCheckIcon,
  ServerStack01Icon,
  Settings02Icon,
  Shield01Icon,
  ShutDownIcon,
  SidebarLeftIcon,
  SidebarRightIcon,
  StopIcon,
  Sun03Icon,
  Tick02Icon,
  UndoIcon,
} from "@hugeicons/core-free-icons";

export type AppIconProps = Omit<HugeiconsIconProps, "icon">;

function makeIcon(icon: IconSvgElement, displayName: string) {
  function Icon({ size = 16, strokeWidth = 1.5, color = "currentColor", ...props }: AppIconProps) {
    return (
      <HugeiconsIcon
        icon={icon}
        size={size}
        strokeWidth={strokeWidth}
        color={color}
        {...props}
      />
    );
  }
  Icon.displayName = displayName;
  return Icon;
}

export const AlertTriangle = makeIcon(Alert02Icon, "AlertTriangle");
export const ArrowDown = makeIcon(ArrowDown02Icon, "ArrowDown");
export const ArrowUp = makeIcon(ArrowUp02Icon, "ArrowUp");
export const Bot = makeIcon(BotIcon, "Bot");
export const Brain = makeIcon(BrainIcon, "Brain");
export const Check = makeIcon(Tick02Icon, "Check");
export const CheckIcon = Check;
export const ChevronDown = makeIcon(ArrowDown01Icon, "ChevronDown");
export const ChevronDownIcon = ChevronDown;
export const ChevronRight = makeIcon(ArrowRight01Icon, "ChevronRight");
export const ChevronRightIcon = ChevronRight;
export const ChevronUpIcon = makeIcon(ArrowUp01Icon, "ChevronUpIcon");
export const CircleIcon = makeIcon(HugeCircleIcon, "CircleIcon");
export const Clock = makeIcon(Clock01Icon, "Clock");
export const Command = makeIcon(CommandIcon, "Command");
export const Copy = makeIcon(Copy01Icon, "Copy");
export const Dice = makeIcon(DiceFaces05Icon, "Dice");
export const FileEdit = makeIcon(PencilEdit02Icon, "FileEdit");
export const FileSpreadsheet = makeIcon(Csv02Icon, "FileSpreadsheet");
export const FileText = makeIcon(File02Icon, "FileText");
export const FolderOpen = makeIcon(FolderOpenIcon, "FolderOpen");
export const Inbox = makeIcon(InboxIcon, "Inbox");
export const KeyRound = makeIcon(Key01Icon, "KeyRound");
export const Keyboard = makeIcon(KeyboardIcon, "Keyboard");
export const Laptop = makeIcon(LaptopIcon, "Laptop");
export const MessageSquare = makeIcon(Message01Icon, "MessageSquare");
export const Moon = makeIcon(Moon02Icon, "Moon");
export const MoreHorizontal = makeIcon(MoreHorizontalIcon, "MoreHorizontal");
export const PanelLeft = makeIcon(SidebarLeftIcon, "PanelLeft");
export const PanelRight = makeIcon(SidebarRightIcon, "PanelRight");
export const PencilEdit = makeIcon(PencilEdit02Icon, "PencilEdit");
export const Play = makeIcon(PlayIcon, "Play");
export const Plug = makeIcon(Plug01Icon, "Plug");
export const Plus = makeIcon(Add01Icon, "Plus");
export const Power = makeIcon(ShutDownIcon, "Power");
export const RefreshCw = makeIcon(RefreshIcon, "RefreshCw");
export const RotateCcw = makeIcon(UndoIcon, "RotateCcw");
export const Save = makeIcon(FloppyDiskIcon, "Save");
export const Search = makeIcon(Search01Icon, "Search");
export const SearchIcon = Search;
export const Server = makeIcon(ServerStack01Icon, "Server");
export const Settings = makeIcon(Settings02Icon, "Settings");
export const ShieldAlert = makeIcon(Shield01Icon, "ShieldAlert");
export const ShieldCheck = makeIcon(SecurityCheckIcon, "ShieldCheck");
export const SlidersHorizontal = makeIcon(PreferenceHorizontalIcon, "SlidersHorizontal");
export const Square = makeIcon(StopIcon, "Square");
export const Sun = makeIcon(Sun03Icon, "Sun");
export const Terminal = makeIcon(ComputerTerminal01Icon, "Terminal");
export const Trash2 = makeIcon(Delete02Icon, "Trash2");
export const X = makeIcon(Cancel01Icon, "X");
export const XIcon = X;
