import test from "node:test";
import assert from "node:assert/strict";
import { parseCsv, outputPaths } from "../src/lib/deliverables.ts";

test("CSV preserves quoted commas, line breaks, escaped quotes and empty cells", () => {
  assert.deepEqual(parseCsv('\uFEFFa,b,\r\n"a,b","a""b\nc",""').rows,
    [["a","b",""],["a,b",'a"b\nc',""]]);
  assert.throws(() => parseCsv('"unfinished'));
  assert.throws(() => parseCsv(",".repeat(100)));
});
test("CSV stops at 200 rows without a phantom trailing row", () => {
  assert.equal(parseCsv("a\n".repeat(200)).truncated,false);
  const result = parseCsv("a\n".repeat(201));
  assert.equal(result.rows.length,200);
  assert.equal(result.truncated,true);
});
test("relative references, deduplication and unsupported paths", () => {
  assert.deepEqual(outputPaths("See \x60docs/a file.MD\x60 and [table](out/a.csv), index.html. draft..v2.md SKILL.md MEMORY.md AGENTS.md https://host/x.md ../bad.md C:\\bad.md", ["out\\a.csv","bad.exe"]),
    ["out/a.csv","docs/a file.MD","index.html","draft..v2.md"]);
  assert.deepEqual(outputPaths("", ["SKILL.md"]), ["SKILL.md"]);
});
