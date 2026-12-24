import { FolderOpen } from "@/components/icons";
import { ToolBash } from "@/components/ui/chatcn/tool-bash";
import { ToolCall } from "@/components/ui/chatcn/tool-call";
import { ToolFileRead } from "@/components/ui/chatcn/tool-file-read";
import { ToolFileWrite } from "@/components/ui/chatcn/tool-file-write";
import { ToolMemory } from "@/components/ui/chatcn/tool-memory";
import type { ToolDisplayState } from "@/lib/chatcn-types";
import type { ToolCallRecord } from "../types/bot";

interface ToolCallBlockProps {
  record: ToolCallRecord;
  onOpenMemory?: () => void;
}

function mapToolState(record: ToolCallRecord): {
  state: ToolDisplayState;
  statusLabel?: string;
  errorText?: string;
} {
  if (record.decision === "denied") {
    return {
      state: "output-denied",
      statusLabel: "Denied",
    };
  }
  if (record.decision === "blocked") {
    return {
      state: "output-error",
      statusLabel: "Blocked",
      errorText: record.output || "Blocked by workspace policy.",
    };
  }
  if (record.decision === "queued") {
    return {
      state: "approval-requested",
      statusLabel: "Queued",
    };
  }
  if (!record.ok) {
    return {
      state: "output-error",
      errorText: record.output || "The tool returned an error.",
    };
  }
  return {
    state: "output-available",
  };
}

function parseReadFilePath(preview: string): string | undefined {
  const first = preview.split(/\r?\n/)[0]?.trim() ?? "";
  const match = first.match(/^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
  return match?.[1]?.trim() || (first || undefined);
}

function parseWriteFilePreview(preview: string): { path?: string; content?: string } {
  const sep = preview.indexOf("\n\n");
  const header = (sep >= 0 ? preview.slice(0, sep) : preview).trim();
  const body = sep >= 0 ? preview.slice(sep + 2) : undefined;
  const match = header.match(/^Path:\s*(.+?)(?:\s*\(\d+\s*bytes,\s*\d+\s*lines?\))?$/i);
  return {
    path: match?.[1]?.trim() || (header || undefined),
    content: body,
  };
}

function parseRunCommand(preview: string, output: string): {
  command?: string;
  exitCode?: number;
} {
  const first = preview.split(/\r?\n/)[0]?.trim() ?? "";
  const cmdMatch = first.match(/^Command:\s*(.+)$/i);
  const command = cmdMatch?.[1]?.trim() || (first || undefined);
  const exitMatch = output.match(/exit(?:\s+code|\s+status)?[:=\s]+(-?\d+)/i);
  const exitCode = exitMatch ? Number.parseInt(exitMatch[1], 10) : undefined;
  return {
    command,
    exitCode: Number.isNaN(exitCode) ? undefined : exitCode,
  };
}

function parseMemoryPreview(preview: string): {
  action: "save" | "update";
  memory?: string;
} {
  const sep = preview.indexOf("\n\n");
  const header = (sep >= 0 ? preview.slice(0, sep) : preview).trim();
  const isReplace = /mode:\s*replace/i.test(header);
  const body =
    sep >= 0
      ? preview.slice(sep + 2).trim()
      : /^mode:\s*(append|replace)\b/i.test(header)
        ? ""
        : preview.trim();
  return {
    action: isReplace ? "update" : "save",
    memory: body || undefined,
  };
}

function parseListDirPath(preview: string): string | undefined {
  const first = preview.split(/\r?\n/)[0]?.trim() ?? "";
  const match = first.match(/^Directory:\s*(.+)$/i);
  return match?.[1]?.trim() || (first || undefined);
}

export function ToolCallBlock({ record, onOpenMemory }: ToolCallBlockProps) {
  const { state, statusLabel, errorText } = mapToolState(record);
  const defaultOpen = record.decision === "queued";

  if (record.tool === "read_file") {
    const path = parseReadFilePath(record.arguments_preview);
    return (
      <ToolFileRead
        name="read_file"
        state={state}
        statusLabel={statusLabel}
        errorText={errorText}
        path={path}
        content={state === "output-available" ? record.output : undefined}
        defaultOpen={defaultOpen}
        variant="inline"
      />
    );
  }

  if (record.tool === "write_file") {
    const { path, content } = parseWriteFilePreview(record.arguments_preview);
    return (
      <ToolFileWrite
        name="write_file"
        state={state}
        statusLabel={statusLabel}
        errorText={errorText}
        path={path}
        content={content}
        overwrite
        defaultOpen={defaultOpen}
        variant="inline"
      />
    );
  }

  if (record.tool === "run_command") {
    const { command, exitCode } = parseRunCommand(record.arguments_preview, record.output);
    return (
      <ToolBash
        name="run_command"
        state={state}
        statusLabel={statusLabel}
        errorText={errorText}
        command={command}
        output={state === "output-available" ? record.output : undefined}
        stderr={state === "output-error" ? record.output : undefined}
        exitCode={exitCode ?? (state === "output-available" ? 0 : undefined)}
        defaultOpen={defaultOpen}
        variant="inline"
      />
    );
  }

  if (record.tool === "update_memory") {
    const { action, memory } = parseMemoryPreview(record.arguments_preview);
    return (
      <ToolMemory
        name="update_memory"
        state={state}
        statusLabel={statusLabel}
        errorText={errorText}
        action={action}
        memory={memory}
        onManage={onOpenMemory}
        defaultOpen={defaultOpen}
        variant="inline"
      />
    );
  }

  if (record.tool === "list_dir") {
    const dir = parseListDirPath(record.arguments_preview);
    return (
      <ToolCall
        name="list_dir"
        title="Listed folder"
        detail={dir}
        icon={<FolderOpen size={16} strokeWidth={1.5} aria-hidden="true" />}
        state={state}
        statusLabel={statusLabel}
        errorText={errorText}
        input={record.arguments_preview}
        output={state === "output-available" ? record.output || "(empty)" : undefined}
        defaultOpen={defaultOpen}
        variant="inline"
      />
    );
  }

  const firstLine = record.arguments_preview.split(/\r?\n/)[0]?.trim() ?? "";
  return (
    <ToolCall
      name={record.tool}
      detail={firstLine || undefined}
      state={state}
      statusLabel={statusLabel}
      errorText={errorText}
      input={record.arguments_preview || undefined}
      output={state === "output-available" ? record.output || "(no output)" : undefined}
      defaultOpen={defaultOpen}
      variant="inline"
    />
  );
}
