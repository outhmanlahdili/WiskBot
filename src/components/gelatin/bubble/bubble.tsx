import { resolveClassName } from "@/components/gelatin/styles/resolve-class-name";
import { type PartProps, renderElement } from "@ui-sdk/react/primitive";

import { type BubbleVariantProps, bubbleVariants } from "./bubble-variants";

type BubbleProps = PartProps<"div"> &
  BubbleVariantProps & {
    align?: "start" | "end";
  };

const TAIL_FILL = "M 0.5 -14 C 0.5 -4 -0.5 4 -5 8 C 0 8.5 7 5 14 -0.5 L 14 -14 Z";
const TAIL_EDGE = "M 0.5 -14 C 0.5 -4 -0.5 4 -5 8 C 0 8.5 7 5 14 -0.5";

export function Bubble({
  variant,
  tail = "corner",
  align,
  className,
  render,
  children,
  ...props
}: BubbleProps) {
  const slots = bubbleVariants({ variant, tail, align });
  return renderElement(
    "div",
    {
      "data-slot": "bubble",
      "data-variant": variant ?? "default",
      "data-tail": tail,
      "data-align": align,
      className: slots.root({ className: resolveClassName(className, {}) }),
      ...props,
      children: (
        <>
          {children}
          {tail === "curve" ? (
            <svg
              aria-hidden
              data-slot="bubble-tail"
              viewBox="-6 -15 22 24"
              className={slots.tail()}
            >
              <path d={TAIL_FILL} className={slots.tailFill()} />
              <path d={TAIL_EDGE} className={slots.tailEdge()} />
            </svg>
          ) : null}
        </>
      ),
    },
    render,
  );
}
