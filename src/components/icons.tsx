import { useEffect, useRef, useState, type ComponentType, type ReactNode, type Ref, type RefObject, type SVGProps } from "react";
import { HugeiconsIcon, type IconSvgElement } from "@hugeicons/react";
import {
  ArrowUpRight01Icon,
  BrainIcon,
  CircleIcon as HugeCircleIcon,
  CommandIcon,
  Csv02Icon,
  DiceFaces05Icon,
  File02Icon,
  InboxIcon,
  InformationCircleIcon,
  LaptopIcon,
  ExpandIcon,
  ShrinkIcon,
  ServerStack01Icon,
  Shield01Icon,
  StopIcon,
} from "@hugeicons/core-free-icons";
import type { IconProps as AnimateUiIconProps } from "@animate-ui/react/icons";
import { Add01 } from "@/components/animate-ui/icons/hugeicons/add-01";
import { ArrowDown01 } from "@/components/animate-ui/icons/hugeicons/arrow-down-01";
import { ArrowDown02 } from "@/components/animate-ui/icons/hugeicons/arrow-down-02";
import { ArrowRight01 } from "@/components/animate-ui/icons/hugeicons/arrow-right-01";
import { ArrowUp01 } from "@/components/animate-ui/icons/hugeicons/arrow-up-01";
import { ArrowUp02 } from "@/components/animate-ui/icons/hugeicons/arrow-up-02";
import { Bot as AnimatedBot } from "@/components/animate-ui/icons/hugeicons/bot";
import { Cancel01 } from "@/components/animate-ui/icons/hugeicons/cancel-01";
import { Check as AnimatedCheck } from "@/components/animate-ui/icons/hugeicons/check";
import { Clock01 } from "@/components/animate-ui/icons/hugeicons/clock-01";
import { ComputerTerminal01 } from "@/components/animate-ui/icons/hugeicons/computer-terminal-01";
import { Copy01 } from "@/components/animate-ui/icons/hugeicons/copy-01";
import { Delete02 } from "@/components/animate-ui/icons/hugeicons/delete-02";
import { FolderOpen as AnimatedFolderOpen } from "@/components/animate-ui/icons/hugeicons/folder-open";
import { Key01 } from "@/components/animate-ui/icons/hugeicons/key-01";
import { Message01 } from "@/components/animate-ui/icons/hugeicons/message-01";
import { Moon02 } from "@/components/animate-ui/icons/hugeicons/moon-02";
import { MoreHorizontal as AnimatedMoreHorizontal } from "@/components/animate-ui/icons/hugeicons/more-horizontal";
import { PanelLeft as AnimatedPanelLeft } from "@/components/animate-ui/icons/hugeicons/panel-left";
import { PanelRight as AnimatedPanelRight } from "@/components/animate-ui/icons/hugeicons/panel-right";
import { PencilEdit02 } from "@/components/animate-ui/icons/hugeicons/pencil-edit-02";
import { Play as AnimatedPlay } from "@/components/animate-ui/icons/hugeicons/play";
import { PlugZap } from "@/components/animate-ui/icons/hugeicons/plug-zap";
import { Power as AnimatedPower } from "@/components/animate-ui/icons/hugeicons/power";
import { PreferenceHorizontal } from "@/components/animate-ui/icons/hugeicons/preference-horizontal";
import { Refresh } from "@/components/animate-ui/icons/hugeicons/refresh";
import { RotateCcw as AnimatedRotateCcw } from "@/components/animate-ui/icons/hugeicons/rotate-ccw";
import { Save as AnimatedSave } from "@/components/animate-ui/icons/hugeicons/save";
import { Search01 } from "@/components/animate-ui/icons/hugeicons/search-01";
import { Settings02 } from "@/components/animate-ui/icons/hugeicons/settings-02";
import { ShieldCheck as AnimatedShieldCheck } from "@/components/animate-ui/icons/hugeicons/shield-check";
import { Sun03 } from "@/components/animate-ui/icons/hugeicons/sun-03";
import { TriangleAlert } from "@/components/animate-ui/icons/hugeicons/triangle-alert";

export type AppIconProps = Omit<
  SVGProps<SVGSVGElement>,
  "ref" | "onAnimationStart" | "onDragStart" | "onDragEnd" | "onDrag"
> & {
  size?: number | string;
  strokeWidth?: number;
  color?: string;
  animate?: boolean;
  animateOnHover?: boolean;
};

type FallbackMotionKind = "nudge" | "tilt" | "pulse";

const INTERACTIVE_HOST_SELECTOR =
  'button, a, [role="button"], [role="tab"], [role="menuitem"], [role="option"], [data-slot="dropdown-menu-item"], [data-slot="select-item"]';

function toNumericSize(size: number | string): number {
  return typeof size === "number" ? size : Number.parseFloat(size) || 16;
}

/**
 * Tracks hover on the nearest interactive parent (buttons/tabs/menu items often set
 * `[&_svg]:pointer-events-none`), falling back to the SVG element itself.
 */
function useInteractiveHover(svgRef: RefObject<SVGSVGElement | null>, enabled: boolean): boolean {
  const [hovered, setHovered] = useState(false);

  useEffect(() => {
    if (!enabled) {
      setHovered(false);
      return;
    }
    const svg = svgRef.current;
    if (!svg) return;
    const host = svg.closest(INTERACTIVE_HOST_SELECTOR) ?? svg;
    const onEnter = () => setHovered(true);
    const onLeave = () => setHovered(false);
    host.addEventListener("mouseenter", onEnter);
    host.addEventListener("mouseleave", onLeave);
    return () => {
      host.removeEventListener("mouseenter", onEnter);
      host.removeEventListener("mouseleave", onLeave);
    };
  }, [svgRef, enabled]);

  return hovered;
}

function makeAnimatedIcon<T extends string>(
  AnimatedComponent: ComponentType<AnimateUiIconProps<T> & { ref?: Ref<SVGSVGElement> }>,
  displayName: string,
) {
  function Icon({
    size = 16,
    strokeWidth = 1.5,
    color = "currentColor",
    animate,
    animateOnHover = true,
    style,
    ...props
  }: AppIconProps) {
    const svgRef = useRef<SVGSVGElement | null>(null);
    const hovered = useInteractiveHover(svgRef, animateOnHover && animate === undefined);
    const resolvedColor = color === "currentColor" ? undefined : color;

    return (
      <AnimatedComponent
        ref={svgRef}
        size={toNumericSize(size)}
        strokeWidth={strokeWidth}
        style={resolvedColor ? { color: resolvedColor, ...style } : style}
        animate={animate ?? (animateOnHover ? hovered : false)}
        {...(props as Omit<AnimateUiIconProps<T>, "size" | "strokeWidth" | "animate" | "style" | "ref">)}
      />
    );
  }
  Icon.displayName = displayName;
  return Icon;
}

function makeFallbackIcon(
  icon: IconSvgElement,
  displayName: string,
  motionKind: FallbackMotionKind = "nudge",
  defaultAnimateOnHover = true,
) {
  function Icon({
    size = 16,
    strokeWidth = 1.5,
    color = "currentColor",
    animate,
    animateOnHover = defaultAnimateOnHover,
    className,
    ...props
  }: AppIconProps) {
    const svgRef = useRef<SVGSVGElement | null>(null);
    const hovered = useInteractiveHover(svgRef, animateOnHover && animate === undefined);
    const active = animate ?? (animateOnHover ? hovered : false);

    return (
      <HugeiconsIcon
        ref={svgRef}
        icon={icon}
        size={size}
        strokeWidth={strokeWidth}
        color={color}
        data-icon-hover={active ? motionKind : undefined}
        className={className ? `wisk-icon-motion ${className}` : "wisk-icon-motion"}
        {...props}
      />
    );
  }
  Icon.displayName = displayName;
  return Icon;
}

export const AlertTriangle = makeAnimatedIcon(TriangleAlert, "AlertTriangle");
export const ArrowDown = makeAnimatedIcon(ArrowDown02, "ArrowDown");
export const ArrowUp = makeAnimatedIcon(ArrowUp02, "ArrowUp");
export const Bot = makeAnimatedIcon(AnimatedBot, "Bot");
export const Brain = makeFallbackIcon(BrainIcon, "Brain", "pulse");
export const Check = makeAnimatedIcon(AnimatedCheck, "Check");
export const CheckIcon = Check;
export const ChevronDown = makeAnimatedIcon(ArrowDown01, "ChevronDown");
export const ChevronDownIcon = ChevronDown;
export const ChevronRight = makeAnimatedIcon(ArrowRight01, "ChevronRight");
export const ChevronRightIcon = ChevronRight;
export const ChevronUpIcon = makeAnimatedIcon(ArrowUp01, "ChevronUpIcon");
export const CircleIcon = makeFallbackIcon(HugeCircleIcon, "CircleIcon", "pulse", false);
export const Clock = makeAnimatedIcon(Clock01, "Clock");
export const Command = makeFallbackIcon(CommandIcon, "Command", "nudge");
export const Copy = makeAnimatedIcon(Copy01, "Copy");
export const Dice = makeFallbackIcon(DiceFaces05Icon, "Dice", "tilt");
export const ExternalLink = makeFallbackIcon(ArrowUpRight01Icon, "ExternalLink", "nudge");
export const FileEdit = makeAnimatedIcon(PencilEdit02, "FileEdit");
export const FileSpreadsheet = makeFallbackIcon(Csv02Icon, "FileSpreadsheet", "nudge");
export const FileText = makeFallbackIcon(File02Icon, "FileText", "nudge");
export const FolderOpen = makeAnimatedIcon(AnimatedFolderOpen, "FolderOpen");
export const Inbox = makeFallbackIcon(InboxIcon, "Inbox", "nudge");
export const Info = makeFallbackIcon(InformationCircleIcon, "Info", "pulse", false);
export const KeyRound = makeAnimatedIcon(Key01, "KeyRound");
export const Laptop = makeFallbackIcon(LaptopIcon, "Laptop", "nudge");
export const Maximize = makeFallbackIcon(ExpandIcon, "Maximize", "pulse");
export const Minimize = makeFallbackIcon(ShrinkIcon, "Minimize", "pulse");
export const MessageSquare = makeAnimatedIcon(Message01, "MessageSquare");
export const Moon = makeAnimatedIcon(Moon02, "Moon");
export const MoreHorizontal = makeAnimatedIcon(AnimatedMoreHorizontal, "MoreHorizontal");
export const PanelLeft = makeAnimatedIcon(AnimatedPanelLeft, "PanelLeft");
export const PanelRight = makeAnimatedIcon(AnimatedPanelRight, "PanelRight");
export const PencilEdit = makeAnimatedIcon(PencilEdit02, "PencilEdit");
export const Play = makeAnimatedIcon(AnimatedPlay, "Play");
export const Plug = makeAnimatedIcon(PlugZap, "Plug");
export const Plus = makeAnimatedIcon(Add01, "Plus");
export const Power = makeAnimatedIcon(AnimatedPower, "Power");
export const RefreshCw = makeAnimatedIcon(Refresh, "RefreshCw");
export const RotateCcw = makeAnimatedIcon(AnimatedRotateCcw, "RotateCcw");
export const Save = makeAnimatedIcon(AnimatedSave, "Save");
export const Search = makeAnimatedIcon(Search01, "Search");
export const SearchIcon = Search;
export const Server = makeFallbackIcon(ServerStack01Icon, "Server", "pulse");
export const Settings = makeAnimatedIcon(Settings02, "Settings");
export const ShieldAlert = makeFallbackIcon(Shield01Icon, "ShieldAlert", "tilt");
export const ShieldCheck = makeAnimatedIcon(AnimatedShieldCheck, "ShieldCheck");
export const SlidersHorizontal = makeAnimatedIcon(PreferenceHorizontal, "SlidersHorizontal");
export const Square = makeFallbackIcon(StopIcon, "Square", "pulse");
export const Sun = makeAnimatedIcon(Sun03, "Sun");
export const Terminal = makeAnimatedIcon(ComputerTerminal01, "Terminal");
export const Trash2 = makeAnimatedIcon(Delete02, "Trash2");
export const X = makeAnimatedIcon(Cancel01, "X");
export const XIcon = X;

function makeSolidIcon(
  paths: () => ReactNode,
  displayName: string,
  motionKind: FallbackMotionKind = "nudge",
  defaultAnimateOnHover = true,
) {
  function Icon({
    size = 16,
    strokeWidth: _strokeWidth,
    color = "currentColor",
    animate,
    animateOnHover = defaultAnimateOnHover,
    className,
    style,
    ...props
  }: AppIconProps) {
    const svgRef = useRef<SVGSVGElement | null>(null);
    const hovered = useInteractiveHover(svgRef, animateOnHover && animate === undefined);
    const active = animate ?? (animateOnHover ? hovered : false);

    return (
      <svg
        ref={svgRef}
        viewBox="0 0 24 24"
        width={size}
        height={size}
        fill={color}
        data-icon-hover={active ? motionKind : undefined}
        className={className ? `wisk-icon-motion ${className}` : "wisk-icon-motion"}
        style={style}
        {...props}
      >
        {paths()}
      </svg>
    );
  }
  Icon.displayName = displayName;
  return Icon;
}

export const SolidTray = makeSolidIcon(
  () => <path fillRule="evenodd" d="M5 4h14a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3Zm0 2a1 1 0 0 0-1 1v7h16V7a1 1 0 0 0-1-1Zm11 10a1 1 0 0 0 0 2h2a1 1 0 0 0 0-2Z" />,
  "SolidTray",
);

export const SolidWindows = makeSolidIcon(
  () => <path fillRule="evenodd" d="M3 3h8v8H3zm10 0h8v8h-8zM3 13h8v8H3zm10 0h8v8h-8z" />,
  "SolidWindows",
);

export const SolidBell = makeSolidIcon(
  () => <path fillRule="evenodd" d="M10.5 3a1.5 1.5 0 0 1 3 0v.4A7 7 0 0 1 19 10v2l1.8 3a2 2 0 0 1-1.8 3H5a2 2 0 0 1-1.8-3L5 12v-2a7 7 0 0 1 5.5-6.6zM9 19.5h6a3.1 3.1 0 0 1-6 0Z" />,
  "SolidBell",
);

export const SolidSettings = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M11.29 1.95Q12.00 1.90 12.71 1.95Q13.42 2.00 13.63 3.42Q13.84 4.83 14.80 5.23Q15.77 5.63 16.92 4.78Q18.06 3.92 18.60 4.39Q19.14 4.86 19.61 5.40Q20.08 5.94 19.22 7.08Q18.37 8.23 18.77 9.20Q19.17 10.16 20.58 10.37Q22.00 10.58 22.05 11.29Q22.10 12.00 22.05 12.71Q22.00 13.42 20.58 13.63Q19.17 13.84 18.77 14.80Q18.37 15.77 19.22 16.92Q20.08 18.06 19.61 18.60Q19.14 19.14 18.60 19.61Q18.06 20.08 16.92 19.22Q15.77 18.37 14.80 18.77Q13.84 19.17 13.63 20.58Q13.42 22.00 12.71 22.05Q12.00 22.10 11.29 22.05Q10.58 22.00 10.37 20.58Q10.16 19.17 9.20 18.77Q8.23 18.37 7.08 19.22Q5.94 20.08 5.40 19.61Q4.86 19.14 4.39 18.60Q3.92 18.06 4.78 16.92Q5.63 15.77 5.23 14.80Q4.83 13.84 3.42 13.63Q2.00 13.42 1.95 12.71Q1.90 12.00 1.95 11.29Q2.00 10.58 3.42 10.37Q4.83 10.16 5.23 9.20Q5.63 8.23 4.78 7.08Q3.92 5.94 4.39 5.40Q4.86 4.86 5.40 4.39Q5.94 3.92 7.08 4.78Q8.23 5.63 9.20 5.23Q10.16 4.83 10.37 3.42Q10.58 2.00 11.29 1.95ZM12 8.6a3.4 3.4 0 1 0 0 6.8 3.4 3.4 0 0 0 0-6.8Z"
    />
  ),
  "SolidSettings",
  "tilt",
);

export const SolidPalette = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M12 2.2C6.59 2.2 2.2 6.59 2.2 12c0 5.41 4.39 9.8 9.8 9.8 1.56 0 2.75-1.15 2.75-2.55 0-.62-.24-1.18-.62-1.63-.31-.36-.46-.73-.46-1.12 0-.9.73-1.6 1.68-1.6h1.95c2.48 0 4.5-1.92 4.5-4.35C21.8 5.88 17.4 2.2 12 2.2ZM7.1 10.7a1.55 1.55 0 1 0 0 3.1 1.55 1.55 0 0 0 0-3.1Zm2.35-4.3a1.55 1.55 0 1 0 0 3.1 1.55 1.55 0 0 0 0-3.1Zm5.1 0a1.55 1.55 0 1 0 0 3.1 1.55 1.55 0 0 0 0-3.1Zm2.45 4.05a1.55 1.55 0 1 0 0 3.1 1.55 1.55 0 0 0 0-3.1Z"
    />
  ),
  "SolidPalette",
  "tilt",
);

export const SolidKeyboard = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M5.2 5C3.43 5 2 6.43 2 8.2v7.6C2 17.57 3.43 19 5.2 19h13.6c1.77 0 3.2-1.43 3.2-3.2V8.2C22 6.43 20.57 5 18.8 5H5.2ZM6.2 8.6a1.1 1.1 0 1 0 0 2.2h.3a1.1 1.1 0 1 0 0-2.2h-.3Zm3.7 0a1.1 1.1 0 1 0 0 2.2h.3a1.1 1.1 0 1 0 0-2.2h-.3Zm3.7 0a1.1 1.1 0 1 0 0 2.2h.3a1.1 1.1 0 1 0 0-2.2h-.3Zm3.7 0a1.1 1.1 0 1 0 0 2.2h.3a1.1 1.1 0 1 0 0-2.2h-.3ZM7.6 13.6a1.1 1.1 0 1 0 0 2.2h8.8a1.1 1.1 0 1 0 0-2.2H7.6Z"
    />
  ),
  "SolidKeyboard",
  "nudge",
);

export const SolidPlug = makeSolidIcon(
  () => (
    <path d="M9.1 2.2a1.2 1.2 0 0 1 1.2 1.2v3.3h3.4V3.4a1.2 1.2 0 1 1 2.4 0v3.3h1.35a1.55 1.55 0 0 1 0 3.1h-.45v2.45a5 5 0 0 1-3.8 4.85v3.5a1.2 1.2 0 1 1-2.4 0v-3.5a5 5 0 0 1-3.8-4.85V9.8h-.45a1.55 1.55 0 0 1 0-3.1H7.9V3.4a1.2 1.2 0 0 1 1.2-1.2Z" />
  ),
  "SolidPlug",
  "tilt",
);

export const SolidServer = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M5.2 3.2A2.9 2.9 0 0 0 2.3 6.1v2.2a2.9 2.9 0 0 0 2.9 2.9h13.6a2.9 2.9 0 0 0 2.9-2.9V6.1a2.9 2.9 0 0 0-2.9-2.9H5.2ZM7 5.95a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5Zm4.1.25a1 1 0 1 0 0 2h6.2a1 1 0 1 0 0-2h-6.2ZM5.2 12.8a2.9 2.9 0 0 0-2.9 2.9v2.2a2.9 2.9 0 0 0 2.9 2.9h13.6a2.9 2.9 0 0 0 2.9-2.9v-2.2a2.9 2.9 0 0 0-2.9-2.9H5.2ZM7 15.55a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5Zm4.1.25a1 1 0 1 0 0 2h6.2a1 1 0 1 0 0-2h-6.2Z"
    />
  ),
  "SolidServer",
  "pulse",
  false,
);

export const SolidShield = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M12.78 2.24a1.85 1.85 0 0 0-1.56 0L4.45 5.4A2.2 2.2 0 0 0 3.2 7.38v4.37c0 4.97 3.35 8.58 7.82 10.01a3.2 3.2 0 0 0 1.96 0c4.47-1.43 7.82-5.04 7.82-10.01V7.38A2.2 2.2 0 0 0 19.55 5.4l-6.77-3.16Zm3.44 7.98a1 1 0 0 0-1.44-1.39l-3.7 3.84-1.85-1.85a1 1 0 1 0-1.42 1.41l2.58 2.58a1 1 0 0 0 1.44-.01l4.39-4.58Z"
    />
  ),
  "SolidShield",
  "tilt",
);

export const SolidInfo = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M12 2.2a9.8 9.8 0 1 0 0 19.6 9.8 9.8 0 0 0 0-19.6ZM12 6.8a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5Zm-1.05 4.35a1.05 1.05 0 0 1 2.1 0v4.95a1.05 1.05 0 0 1-2.1 0v-4.95Z"
    />
  ),
  "SolidInfo",
  "pulse",
  false,
);

export const SolidSend = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M21.02 2.98a1.65 1.65 0 0 0-1.76-.36L3.63 8.48c-1.5.56-1.48 2.7.04 3.22l5.86 2.02a1.1 1.1 0 0 1 .68.68l2.02 5.86c.52 1.52 2.66 1.54 3.22.04l5.86-15.63c.23-.61.08-1.3-.29-1.69Zm-4.94 6.13a.85.85 0 0 0-1.2-1.2l-3.7 3.7a.85.85 0 1 0 1.2 1.2l3.7-3.7Z"
    />
  ),
  "SolidSend",
  "nudge",
);

export const SolidPanelRight = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M5.4 3.5A3.4 3.4 0 0 0 2 6.9v10.2a3.4 3.4 0 0 0 3.4 3.4h13.2a3.4 3.4 0 0 0 3.4-3.4V6.9a3.4 3.4 0 0 0-3.4-3.4H5.4Zm0 2.1h7.9a.7.7 0 0 1 .7.7v11.4a.7.7 0 0 1-.7.7H5.4a1.3 1.3 0 0 1-1.3-1.3V6.9a1.3 1.3 0 0 1 1.3-1.3Z"
    />
  ),
  "SolidPanelRight",
  "nudge",
);

export const SolidBot = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M12 2.3a1.25 1.25 0 0 1 1.25 1.25V6h2.95A4.8 4.8 0 0 1 21 10.8v4.4a4.8 4.8 0 0 1-4.8 4.8H7.8A4.8 4.8 0 0 1 3 15.2v-4.4A4.8 4.8 0 0 1 7.8 6h2.95V3.55A1.25 1.25 0 0 1 12 2.3Zm-2.6 8.95a1.25 1.25 0 0 0-1.25 1.25v1.5a1.25 1.25 0 1 0 2.5 0v-1.5a1.25 1.25 0 0 0-1.25-1.25Zm5.2 0a1.25 1.25 0 0 0-1.25 1.25v1.5a1.25 1.25 0 1 0 2.5 0v-1.5a1.25 1.25 0 0 0-1.25-1.25Z"
    />
  ),
  "SolidBot",
  "nudge",
);

export const SolidKey = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M8.5 6.4a5.6 5.6 0 1 0 5.36 7.2h1.64l.85.85a1.3 1.3 0 0 0 1.84 0l.46-.46.66.66a1.3 1.3 0 0 0 1.84 0l.6-.6a1.3 1.3 0 0 0 .38-.92v-.92c0-.94-.76-1.7-1.7-1.7h-6.57A5.6 5.6 0 0 0 8.5 6.4Zm-1 3.7a1.9 1.9 0 1 0 0 3.8 1.9 1.9 0 0 0 0-3.8Z"
    />
  ),
  "SolidKey",
  "tilt",
);

export const SolidSun = makeSolidIcon(
  () => (
    <path d="M12 1.7a1.2 1.2 0 0 1 1.2 1.2v1.25a1.2 1.2 0 1 1-2.4 0V2.9A1.2 1.2 0 0 1 12 1.7Zm0 16.95a1.2 1.2 0 0 1 1.2 1.2v1.25a1.2 1.2 0 1 1-2.4 0v-1.25a1.2 1.2 0 0 1 1.2-1.2ZM1.7 12a1.2 1.2 0 0 1 1.2-1.2h1.25a1.2 1.2 0 1 1 0 2.4H2.9A1.2 1.2 0 0 1 1.7 12Zm16.95 0a1.2 1.2 0 0 1 1.2-1.2h1.25a1.2 1.2 0 1 1 0 2.4h-1.25a1.2 1.2 0 0 1-1.2-1.2ZM4.72 4.72a1.2 1.2 0 0 1 1.7 0l.88.88a1.2 1.2 0 1 1-1.7 1.7l-.88-.88a1.2 1.2 0 0 1 0-1.7Zm11.98 11.98a1.2 1.2 0 0 1 1.7 0l.88.88a1.2 1.2 0 1 1-1.7 1.7l-.88-.88a1.2 1.2 0 0 1 0-1.7ZM19.28 4.72a1.2 1.2 0 0 1 0 1.7l-.88.88a1.2 1.2 0 1 1-1.7-1.7l.88-.88a1.2 1.2 0 0 1 1.7 0ZM7.3 16.7a1.2 1.2 0 0 1 0 1.7l-.88.88a1.2 1.2 0 1 1-1.7-1.7l.88-.88a1.2 1.2 0 0 1 1.7 0ZM12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10Z" />
  ),
  "SolidSun",
  "tilt",
);

export const SolidMoon = makeSolidIcon(
  () => (
    <path d="M12.35 2.4a1 1 0 0 1 .93 1.46A7.1 7.1 0 0 0 20.14 14a1 1 0 0 1 1.09 1.46 9.65 9.65 0 1 1-8.88-13.06Z" />
  ),
  "SolidMoon",
  "tilt",
);

export const SolidMessage = makeSolidIcon(
  () => (
    <path
      fillRule="evenodd"
      clipRule="evenodd"
      d="M6.2 3.4A3.8 3.8 0 0 0 2.4 7.2v6.6a3.8 3.8 0 0 0 3.8 3.8h.5v2.35c0 1.05 1.24 1.6 2.02.9l3.52-3.25h5.56a3.8 3.8 0 0 0 3.8-3.8V7.2a3.8 3.8 0 0 0-3.8-3.8H6.2ZM7.4 8.2a1 1 0 1 0 0 2h9.2a1 1 0 1 0 0-2H7.4Zm0 3.6a1 1 0 1 0 0 2h5.8a1 1 0 1 0 0-2H7.4Z"
    />
  ),
  "SolidMessage",
  "nudge",
);

export const SolidDensity = makeSolidIcon(
  () => (
    <path d="M4.5 5a1.5 1.5 0 0 1 1.5-1.5h12a1.5 1.5 0 0 1 0 3H6A1.5 1.5 0 0 1 4.5 5ZM3 12a1.5 1.5 0 0 1 1.5-1.5h15a1.5 1.5 0 0 1 0 3h-15A1.5 1.5 0 0 1 3 12Zm3 5.5a1.5 1.5 0 0 0 0 3h9a1.5 1.5 0 0 0 0-3H6Z" />
  ),
  "SolidDensity",
  "nudge",
);
