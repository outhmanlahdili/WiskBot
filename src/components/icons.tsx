import { useEffect, useRef, useState, type ComponentType, type Ref, type RefObject, type SVGProps } from "react";
import { HugeiconsIcon, type IconSvgElement } from "@hugeicons/react";
import {
  BrainIcon,
  CircleIcon as HugeCircleIcon,
  CommandIcon,
  Csv02Icon,
  DiceFaces05Icon,
  File02Icon,
  InboxIcon,
  InformationCircleIcon,
  LaptopIcon,
  PaintBoardIcon,
  ParagraphSpacingIcon,
  SentIcon,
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
export const FileEdit = makeAnimatedIcon(PencilEdit02, "FileEdit");
export const FileSpreadsheet = makeFallbackIcon(Csv02Icon, "FileSpreadsheet", "nudge");
export const FileText = makeFallbackIcon(File02Icon, "FileText", "nudge");
export const FolderOpen = makeAnimatedIcon(AnimatedFolderOpen, "FolderOpen");
export const Inbox = makeFallbackIcon(InboxIcon, "Inbox", "nudge");
export const Info = makeFallbackIcon(InformationCircleIcon, "Info", "pulse", false);
export const KeyRound = makeAnimatedIcon(Key01, "KeyRound");
export const Laptop = makeFallbackIcon(LaptopIcon, "Laptop", "nudge");
export const MessageSquare = makeAnimatedIcon(Message01, "MessageSquare");
export const Moon = makeAnimatedIcon(Moon02, "Moon");
export const MoreHorizontal = makeAnimatedIcon(AnimatedMoreHorizontal, "MoreHorizontal");
export const PaintBoard = makeFallbackIcon(PaintBoardIcon, "PaintBoard", "tilt");
export const PanelLeft = makeAnimatedIcon(AnimatedPanelLeft, "PanelLeft");
export const PanelRight = makeAnimatedIcon(AnimatedPanelRight, "PanelRight");
export const ParagraphSpacing = makeFallbackIcon(ParagraphSpacingIcon, "ParagraphSpacing", "nudge");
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
export const Sent = makeFallbackIcon(SentIcon, "Sent", "nudge");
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
