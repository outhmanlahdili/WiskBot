import * as React from "react"
import { cn } from "@/lib/utils"
import { Switch as SwitchPrimitive } from "radix-ui"

function Switch({
  className,
  size = "default",
  ...props
}: React.ComponentProps<typeof SwitchPrimitive.Root> & {
  size?: "sm" | "default"
}) {
  return (
    <SwitchPrimitive.Root
      data-slot="switch"
      data-size={size}
      className={cn(
        "peer group/switch inline-flex shrink-0 items-center rounded-full border border-transparent shadow-[var(--hairline-inset)] transition-[background-color,box-shadow,transform] duration-[220ms] ease-[var(--spring)] active:[transform:scale(0.95,0.9)] active:duration-[75ms] motion-reduce:transition-none motion-reduce:active:transform-none outline-none focus-visible:ring-[1.5px] focus-visible:ring-[var(--action)] focus-visible:ring-offset-0 disabled:cursor-not-allowed disabled:opacity-50 data-[size=default]:h-[1.15rem] data-[size=default]:w-8 data-[size=sm]:h-3.5 data-[size=sm]:w-6 data-[state=checked]:bg-[var(--action)] data-[state=unchecked]:bg-[var(--control-gray)]",
        className
      )}
      {...props}
    >
      <SwitchPrimitive.Thumb
        data-slot="switch-thumb"
        className={cn(
          "pointer-events-none block rounded-full bg-[var(--paper)] shadow-[var(--shadow-stage-item)] ring-0 transition-[transform,background-color] duration-[240ms] ease-[var(--spring)] motion-reduce:transition-none group-data-[size=default]/switch:size-4 group-data-[size=sm]/switch:size-3 data-[state=checked]:translate-x-[calc(100%-2px)] data-[state=unchecked]:translate-x-0 data-[state=checked]:bg-[var(--text-on-brand)] dark:data-[state=unchecked]:bg-[var(--ink)]"
        )}
      />
    </SwitchPrimitive.Root>
  )
}

export { Switch }
