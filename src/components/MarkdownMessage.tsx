import { Fragment, memo, useEffect, useRef, useState } from "react";
import { Check, ChevronDown, Copy, FileSpreadsheet, FileText } from "@/components/icons";
import BeautifulCodeBlock from "@/components/primitives/CodeBlock";
import {
  GlassMenu,
  GlassMenuContent,
  GlassMenuItem,
  GlassMenuTrigger,
} from "@/components/liquid-glass/glass-menu";
import { StreamingCaret } from "@/components/ui/chatcn/streaming-caret";

interface MarkdownMessageProps {
  content: string;
  streaming?: boolean;
}

type Segment =
  | { type: "code"; lang: string; code: string }
  | { type: "text"; text: string };

type TextBlock =
  | { type: "heading"; level: number; text: string }
  | { type: "hr" }
  | { type: "ul"; items: string[] }
  | { type: "ol"; items: string[] }
  | { type: "quote"; lines: string[] }
  | { type: "table"; headers: string[]; rows: string[][] }
  | { type: "paragraph"; lines: string[] };

function splitCodeBlocks(input: string): Segment[] {
  const segments: Segment[] = [];
  const normalized = input.replace(/\r\n/g, "\n");
  const fenceRegex = /```([^\n]*)\n([\s\S]*?)```/g;

  let lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = fenceRegex.exec(normalized)) !== null) {
    if (match.index > lastIndex) {
      segments.push({ type: "text", text: normalized.slice(lastIndex, match.index) });
    }
    const info = match[1].trim().split(/\s+/)[0] || "text";
    segments.push({
      type: "code",
      lang: info,
      code: match[2].replace(/\n$/, ""),
    });
    lastIndex = fenceRegex.lastIndex;
  }

  if (lastIndex < normalized.length) {
    const rest = normalized.slice(lastIndex);
    const openIdx = rest.indexOf("```");
    if (openIdx !== -1) {
      if (openIdx > 0) {
        segments.push({ type: "text", text: rest.slice(0, openIdx) });
      }
      const afterFence = rest.slice(openIdx + 3);
      const newlineIdx = afterFence.indexOf("\n");
      const info =
        newlineIdx === -1
          ? afterFence.trim().split(/\s+/)[0] || "text"
          : afterFence.slice(0, newlineIdx).trim().split(/\s+/)[0] || "text";
      const code = newlineIdx === -1 ? "" : afterFence.slice(newlineIdx + 1);
      segments.push({ type: "code", lang: info, code });
    } else {
      segments.push({ type: "text", text: rest });
    }
  }

  return segments;
}

function splitTableCells(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split("|").map((cell) => cell.trim());
}

function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes("|") || !trimmed.includes("-")) return false;
  const cells = splitTableCells(trimmed);
  return cells.length > 0 && cells.every((c) => /^:?-{3,}:?$/.test(c));
}

function parseTextBlocks(text: string): TextBlock[] {
  const lines = text.split("\n");
  const blocks: TextBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (trimmed.length === 0) {
      i++;
      continue;
    }

    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push({ type: "hr" });
      i++;
      continue;
    }

    const headingMatch = /^(#{1,4})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      blocks.push({
        type: "heading",
        level: headingMatch[1].length,
        text: headingMatch[2],
      });
      i++;
      continue;
    }

    if (trimmed.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headers = splitTableCells(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim().includes("|") && lines[i].trim().length > 0) {
        rows.push(splitTableCells(lines[i]));
        i++;
      }
      blocks.push({ type: "table", headers, rows });
      continue;
    }

    if (/^>\s?/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^>\s?/.test(lines[i].trim())) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i++;
      }
      blocks.push({ type: "quote", lines: quoteLines });
      continue;
    }

    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push({ type: "ul", items });
      continue;
    }

    if (/^\s*\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      blocks.push({ type: "ol", items });
      continue;
    }

    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        curTrim.length === 0 ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(curTrim) ||
        /^(#{1,4})\s+/.test(curTrim) ||
        /^>\s?/.test(curTrim) ||
        /^\s*[-*]\s+/.test(cur) ||
        /^\s*\d+\.\s+/.test(cur) ||
        (curTrim.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(cur);
      i++;
    }
    if (paraLines.length > 0) {
      blocks.push({ type: "paragraph", lines: paraLines });
    }
  }

  return blocks;
}

function renderInline(line: string, keyPrefix: string) {
  const tokens = line.split(/(`[^`]+`|\*\*[^*]+\*\*|\*(?!\s)[^*]+(?<!\s)\*)/g);
  return tokens.map((token, idx) => {
    const key = `${keyPrefix}-${idx}`;
    if (token.startsWith("`") && token.endsWith("`") && token.length > 2) {
      return (
        <code key={key} className="md-inline-code">
          {token.slice(1, -1)}
        </code>
      );
    }
    if (token.startsWith("**") && token.endsWith("**") && token.length > 4) {
      return <strong key={key}>{token.slice(2, -2)}</strong>;
    }
    if (token.startsWith("*") && token.endsWith("*") && token.length > 2) {
      return <em key={key}>{token.slice(1, -1)}</em>;
    }
    return <Fragment key={key}>{token}</Fragment>;
  });
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  return (
    <div className="my-2">
      <BeautifulCodeBlock
        variant="Code"
        filename={lang || "text"}
        code={code}
        lines={code.split("\n")}
      />
    </div>
  );
}

function TableBlock({
  headers,
  rows,
  keyPrefix,
}: {
  headers: string[];
  rows: string[][];
  keyPrefix: string;
}) {
  const [copiedMode, setCopiedMode] = useState<"md" | "csv" | null>(null);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  async function copyTable(mode: "md" | "csv") {
    let text: string;
    if (mode === "csv") {
      const esc = (cell: string) => {
        const clean = cell.replace(/\r?\n/g, " ");
        return /[",]/.test(clean) ? `"${clean.replace(/"/g, '""')}"` : clean;
      };
      text = [
        headers.map(esc).join(","),
        ...rows.map((r) => headers.map((_, idx) => esc(r[idx] ?? "")).join(",")),
      ].join("\n");
    } else {
      const headerRow = `| ${headers.join(" | ")} |`;
      const sepRow = `| ${headers.map(() => "---").join(" | ")} |`;
      const bodyRows = rows.map(
        (r) => `| ${headers.map((_, idx) => r[idx] ?? "").join(" | ")} |`,
      );
      text = [headerRow, sepRow, ...bodyRows].join("\n");
    }
    try {
      await navigator.clipboard.writeText(text);
      setCopiedMode(mode);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => setCopiedMode(null), 1600);
    } catch {
      // Clipboard unavailable.
    }
  }

  return (
    <div className="md-table-card">
      <div className="md-table-wrap">
        <table className="md-table">
          <thead>
            <tr>
              {headers.map((h, hIdx) => (
                <th key={`${keyPrefix}-th-${hIdx}`}>{renderInline(h, `${keyPrefix}-th-${hIdx}`)}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, rIdx) => (
              <tr key={`${keyPrefix}-tr-${rIdx}`}>
                {headers.map((_, cIdx) => (
                  <td key={`${keyPrefix}-td-${rIdx}-${cIdx}`}>
                    {renderInline(row[cIdx] ?? "", `${keyPrefix}-td-${rIdx}-${cIdx}`)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="md-table-card__actions">
        <GlassMenu tempo="quick">
          <GlassMenuTrigger
            className="wisk-glass-trigger wisk-glass-trigger--pill"
            aria-label="Table actions"
          >
            {copiedMode ? (
              <Check size={13} strokeWidth={1.5} aria-hidden="true" />
            ) : (
              <Copy size={13} strokeWidth={1.5} aria-hidden="true" />
            )}
            <span>
              {copiedMode === "csv"
                ? "Copied CSV"
                : copiedMode === "md"
                  ? "Copied Markdown"
                  : "Copy table"}
            </span>
            <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
          </GlassMenuTrigger>
          <GlassMenuContent
            side="bottom"
            align="end"
            sideOffset={6}
            className="wisk-glass-menu"
          >
            <GlassMenuItem
              className="wisk-glass-menu__item"
              onSelect={() => void copyTable("md")}
            >
              <FileText size={15} strokeWidth={1.5} aria-hidden="true" />
              <span>Copy as Markdown</span>
            </GlassMenuItem>
            <GlassMenuItem
              className="wisk-glass-menu__item"
              onSelect={() => void copyTable("csv")}
            >
              <FileSpreadsheet size={15} strokeWidth={1.5} aria-hidden="true" />
              <span>Copy as CSV</span>
            </GlassMenuItem>
          </GlassMenuContent>
        </GlassMenu>
      </div>
    </div>
  );
}

function renderBlocks(text: string, segIdx: number, showInlineCaret: boolean) {
  const blocks = parseTextBlocks(text);

  return blocks.map((block, bIdx) => {
    const key = `s${segIdx}-b${bIdx}`;
    const isLastBlock = showInlineCaret && bIdx === blocks.length - 1;
    const caret = isLastBlock ? <StreamingCaret status="streaming" /> : null;

    switch (block.type) {
      case "hr":
        return <hr key={key} className="md-hr" />;
      case "heading": {
        const cls =
          block.level === 1
            ? "md-heading md-heading--lg"
            : block.level >= 3
              ? "md-heading md-heading--sm"
              : "md-heading";
        return (
          <h4 key={key} className={cls}>
            {renderInline(block.text, key)}
            {caret}
          </h4>
        );
      }
      case "ul":
        return (
          <ul key={key} className="md-list">
            {block.items.map((item, idx) => (
              <li key={`${key}-li-${idx}`}>
                {renderInline(item, `${key}-li-${idx}`)}
                {isLastBlock && idx === block.items.length - 1 ? caret : null}
              </li>
            ))}
          </ul>
        );
      case "ol":
        return (
          <ol key={key} className="md-list">
            {block.items.map((item, idx) => (
              <li key={`${key}-ol-${idx}`}>
                {renderInline(item, `${key}-ol-${idx}`)}
                {isLastBlock && idx === block.items.length - 1 ? caret : null}
              </li>
            ))}
          </ol>
        );
      case "quote":
        return (
          <blockquote key={key} className="md-quote">
            {block.lines.map((line, idx) => (
              <Fragment key={`${key}-q-${idx}`}>
                {idx > 0 && <br />}
                {renderInline(line, `${key}-q-${idx}`)}
                {isLastBlock && idx === block.lines.length - 1 ? caret : null}
              </Fragment>
            ))}
          </blockquote>
        );
      case "table":
        return (
          <TableBlock
            key={key}
            headers={block.headers}
            rows={block.rows}
            keyPrefix={key}
          />
        );
      case "paragraph":
        return (
          <p key={key} className="md-paragraph">
            {block.lines.map((line, lIdx) => (
              <Fragment key={`${key}-l-${lIdx}`}>
                {lIdx > 0 && <br />}
                {renderInline(line, `${key}-l-${lIdx}`)}
                {isLastBlock && lIdx === block.lines.length - 1 ? caret : null}
              </Fragment>
            ))}
          </p>
        );
    }
  });
}

export const MarkdownMessage = memo(function MarkdownMessage({
  content,
  streaming = false,
}: MarkdownMessageProps) {
  const segments = splitCodeBlocks(content);
  const lastSeg = segments[segments.length - 1];
  const trailingCaretOutside =
    streaming && (!lastSeg || lastSeg.type === "code" || !lastSeg.text.trim());

  return (
    <div className="md-content">
      {segments.map((seg, idx) =>
        seg.type === "code" ? (
          <CodeBlock key={`code-${idx}`} lang={seg.lang} code={seg.code} />
        ) : (
          <Fragment key={`text-${idx}`}>
            {renderBlocks(seg.text, idx, streaming && idx === segments.length - 1)}
          </Fragment>
        ),
      )}
      {trailingCaretOutside && (
        <div className="md-streaming-tail">
          <StreamingCaret status="streaming" />
        </div>
      )}
    </div>
  );
});
