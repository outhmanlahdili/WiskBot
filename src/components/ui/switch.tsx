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
        "peer group/switch inline-flex shrink-0 items-center rounded-full border-0 p-[3px] shadow-[var(--hairline-inset)] transition-[background-color,box-shadow,transform] duration-[240ms] ease-[var(--spring)] active:[transform:scale(0.95,0.9)] active:duration-[75ms] motion-reduce:transition-none motion-reduce:active:transform-none outline-none focus-visible:ring-[1.5px] focus-visible:ring-[var(--action)] focus-visible:ring-offset-0 disabled:cursor-not-allowed disabled:opacity-50 data-[size=default]:h-[26px] data-[size=default]:w-[46px] data-[size=sm]:h-[20px] data-[size=sm]:w-[34px] data-[state=checked]:bg-[var(--action)] data-[state=unchecked]:bg-[var(--control-gray)] dark:data-[state=unchecked]:bg-[#35353a]",
        className
      )}
      {...props}
    >
      <SwitchPrimitive.Thumb
        data-slot="switch-thumb"
        className={cn(
          "pointer-events-none block rounded-full bg-white shadow-[0_1px_3px_rgba(0,0,0,0.22),0_1px_1px_rgba(0,0,0,0.12)] ring-0 transition-transform duration-[260ms] ease-[var(--spring)] motion-reduce:transition-none group-data-[size=default]/switch:size-[20px] group-data-[size=sm]/switch:size-[14px] data-[state=unchecked]:translate-x-0 group-data-[size=default]/switch:data-[state=checked]:translate-x-[20px] group-data-[size=sm]/switch:data-[state=checked]:translate-x-[14px]"
        )}
      />
    </SwitchPrimitive.Root>
  )
}

export { Switch }
