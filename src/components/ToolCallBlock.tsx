import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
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
  Plug,
  Search,
  ShieldAlert,
  Terminal,
} from "@/components/icons";
import { formatBackendError, isTauriRuntime, openWorkspacePath } from "../api/bots";
import type { ToolCallRecord } from "../types/bot";

interface ToolCallBlockProps {
  record: ToolCallRecord;
  botId?: string;
  sandbox?: boolean;
  onOpenMemory?: () => void;
  onOpenWorkspace?: () => void;
  onOpenPermissions?: () => void;
  onOpenConnectors?: () => void;
}

type ToolTone = "ok" | "warn" | "error" | "muted";

interface ToolAction {
  label: string;
  kind: "workspace" | "permissions" | "memory" | "connectors";
}

function parseCommandExitCode(output: string): number | null {
  const m = /^Exit code:\s*(-?\d+)/m.exec(output);
  if (!m) return null;
  const n = Number.parseInt(m[1], 10);
  return Number.isFinite(n) ? n : null;
}

function stripAnsi(text: string): string {
  // Strip CSI/OSC ANSI escape codes so terminal test runners render cleanly without raw \x1b garbage.
  return text.replace(/\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07/g, "");
}

interface ToolNotice {
  tone: "warn" | "error";
  message: string;
  isPre: boolean;
  action?: ToolAction;
}

export interface ToolDisplayMeta {
  verb: string;
  target?: string;
  body?: string;
  icon: typeof Terminal;
  statusTail?: string;
  tone: ToolTone;
  errorText?: string;
  notice?: ToolNotice;
}

export interface ActiveToolDisplayMeta {
  verb: string;
  target?: string;
  icon: typeof Terminal;
}

export interface ToolActivitySummary {
  label: string;
  issueCount: number;
}

function compactUrlTarget(raw: string): string {
  const cleaned = raw.trim().replace(/^https?:\/\//i, "").replace(/^www\./i, "").replace(/\/+$/, "");
  return cleaned || raw.trim();
}

export function formatActivityTarget(tool: string, preview: string): string | undefined {
  const trimmed = preview.trim();
  if (!trimmed) return undefined;
  switch (tool) {
    case "web_search":
      return parseFirstLine(trimmed, /^Query:\s*(.+)$/i);
    case "browser":
      return trimmed.replace(/^Browser /, "");
    case "web_browse":
    case "web_fetch": {
      const url = parseFirstLine(trimmed, /^URL:\s*(.+)$/i);
      return url ? compactUrlTarget(url) : undefined;
    }
    case "read_file":
      return parseFirstLine(trimmed, /^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
    case "write_file": {
      const first = trimmed.split(/\r?\n/)[0]?.trim() ?? "";
      const match = first.match(/^Path(?:\s*\([^)]*\))?:\s*(.+?)(?:\s*\(\d+\s*bytes,\s*\d+\s*lines?\))?$/i);
      return match?.[1]?.trim() || first || undefined;
    }
    case "edit_file": {
      const first = trimmed.split(/\r?\n/)[0]?.trim() ?? "";
      const match = first.match(/^Path(?:\s*\([^)]*\))?:\s*(.+?)(?:\s*\(replace all\))?$/i);
      return match?.[1]?.trim() || first || undefined;
    }
    case "find_files":
      return parseFirstLine(trimmed, /^Pattern:\s*(.+)$/i);
    case "search_files":
      return parseFirstLine(trimmed, /^Search:\s*(.+)$/i);
    case "list_dir":
      return parseFirstLine(trimmed, /^Directory(?:\s*\([^)]*\))?:\s*(.+)$/i);
    case "run_command":
      return parseFirstLine(trimmed, /^(?:Linux\s+)?Command(?:\s*\([^)]*\))?:\s*(.+)$/i);
    case "update_plan":
      return parseFirstLine(trimmed, /^Title:\s*(.+)$/i);
    case "update_memory": {
      const { body } = parseMemoryPreview(trimmed);
      return body ? cleanSingleLine(body).slice(0, 64) : undefined;
    }
    case "github_list_issues":
      return parseFirstLine(trimmed, /^State:\s*(.+)$/i);
    case "github_get_issue":
    case "github_comment_issue":
      return parseFirstLine(trimmed, /^Issue:\s*(.+)$/i);
    case "notion_read_page":
      return parseFirstLine(trimmed, /^Page:\s*(.+)$/i);
    case "calendar_list_events":
      return trimmed || undefined;
    case "gmail_list_messages":
      return parseFirstLine(trimmed, /^Query:\s*(.+)$/i);
    case "gmail_read_message":
      return parseFirstLine(trimmed, /^Message:\s*(.+)$/i);
    case "gmail_send_message":
      return parseFirstLine(trimmed, /^To:\s*(.+)$/i);
    default: {
      if (tool.startsWith("mcp:")) {
        const rest = tool.slice(4);
        const slash = rest.indexOf("/");
        return slash >= 0 ? rest.slice(0, slash) : "mcp";
      }
      return trimmed.split(/\r?\n/)[0]?.trim() || undefined;
    }
  }
}

export function describeActiveTool(tool: string, preview: string): ActiveToolDisplayMeta {
  const target = formatActivityTarget(tool, preview);
  switch (tool) {
    case "web_search":
      return { verb: "Searching web", target, icon: Search };
    case "browser":
    case "web_browse":
      return { verb: "Browsing page", target, icon: Search };
    case "web_fetch":
      return { verb: "Fetching page", target, icon: FileText };
    case "read_file":
      return { verb: "Reading", target, icon: FileText };
    case "write_file":
      return { verb: "Writing", target, icon: FileEdit };
    case "edit_file":
      return { verb: "Editing", target, icon: FileEdit };
    case "find_files":
      return { verb: "Finding files", target, icon: Search };
    case "search_files":
      return { verb: "Searching files", target, icon: Search };
    case "list_dir":
      return { verb: "Listing folder", target, icon: FolderOpen };
    case "run_command":
      return { verb: "Running command", target, icon: Terminal };
    case "update_memory":
      return { verb: "Updating memory", target, icon: Brain };
    case "update_plan":
      return { verb: "Updating plan", target, icon: Check };
    case "github_list_issues":
      return { verb: "Checking GitHub issues", target, icon: Search };
    case "github_get_issue":
      return { verb: "Reading GitHub issue", target, icon: FileText };
    case "github_comment_issue":
      return { verb: "Posting GitHub comment", target, icon: FileEdit };
    case "notion_list_pages":
      return { verb: "Listing Notion pages", icon: FolderOpen };
    case "notion_read_page":
      return { verb: "Reading Notion page", target, icon: FileText };
    case "calendar_list_events":
      return { verb: "Checking Google Calendar", target, icon: Clock };
    case "gmail_list_messages":
      return { verb: "Checking Gmail", target, icon: Search };
    case "gmail_read_message":
      return { verb: "Reading email", target, icon: FileText };
    case "gmail_send_message":
      return { verb: "Sending email", target, icon: FileEdit };
    default: {
      if (tool.startsWith("mcp:")) {
        const rest = tool.slice(4);
        const slash = rest.indexOf("/");
        const serverId = slash >= 0 ? rest.slice(0, slash) : "mcp";
        const mcpName = slash >= 0 ? rest.slice(slash + 1) : rest;
        return { verb: `Running ${mcpName}`, target: serverId, icon: Terminal };
      }
      return { verb: `Running ${tool.replace(/[_-]+/g, " ")}`, target, icon: Terminal };
    }
  }
}

function plural(count: number, one: string, many = `${one}s`): string {
  return count === 1 ? `1 ${one}` : `${count} ${many}`;
}

function joinParts(parts: string[]): string {
  if (parts.length <= 1) return parts[0] ?? "";
  if (parts.length === 2) return `${parts[0]} & ${parts[1]}`;
  return `${parts[0]}, ${parts[1]} & ${parts.length - 2} more`;
}

export function summarizeToolActivity(records: ToolCallRecord[]): ToolActivitySummary {
  const issueCount = records.filter((r) => {
    if (!r.ok && r.decision !== "denied") return true;
    if (r.tool === "run_command" && r.ok) {
      const code = parseCommandExitCode(r.output);
      if (code !== null && code !== 0) return true;
    }
    return false;
  }).length;

  if (records.length === 0) {
    return { label: "Activity", issueCount: 0 };
  }
  if (records.length === 1) {
    const meta = describeTool(records[0]);
    return { label: meta.verb, issueCount };
  }

  let webSearches = 0;
  let pagesBrowsed = 0;
  let pagesFetched = 0;
  let filesRead = 0;
  let filesChanged = 0;
  let searches = 0;
  let commands = 0;
  let memoryUpdates = 0;
  let planUpdates = 0;
  let githubReads = 0;
  let githubComments = 0;
  let notionCalls = 0;
  let calendarCalls = 0;
  let gmailReads = 0;
  let emailsSent = 0;
  let other = 0;

  for (const r of records) {
    switch (r.tool) {
      case "web_search":
        webSearches++;
        break;
      case "browser":
      case "web_browse":
        pagesBrowsed++;
        break;
      case "web_fetch":
        pagesFetched++;
        break;
      case "read_file":
      case "list_dir":
        filesRead++;
        break;
      case "write_file":
      case "edit_file":
        if (r.decision !== "denied" && r.decision !== "blocked") filesChanged++;
        break;
      case "find_files":
      case "search_files":
        searches++;
        break;
      case "run_command":
        if (r.decision !== "denied" && r.decision !== "blocked") commands++;
        break;
      case "update_memory":
        memoryUpdates++;
        break;
      case "update_plan":
        planUpdates++;
        break;
      case "github_list_issues":
      case "github_get_issue":
        githubReads++;
        break;
      case "github_comment_issue":
        if (r.ok) githubComments++;
        break;
      case "notion_list_pages":
      case "notion_read_page":
        notionCalls++;
        break;
      case "calendar_list_events":
        calendarCalls++;
        break;
      case "gmail_list_messages":
      case "gmail_read_message":
        gmailReads++;
        break;
      case "gmail_send_message":
        if (r.ok) emailsSent++;
        break;
      default:
        other++;
        break;
    }
  }

  const parts: string[] = [];
  if (webSearches > 0) parts.push("searched web");
  if (pagesBrowsed > 0) parts.push(`browsed ${plural(pagesBrowsed, "page")}`);
  if (pagesFetched > 0) parts.push(`fetched ${plural(pagesFetched, "page")}`);
  if (filesChanged > 0) parts.push(`edited ${plural(filesChanged, "file")}`);
  if (commands > 0) parts.push(`ran ${plural(commands, "command")}`);
  if (filesRead > 0) parts.push(`read ${plural(filesRead, "file")}`);
  if (searches > 0) parts.push(`searched ${plural(searches, "folder")}`);
  const checkedServices: string[] = [];
  if (githubReads > 0) checkedServices.push("GitHub");
  if (calendarCalls > 0) checkedServices.push("Calendar");
  if (gmailReads > 0) checkedServices.push("Gmail");
  if (checkedServices.length === 1) {
    parts.push(`checked ${checkedServices[0]}`);
  } else if (checkedServices.length === 2) {
    parts.push(`checked ${checkedServices[0]} & ${checkedServices[1]}`);
  } else if (checkedServices.length >= 3) {
    parts.push(
      `checked ${checkedServices.slice(0, -1).join(", ")} & ${checkedServices[checkedServices.length - 1]}`,
    );
  }
  if (githubComments > 0) parts.push(`posted ${plural(githubComments, "comment")}`);
  if (emailsSent > 0) parts.push(`sent ${plural(emailsSent, "email")}`);
  if (notionCalls > 0) parts.push("read Notion");
  if (memoryUpdates > 0) parts.push("updated memory");
  if (planUpdates > 0) parts.push("updated plan");
  if (other > 0) {
    parts.push(parts.length === 0 ? `used ${plural(other, "tool")}` : `${plural(other, "other step")}`);
  }

  const joined = joinParts(parts);
  const label = joined ? joined[0].toUpperCase() + joined.slice(1) : `Used ${records.length} tools`;
  return { label, issueCount };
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

function cleanSingleLine(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

function classifyToolNotice(record: ToolCallRecord, rawError: string): ToolNotice {
  const trimmed = rawError.trim();

  if (/no allowed workspace folder/i.test(trimmed)) {
    return {
      tone: "warn",
      message: "No workspace folder is set for this bot yet.",
      isPre: false,
      action: { label: "Choose workspace", kind: "workspace" },
    };
  }

  if (/outside.*workspace|escapes.*workspace|must be relative|path traversal|\.git/i.test(trimmed)) {
    return {
      tone: "error",
      message: cleanSingleLine(trimmed),
      isPre: false,
      action: { label: "Check workspace", kind: "workspace" },
    };
  }

  const isConnectorTool = /^(github_|gmail_|calendar_|notion_)/.test(record.tool);
  if (
    isConnectorTool &&
    (/settings\s*→\s*connectors|reconnect|restricted to local models|session expired|revoked|returned 401|send permission|save a .*token|connect .* first/i.test(
      trimmed,
    ) ||
      record.decision === "blocked")
  ) {
    return {
      tone: "warn",
      message: cleanSingleLine(trimmed),
      isPre: false,
      action: { label: "Open Connectors", kind: "connectors" },
    };
  }

  if (
    /disabled|denied by policy|permission/i.test(trimmed) ||
    record.decision === "blocked"
  ) {
    return {
      tone: "warn",
      message: cleanSingleLine(trimmed),
      isPre: false,
      action: { label: "Edit permissions", kind: "permissions" },
    };
  }

  return {
    tone: "error",
    message: trimmed,
    isPre: trimmed.includes("\n") || trimmed.length > 220,
    action:
      record.tool === "update_memory"
        ? { label: "Open MEMORY.md", kind: "memory" }
        : undefined,
  };
}

export function describeTool(record: ToolCallRecord): ToolDisplayMeta {
  let tone: ToolTone = "ok";
  let statusTail: string | undefined;
  let errorText: string | undefined;
  let notice: ToolNotice | undefined;

  if (record.decision === "denied") {
    tone = "muted";
    statusTail = "Denied";
  } else if (record.decision === "blocked") {
    errorText = record.output || "Blocked by workspace policy.";
    notice = classifyToolNotice(record, errorText);
    tone = notice.tone;
    statusTail = "Blocked";
  } else if (record.decision === "queued") {
    tone = "warn";
    statusTail = "Queued";
  } else if (!record.ok) {
    errorText = record.output || "The tool returned an error.";
    notice = classifyToolNotice(record, errorText);
    tone = notice.tone;
    statusTail = "Failed";
  }

  switch (record.tool) {
    case "update_memory": {
      const { isReplace, body } = parseMemoryPreview(record.arguments_preview);
      const verb =
        tone === "error" || (tone === "warn" && errorText)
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
        notice,
      };
    }
    case "read_file": {
      const path = parseFirstLine(record.arguments_preview, /^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't read" : "Read",
        target: path,
        body: tone === "ok" ? record.output : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "write_file": {
      const sep = record.arguments_preview.indexOf("\n\n");
      const header = (sep >= 0 ? record.arguments_preview.slice(0, sep) : record.arguments_preview).trim();
      const body = sep >= 0 ? record.arguments_preview.slice(sep + 2) : record.output;
      const match = header.match(/^Path(?:\s*\([^)]*\))?:\s*(.+?)(?:\s*\(\d+\s*bytes,\s*\d+\s*lines?\))?$/i);
      const notExecuted = record.decision === "denied" || record.decision === "queued";
      return {
        verb: errorText ? "Couldn't write" : notExecuted ? "Write" : "Wrote",
        target: match?.[1]?.trim() || header || undefined,
        body: body || undefined,
        icon: FileEdit,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "edit_file": {
      const sep = record.arguments_preview.indexOf("\n\n");
      const header = (sep >= 0 ? record.arguments_preview.slice(0, sep) : record.arguments_preview).trim();
      const body = sep >= 0 ? record.arguments_preview.slice(sep + 2) : record.output;
      const match = header.match(/^Path(?:\s*\([^)]*\))?:\s*(.+?)(?:\s*\(replace all\))?$/i);
      const notExecuted = record.decision === "denied" || record.decision === "queued";
      return {
        verb: errorText ? "Couldn't edit" : notExecuted ? "Edit" : "Edited",
        target: match?.[1]?.trim() || header || undefined,
        body: body || undefined,
        icon: FileEdit,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "find_files": {
      const pat = parseFirstLine(record.arguments_preview, /^Pattern:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't find" : "Found files",
        target: pat,
        body: tone === "ok" ? record.output || "(no matches)" : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "search_files": {
      const q = parseFirstLine(record.arguments_preview, /^Search:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't search" : "Searched",
        target: q,
        body: tone === "ok" ? record.output || "(no matches)" : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "web_search": {
      const q = parseFirstLine(record.arguments_preview, /^Query:\s*(.+)$/i);
      return {
        verb: errorText ? "Web search failed" : "Searched web",
        target: q,
        body: tone === "ok" ? record.output || "(no results)" : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "update_plan": {
      const lines = record.arguments_preview
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter(Boolean);
      const titleLine = lines.find((l) => /^Title:\s*/i.test(l));
      const title = titleLine ? titleLine.replace(/^Title:\s*/i, "").trim() : undefined;
      const stepLines = lines.filter((l) => /^\[[ x>\-]\]\s+/.test(l));
      const done = stepLines.filter((l) => l.startsWith("[x]")).length;
      const summary =
        stepLines.length > 0 ? `${done}/${stepLines.length} done` : record.output;
      return {
        verb: "Updated plan",
        target: title ? `${title} · ${summary}` : summary,
        body: stepLines.length > 0 ? stepLines.join("\n") : record.output,
        icon: Check,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "web_fetch": {
      const url = parseFirstLine(record.arguments_preview, /^URL:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't fetch" : "Fetched page",
        target: url,
        body: tone === "ok" ? record.output || "(empty)" : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "browser":
    case "web_browse": {
      const url = parseFirstLine(record.arguments_preview, /^URL:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't browse" : "Browsed page",
        target: url,
        body: tone === "ok" ? record.output || "(empty)" : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "run_command": {
      const command = parseFirstLine(record.arguments_preview, /^(?:Linux\s+)?Command(?:\s*\([^)]*\))?:\s*(.+)$/i);
      const cleanOutput = record.output ? stripAnsi(record.output) : undefined;
      const exitCode = record.output ? parseCommandExitCode(record.output) : null;
      const notExecuted = record.decision === "denied" || record.decision === "queued";
      const isNonZeroExit = exitCode !== null && exitCode !== 0 && !notExecuted;
      if (isNonZeroExit) {
        return {
          verb: "Command failed",
          target: command,
          body: cleanOutput,
          icon: AlertTriangle,
          statusTail: `Exit ${exitCode}`,
          tone: "error",
          errorText: undefined,
          notice: undefined,
        };
      }
      return {
        verb: errorText ? "Command failed" : notExecuted ? "Run" : "Ran",
        target: command,
        body: cleanOutput,
        icon: Terminal,
        statusTail:
          statusTail === "Failed"
            ? undefined
            : statusTail ?? (exitCode === 0 && !notExecuted ? "Exit 0" : undefined),
        tone,
        errorText,
        notice,
      };
    }
    case "list_dir": {
      const dir = parseFirstLine(record.arguments_preview, /^Directory(?:\s*\([^)]*\))?:\s*(.+)$/i);
      return {
        verb: errorText ? "Couldn't list" : "Listed",
        target: dir,
        body: tone === "ok" ? record.output || "(empty)" : undefined,
        icon: FolderOpen,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "github_list_issues":
      return {
        verb: errorText ? "GitHub failed" : "Checked GitHub issues",
        target: parseFirstLine(record.arguments_preview, /^State:\s*(.+)$/i),
        body: tone === "ok" ? record.output : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "github_get_issue":
      return {
        verb: errorText ? "Couldn't read issue" : "Read GitHub issue",
        target: parseFirstLine(record.arguments_preview, /^Issue:\s*(.+)$/i),
        body: tone === "ok" ? record.output : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "github_comment_issue": {
      const notExecuted = record.decision === "denied" || record.decision === "queued";
      return {
        verb: errorText
          ? "Couldn't post comment"
          : notExecuted
            ? "Post GitHub comment"
            : "Posted GitHub comment",
        target: parseFirstLine(record.arguments_preview, /^Issue:\s*(.+)$/i),
        body: record.output || undefined,
        icon: FileEdit,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    case "notion_list_pages":
      return {
        verb: errorText ? "Notion failed" : "Listed Notion pages",
        body: tone === "ok" ? record.output : undefined,
        icon: FolderOpen,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "notion_read_page":
      return {
        verb: errorText ? "Couldn't read Notion page" : "Read Notion page",
        target: parseFirstLine(record.arguments_preview, /^Page:\s*(.+)$/i),
        body: tone === "ok" ? record.output : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "calendar_list_events":
      return {
        verb: errorText ? "Calendar failed" : "Checked Google Calendar",
        target: record.arguments_preview.trim() || undefined,
        body: tone === "ok" ? record.output : undefined,
        icon: Clock,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "gmail_list_messages":
      return {
        verb: errorText ? "Gmail failed" : "Checked Gmail",
        target: parseFirstLine(record.arguments_preview, /^Query:\s*(.+)$/i),
        body: tone === "ok" ? record.output : undefined,
        icon: Search,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "gmail_read_message":
      return {
        verb: errorText ? "Couldn't read email" : "Read email",
        target: parseFirstLine(record.arguments_preview, /^Message:\s*(.+)$/i),
        body: tone === "ok" ? record.output : undefined,
        icon: FileText,
        statusTail,
        tone,
        errorText,
        notice,
      };
    case "gmail_send_message": {
      const notExecuted = record.decision === "denied" || record.decision === "queued";
      return {
        verb: errorText
          ? "Couldn't send email"
          : notExecuted
            ? "Send email"
            : "Sent email",
        target: parseFirstLine(record.arguments_preview, /^To:\s*(.+)$/i),
        body: record.output || undefined,
        icon: FileEdit,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
    default: {
      if (record.tool.startsWith("mcp:")) {
        const rest = record.tool.slice(4);
        const slash = rest.indexOf("/");
        const serverId = slash >= 0 ? rest.slice(0, slash) : "mcp";
        const mcpName = slash >= 0 ? rest.slice(slash + 1) : rest;
        const body = tone === "ok" ? record.output || "(ok)" : undefined;
        return {
          verb: errorText ? `Couldn't run ${mcpName}` : `Ran ${mcpName}`,
          target: serverId,
          body,
          icon: tone === "error" ? AlertTriangle : tone === "warn" ? Clock : Terminal,
          statusTail,
          tone,
          errorText,
          notice,
        };
      }
      const firstLine = record.arguments_preview.split(/\r?\n/)[0]?.trim() || undefined;
      return {
        verb: record.tool.replace(/[_-]+/g, " "),
        target: firstLine,
        body: tone === "ok" ? record.output || record.arguments_preview || undefined : undefined,
        icon: tone === "error" ? AlertTriangle : tone === "warn" ? Clock : ShieldAlert,
        statusTail,
        tone,
        errorText,
        notice,
      };
    }
  }
}

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;

/**
 * Native WiskBot collapsible Tool Call card (Made of Jelly jxFace/jxFold anatomy).
 * Keeps errors unified in a single actionable card with a pill copy button.
 */
export function ToolCallBlock({
  record,
  botId,
  sandbox = false,
  onOpenMemory,
  onOpenWorkspace,
  onOpenPermissions,
  onOpenConnectors,
}: ToolCallBlockProps) {
  const meta = describeTool(record);
  const startOpen = record.decision === "queued" || meta.tone === "error" || meta.tone === "warn";
  const [open, setOpen] = useState(startOpen);
  const [copied, setCopied] = useState(false);
  const [openErr, setOpenErr] = useState("");
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
    };
  }, []);

  const hasBody = Boolean(
    meta.body ||
      meta.notice ||
      (record.tool === "update_memory" && onOpenMemory),
  );
  const Icon = meta.icon;
  const copyValue = meta.errorText ?? meta.body ?? meta.target ?? "";

  function toggleOpen() {
    if (!hasBody) return;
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

  const actionHandler =
    meta.notice?.action?.kind === "connectors"
      ? onOpenConnectors
      : meta.notice?.action?.kind === "permissions"
        ? (onOpenPermissions ?? onOpenWorkspace)
        : meta.notice?.action?.kind === "workspace"
          ? onOpenWorkspace
          : meta.notice?.action?.kind === "memory"
            ? onOpenMemory
            : undefined;
  const ActionIcon =
    meta.notice?.action?.kind === "connectors"
      ? Plug
      : meta.notice?.action?.kind === "permissions"
        ? ShieldAlert
        : meta.notice?.action?.kind === "workspace"
          ? FolderOpen
          : Brain;

  const badgeBg =
    meta.tone === "error"
      ? "var(--action-soft, rgba(255, 70, 106, 0.14))"
      : meta.tone === "warn"
        ? "var(--warning-bg)"
        : "var(--paper)";
  const badgeColor =
    meta.tone === "error"
      ? "var(--action)"
      : meta.tone === "warn"
        ? "var(--warning-text)"
        : "var(--ink)";
  const statusBg =
    meta.tone === "error"
      ? "var(--action-soft, rgba(255, 70, 106, 0.14))"
      : meta.tone === "warn"
        ? "var(--warning-bg)"
        : "var(--control-gray)";
  const statusColor =
    meta.tone === "error"
      ? "var(--action)"
      : meta.tone === "warn"
        ? "var(--warning-text)"
        : "var(--sub)";

  return (
    <div
      className="tool-event jx-face"
      data-open={open ? "true" : "false"}
      data-tone={meta.tone}
      style={{
        borderRadius: 18,
        background: "var(--faint)",
        boxShadow: open
          ? "var(--shadow-stage-item), var(--hairline-inset)"
          : "var(--hairline-inset)",
        overflow: "hidden",
      }}
    >
      <button
        type="button"
        className="tool-event__trigger jx-row jelly-pressable"
        aria-expanded={hasBody ? open : undefined}
        disabled={!hasBody}
        onClick={toggleOpen}
        style={{
          width: "100%",
          display: "flex",
          alignItems: "center",
          gap: 10,
          padding: "7px 12px 7px 7px",
          minHeight: 42,
        }}
      >
        <span
          className="jx-icon shrink-0"
          style={{
            width: 28,
            height: 28,
            borderRadius: 10,
            display: "inline-flex",
            alignItems: "center",
            justifyContent: "center",
            background: badgeBg,
            color: badgeColor,
            boxShadow: "var(--hairline-inset)",
          }}
          aria-hidden="true"
        >
          <Icon size={14} strokeWidth={1.6} className="tool-event__icon" />
        </span>
        <span
          className="tool-event__verb shrink-0"
          style={{ fontWeight: 560, letterSpacing: "-0.02em", color: "var(--ink)" }}
        >
          {meta.verb}
        </span>
        <span
          className="jx-end jx-num"
          style={{
            display: "inline-flex",
            alignItems: "center",
            gap: 6,
            marginLeft: "auto",
            minWidth: 0,
            maxWidth: "62%",
          }}
        >
          {meta.target && (
            <span
              className="tool-event__target jx-mono jx-tabular truncate"
              title={meta.target}
              style={{
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: 11.5,
                padding: "2px 8px",
                borderRadius: 999,
                background: "var(--paper)",
                color: "var(--sub)",
                boxShadow: "var(--hairline-inset)",
              }}
            >
              {meta.target}
            </span>
          )}
          {meta.statusTail && (
            <span
              className={`tool-event__status tool-event__status--${meta.tone} jx-mono jx-tabular shrink-0`}
              style={{
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: 11,
                fontWeight: 600,
                padding: "2px 8px",
                borderRadius: 999,
                background: statusBg,
                color: statusColor,
              }}
            >
              {meta.statusTail}
            </span>
          )}
          {hasBody && (
            <motion.span
              animate={{ rotate: open ? 90 : 0 }}
              transition={CHEVRON_SPRING}
              className="shrink-0"
              style={{ display: "inline-flex", alignItems: "center", color: "var(--sub)" }}
              aria-hidden="true"
            >
              <ChevronRight size={13} strokeWidth={1.6} className="tool-event__chevron" />
            </motion.span>
          )}
        </span>
      </button>

      <AnimatePresence initial={false}>
        {open && hasBody && (
          <motion.div
            key="tool-fold"
            className="tool-event__body"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
            <div style={{ padding: "0 8px 8px" }}>
              {meta.notice ? (
                <div
                  className="tool-event__notice"
                  data-tone={meta.notice.tone}
                  style={{
                    borderRadius: 14,
                    background: "var(--paper)",
                    boxShadow: "var(--hairline-inset)",
                    padding: "10px 12px",
                  }}
                >
                  <div className="tool-event__notice-row" style={{ gap: 8, alignItems: "flex-start" }}>
                    {meta.notice.isPre ? (
                      <pre
                        className="tool-event__notice-pre jx-mono"
                        style={{ fontFamily: "var(--font-mono)", margin: 0 }}
                      >
                        <code>{meta.notice.message}</code>
                      </pre>
                    ) : (
                      <p className="tool-event__notice-text">{meta.notice.message}</p>
                    )}
                    {copyValue && (
                      <button
                        type="button"
                        className="tool-event__icon-btn jelly-pressable shrink-0"
                        onClick={handleCopy}
                        aria-label={copied ? "Copied" : "Copy error details"}
                        title={copied ? "Copied" : "Copy"}
                        style={{
                          display: "inline-flex",
                          alignItems: "center",
                          gap: 4,
                          padding: "4px 10px",
                          borderRadius: 999,
                          background: "var(--control-gray)",
                          fontSize: 11.5,
                          fontWeight: 560,
                        }}
                      >
                        {copied ? (
                          <Check size={12} strokeWidth={1.8} aria-hidden="true" />
                        ) : (
                          <Copy size={12} strokeWidth={1.6} aria-hidden="true" />
                        )}
                        <span>{copied ? "Copied" : "Copy"}</span>
                      </button>
                    )}
                  </div>
                  {meta.notice.action && actionHandler && (
                    <div className="tool-event__notice-actions">
                      <button
                        type="button"
                        className="tool-event__inline-btn jelly-pressable"
                        onClick={actionHandler}
                        style={{ borderRadius: 999, fontWeight: 560 }}
                      >
                        <ActionIcon size={13} strokeWidth={1.5} aria-hidden="true" />
                        <span>{meta.notice.action.label}</span>
                      </button>
                    </div>
                  )}
                </div>
              ) : record.tool === "update_memory" ? (
                <div
                  className="tool-event__memory-card"
                  style={{
                    borderRadius: 14,
                    background: "var(--paper)",
                    boxShadow: "var(--hairline-inset)",
                    padding: "10px 12px",
                  }}
                >
                  {meta.body && <p className="tool-event__memory-text">{meta.body}</p>}
                  {onOpenMemory && (
                    <div className="tool-event__notice-actions">
                      <button
                        type="button"
                        className="tool-event__inline-btn jelly-pressable"
                        onClick={onOpenMemory}
                        style={{ borderRadius: 999, fontWeight: 560 }}
                      >
                        <Brain size={13} strokeWidth={1.5} aria-hidden="true" />
                        <span>Open MEMORY.md</span>
                      </button>
                    </div>
                  )}
                </div>
              ) : (
                meta.body && (
                  <div
                    className="tool-event__output-card"
                    style={{
                      borderRadius: 14,
                      background: "var(--paper)",
                      boxShadow: "var(--hairline-inset)",
                      overflow: "hidden",
                    }}
                  >
                    <div
                      className="tool-event__output-head"
                      style={{
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 8,
                        padding: "7px 8px 7px 12px",
                      }}
                    >
                      <span
                        className="tool-event__body-target jx-mono truncate"
                        style={{ fontFamily: "var(--font-mono)", fontSize: 11.5 }}
                      >
                        {meta.target || meta.verb}
                      </span>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
                        {botId &&
                          !sandbox &&
                          isTauriRuntime() &&
                          meta.tone === "ok" &&
                          meta.target &&
                          (record.tool === "write_file" || record.tool === "edit_file") && (
                            <>
                              <button
                                type="button"
                                className="tool-event__inline-btn jelly-pressable"
                                onClick={() => {
                                  setOpenErr("");
                                  void openWorkspacePath(botId, meta.target!, false).catch((err) =>
                                    setOpenErr(formatBackendError(err)),
                                  );
                                }}
                                title="Open file with default app"
                                style={{ borderRadius: 999, fontWeight: 560 }}
                              >
                                <span>Open</span>
                              </button>
                              <button
                                type="button"
                                className="tool-event__inline-btn jelly-pressable"
                                onClick={() => {
                                  setOpenErr("");
                                  void openWorkspacePath(botId, meta.target!, true).catch((err) =>
                                    setOpenErr(formatBackendError(err)),
                                  );
                                }}
                                title="Show in folder"
                                style={{ borderRadius: 999, fontWeight: 560 }}
                              >
                                <FolderOpen size={12} strokeWidth={1.5} aria-hidden="true" />
                                <span>Folder</span>
                              </button>
                            </>
                          )}
                        {copyValue && (
                          <button
                            type="button"
                            className="tool-event__icon-btn jelly-pressable"
                            onClick={handleCopy}
                            aria-label={copied ? "Copied" : "Copy output"}
                            title={copied ? "Copied" : "Copy"}
                            style={{
                              display: "inline-flex",
                              alignItems: "center",
                              gap: 4,
                              padding: "4px 10px",
                              borderRadius: 999,
                              background: "var(--control-gray)",
                              fontSize: 11.5,
                              fontWeight: 560,
                            }}
                          >
                            {copied ? (
                              <Check size={12} strokeWidth={1.8} aria-hidden="true" />
                            ) : (
                              <Copy size={12} strokeWidth={1.6} aria-hidden="true" />
                            )}
                            <span>{copied ? "Copied" : "Copy"}</span>
                          </button>
                        )}
                      </div>
                    </div>
                    <pre
                      className="tool-event__pre jx-mono"
                      style={{ fontFamily: "var(--font-mono)" }}
                    >
                      <code>{meta.body}</code>
                    </pre>
                    {openErr && (
                      <p role="alert" style={{ margin: "4px 12px 8px", fontSize: 12, color: "var(--danger-text)" }}>
                        {openErr}
                      </p>
                    )}
                  </div>
                )
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
