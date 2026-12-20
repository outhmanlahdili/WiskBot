import { Popover as PopoverPrimitive } from "radix-ui"
import * as React from "react"
import { cn } from "@/lib/utils"

/* -------------------------------------------------------------------------------------------------
 * Motion
 *
 * Enter: opacity, scale from 0.96 and 4 px of travel away from the trigger, 180 ms ease-chatcn-out,
 * growing out of the trigger through the popper transform origin. Exit: 140 ms to scale 0.98, no
 * travel. Opened or dismissed with the keyboard, `data-instant` is set and nothing animates.
 * Reduced motion keeps the fade and drops scale and travel.
 *
 * Radix unmounts closed content at once unless a CSS animation runs, so the closed state also
 * runs a keyframe for the transition's duration (`--tw-duration`) to keep the exit visible.
 * `chatcn-shimmer` only moves background-position, which these surfaces do not use.
 * -----------------------------------------------------------------------------------------------*/

const popupMotion = cn(
  "ease-chatcn-out origin-(--radix-popper-transform-origin) transition-[opacity,scale,translate] duration-180",
  "starting:scale-96 starting:opacity-0",
  "data-[side=bottom]:starting:-translate-y-1 data-[side=top]:starting:translate-y-1",
  "data-[side=left]:starting:translate-x-1 data-[side=right]:starting:-translate-x-1",
  "data-[state=closed]:scale-98 data-[state=closed]:opacity-0 data-[state=closed]:duration-140",
  "data-[state=closed]:animate-[chatcn-shimmer_var(--tw-duration,150ms)]",
  "data-[instant]:animate-none data-[instant]:transition-none",
  "motion-reduce:translate-none! motion-reduce:scale-none!",
)

/** Surface shared by popovers and menus: 12 px radius, surface fill, medium shadow. */
const popupSurface = cn(
  "bg-chatcn-surface text-chatcn-fg shadow-chatcn-md rounded-chatcn-lg outline-none",
  "max-h-(--radix-popper-available-height) max-w-(--radix-popper-available-width)",
  // Shadows vanish in forced colors; keep an edge.
  "forced-colors:outline-1 forced-colors:outline-solid",
)

/* -------------------------------------------------------------------------------------------------
 * Interaction tracking
 *
 * Base UI knows whether a popup was opened or closed from the keyboard (`data-instant`) and with
 * which pointer (`initialFocus` callbacks). Radix does not, so the last input is tracked here.
 * -----------------------------------------------------------------------------------------------*/

type InteractionType = "mouse" | "touch" | "pen" | "keyboard" | ""

let lastInteraction: InteractionType = ""
let listening = false

function trackInteraction() {
  if (listening || typeof document === "undefined") return
  listening = true
  document.addEventListener(
    "pointerdown",
    (event) => {
      lastInteraction = (event.pointerType || "mouse") as InteractionType
    },
    true,
  )
  document.addEventListener(
    "keydown",
    (event) => {
      if (!event.metaKey && !event.ctrlKey && !event.altKey) lastInteraction = "keyboard"
    },
    true,
  )
}

/** True when the latest input was the keyboard, read when the popup mounts and when it closes. */
function useInstant() {
  const [instant, setInstant] = React.useState(false)
  React.useLayoutEffect(() => {
    trackInteraction()
    setInstant(lastInteraction === "keyboard")
  }, [])
  const onClose = React.useCallback(() => setInstant(lastInteraction === "keyboard"), [])
  return [instant, onClose] as const
}

type FocusTarget =
  | boolean
  | React.RefObject<HTMLElement | null>
  | ((type: InteractionType) => boolean | HTMLElement | null | undefined)

/** Base UI initialFocus/finalFocus as a Radix onOpenAutoFocus/onCloseAutoFocus handler. */
function focusHandler(target: FocusTarget | undefined, user?: (event: Event) => void) {
  return (event: Event) => {
    user?.(event)
    if (event.defaultPrevented || target === undefined || target === true) return
    const resolved =
      typeof target === "function"
        ? target(lastInteraction)
        : typeof target === "boolean"
          ? target
          : target.current
    if (resolved === true || resolved == null) return
    event.preventDefault()
    if (resolved instanceof HTMLElement) resolved.focus({ preventScroll: true })
  }
}

/* -------------------------------------------------------------------------------------------------
 * Parts
 * -----------------------------------------------------------------------------------------------*/

/**
 * Root. Controlled with `open` and `onOpenChange`, or uncontrolled with `defaultOpen`.
 * Not modal by default: the page stays scrollable and clickable.
 */
function Popover(props: React.ComponentProps<typeof PopoverPrimitive.Root>) {
  return <PopoverPrimitive.Root {...props} />
}

/** The button that toggles the popover. Pass `asChild` to use your own element. */
function PopoverTrigger(props: React.ComponentProps<typeof PopoverPrimitive.Trigger>) {
  return <PopoverPrimitive.Trigger data-slot="popover-trigger" {...props} />
}

type VirtualAnchor = { getBoundingClientRect: () => DOMRect }
type AnchorTarget =
  | Element
  | VirtualAnchor
  | React.RefObject<Element | null>
  | (() => Element | VirtualAnchor | null)
  | null

interface PopoverContentProps
  extends Omit<React.ComponentProps<typeof PopoverPrimitive.Content>, "side"> {
  /** Side of the trigger to open on. Flips when there is no room. Default `bottom`. */
  side?: "top" | "bottom" | "left" | "right"
  /** Element to position against instead of the trigger. */
  anchor?: AnchorTarget
  /** Portal container. Defaults to `document.body`. */
  container?: React.ComponentProps<typeof PopoverPrimitive.Portal>["container"]
  /** What to focus on open: `false` keeps focus on the trigger, a ref or a callback picks one. */
  initialFocus?: FocusTarget
  /** What to focus on close: `false` leaves focus where it is. */
  finalFocus?: FocusTarget
}

const LabelContext = React.createContext<{
  titleId: string
  descriptionId: string
  setTitle: (on: boolean) => void
  setDescription: (on: boolean) => void
} | null>(null)

function resolveAnchor(anchor: AnchorTarget | undefined): Element | VirtualAnchor | null {
  if (!anchor) return null
  if (typeof anchor === "function") return anchor()
  if ("current" in anchor) return anchor.current
  return anchor
}

/**
 * The floating panel. Portalled and positioned for you. Padding defaults to 4 px, the right inset
 * for lists; pass `className="p-3"` for text content.
 */
function PopoverContent({
  side = "bottom",
  align = "center",
  sideOffset = 6,
  alignOffset = 0,
  collisionPadding = 5,
  anchor,
  container,
  initialFocus,
  finalFocus,
  onOpenAutoFocus,
  onCloseAutoFocus,
  onEscapeKeyDown,
  onPointerDownOutside,
  className,
  children,
  ...props
}: PopoverContentProps) {
  const [instant, markClose] = useInstant()
  const titleId = React.useId()
  const descriptionId = React.useId()
  const [hasTitle, setTitle] = React.useState(false)
  const [hasDescription, setDescription] = React.useState(false)
  const labels = React.useMemo(
    () => ({ titleId, descriptionId, setTitle, setDescription }),
    [titleId, descriptionId],
  )
  const virtualRef = React.useMemo(
    () =>
      anchor
        ? {
            current: {
              getBoundingClientRect: () =>
                resolveAnchor(anchor)?.getBoundingClientRect() ?? new DOMRect(),
            },
          }
        : undefined,
    [anchor],
  )
  return (
    <>
      {virtualRef ? <PopoverPrimitive.Anchor virtualRef={virtualRef} /> : null}
      <PopoverPrimitive.Portal container={container}>
        <PopoverPrimitive.Content
          data-slot="popover-content"
          data-instant={instant ? "" : undefined}
          side={side}
          align={align}
          sideOffset={sideOffset}
          alignOffset={alignOffset}
          collisionPadding={collisionPadding}
          aria-labelledby={hasTitle ? titleId : undefined}
          aria-describedby={hasDescription ? descriptionId : undefined}
          onOpenAutoFocus={focusHandler(initialFocus, onOpenAutoFocus)}
          onCloseAutoFocus={focusHandler(finalFocus, onCloseAutoFocus)}
          onEscapeKeyDown={(event) => {
            markClose()
            onEscapeKeyDown?.(event)
          }}
          onPointerDownOutside={(event) => {
            markClose()
            onPointerDownOutside?.(event)
          }}
          className={cn(
            "z-50",
            popupSurface,
            popupMotion,
            "chatcn-text-14 overflow-auto p-1",
            className,
          )}
          {...props}
        >
          <LabelContext.Provider value={labels}>{children}</LabelContext.Provider>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </>
  )
}

/** Registers a label part with its PopoverContent so the panel is named by it. */
function useLabel(kind: "title" | "description") {
  const ctx = React.useContext(LabelContext)
  React.useLayoutEffect(() => {
    if (!ctx) return
    const set = kind === "title" ? ctx.setTitle : ctx.setDescription
    set(true)
    return () => set(false)
  }, [ctx, kind])
  return ctx ? (kind === "title" ? ctx.titleId : ctx.descriptionId) : undefined
}

/** Labels the popover for assistive tech. */
function PopoverTitle({ className, id, ...props }: React.ComponentProps<"h2">) {
  const ctxId = useLabel("title")
  return (
    <h2
      id={id ?? ctxId}
      data-slot="popover-title"
      className={cn("chatcn-text-14 text-chatcn-fg font-medium", className)}
      {...props}
    />
  )
}

function PopoverDescription({ className, id, ...props }: React.ComponentProps<"p">) {
  const ctxId = useLabel("description")
  return (
    <p
      id={id ?? ctxId}
      data-slot="popover-description"
      className={cn("chatcn-text-13 text-chatcn-fg-muted text-pretty", className)}
      {...props}
    />
  )
}

/** Closes the popover. Renders a button; pass `asChild` to use your own. */
function PopoverClose(props: React.ComponentProps<typeof PopoverPrimitive.Close>) {
  return <PopoverPrimitive.Close data-slot="popover-close" {...props} />
}

export type { FocusTarget, InteractionType, PopoverContentProps }
export {
  focusHandler,
  Popover,
  PopoverClose,
  PopoverContent,
  PopoverDescription,
  PopoverTitle,
  PopoverTrigger,
  popupMotion,
  popupSurface,
  useInstant,
}
