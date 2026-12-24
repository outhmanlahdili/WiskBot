import { useEffect, useRef, useState } from "react";
import { Check, Copy, MoreHorizontal, RefreshCw } from "@/components/icons";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

interface MessageActionMenuProps {
  content: string;
  placement: "left" | "right";
  canRetry?: boolean;
  retryDisabled?: boolean;
  onRetry?: () => void;
}

async function copyTextToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to hidden textarea below.
  }

  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    area.style.pointerEvents = "none";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(area);
    return ok;
  } catch {
    return false;
  }
}

export function MessageActionMenu({
  content,
  placement,
  canRetry = false,
  retryDisabled = false,
  onRetry,
}: MessageActionMenuProps) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const resetTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (resetTimerRef.current !== null) {
        window.clearTimeout(resetTimerRef.current);
      }
    };
  }, []);

  async function handleCopy() {
    const ok = await copyTextToClipboard(content);
    if (!ok) return;
    setCopied(true);
    if (resetTimerRef.current !== null) {
      window.clearTimeout(resetTimerRef.current);
    }
    resetTimerRef.current = window.setTimeout(() => {
      setCopied(false);
      resetTimerRef.current = null;
    }, 1500);
  }

  return (
    <div className="chat-msg-menu" data-open={open ? "true" : undefined}>
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            className="chat-msg-menu__trigger"
            aria-label="Message actions"
          >
            <MoreHorizontal size={15} strokeWidth={1.5} aria-hidden="true" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          side="bottom"
          align={placement === "left" ? "end" : "start"}
          sideOffset={6}
          className="chat-msg-menu__content"
        >
          <DropdownMenuItem
            className="chat-msg-menu__item"
            onSelect={() => void handleCopy()}
          >
            {copied ? (
              <Check size={14} strokeWidth={1.5} aria-hidden="true" />
            ) : (
              <Copy size={14} strokeWidth={1.5} aria-hidden="true" />
            )}
            <span>{copied ? "Copied" : "Copy message"}</span>
          </DropdownMenuItem>
          {canRetry && onRetry && (
            <DropdownMenuItem
              className="chat-msg-menu__item"
              disabled={retryDisabled}
              onSelect={() => onRetry()}
            >
              <RefreshCw size={14} strokeWidth={1.5} aria-hidden="true" />
              <span>Retry response</span>
            </DropdownMenuItem>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
