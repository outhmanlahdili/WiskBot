import { tv } from "@/components/gelatin/styles/tv";
import type { VariantProps } from "tailwind-variants/config";

export const bubbleVariants = tv({
  slots: {
    root: [
      "relative w-fit max-w-[80%] min-w-0 rounded-[1.125rem] px-3.5 py-2 text-sm leading-5 break-words",
      "self-start in-data-[align=end]:self-end",
      "has-data-[slot=bubble-reactions]:mb-3",
      "has-[>[data-slot=bubble-reactions][data-side=bottom]]:pb-3.5 has-[>[data-slot=bubble-reactions][data-side=top]]:pt-3.5",
    ],
    tail: [
      "pointer-events-none absolute -start-1.5 -bottom-[9px] -z-1 h-6 w-[22px] overflow-visible rtl:-scale-x-100",
      "in-data-[align=end]:start-auto in-data-[align=end]:-end-1.5 in-data-[align=end]:scale-x-[-1] in-data-[align=end]:rtl:scale-x-100",
    ],
    tailFill: "",
    tailEdge: "hidden fill-none",
  },
  variants: {
    align: {
      start: { root: "data-[align=start]:self-start" },
      end: { root: "data-[align=end]:self-end" },
    },
    tail: {
      corner: {
        root: [
          "rounded-es-md in-data-[align=end]:rounded-ee-md in-data-[align=end]:rounded-es-[1.125rem]",
        ],
      },
      curve: { root: "isolate mb-2" },
    },
    variant: {
      default: { root: "bg-primary text-primary-foreground", tailFill: "fill-primary" },
      secondary: { root: "bg-secondary text-secondary-foreground", tailFill: "fill-secondary" },
      muted: { root: "bg-muted text-foreground", tailFill: "fill-muted" },
      tinted: {
        root: "bg-[color-mix(in_oklab,var(--primary)_9%,var(--background))] text-foreground",
        tailFill: "fill-[color-mix(in_oklab,var(--primary)_9%,var(--background))]",
      },
      outline: {
        root: "border border-border bg-background text-foreground",
        tail: "-start-[7px] -bottom-[10px] in-data-[align=end]:-end-[7px]",
        tailFill: "fill-background",
        tailEdge: "block stroke-border",
      },
      ghost: { root: "max-w-none bg-transparent px-0 text-foreground", tail: "hidden" },
      destructive: {
        root: "border border-destructive/30 bg-destructive/8 text-foreground",
        tail: "-start-[7px] -bottom-[10px] in-data-[align=end]:-end-[7px]",
        tailFill: "fill-[color-mix(in_oklab,var(--destructive)_8%,var(--background))]",
        tailEdge: "block stroke-destructive/30",
      },
    },
  },
  compoundVariants: [
    {
      align: "start",
      tail: "corner",
      className: {
        root: "data-[align=start]:rounded-ee-[1.125rem] data-[align=start]:rounded-es-md",
      },
    },
    {
      align: "end",
      tail: "corner",
      className: {
        root: "data-[align=end]:rounded-ee-md data-[align=end]:rounded-es-[1.125rem]",
      },
    },
  ],
  defaultVariants: { variant: "default", tail: "corner" },
});

export type BubbleVariantProps = VariantProps<typeof bubbleVariants>;
