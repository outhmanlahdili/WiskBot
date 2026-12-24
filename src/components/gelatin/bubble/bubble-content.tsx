import { cn } from "@/components/gelatin/styles/cn";
import { resolveClassName } from "@/components/gelatin/styles/resolve-class-name";
import { type PartProps, renderElement } from "@ui-sdk/react/primitive";

type BubbleContentProps = PartProps<"div">;

export function BubbleContent({ className: classNameProp, render, ...props }: BubbleContentProps) {
  const className = resolveClassName(classNameProp, {});
  return renderElement(
    "div",
    {
      "data-slot": "bubble-content",
      className: cn(
        "flex min-w-0 flex-col gap-2 [&_:is(a,button):focus-visible]:rounded-sm [&_:is(a,button):focus-visible]:outline-2 [&_:is(a,button):focus-visible]:outline-offset-2 [&_:is(a,button):focus-visible]:outline-ring [&_a]:underline [&_a]:underline-offset-2",
        className,
      ),
      ...props,
    },
    render,
  );
}
