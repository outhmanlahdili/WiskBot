import * as React from "react"
import { cn } from "@/lib/utils"

function Textarea({ className, ...props }: React.ComponentProps<"textarea">) {
  return (
    <textarea
      data-slot="textarea"
      className={cn(
        "flex field-sizing-content min-h-16 w-full rounded-[14px] border-0 bg-[var(--control-gray)] px-3.5 py-2.5 text-[13.5px] leading-relaxed font-medium tracking-[-0.02em] text-[var(--ink)] shadow-[var(--hairline-inset)] transition-[background-color,box-shadow,color] duration-[180ms] ease-[var(--soft)] outline-none selection:bg-[var(--action)] selection:text-[var(--text-on-brand)] placeholder:text-[var(--sub)] hover:bg-[var(--hover)] focus-visible:bg-[var(--paper)] focus-visible:shadow-[0_0_0_1.5px_var(--action)] disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:shadow-[0_0_0_1.5px_var(--danger-solid)] md:text-[13px] motion-reduce:transition-none",
        className
      )}
      {...props}
    />
  )
}

export { Textarea }
