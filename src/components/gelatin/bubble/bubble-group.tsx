import { cn } from "@/components/gelatin/styles/cn";
import { resolveClassName } from "@/components/gelatin/styles/resolve-class-name";
import { type PartProps, renderElement } from "@ui-sdk/react/primitive";

type BubbleGroupProps = PartProps<"div">;

export function BubbleGroup({ className: classNameProp, render, ...props }: BubbleGroupProps) {
  const className = resolveClassName(classNameProp, {});
  return renderElement(
    "div",
    {
      "data-slot": "bubble-group",
      className: cn(
        "flex min-w-0 flex-col gap-0.5",
        "[&>[data-tail=corner]:not(:first-child)]:rounded-ss-md in-data-[align=end]:[&>[data-tail=corner]:not(:first-child)]:rounded-ss-[1.125rem] in-data-[align=end]:[&>[data-tail=corner]:not(:first-child)]:rounded-se-md",
        className,
      ),
      ...props,
    },
    render,
  );
}
