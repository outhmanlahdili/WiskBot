import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime, openExternalUrl, openWorkspacePath } from "../api/bots";
import { outputPaths, parseCsv } from "../lib/deliverables";
import type { ToolCallRecord } from "../types/bot";
import { describeTool } from "./ToolCallBlock";
import { MarkdownMessage } from "./MarkdownMessage";
import { Copy, ExternalLink, FileSpreadsheet, FileText, FolderOpen, Maximize, Minimize, Save, X } from "./icons";
import { Dialog, DialogClose, DialogContent, DialogTitle, DialogTrigger } from "./ui/dialog";
import "../styles/deliverables.css";

type Preview = { path: string; kind: "html" | "md" | "csv"; content: string };

function makePreviewToken(): string {
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  return `${Date.now().toString(16)}${Math.random().toString(16).slice(2, 18)}`;
}

function safeHttpUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" || parsed.protocol === "http:" ? parsed.href : null;
  } catch {
    return null;
  }
}

function safePage(content: string, nonce: string) {
  // Template contents are inert. Strip scripts, unsafe tags, and non-http(s) links.
  const template = document.createElement("template");
  template.innerHTML = content;
  template.content.querySelectorAll(
    "meta,base,link,script,template,iframe,frame,object,embed,animate,set,foreignObject,noscript",
  ).forEach(node => node.remove());
  for (const node of template.content.querySelectorAll("*")) {
    node.removeAttribute("data-wisk-href");
    const isAnchor = node.tagName === "A" && node.namespaceURI === "http://www.w3.org/1999/xhtml";
    let safeHref: string | null = null;
    for (const attr of Array.from(node.attributes)) {
      if (/^on|^(action|formaction|ping|target|srcdoc|xlink:href)$/i.test(attr.localName)) {
        node.removeAttributeNode(attr);
      } else if (attr.localName.toLowerCase() === "href") {
        if (isAnchor) {
          safeHref = safeHttpUrl(attr.value);
        }
        if (!safeHref) {
          node.removeAttributeNode(attr);
        }
      }
    }
    if (safeHref) {
      node.setAttribute("href", safeHref);
      node.setAttribute("data-wisk-href", safeHref);
      node.setAttribute("rel", "noopener noreferrer");
      if (!node.hasAttribute("title")) {
        node.setAttribute("title", safeHref);
      }
    }
  }
  const bridge =
    `<script nonce="${nonce}">` +
    `document.addEventListener("click",function(e){` +
    `var a=e.target&&e.target.closest?e.target.closest("a[data-wisk-href]"):null;` +
    `if(!a)return;e.preventDefault();` +
    `parent.postMessage({type:"wiskbot:open-link",token:"${nonce}",url:a.getAttribute("data-wisk-href")},"*");` +
    `});` +
    `</script>`;
  return (
    `<!doctype html>` +
    `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; script-src 'nonce-${nonce}'">` +
    `<meta name="referrer" content="no-referrer">` +
    `<style>a[data-wisk-href]{cursor:pointer;}</style>` +
    template.innerHTML +
    bridge
  );
}

function renderPreview(file: Preview, iframeRef: RefObject<HTMLIFrameElement | null>, linkToken: string) {
  if (!file.content) return <p>This file is empty.</p>;
  if (file.kind === "html") {
    return (
      <iframe
        ref={iframeRef}
        title="HTML preview"
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        srcDoc={safePage(file.content, linkToken)}
      />
    );
  }
  if (file.kind === "md") return <MarkdownMessage content={file.content} />;
  const { rows, truncated } = parseCsv(file.content);
  return <>
    {truncated && <p>Showing the first 200 rows.</p>}
    <table><tbody>{rows.map((row, i) => {
      return (
        <tr key={i}>
          {row.map((value, j) =>
            i === 0 ? (
              <th key={j} scope="col">{value}</th>
            ) : (
              <td key={j}>{value}</td>
            ),
          )}
        </tr>
      );
    })}</tbody></table>
  </>;
}

function message(error: unknown) {
  return typeof error === "string" ? error : (error as Error)?.message || "File unavailable.";
}

function LivePreview({ botId, relativePath }: { botId: string; relativePath: string }) {
  const [file, setFile] = useState<Preview>();
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [expanded, setExpanded] = useState(false);
  const [retryTick, setRetryTick] = useState(0);
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const linkToken = useMemo(() => makePreviewToken(), []);
  useEffect(() => {
    function onMessage(event: MessageEvent) {
      if (event.source !== iframeRef.current?.contentWindow) return;
      const data = event.data as { type?: unknown; token?: unknown; url?: unknown } | null;
      if (!data || typeof data !== "object") return;
      if (data.type !== "wiskbot:open-link" || data.token !== linkToken || typeof data.url !== "string") return;
      const valid = safeHttpUrl(data.url);
      if (valid) void act(openExternalUrl(valid));
    }
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [linkToken]);
  useEffect(() => {
    let stopped = false;
    let timer: number;
    async function refresh() {
      try {
        const next = await invoke<Preview>("preview_output", { botId, relativePath });
        if (stopped) return;
        setFile(prev => prev?.content === next.content && prev.path === next.path ? prev : next);
        setError("");
      } catch (e) {
        if (stopped) return;
        // Keep the last rendered preview during transient file-rewrite locks on Windows.
        setError(message(e));
      }
      timer = window.setTimeout(refresh, 2000);
    }
    void refresh();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [botId, relativePath, retryTick]);

  const body = useMemo(() => {
    if (!file) return error ? null : <p role="status">Loading preview...</p>;
    try { return renderPreview(file, iframeRef, linkToken); }
    catch (e) { return <p role="alert">{message(e)}</p>; }
  }, [file, error, linkToken]);

  async function act(operation: Promise<unknown>, success = "") {
    setNotice("");
    try { if (await operation !== false) setNotice(success); }
    catch (e) { setNotice(message(e)); }
  }

  const FileIcon = relativePath.toLowerCase().endsWith(".csv") ? FileSpreadsheet : FileText;
  const sizeLabel = expanded ? "Restore preview" : "Expand preview";
  return <>
    <header className="output-toolbar">
      <DialogTitle className="output-title" title={relativePath}>
        <FileIcon size={18} aria-hidden="true" />
        <span className="truncate">{relativePath}</span>
      </DialogTitle>
      <div className="output-actions">
        <button type="button" title="Open" aria-label="Open" disabled={!file}
          onClick={() => void act(openWorkspacePath(botId, relativePath, false))}>
          <ExternalLink size={16} aria-hidden="true" /><span>Open</span>
        </button>
        <button type="button" title="Open folder" aria-label="Open folder" disabled={!file}
          onClick={() => void act(openWorkspacePath(botId, relativePath, true))}>
          <FolderOpen size={16} aria-hidden="true" /><span>Open folder</span>
        </button>
        <button type="button" title="Copy path" aria-label="Copy path" disabled={!file}
          onClick={() => file && void act(navigator.clipboard.writeText(file.path), "Path copied")}>
          <Copy size={16} aria-hidden="true" /><span>Copy path</span>
        </button>
        <button type="button" className="output-save" disabled={!file}
          onClick={() => void act(invoke("save_output_copy", { botId, relativePath }), "Copy saved")}>
          <Save size={16} aria-hidden="true" />Save copy
        </button>
      </div>
      <button type="button" className="output-expand" title={sizeLabel} aria-label={sizeLabel}
        aria-pressed={expanded} onClick={() => setExpanded(prev => !prev)}>
        {expanded ? <Minimize size={16} aria-hidden="true" /> : <Maximize size={16} aria-hidden="true" />}
      </button>
      <DialogClose title="Close preview" aria-label="Close preview">
        <X size={16} aria-hidden="true" />
      </DialogClose>
    </header>
    <div className="output-feedback">
      {error && <p role="alert">
        {error}{" "}
        <button type="button" className="underline" onClick={() => setRetryTick(t => t + 1)}>Retry</button>
      </p>}
      <span role="status">{notice}</span>
    </div>
    <div className="output-body">{body}</div>
  </>;
}

export function Deliverables({ botId, tools, answer }: {
  botId?: string; tools?: ToolCallRecord[]; answer: string;
}) {
  const toolTargets = useMemo(
    () =>
      (tools ?? [])
        .filter((t) => t.ok && ["write_file", "read_file", "edit_file"].includes(t.tool))
        .map((t) => describeTool(t).target?.replace(/ \((?:lines |from line |up to line )[\d-]+\)$/, "") ?? ""),
    [tools],
  );
  const candidatePaths = useMemo(() => outputPaths(answer, toolTargets), [answer, toolTargets]);
  const confirmedSet = useMemo(
    () => new Set(outputPaths("", toolTargets).map((p) => p.toLowerCase())),
    [toolTargets],
  );
  const [verifiedPaths, setVerifiedPaths] = useState<string[]>(() =>
    candidatePaths.filter((p) => confirmedSet.has(p.toLowerCase())),
  );

  useEffect(() => {
    if (!botId || !isTauriRuntime() || candidatePaths.length === 0) {
      setVerifiedPaths([]);
      return;
    }
    const immediate = candidatePaths.filter((p) => confirmedSet.has(p.toLowerCase()));
    const unverified = candidatePaths.filter((p) => !confirmedSet.has(p.toLowerCase()));
    setVerifiedPaths(immediate);
    if (unverified.length === 0) return;

    let cancelled = false;
    void Promise.all(
      unverified.map(async (relativePath) => {
        try {
          await invoke("preview_output", { botId, relativePath });
          return relativePath;
        } catch {
          return null;
        }
      }),
    ).then((found) => {
      if (cancelled) return;
      const existing = found.filter((p): p is string => p !== null);
      if (existing.length === 0) return;
      const keep = new Set([...immediate, ...existing].map((p) => p.toLowerCase()));
      setVerifiedPaths(candidatePaths.filter((p) => keep.has(p.toLowerCase())));
    });
    return () => {
      cancelled = true;
    };
  }, [botId, candidatePaths, confirmedSet]);

  if (!botId || !isTauriRuntime() || verifiedPaths.length === 0) return null;
  return <div className="output-links">{verifiedPaths.map(relativePath =>
    <Dialog key={botId + "/" + relativePath}>
      <DialogTrigger className="output-chip" title={relativePath} aria-label={"Preview " + relativePath}>
        {relativePath.toLowerCase().endsWith(".csv")
          ? <FileSpreadsheet size={17} aria-hidden="true" />
          : <FileText size={17} aria-hidden="true" />}
        <span className="truncate">{relativePath.split("/").pop()}</span>
        {relativePath.includes("/") && <small className="truncate">{relativePath.slice(0, relativePath.lastIndexOf("/"))}</small>}
        <span className="output-chip__action">Preview</span>
      </DialogTrigger>
      <DialogContent showCloseButton={false} className="output-dialog" aria-describedby={undefined}>
        <LivePreview botId={botId} relativePath={relativePath} />
      </DialogContent>
    </Dialog>
  )}</div>;
}
