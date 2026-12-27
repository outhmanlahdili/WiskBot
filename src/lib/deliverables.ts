export function parseCsv(text: string) {
  const rows: string[][] = [];
  let row: string[] = [];
  let value = "";
  let quoted = false;
  let closed = false;
  for (let i = text.startsWith("\uFEFF") ? 1 : 0; i < text.length; i++) {
    if (rows.length === 200) return { rows, truncated: true };
    const c = text[i];
    if (quoted) {
      if (c !== '"') value += c;
      else if (text[i + 1] === '"') { value += '"'; i++; }
      else { quoted = false; closed = true; }
    } else if (c === "," || c === "\n" || c === "\r") {
      row.push(value);
      value = "";
      closed = false;
      if (c !== ",") {
        if (c === "\r" && text[i + 1] === "\n") i++;
        rows.push(row);
        row = [];
      } else if (row.length >= 100) throw new Error("Preview supports up to 100 columns.");
    } else if (closed) throw new Error("Unexpected text after a quoted CSV field.");
    else if (c === '"' && !value) quoted = true;
    else value += c;
  }
  if (quoted) throw new Error("Unclosed quoted CSV field.");
  if (closed || value || row.length) rows.push([...row, value]);
  return { rows, truncated: false };
}

export function outputPaths(answer: string, targets: string[]) {
  const paths = new Set<string>();
  const brainFiles = new Set(["skill.md", "memory.md", "agents.md"]);
  function add(path: string, fromTool = false) {
    path = path.trim().replaceAll("\\", "/").replace(/^\.\//, "");
    if (!path || /[:\r\n]|^\/|(?:^|\/)\.\.(?:\/|$)/.test(path) || !/\.(html|md|csv)$/i.test(path)) return;
    if (!fromTool && brainFiles.has(path.toLowerCase())) return;
    paths.add(path);
  }
  targets.forEach((t) => add(t, true));
  const plain = answer.replace(/\x60\x60\x60[\s\S]*?\x60\x60\x60/g, "").replace(
    /\x60([^\x60\n]+)\x60|\]\(([^)\n]+)\)/g,
    (_, code, link) => { add(code ?? link); return " "; },
  );
  for (const token of plain.split(/[\s*"'()[\],]+/)) add(token.replace(/[.!?;:]+$/, ""));
  return [...paths].slice(0, 12);
}
