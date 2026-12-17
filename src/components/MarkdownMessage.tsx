import { Fragment, memo, useEffect, useRef, useState } from "react";
import { Check, Copy } from "lucide-react";

interface MarkdownMessageProps {
  content: string;
}

type Segment =
  | { type: "code"; lang: string; code: string }
  | { type: "text"; text: string };

type TextBlock =
  | { type: "heading"; level: number; text: string }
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

    // Headings (# to ####)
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

    // Markdown table (header row + separator row + optional body rows)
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

    // Blockquote
    if (/^>\s?/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^>\s?/.test(lines[i].trim())) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i++;
      }
      blocks.push({ type: "quote", lines: quoteLines });
      continue;
    }

    // Unordered list
    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push({ type: "ul", items });
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      blocks.push({ type: "ol", items });
      continue;
    }

    // Paragraph (collect consecutive non-special lines)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        curTrim.length === 0 ||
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
  // Match inline code, bold (**...**), or italic (*...* with non-space edges to avoid `2 * 3 * 4`).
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
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => setCopied(false), 1600);
    } catch {
      // Clipboard may be unavailable; fail quietly.
    }
  }

  return (
    <div className="md-code-block">
      <div className="md-code-block__header">
        <span className="md-code-block__lang">{lang}</span>
        <button
          type="button"
          className="md-code-block__copy"
          onClick={() => void handleCopy()}
          aria-label="Copy code block"
        >
          {copied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
          <span>{copied ? "Copied" : "Copy"}</span>
        </button>
      </div>
      <pre className="md-code-block__pre">
        <code>{code}</code>
      </pre>
    </div>
  );
}

function renderBlocks(text: string, segIdx: number) {
  const blocks = parseTextBlocks(text);

  return blocks.map((block, bIdx) => {
    const key = `s${segIdx}-b${bIdx}`;
    switch (block.type) {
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
          </h4>
        );
      }
      case "ul":
        return (
          <ul key={key} className="md-list">
            {block.items.map((item, idx) => (
              <li key={`${key}-li-${idx}`}>{renderInline(item, `${key}-li-${idx}`)}</li>
            ))}
          </ul>
        );
      case "ol":
        return (
          <ol key={key} className="md-list">
            {block.items.map((item, idx) => (
              <li key={`${key}-ol-${idx}`}>{renderInline(item, `${key}-ol-${idx}`)}</li>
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
              </Fragment>
            ))}
          </blockquote>
        );
      case "table":
        return (
          <div key={key} className="md-table-wrap">
            <table className="md-table">
              <thead>
                <tr>
                  {block.headers.map((h, hIdx) => (
                    <th key={`${key}-th-${hIdx}`}>{renderInline(h, `${key}-th-${hIdx}`)}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {block.rows.map((row, rIdx) => (
                  <tr key={`${key}-tr-${rIdx}`}>
                    {block.headers.map((_, cIdx) => (
                      <td key={`${key}-td-${rIdx}-${cIdx}`}>
                        {renderInline(row[cIdx] ?? "", `${key}-td-${rIdx}-${cIdx}`)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
      case "paragraph":
        return (
          <p key={key} className="md-paragraph">
            {block.lines.map((line, lIdx) => (
              <Fragment key={`${key}-l-${lIdx}`}>
                {lIdx > 0 && <br />}
                {renderInline(line, `${key}-l-${lIdx}`)}
              </Fragment>
            ))}
          </p>
        );
    }
  });
}

export const MarkdownMessage = memo(function MarkdownMessage({ content }: MarkdownMessageProps) {
  const segments = splitCodeBlocks(content);

  return (
    <div className="md-content">
      {segments.map((seg, idx) =>
        seg.type === "code" ? (
          <CodeBlock key={`code-${idx}`} lang={seg.lang} code={seg.code} />
        ) : (
          <Fragment key={`text-${idx}`}>{renderBlocks(seg.text, idx)}</Fragment>
        ),
      )}
    </div>
  );
});
