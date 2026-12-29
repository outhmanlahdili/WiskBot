import { Fragment, memo, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ChevronUpIcon, Copy, FileSpreadsheet, FileText } from "@/components/icons";
import {
  GlassMenu,
  GlassMenuContent,
  GlassMenuItem,
  GlassMenuTrigger,
} from "@/components/liquid-glass/glass-menu";
import { openExternalUrl } from "../api/bots";
import { StreamingCaret } from "@/components/ui/chatcn/streaming-caret";

interface MarkdownMessageProps {
  content: string;
  streaming?: boolean;
}

type Segment =
  | { type: "code"; lang: string; code: string; closed: boolean }
  | { type: "text"; text: string };

type TextBlock =
  | { type: "heading"; level: number; text: string }
  | { type: "hr" }
  | { type: "ul"; items: string[] }
  | { type: "ol"; items: string[]; start: number }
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
      closed: true,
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
      segments.push({ type: "code", lang: info, code, closed: false });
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

    const headingMatch = /^(#{1,6})\s+(.+)$/.exec(trimmed);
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
      const start = Number(line.match(/^\s*(\d+)\./)?.[1] ?? 1) || 1;
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      blocks.push({ type: "ol", items, start });
      continue;
    }

    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        curTrim.length === 0 ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(curTrim) ||
        /^(#{1,6})\s+/.test(curTrim) ||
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

function normalizeHttpUrl(raw: string): string | null {
  const trimmed = raw.trim();
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.toString();
    }
  } catch {
    return null;
  }
  return null;
}

function trimBareUrl(raw: string): { url: string; trailing: string } {
  let url = raw;
  let trailing = "";
  while (url.length > 0) {
    const last = url[url.length - 1];
    if (/[.,;:!?'"»]/.test(last)) {
      trailing = last + trailing;
      url = url.slice(0, -1);
    } else if (last === ")" && (url.match(/\(/g)?.length ?? 0) < (url.match(/\)/g)?.length ?? 0)) {
      trailing = last + trailing;
      url = url.slice(0, -1);
    } else if (last === "]" && (url.match(/\[/g)?.length ?? 0) < (url.match(/\]/g)?.length ?? 0)) {
      trailing = last + trailing;
      url = url.slice(0, -1);
    } else {
      break;
    }
  }
  return { url, trailing };
}

function renderInline(line: string, keyPrefix: string, depth = 0): React.ReactNode {
  if (depth >= 3) return line;
  const tokens = line.split(
    /(`[^`]+`|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|\*\*(?:[^*`]|`[^`]+`)+\*\*|\*(?!\s)(?:[^*`]|`[^`]+`)+(?<!\s)\*|https?:\/\/[^\s<>]+)/g,
  );
  return tokens.map((token, idx) => {
    const key = `${keyPrefix}-${idx}`;
    if (!token) return null;
    if (token.startsWith("`") && token.endsWith("`") && token.length > 2) {
      return (
        <code key={key} className="md-inline-code">
          {token.slice(1, -1)}
        </code>
      );
    }
    const mdLink = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(token);
    if (mdLink) {
      const safe = normalizeHttpUrl(mdLink[2]);
      if (safe) {
        return (
          <a
            key={key}
            href={safe}
            className="md-link"
            title={safe}
            onClick={(e) => {
              e.preventDefault();
              void openExternalUrl(safe);
            }}
          >
            {renderInline(mdLink[1], `${key}-a`, depth + 1)}
          </a>
        );
      }
    }
    if (/^https?:\/\//.test(token)) {
      const { url, trailing } = trimBareUrl(token);
      const safe = normalizeHttpUrl(url);
      if (safe) {
        return (
          <Fragment key={key}>
            <a
              href={safe}
              className="md-link"
              title={safe}
              onClick={(e) => {
                e.preventDefault();
                void openExternalUrl(safe);
              }}
            >
              {url}
            </a>
            {trailing}
          </Fragment>
        );
      }
    }
    if (token.startsWith("**") && token.endsWith("**") && token.length > 4) {
      return (
        <strong key={key}>
          {renderInline(token.slice(2, -2), `${key}-b`, depth + 1)}
        </strong>
      );
    }
    if (token.startsWith("*") && token.endsWith("*") && token.length > 2) {
      return (
        <em key={key}>
          {renderInline(token.slice(1, -1), `${key}-i`, depth + 1)}
        </em>
      );
    }
    return <Fragment key={key}>{token}</Fragment>;
  });
}

type TokenKind = "plain" | "comment" | "keyword" | "string" | "number" | "tag" | "attr" | "fn";

interface CodeToken {
  kind: TokenKind;
  text: string;
}

const WRAP_BY_DEFAULT_LANGS = new Set(["text", "txt", "plain", "markdown", "md", "log"]);
const MARKUP_LANGS = new Set(["html", "htm", "xml", "svg", "xhtml", "jsx", "tsx", "vue", "astro"]);
const HASH_COMMENT_LANGS = new Set([
  "py",
  "python",
  "sh",
  "bash",
  "zsh",
  "shell",
  "ps1",
  "powershell",
  "yaml",
  "yml",
  "toml",
  "ini",
  "env",
  "rb",
  "ruby",
  "r",
]);
const SQL_COMMENT_LANGS = new Set(["sql", "postgres", "sqlite", "mysql"]);
const CODE_KEYWORDS = new Set([
  // JS / TS
  "const", "let", "var", "function", "return", "if", "else", "for", "while", "do",
  "switch", "case", "break", "continue", "default", "import", "export", "from", "as",
  "type", "interface", "class", "extends", "implements", "new", "try", "catch",
  "finally", "throw", "async", "await", "typeof", "instanceof", "in", "of",
  "true", "false", "null", "undefined", "void", "this", "super",
  // Rust
  "fn", "pub", "mut", "struct", "enum", "impl", "trait", "match", "mod", "use",
  "crate", "where", "loop", "ref", "move", "unsafe", "extern", "Some", "None",
  "Ok", "Err", "Self", "self", "dyn", "static",
  // Python
  "def", "elif", "except", "pass", "lambda", "with", "yield", "raise", "and",
  "or", "not", "is", "True", "False", "global", "nonlocal", "class",
  // SQL / Shell / CSS
  "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
  "JOIN", "LEFT", "RIGHT", "INNER", "ON", "GROUP", "BY", "ORDER", "LIMIT", "CREATE",
  "TABLE", "DROP", "ALTER", "select", "from", "where", "insert", "into", "values",
  "update", "delete", "join", "then", "fi", "esac", "done", "echo", "export",
  "important",
]);

function pushToken(out: CodeToken[], kind: TokenKind, text: string) {
  if (!text) return;
  const last = out[out.length - 1];
  if (last && last.kind === kind) {
    last.text += text;
  } else {
    out.push({ kind, text });
  }
}

function tokenizeMarkup(code: string): CodeToken[] {
  const tokens: CodeToken[] = [];
  let i = 0;
  const len = code.length;

  while (i < len) {
    if (code.startsWith("<!--", i)) {
      const end = code.indexOf("-->", i + 4);
      const stop = end === -1 ? len : end + 3;
      pushToken(tokens, "comment", code.slice(i, stop));
      i = stop;
      continue;
    }

    if (code[i] === "<" && (code[i + 1] === "/" || code[i + 1] === "!" || /[A-Za-z]/.test(code[i + 1] ?? ""))) {
      const tagStart = i;
      i++;
      const isClosing = code[i] === "/";
      if (isClosing || code[i] === "!") i++;
      const nameStart = i;
      while (i < len && /[A-Za-z0-9:_-]/.test(code[i])) i++;
      const tagName = code.slice(nameStart, i).toLowerCase();
      pushToken(tokens, "tag", code.slice(tagStart, i));

      let isSelfClosing = false;
      while (i < len) {
        if (code[i] === ">") {
          pushToken(tokens, "tag", ">");
          i++;
          break;
        }
        if (code[i] === "/" && code[i + 1] === ">") {
          pushToken(tokens, "tag", "/>");
          isSelfClosing = true;
          i += 2;
          break;
        }
        if (/\s/.test(code[i])) {
          const ws = i;
          while (i < len && /\s/.test(code[i])) i++;
          pushToken(tokens, "plain", code.slice(ws, i));
          continue;
        }
        if (code[i] === '"' || code[i] === "'") {
          const q = code[i];
          let j = i + 1;
          while (j < len && code[j] !== q) {
            if (code[j] === "\\") j++;
            j++;
          }
          const stop = Math.min(j + 1, len);
          pushToken(tokens, "string", code.slice(i, stop));
          i = stop;
          continue;
        }
        if (/[A-Za-z_:@.-]/.test(code[i])) {
          const attrStart = i;
          while (i < len && /[A-Za-z0-9_:@.-]/.test(code[i])) i++;
          pushToken(tokens, "attr", code.slice(attrStart, i));
          continue;
        }
        pushToken(tokens, "plain", code[i]);
        i++;
      }

      if (!isClosing && !isSelfClosing && (tagName === "style" || tagName === "script")) {
        const closeRe = new RegExp(`</${tagName}\\s*>`, "ig");
        closeRe.lastIndex = i;
        const closeMatch = closeRe.exec(code);
        const innerEnd = closeMatch ? closeMatch.index : len;
        if (innerEnd > i) {
          const inner = code.slice(i, innerEnd);
          const embedded = tokenizeGeneric(inner, tagName === "style" ? "css" : "js");
          for (const tok of embedded) {
            pushToken(tokens, tok.kind, tok.text);
          }
          i = innerEnd;
        }
      }
      continue;
    }

    const nextLt = code.indexOf("<", i + 1);
    const stop = nextLt === -1 ? len : nextLt;
    pushToken(tokens, "plain", code.slice(i, stop));
    i = stop;
  }

  return tokens;
}

function tokenizeGeneric(code: string, lang: string): CodeToken[] {
  const tokens: CodeToken[] = [];
  const lower = lang.toLowerCase();
  const allowHashComment = HASH_COMMENT_LANGS.has(lower);
  const allowSqlComment = SQL_COMMENT_LANGS.has(lower);
  const allowSlashComment = !allowHashComment;
  let i = 0;
  const len = code.length;

  while (i < len) {
    const ch = code[i];
    const next = code[i + 1];

    // Block comment /* ... */
    if (allowSlashComment && ch === "/" && next === "*") {
      const end = code.indexOf("*/", i + 2);
      const stop = end === -1 ? len : end + 2;
      pushToken(tokens, "comment", code.slice(i, stop));
      i = stop;
      continue;
    }
    // Line comment //
    if (allowSlashComment && !allowHashComment && ch === "/" && next === "/") {
      const end = code.indexOf("\n", i + 2);
      const stop = end === -1 ? len : end;
      pushToken(tokens, "comment", code.slice(i, stop));
      i = stop;
      continue;
    }
    // Line comment # (only for hash-comment languages)
    if (allowHashComment && ch === "#") {
      const end = code.indexOf("\n", i + 1);
      const stop = end === -1 ? len : end;
      pushToken(tokens, "comment", code.slice(i, stop));
      i = stop;
      continue;
    }
    // SQL line comment --
    if (allowSqlComment && ch === "-" && next === "-") {
      const end = code.indexOf("\n", i + 2);
      const stop = end === -1 ? len : end;
      pushToken(tokens, "comment", code.slice(i, stop));
      i = stop;
      continue;
    }
    // String literals
    if (ch === '"' || ch === "'" || ch === "`") {
      let j = i + 1;
      while (j < len && code[j] !== ch) {
        if (code[j] === "\\") j++;
        j++;
      }
      const stop = Math.min(j + 1, len);
      pushToken(tokens, "string", code.slice(i, stop));
      i = stop;
      continue;
    }
    // CSS at-rules (@media, @keyframes, @import, ...)
    if ((lower === "css" || lower === "scss") && ch === "@" && /[A-Za-z-]/.test(next ?? "")) {
      let j = i + 1;
      while (j < len && /[A-Za-z0-9_-]/.test(code[j])) j++;
      pushToken(tokens, "keyword", code.slice(i, j));
      i = j;
      continue;
    }
    // CSS hex colors (#fff, #1a1a1a, ...)
    if ((lower === "css" || lower === "scss") && ch === "#" && /[0-9A-Fa-f]{3}/.test(code.slice(i + 1, i + 4))) {
      let j = i + 1;
      while (j < len && /[0-9A-Fa-f]/.test(code[j])) j++;
      const hexLen = j - i - 1;
      if (hexLen === 3 || hexLen === 4 || hexLen === 6 || hexLen === 8) {
        pushToken(tokens, "number", code.slice(i, j));
        i = j;
        continue;
      }
    }
    // Numbers (including CSS units & hex)
    if (/[0-9]/.test(ch) && (i === 0 || !/[A-Za-z0-9_$]/.test(code[i - 1]))) {
      let j = i;
      if (ch === "0" && (next === "x" || next === "X" || next === "b" || next === "B")) {
        j += 2;
        while (j < len && /[0-9A-Fa-f_]/.test(code[j])) j++;
      } else {
        while (j < len && /[0-9._]/.test(code[j])) j++;
        if (lower === "css" || lower === "scss") {
          while (j < len && /[a-z%]/.test(code[j])) j++;
        }
      }
      pushToken(tokens, "number", code.slice(i, j));
      i = j;
      continue;
    }
    // Identifiers / keywords / CSS properties / function calls
    if (/[A-Za-z_$]/.test(ch)) {
      const isCss = lower === "css" || lower === "scss";
      let j = i + 1;
      while (j < len && /[A-Za-z0-9_$-]/.test(code[j]) && (isCss || code[j] !== "-")) j++;
      const word = code.slice(i, j);
      if (isCss) {
        let k = j;
        while (k < len && (code[k] === " " || code[k] === "\t")) k++;
        if (code[k] === ":" && code[k + 1] !== ":") {
          pushToken(tokens, "attr", word);
          i = j;
          continue;
        }
      }
      if (CODE_KEYWORDS.has(word)) {
        pushToken(tokens, "keyword", word);
      } else if (code[j] === "(") {
        pushToken(tokens, "fn", word);
      } else {
        pushToken(tokens, "plain", word);
      }
      i = j;
      continue;
    }

    pushToken(tokens, "plain", ch);
    i++;
  }

  return tokens;
}

function splitTokensIntoLines(tokens: CodeToken[]): CodeToken[][] {
  const lines: CodeToken[][] = [[]];
  for (const tok of tokens) {
    if (!tok.text.includes("\n")) {
      lines[lines.length - 1].push(tok);
      continue;
    }
    const parts = tok.text.split("\n");
    parts.forEach((part, idx) => {
      if (idx > 0) lines.push([]);
      if (part.length > 0) {
        lines[lines.length - 1].push({ kind: tok.kind, text: part });
      }
    });
  }
  return lines;
}

function tokenizeCodeLines(code: string, lang: string): CodeToken[][] {
  const lower = lang.toLowerCase();
  if (WRAP_BY_DEFAULT_LANGS.has(lower)) {
    return code.split("\n").map((line) => (line ? [{ kind: "plain", text: line }] : []));
  }
  const tokens = MARKUP_LANGS.has(lower) ? tokenizeMarkup(code) : tokenizeGeneric(code, lower);
  return splitTokensIntoLines(tokens);
}

async function copyTextSafe(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.top = "-9999px";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(ta);
      return ok;
    } catch {
      return false;
    }
  }
}

const COLLAPSE_THRESHOLD = 22;

const CodeBlock = memo(function CodeBlock({
  lang,
  code,
  closed = true,
}: {
  lang: string;
  code: string;
  closed?: boolean;
}) {
  const normalizedLang = (lang || "text").toLowerCase();
  const [wrapped, setWrapped] = useState(() => WRAP_BY_DEFAULT_LANGS.has(normalizedLang));
  const [copied, setCopied] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  const rawLines = useMemo(() => code.split("\n"), [code]);
  const highlightedLines = useMemo(() => {
    if (!closed) return null;
    return tokenizeCodeLines(code, normalizedLang);
  }, [closed, code, normalizedLang]);

  async function handleCopy() {
    const ok = await copyTextSafe(code);
    if (!ok) return;
    setCopied(true);
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => setCopied(false), 1600);
  }

  const lineCount = rawLines.length;
  const isCollapsible = closed && lineCount > COLLAPSE_THRESHOLD;
  const isCollapsed = isCollapsible && !expanded;

  return (
    <div className="md-code-block" data-lang={normalizedLang}>
      <div className="md-code-block__header">
        <div className="md-code-block__meta">
          <span className="md-code-block__lang">{normalizedLang}</span>
          {lineCount >= 25 && (
            <span className="md-code-block__count">· {lineCount} lines</span>
          )}
        </div>
        <div className="md-code-block__actions">
          <button
            type="button"
            className="md-code-block__btn"
            aria-pressed={wrapped}
            aria-label="Toggle word wrap"
            data-active={wrapped ? "true" : undefined}
            onClick={() => setWrapped((prev) => !prev)}
          >
            Wrap
          </button>
          <button
            type="button"
            className="md-code-block__btn"
            aria-label={copied ? "Copied" : "Copy code"}
            data-copied={copied ? "true" : undefined}
            onClick={() => void handleCopy()}
          >
            {copied ? (
              <Check size={13} strokeWidth={1.5} aria-hidden="true" />
            ) : (
              <Copy size={13} strokeWidth={1.5} aria-hidden="true" />
            )}
            <span>{copied ? "Copied" : "Copy"}</span>
          </button>
        </div>
      </div>
      <div className="md-code-block__body-wrap">
        <div
          className="md-code-block__body"
          data-wrap={wrapped ? "true" : undefined}
          data-collapsed={isCollapsed ? "true" : undefined}
        >
          <pre className="md-code-block__pre">
            <code>
              {highlightedLines
                ? highlightedLines.map((lineTokens, idx) => (
                    <span key={idx} className="md-code-block__line">
                      <span className="md-code-block__ln" aria-hidden="true">
                        {idx + 1}
                      </span>
                      <span className="md-code-block__code">
                        {lineTokens.length > 0
                          ? lineTokens.map((tok, tIdx) =>
                              tok.kind === "plain" ? (
                                <Fragment key={tIdx}>{tok.text}</Fragment>
                              ) : (
                                <span key={tIdx} className={`tok-${tok.kind}`}>
                                  {tok.text}
                                </span>
                              ),
                            )
                          : ""}
                        {idx < lineCount - 1 ? "\n" : ""}
                      </span>
                    </span>
                  ))
                : rawLines.map((line, idx) => (
                    <span key={idx} className="md-code-block__line">
                      <span className="md-code-block__ln" aria-hidden="true">
                        {idx + 1}
                      </span>
                      <span className="md-code-block__code">
                        {line}
                        {idx < lineCount - 1 ? "\n" : ""}
                      </span>
                    </span>
                  ))}
            </code>
          </pre>
        </div>
        {isCollapsed && <div className="md-code-block__fade" aria-hidden="true" />}
      </div>
      {isCollapsible && (
        <div className="md-code-block__footer">
          <button
            type="button"
            className="md-code-block__expand-btn"
            aria-expanded={expanded}
            onClick={() => setExpanded((prev) => !prev)}
          >
            {expanded ? (
              <>
                <ChevronUpIcon size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>Show less</span>
              </>
            ) : (
              <>
                <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>Show all {lineCount} lines</span>
              </>
            )}
          </button>
        </div>
      )}
    </div>
  );
});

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
      const ok = await copyTextSafe(text);
      if (ok) {
        setCopiedMode(mode);
        if (timerRef.current !== null) window.clearTimeout(timerRef.current);
        timerRef.current = window.setTimeout(() => setCopiedMode(null), 1600);
      }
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

const MemoBlock = memo(function MemoBlock({
  block,
  keyPrefix,
  showCaret,
}: {
  block: TextBlock;
  keyPrefix: string;
  showCaret: boolean;
}) {
  const caret = showCaret ? <StreamingCaret status="streaming" /> : null;

  switch (block.type) {
    case "hr":
      return <hr className="md-hr" />;
    case "heading": {
      const cls =
        block.level === 1
          ? "md-heading md-heading--lg"
          : block.level >= 3
            ? "md-heading md-heading--sm"
            : "md-heading";
      return (
        <h4 className={cls}>
          {renderInline(block.text, keyPrefix)}
          {caret}
        </h4>
      );
    }
    case "ul":
      return (
        <ul className="md-list">
          {block.items.map((item, idx) => (
            <li key={`${keyPrefix}-li-${idx}`}>
              {renderInline(item, `${keyPrefix}-li-${idx}`)}
              {showCaret && idx === block.items.length - 1 ? caret : null}
            </li>
          ))}
        </ul>
      );
    case "ol":
      return (
        <ol className="md-list" start={block.start > 1 ? block.start : undefined}>
          {block.items.map((item, idx) => (
            <li key={`${keyPrefix}-ol-${idx}`}>
              {renderInline(item, `${keyPrefix}-ol-${idx}`)}
              {showCaret && idx === block.items.length - 1 ? caret : null}
            </li>
          ))}
        </ol>
      );
    case "quote":
      return (
        <blockquote className="md-quote">
          {block.lines.map((line, idx) => (
            <Fragment key={`${keyPrefix}-q-${idx}`}>
              {idx > 0 && <br />}
              {renderInline(line, `${keyPrefix}-q-${idx}`)}
              {showCaret && idx === block.lines.length - 1 ? caret : null}
            </Fragment>
          ))}
        </blockquote>
      );
    case "table":
      return (
        <TableBlock
          headers={block.headers}
          rows={block.rows}
          keyPrefix={keyPrefix}
        />
      );
    case "paragraph":
      return (
        <p className="md-paragraph">
          {block.lines.map((line, lIdx) => (
            <Fragment key={`${keyPrefix}-l-${lIdx}`}>
              {lIdx > 0 && <br />}
              {renderInline(line, `${keyPrefix}-l-${lIdx}`)}
              {showCaret && lIdx === block.lines.length - 1 ? caret : null}
            </Fragment>
          ))}
        </p>
      );
  }
});

const MemoTextSegment = memo(function MemoTextSegment({
  text,
  segIdx,
  showInlineCaret,
}: {
  text: string;
  segIdx: number;
  showInlineCaret: boolean;
}) {
  const blocks = useMemo(() => parseTextBlocks(text), [text]);

  return (
    <>
      {blocks.map((block, bIdx) => (
        <MemoBlock
          key={`s${segIdx}-b${bIdx}`}
          block={block}
          keyPrefix={`s${segIdx}-b${bIdx}`}
          showCaret={showInlineCaret && bIdx === blocks.length - 1}
        />
      ))}
    </>
  );
});

export const MarkdownMessage = memo(function MarkdownMessage({
  content,
  streaming = false,
}: MarkdownMessageProps) {
  const segments = useMemo(() => splitCodeBlocks(content), [content]);
  const lastSeg = segments[segments.length - 1];
  const trailingCaretOutside =
    streaming && (!lastSeg || lastSeg.type === "code" || !lastSeg.text.trim());

  return (
    <div className="md-content">
      {segments.map((seg, idx) =>
        seg.type === "code" ? (
          <CodeBlock
            key={`code-${idx}`}
            lang={seg.lang}
            code={seg.code}
            closed={seg.closed}
          />
        ) : (
          <MemoTextSegment
            key={`text-${idx}`}
            text={seg.text}
            segIdx={idx}
            showInlineCaret={streaming && idx === segments.length - 1}
          />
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
