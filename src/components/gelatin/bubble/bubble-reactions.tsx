import { resolveClassName } from "@/components/gelatin/styles/resolve-class-name";
import { tv } from "@/components/gelatin/styles/tv";
import { type PartProps, renderElement } from "@ui-sdk/react/primitive";

const bubbleReactions = tv({
  base: "absolute z-10 flex h-6 items-center gap-1 rounded-full border border-border bg-background px-1.5 text-xs text-foreground tabular-nums shadow-xs ring-2 ring-background",
  variants: {
    side: { top: "-top-3", bottom: "-bottom-3" },
    align: { start: "start-2.5", end: "end-2.5" },
  },
  defaultVariants: { side: "bottom", align: "end" },
});

type BubbleReactionsProps = PartProps<"div"> & {
  side?: "top" | "bottom";
  align?: "start" | "end";
};

export function BubbleReactions({
  side,
  align,
  className: classNameProp,
  render,
  ...props
}: BubbleReactionsProps) {
  const className = resolveClassName(classNameProp, {});
  return renderElement(
    "div",
    {
      "data-slot": "bubble-reactions",
      "data-side": side ?? "bottom",
      className: bubbleReactions({ side, align, className }),
      ...props,
    },
    render,
  );
}
