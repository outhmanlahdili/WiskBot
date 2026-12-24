import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Brain,
  Check,
  ChevronRight,
  Clock,
  Copy,
  FileEdit,
  FileText,
  FolderOpen,
  ShieldAlert,
  Terminal,
} from "@/components/icons";
import type { ToolCallRecord } from "../types/bot";

interface ToolCallBlockProps {
  record: ToolCallRecord;
  onOpenMemory?: () => void;
}

type ToolTone = "ok" | "warn" | "error" | "muted";

interface ToolDisplayMeta {
  verb: string;
  target?: string;
  body?: string;
  isCommand?: boolean;
  icon: typeof Terminal;
  statusTail?: string;
  tone: ToolTone;
  errorText?: string;
}

function parseFirstLine(preview: string, prefix: RegExp): string | undefined {
  const first = preview.split(/\r?\n/)[0]?.trim() ?? "";
  const match = first.match(prefix);
  return match?.[1]?.trim() || first || undefined;
}

function parseMemoryPreview(preview: string): { isReplace: boolean; body?: string } {
  const sep = preview.indexOf("\n\n");
  const header = (sep >= 0 ? preview.slice(0, sep) : preview).trim();
  const isReplace = /mode:\s*replace/i.test(header);
  const body =
    sep >= 0
      ? preview.slice(sep + 2).trim()
      : /^mode:\s*(append|replace)\b/i.test(header)
        ? ""
        : preview.trim();
  return { isReplace, body: body || undefined };
}

function describeTool(record: ToolCallRecord): ToolDisplayMeta {
  let tone: ToolTone = "ok";
  let statusTail: string | undefined;
  let errorText: string | undefined;

  if (record.decision === "denied") {
    tone = "muted";
    statusTail = "Denied";
  } else if (record.decision === "blocked") {
    tone = "error";
    statusTail = "Blocked";
    errorText = record.output || "Blocked by workspace policy.";
  } else if (record.decision === "queued") {
    tone = "warn";
    statusTail = "Queued";
  } else if (!record.ok) {
    tone = "error";
    statusTail = "Failed";
    errorText = record.output || "The tool returned an error.";
  }

  switch (record.tool) {
    case "update_memory": {
      const { isReplace, body } = parseMemoryPreview(record.arguments_preview);
      const verb =
        tone === "error"
          ? "Couldn't update memory"
          : isReplace
            ? "Updated memory"
            : "Saved to memory";
      return {
        verb,
        target: body,
        body: body ?? record.output,
        icon: Brain,
        statusTail,
        tone,
        errorText,
      };
    }
    case "read_file": {
      const path = parseFirstLine(record.arguments_preview, /^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
      return {
        verb: tone === "error" ? "Couldn't read" : "Read",
        target: path,
        body: tone === "ok" ? record.output : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
      };
    }
    case "write_file": {
      const sep = record.arguments_preview.indexOf("\n\n");
      const header = (sep >= 0 ? record.arguments_preview.slice(0, sep) : record.arguments_preview).trim();
      const body = sep >= 0 ? record.arguments_preview.slice(sep + 2) : record.output;
      const match = header.match(/^Path:\s*(.+?)(?:\s*\(\d+\s*bytes,\s*\d+\s*lines?\))?$/i);
      return {
        verb: tone === "error" ? "Couldn't write" : "Wrote",
        target: match?.[1]?.trim() || header || undefined,
        body: body || undefined,
        icon: FileEdit,
        statusTail,
        tone,
        errorText,
      };
    }
    case "run_command": {
      const command = parseFirstLine(record.arguments_preview, /^Command:\s*(.+)$/i);
      return {
        verb: tone === "error" ? "Command failed" : "Ran",
        target: command,
        body: record.output || undefined,
        isCommand: true,
        icon: Terminal,
        statusTail: statusTail === "Failed" ? undefined : statusTail,
        tone,
        errorText,
      };
    }
    case "list_dir": {
      const dir = parseFirstLine(record.arguments_preview, /^Directory:\s*(.+)$/i);
      return {
        verb: tone === "error" ? "Couldn't list" : "Listed",
        target: dir,
        body: tone === "ok" ? record.output || "(empty)" : undefined,
        icon: FolderOpen,
        statusTail,
        tone,
        errorText,
      };
    }
    default: {
      const firstLine = record.arguments_preview.split(/\r?\n/)[0]?.trim() || undefined;
      return {
        verb: record.tool.replace(/[_-]+/g, " "),
        target: firstLine,
        body: tone === "ok" ? record.output || record.arguments_preview || undefined : undefined,
        icon: tone === "error" ? AlertTriangle : tone === "warn" ? Clock : ShieldAlert,
        statusTail,
        tone,
        errorText,
      };
    }
  }
}

/**
 * Native WiskBot inline disclosure row inspired by DuskBot's ActivityRun, AppuBot's ToolRow,
 * and OpenBot's lazy-mounted ToolLine — quiet at rest, hairline detail panel on open.
 */
export function ToolCallBlock({ record, onOpenMemory }: ToolCallBlockProps) {
  const meta = describeTool(record);
  const startOpen = record.decision === "queued";
  const [open, setOpen] = useState(startOpen);
  const [drawn, setDrawn] = useState(startOpen);
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
    };
  }, []);

  const hasBody = Boolean(meta.body || meta.errorText || (record.tool === "update_memory" && onOpenMemory));
  const Icon = meta.icon;
  const copyValue = meta.errorText ?? meta.body ?? meta.target ?? "";

  function toggleOpen() {
    if (!hasBody) return;
    setDrawn(true);
    setOpen((prev) => !prev);
  }

  function handleCopy() {
    if (!copyValue) return;
    navigator.clipboard
      ?.writeText(copyValue)
      .then(() => {
        setCopied(true);
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => setCopied(false), 1500);
      })
      .catch(() => {});
  }

  return (
    <div
      className="tool-event"
      data-open={open ? "true" : "false"}
      data-tone={meta.tone}
    >
      <button
        type="button"
        className="tool-event__trigger"
        aria-expanded={hasBody ? open : undefined}
        disabled={!hasBody}
        onClick={toggleOpen}
      >
        <Icon size={14} strokeWidth={1.5} className="tool-event__icon" aria-hidden="true" />
        <span className="tool-event__verb">{meta.verb}</span>
        {meta.target && (
          <span
            className={
              meta.isCommand
                ? "tool-event__target tool-event__cmd-chip"
                : "tool-event__target"
            }
          >
            {meta.target}
          </span>
        )}
        {meta.statusTail && (
          <span className={`tool-event__status tool-event__status--${meta.tone}`}>
            · {meta.statusTail}
          </span>
        )}
        {hasBody && (
          <ChevronRight
            size={13}
            strokeWidth={1.5}
            className="tool-event__chevron"
            aria-hidden="true"
          />
        )}
      </button>

      {drawn && open && hasBody && (
        <div className="tool-event__body">
          {record.tool === "update_memory" ? (
            <>
              {meta.body && <p className="tool-event__memory-text">{meta.body}</p>}
              {meta.errorText && <p className="tool-event__error">{meta.errorText}</p>}
              {onOpenMemory && (
                <div className="tool-event__actions">
                  <button
                    type="button"
                    className="tool-event__action-btn"
                    onClick={onOpenMemory}
                  >
                    Open MEMORY.md
                  </button>
                </div>
              )}
            </>
          ) : (
            <>
              {(meta.target || copyValue) && (
                <div className="tool-event__body-head">
                  <span className="tool-event__body-target">{meta.target || record.tool}</span>
                  {copyValue && (
                    <button
                      type="button"
                      className="tool-event__copy-btn"
                      onClick={handleCopy}
                      aria-label={copied ? "Copied" : "Copy output"}
                    >
                      {copied ? (
                        <Check size={13} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <Copy size={13} strokeWidth={1.5} aria-hidden="true" />
                      )}
                      <span>{copied ? "Copied" : "Copy"}</span>
                    </button>
                  )}
                </div>
              )}
              {meta.errorText ? (
                <pre className="tool-event__pre tool-event__pre--error">
                  <code>{meta.errorText}</code>
                </pre>
              ) : (
                meta.body && (
                  <pre className="tool-event__pre">
                    <code>{meta.body}</code>
                  </pre>
                )
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}
