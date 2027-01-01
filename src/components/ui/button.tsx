import * as React from "react"
import { cva, type VariantProps } from "class-variance-authority"
import { cn } from "@/lib/utils"
import { Slot } from "radix-ui"

const buttonVariants = cva(
  "inline-flex shrink-0 items-center justify-center gap-2 rounded-[var(--radius-pill)] text-[13.5px] font-medium tracking-[-0.02em] whitespace-nowrap transition-[background-color,color,border-color,box-shadow,transform,opacity] duration-[220ms] ease-[var(--spring)] active:[transform:scale(0.95,0.9)] active:duration-[75ms] motion-reduce:transition-none motion-reduce:active:transform-none outline-none focus-visible:ring-[1.5px] focus-visible:ring-[var(--action)] focus-visible:ring-offset-0 disabled:pointer-events-none disabled:opacity-50 aria-invalid:ring-[1.5px] aria-invalid:ring-destructive/60 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default:
          "bg-[var(--action)] text-[var(--text-on-brand)] shadow-[var(--shadow-stage-item)] hover:opacity-92",
        destructive:
          "bg-destructive text-white shadow-[var(--shadow-stage-item)] hover:bg-destructive/90 focus-visible:ring-destructive/60 dark:bg-destructive/80",
        outline:
          "bg-[var(--paper)] text-[var(--ink)] shadow-[var(--shadow-stage-item),var(--hairline-inset)] hover:bg-[var(--hover)]",
        secondary:
          "bg-[var(--control-gray)] text-[var(--ink)] shadow-[var(--hairline-inset)] hover:bg-[var(--hover)]",
        ghost:
          "text-[var(--ink)] hover:bg-[var(--hover)]",
        link: "text-[var(--action)] underline-offset-4 hover:underline active:transform-none",
      },
      size: {
        default: "h-9 px-4 py-2 has-[>svg]:px-3.5",
        xs: "h-6 gap-1 rounded-[var(--radius-md)] px-2.5 text-xs has-[>svg]:px-2 [&_svg:not([class*='size-'])]:size-3",
        sm: "h-8 gap-1.5 rounded-[var(--radius-pill)] px-3.5 text-[13px] has-[>svg]:px-3",
        lg: "h-10 rounded-[var(--radius-pill)] px-6 has-[>svg]:px-4.5",
        icon: "size-9 rounded-[var(--radius-md)]",
        "icon-xs": "size-6 rounded-[var(--radius-sm)] [&_svg:not([class*='size-'])]:size-3",
        "icon-sm": "size-8 rounded-[var(--radius-md)]",
        "icon-lg": "size-10 rounded-[var(--radius-md)]",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  }
)

function Button({
  className,
  variant = "default",
  size = "default",
  asChild = false,
  ...props
}: React.ComponentProps<"button"> &
  VariantProps<typeof buttonVariants> & {
    asChild?: boolean
  }) {
  const Comp = asChild ? Slot.Root : "button"

  return (
    <Comp
      data-slot="button"
      data-variant={variant}
      data-size={size}
      className={cn(buttonVariants({ variant, size, className }))}
      {...props}
    />
  )
}

export { Button, buttonVariants }
