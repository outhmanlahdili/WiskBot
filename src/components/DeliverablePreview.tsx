import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime, openWorkspacePath } from "../api/bots";
import { outputPaths, parseCsv } from "../lib/deliverables";
import type { ToolCallRecord } from "../types/bot";
import { describeTool } from "./ToolCallBlock";
import { MarkdownMessage } from "./MarkdownMessage";
import { Copy, ExternalLink, FileSpreadsheet, FileText, FolderOpen, Maximize, Minimize, Save, X } from "./icons";
import { Dialog, DialogClose, DialogContent, DialogTitle, DialogTrigger } from "./ui/dialog";
import "../styles/deliverables.css";

type Preview = { path: string; kind: "html" | "md" | "csv"; content: string };

function safePage(content: string) {
  // Template contents are inert. Remove navigation, including within the sandbox itself.
  const template = document.createElement("template");
  template.innerHTML = content;
  template.content.querySelectorAll(
    "meta,base,link,script,template,iframe,frame,object,embed,animate,set,foreignObject,noscript",
  ).forEach(node => node.remove());
  for (const node of template.content.querySelectorAll("*")) {
    for (const attr of Array.from(node.attributes)) {
      if (/^on|^(href|action|formaction|ping|target|srcdoc)$/i.test(attr.localName)) node.removeAttributeNode(attr);
    }
  }
  return '<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'; img-src data:; base-uri \'none\'; form-action \'none\'; frame-src \'none\'">' +
    '<meta name="referrer" content="no-referrer">' + template.innerHTML;
}

function renderPreview(file: Preview) {
  if (!file.content) return <p>This file is empty.</p>;
  if (file.kind === "html") {
    return <iframe title="HTML preview" sandbox="" referrerPolicy="no-referrer" srcDoc={safePage(file.content)} />;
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
    try { return renderPreview(file); }
    catch (e) { return <p role="alert">{message(e)}</p>; }
  }, [file, error]);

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
