"use client"

import * as React from "react"
import { Checkbox as CheckboxPrimitive } from "radix-ui"
import { Check } from "@/components/icons"
import { cn } from "@/lib/utils"

function Checkbox({
  className,
  ...props
}: React.ComponentProps<typeof CheckboxPrimitive.Root>) {
  return (
    <CheckboxPrimitive.Root
      data-slot="checkbox"
      className={cn(
        "peer inline-flex size-4 shrink-0 items-center justify-center rounded-[5px] border border-[var(--border-strong)] bg-[var(--bg-input)] text-[var(--text-on-brand)] transition-[background-color,border-color,box-shadow] duration-150 ease-out outline-none hover:border-[var(--text-muted)] focus-visible:border-[var(--border-focus)] focus-visible:ring-2 focus-visible:ring-[var(--focus-ring-soft)] disabled:cursor-not-allowed disabled:opacity-45 data-[state=checked]:border-transparent data-[state=checked]:bg-[var(--brand-forest)] dark:data-[state=checked]:bg-[var(--brand-emerald)] data-[state=checked]:hover:opacity-90",
        className
      )}
      {...props}
    >
      <CheckboxPrimitive.Indicator
        data-slot="checkbox-indicator"
        className="flex items-center justify-center text-current pointer-events-none"
      >
        <Check size={11} aria-hidden="true" />
      </CheckboxPrimitive.Indicator>
    </CheckboxPrimitive.Root>
  )
}

export { Checkbox }
