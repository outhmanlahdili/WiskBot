export interface PreviewField {
  label: string;
  value: string;
}

export interface BrowserApprovalPreview {
  fields: PreviewField[];
  body: string;
}

/** Formats interactive `browser` approval previews into structured key-value rows without dumping redundant JSON. */
export function parseBrowserApprovalPreview(
  rawPreview: string,
): BrowserApprovalPreview | null {
  const trimmed = rawPreview.replace(/\r\n/g, "\n").trim();
  const sep = trimmed.indexOf("\n\n");
  if (sep < 0) return null;

  const [urlLine = "", actionLine = ""] = trimmed.slice(0, sep).split("\n");
  const payload = trimmed.slice(sep + 2);
  const fields: PreviewField[] = [
    { label: "URL", value: urlLine.slice(5) },
    { label: "Action", value: actionLine.slice(8) },
  ];
  if (actionLine === "Action: snapshot") {
    fields.push({
      label: "Shares",
      value: "Visible text and controls with your model",
    });
  }
  if (payload === "{}") return { fields, body: "" };

  try {
    const data = JSON.parse(payload) as Record<string, unknown>;
    const control = data.control as Record<string, unknown> | undefined;
    if (control && typeof control === "object") {
      const label = String(control.label || control.name || control.kind || "");
      fields.push({ label: "Target", value: `#${String(control.target)} · ${label}` });
    }
    if (
      typeof data.destination === "string" &&
      (data.destination !== data.url || Boolean(data.method))
    ) {
      const method = typeof data.method === "string" ? data.method.toUpperCase() : "";
      fields.push({
        label: "To",
        value: [method, data.destination].filter(Boolean).join(" "),
      });
    }
    if (typeof data.option === "string" && data.option) {
      fields.push({ label: "Option", value: data.option });
    }
    if (typeof data.key === "string" && data.key) {
      fields.push({ label: "Key", value: data.key });
    }
    if (typeof data.direction === "string" && data.direction) {
      const scrollVal =
        typeof data.amount === "number"
          ? `${data.direction} (${data.amount}px)`
          : data.direction;
      fields.push({ label: "Scroll", value: scrollVal });
    }
    if (typeof data.value === "string") {
      return { fields, body: JSON.stringify(data.value) };
    }
    if (Array.isArray(data.fields)) {
      return {
        fields,
        body: data.fields.length ? JSON.stringify(data.fields, null, 2) : "",
      };
    }
    if (data.option || data.key || data.direction) {
      return { fields, body: "" };
    }
  } catch {
    // Keep the original payload visible if the preview format changes.
  }
  return { fields, body: payload };
}

export interface BrowserNoticeClassification {
  tone: "warn" | "error";
  message: string;
  isPre: boolean;
  action?: { label: string; kind: "connectors" | "permissions" };
}

/** Classifies `browser` failures so stale-snapshot/state blocks never falsely suggest Edit permissions. */
export function classifyBrowserNotice(
  decision: string,
  rawError: string,
): BrowserNoticeClassification | null {
  const trimmed = rawError.trim();
  const singleLine = trimmed.replace(/\s+/g, " ").trim();

  if (/allow cloud models/i.test(trimmed)) {
    return {
      tone: "warn",
      message: singleLine,
      isPre: false,
      action: { label: "Open Connectors", kind: "connectors" },
    };
  }

  const isPermissionBlock =
    /web access|permission|disabled|denied by policy|allowed workspace folder|private local chat/i.test(
      trimmed,
    );
  if (isPermissionBlock) {
    return {
      tone: "warn",
      message: singleLine,
      isPre: false,
      action: { label: "Edit permissions", kind: "permissions" },
    };
  }

  if (decision === "blocked") {
    return {
      tone: "warn",
      message: singleLine,
      isPre: false,
    };
  }

  return null;
}

export function shouldShowResumeTask(input: {
  justHandedBack: boolean;
  manual: boolean;
  hasUncertainOutcome: boolean;
  endedOnRejection?: boolean;
}): boolean {
  return (
    input.justHandedBack &&
    !input.manual &&
    !input.hasUncertainOutcome &&
    !input.endedOnRejection
  );
}

export function buildBrowserResumePrompt(input: {
  origin: string;
  taskPrompt?: string | null;
  completedSteps?: string[];
  rejectedActions?: string[];
}): string {
  const done = input.completedSteps?.length
    ? ` Already completed steps (do not repeat): ${input.completedSteps.join("; ")}.`
    : "";
  const rejected = input.rejectedActions?.length
    ? ` Rejected actions (do NOT retry or reconsider without a new explicit user request): ${input.rejectedActions.join("; ")}.`
    : "";
  const task = input.taskPrompt
    ? `Original task: ${input.taskPrompt}.`
    : "Continue the previous browser task.";
  return `I handed browser control back at ${input.origin}. Take a fresh snapshot first and continue from the current page. ${task}${done}${rejected}`;
}
