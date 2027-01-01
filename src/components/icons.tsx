import {
  forwardRef,
  useEffect,
  useRef,
  type CSSProperties,
  type HTMLAttributes,
} from "react";
import {
  JellyAgent,
  JellyApproval,
  JellyArrowRight,
  JellyBell,
  JellyBolt,
  JellyBrain,
  JellyCheck,
  JellyChevron,
  JellyClock,
  JellyClose,
  JellyCommand,
  JellyConnect,
  JellyCopy,
  JellyEdit,
  JellyExpand,
  JellyExternalLink,
  JellyFile,
  JellyFolderOpen,
  JellyGrid,
  JellyInbox,
  JellyInfo,
  JellyKey,
  JellyKeyboard,
  JellyLaptop,
  JellyMinimize,
  JellyMonitor,
  JellyMoon,
  JellyMore,
  JellyPalette,
  JellyPlay,
  JellyPlus,
  JellyRadio,
  JellyRetry,
  JellyRows,
  JellySave,
  JellySearch,
  JellySend,
  JellyServer,
  JellySettings,
  JellyShieldAlert,
  JellyShuffle,
  JellySidebar,
  JellySliders,
  JellySpreadsheet,
  JellyStop,
  JellySun,
  JellyTerminal,
  JellyThread,
  JellyTrash,
  JellyUndo,
  JellyWarning,
  type JellyHandle,
  type JellyIcon,
} from "madeofjelly";

export type AppIconProps = Omit<
  HTMLAttributes<HTMLSpanElement>,
  "children" | "color"
> & {
  size?: number | string;
  strokeWidth?: number;
  color?: string;
  animate?: boolean;
  animateOnHover?: boolean;
};

interface JellyWrapperOptions {
  transform?: string;
  cutout?: boolean;
  extraClass?: string;
  defaultAnimateOnHover?: boolean;
}

const MONOCHROME_SENTINEL = "#010101";

function toNumericSize(size?: number | string, className?: string): number {
  if (size !== undefined) {
    return typeof size === "number" ? size : Number.parseFloat(size) || 16;
  }
  if (className) {
    const match = className.match(/\bsize-(\d+(?:\.\d+)?)\b/);
    if (match) {
      return Number.parseFloat(match[1]) * 4;
    }
  }
  return 16;
}

function makeJellyIcon(
  JellyComponent: JellyIcon,
  displayName: string,
  options: JellyWrapperOptions = {},
) {
  const {
    transform,
    cutout = true,
    extraClass,
    defaultAnimateOnHover = true,
  } = options;

  const Icon = forwardRef<HTMLSpanElement, AppIconProps>(function Icon(
    {
      size,
      strokeWidth: _strokeWidth,
      color,
      animate,
      animateOnHover = defaultAnimateOnHover,
      className,
      style,
      ...props
    },
    ref,
  ) {
    const jellyRef = useRef<JellyHandle | null>(null);
    const px = toNumericSize(size, className);
    const trigger =
      animate !== undefined
        ? "manual"
        : animateOnHover
          ? "hover"
          : "manual";

    useEffect(() => {
      if (animate === true) {
        jellyRef.current?.play();
      } else if (animate === false) {
        jellyRef.current?.reset();
      }
    }, [animate]);

    const classes = ["wisk-jelly-icon", extraClass, className]
      .filter(Boolean)
      .join(" ");

    const mergedStyle: CSSProperties = {
      width: px,
      height: px,
      ...(color && color !== "currentColor" ? { color } : undefined),
      ...(transform ? { transform } : undefined),
      ...style,
    };

    return (
      <span
        ref={ref}
        className={classes}
        style={mergedStyle}
        data-icon={displayName}
        {...props}
      >
        <JellyComponent
          ref={jellyRef}
          size={px}
          color={MONOCHROME_SENTINEL}
          endColor={MONOCHROME_SENTINEL}
          cutout={cutout}
          sound="off"
          trigger={trigger}
        />
      </span>
    );
  });

  Icon.displayName = displayName;
  return Icon;
}

export const AlertTriangle = makeJellyIcon(JellyWarning, "AlertTriangle");
export const ArrowDown = makeJellyIcon(JellyArrowRight, "ArrowDown", {
  transform: "rotate(90deg)",
});
export const ArrowUp = makeJellyIcon(JellyArrowRight, "ArrowUp", {
  transform: "rotate(-90deg)",
});
export const Bot = makeJellyIcon(JellyAgent, "Bot", {
  cutout: false,
  extraClass: "wisk-jelly-icon--agent",
});
export const Brain = makeJellyIcon(JellyBrain, "Brain");
export const Check = makeJellyIcon(JellyCheck, "Check");
export const CheckIcon = Check;
export const ChevronDown = makeJellyIcon(JellyChevron, "ChevronDown");
export const ChevronDownIcon = ChevronDown;
export const ChevronRight = makeJellyIcon(JellyChevron, "ChevronRight", {
  transform: "rotate(-90deg)",
});
export const ChevronRightIcon = ChevronRight;
export const ChevronUpIcon = makeJellyIcon(JellyChevron, "ChevronUpIcon", {
  transform: "rotate(180deg)",
});
export const CircleIcon = makeJellyIcon(JellyRadio, "CircleIcon", {
  defaultAnimateOnHover: false,
});
export const Clock = makeJellyIcon(JellyClock, "Clock");
export const Command = makeJellyIcon(JellyCommand, "Command");
export const Copy = makeJellyIcon(JellyCopy, "Copy");
export const Dice = makeJellyIcon(JellyShuffle, "Dice");
export const ExternalLink = makeJellyIcon(JellyExternalLink, "ExternalLink");
export const FileEdit = makeJellyIcon(JellyEdit, "FileEdit");
export const FileSpreadsheet = makeJellyIcon(JellySpreadsheet, "FileSpreadsheet");
export const FileText = makeJellyIcon(JellyFile, "FileText");
export const FolderOpen = makeJellyIcon(JellyFolderOpen, "FolderOpen");
export const Inbox = makeJellyIcon(JellyInbox, "Inbox");
export const Info = makeJellyIcon(JellyInfo, "Info", {
  defaultAnimateOnHover: false,
});
export const KeyRound = makeJellyIcon(JellyKey, "KeyRound");
export const Laptop = makeJellyIcon(JellyLaptop, "Laptop");
export const Maximize = makeJellyIcon(JellyExpand, "Maximize");
export const Minimize = makeJellyIcon(JellyMinimize, "Minimize");
export const MessageSquare = makeJellyIcon(JellyThread, "MessageSquare");
export const Moon = makeJellyIcon(JellyMoon, "Moon");
export const MoreHorizontal = makeJellyIcon(JellyMore, "MoreHorizontal");
export const PanelLeft = makeJellyIcon(JellySidebar, "PanelLeft");
export const PanelRight = makeJellyIcon(JellySidebar, "PanelRight", {
  transform: "scaleX(-1)",
});
export const PencilEdit = makeJellyIcon(JellyEdit, "PencilEdit");
export const Play = makeJellyIcon(JellyPlay, "Play");
export const Plug = makeJellyIcon(JellyConnect, "Plug");
export const Plus = makeJellyIcon(JellyPlus, "Plus");
export const Power = makeJellyIcon(JellyBolt, "Power");
export const RefreshCw = makeJellyIcon(JellyRetry, "RefreshCw");
export const RotateCcw = makeJellyIcon(JellyUndo, "RotateCcw");
export const Save = makeJellyIcon(JellySave, "Save");
export const Search = makeJellyIcon(JellySearch, "Search");
export const SearchIcon = Search;
export const Server = makeJellyIcon(JellyServer, "Server");
export const Settings = makeJellyIcon(JellySettings, "Settings");
export const ShieldAlert = makeJellyIcon(JellyShieldAlert, "ShieldAlert");
export const ShieldCheck = makeJellyIcon(JellyApproval, "ShieldCheck");
export const SlidersHorizontal = makeJellyIcon(JellySliders, "SlidersHorizontal");
export const Square = makeJellyIcon(JellyStop, "Square");
export const Sun = makeJellyIcon(JellySun, "Sun");
export const Terminal = makeJellyIcon(JellyTerminal, "Terminal");
export const Trash2 = makeJellyIcon(JellyTrash, "Trash2");
export const X = makeJellyIcon(JellyClose, "X");
export const XIcon = X;

// Unboxed monochrome Settings icons mapped directly to Made of Jelly
export const SolidTray = makeJellyIcon(JellyMonitor, "SolidTray");
export const SolidWindows = makeJellyIcon(JellyGrid, "SolidWindows");
export const SolidBell = makeJellyIcon(JellyBell, "SolidBell");
export const SolidSettings = makeJellyIcon(JellySettings, "SolidSettings");
export const SolidPalette = makeJellyIcon(JellyPalette, "SolidPalette");
export const SolidKeyboard = makeJellyIcon(JellyKeyboard, "SolidKeyboard");
export const SolidPlug = makeJellyIcon(JellyConnect, "SolidPlug");
export const SolidServer = makeJellyIcon(JellyServer, "SolidServer", {
  defaultAnimateOnHover: false,
});
export const SolidShield = makeJellyIcon(JellyApproval, "SolidShield");
export const SolidInfo = makeJellyIcon(JellyInfo, "SolidInfo", {
  defaultAnimateOnHover: false,
});
export const SolidSend = makeJellyIcon(JellySend, "SolidSend");
export const SolidPanelRight = makeJellyIcon(JellySidebar, "SolidPanelRight", {
  transform: "scaleX(-1)",
});
export const SolidBot = makeJellyIcon(JellyAgent, "SolidBot", {
  cutout: false,
  extraClass: "wisk-jelly-icon--agent",
});
export const SolidKey = makeJellyIcon(JellyKey, "SolidKey");
export const SolidSun = makeJellyIcon(JellySun, "SolidSun");
export const SolidMoon = makeJellyIcon(JellyMoon, "SolidMoon");
export const SolidMessage = makeJellyIcon(JellyThread, "SolidMessage");
export const SolidDensity = makeJellyIcon(JellyRows, "SolidDensity");
