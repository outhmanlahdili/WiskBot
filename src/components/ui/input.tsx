import * as React from "react"
import { cn } from "@/lib/utils"

function Input({ className, type, ...props }: React.ComponentProps<"input">) {
  return (
    <input
      type={type}
      data-slot="input"
      className={cn(
        "h-[36px] w-full min-w-0 rounded-[14px] bg-[var(--control-gray)] px-3.5 py-1.5 text-[13px] font-medium tracking-[-0.02em] text-[var(--ink)] shadow-[var(--hairline-inset)] transition-[background-color,box-shadow,color] duration-[180ms] ease-[var(--soft)] outline-none selection:bg-[var(--action)] selection:text-[var(--text-on-brand)] file:inline-flex file:h-7 file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-[var(--ink)] placeholder:text-[var(--sub)] hover:bg-[var(--hover)] focus-visible:bg-[var(--paper)] focus-visible:shadow-[0_0_0_1.5px_var(--action)] disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:shadow-[0_0_0_1.5px_var(--danger-solid)] motion-reduce:transition-none",
        className
      )}
      {...props}
    />
  )
}

export { Input }
