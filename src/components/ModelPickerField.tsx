import { useId } from "react";
import type { ProviderSettingsSummary } from "../types/bot";
import { providerOptions } from "../utils/providers";
import { ProviderLogo } from "./ProviderLogo";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

type Props = {
  value: string;
  disabled?: boolean;
  compact?: boolean;
  onValueChange: (value: string) => void;
} & (
  | { label: "Provider"; providers?: ProviderSettingsSummary[] }
  | { label: "Model"; models: string[]; allowCustom?: boolean }
);

export function ModelPickerField(props: Props) {
  const id = useId();
  const { value, label, disabled, compact = false, onValueChange } = props;
  const options = new Map<string, string>();
  if (props.label === "Provider") {
    for (const p of providerOptions(props.providers)) options.set(p.value, p.label);
  } else {
    for (const model of props.models) options.set(model, model);
    if (props.allowCustom) options.set("__custom__", "Custom model ID…");
  }
  if (value && !options.has(value)) options.set(value, value);

  const select = (
    <Select value={value} disabled={disabled} onValueChange={onValueChange}>
      <SelectTrigger
        id={compact ? undefined : id}
        aria-label={compact ? label : undefined}
        className={
          compact
            ? "h-8 w-full min-w-0 rounded-full px-3 text-[12.5px] font-medium jelly-pressable"
            : "w-full min-w-0 rounded-full px-4 font-medium jelly-pressable"
        }
      >
        <SelectValue placeholder={`Choose a ${label.toLowerCase()}`} />
      </SelectTrigger>
      <SelectContent
        position="popper"
        className="z-[60] w-[var(--radix-select-trigger-width)] max-h-80 rounded-[20px]"
        style={{
          background: "var(--paper)",
          boxShadow: "var(--shadow-popover), var(--hairline-inset)",
        }}
      >
        {Array.from(options, ([key, text]) => key && (
          <SelectItem
            key={key}
            value={key}
            textValue={text}
            className="min-w-0 rounded-[12px] jelly-pressable [&>span:last-child]:min-w-0"
          >
            {label === "Provider" && <ProviderLogo provider={key} size={14} />}
            <span
              className={`truncate${label === "Model" ? " jx-mono" : " font-medium"}`}
              style={label === "Model" ? { fontFamily: "var(--font-mono)" } : undefined}
            >
              {text}
            </span>
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );

  if (compact) return select;

  return (
    <div className="field min-w-0">
      <label className="field__label" htmlFor={id}>{label}</label>
      {select}
    </div>
  );
}
