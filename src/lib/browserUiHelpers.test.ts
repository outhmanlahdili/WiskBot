import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  classifyBrowserNotice,
  parseBrowserApprovalPreview,
} from "./browserUiHelpers.ts";

describe("parseBrowserApprovalPreview", () => {
  it("renders dropdown Option without raw JSON body", () => {
    const raw =
      'URL: https://www.selenium.dev/selenium/web/web-form.html\nAction: select\nModel route: openrouter · openrouter/free (Cloud)\n\n{"url":"https://www.selenium.dev/selenium/web/web-form.html","destination":"https://www.selenium.dev/selenium/web/web-form.html","control":{"target":5,"kind":"select-one","name":"my-select","label":""},"option":"Two"}';
    const parsed = parseBrowserApprovalPreview(raw);
    assert.ok(parsed);
    assert.deepEqual(parsed.fields, [
      { label: "URL", value: "https://www.selenium.dev/selenium/web/web-form.html" },
      { label: "Action", value: "select" },
      { label: "Target", value: "#5 · my-select" },
      { label: "Option", value: "Two" },
    ]);
    assert.equal(parsed.body, "");
  });

  it("renders Key and Scroll fields cleanly without dumping raw JSON", () => {
    const keyRaw =
      'URL: https://example.org/\nAction: press_key\n\n{"url":"https://example.org/","destination":"https://example.org/","control":{"target":2,"kind":"textarea","name":"q","label":"Search"},"key":"Enter"}';
    const keyParsed = parseBrowserApprovalPreview(keyRaw);
    assert.ok(keyParsed);
    assert.ok(keyParsed.fields.some((f) => f.label === "Key" && f.value === "Enter"));
    assert.equal(keyParsed.body, "");

    const scrollRaw =
      'URL: https://example.org/\nAction: scroll\n\n{"url":"https://example.org/","direction":"down","amount":450}';
    const scrollParsed = parseBrowserApprovalPreview(scrollRaw);
    assert.ok(scrollParsed);
    assert.deepEqual(scrollParsed.fields, [
      { label: "URL", value: "https://example.org/" },
      { label: "Action", value: "scroll" },
      { label: "Scroll", value: "down (450px)" },
    ]);
    assert.equal(scrollParsed.body, "");
  });

  it("keeps fill value in body and avoids misleading To row when destination is missing", () => {
    const fillRaw =
      'URL: https://example.org/\nAction: fill\n\n{"url":"https://example.org/","destination":"https://example.org/","control":{"target":1,"kind":"text","name":"q","label":"Search"},"value":"WiskBot QA"}';
    const parsed = parseBrowserApprovalPreview(fillRaw);
    assert.ok(parsed);
    assert.equal(parsed.body, '"WiskBot QA"');
    assert.ok(!parsed.fields.some((f) => f.label === "To"));
  });
});

describe("classifyBrowserNotice", () => {
  it("omits Edit permissions for stale-snapshot blocks", () => {
    const notice = classifyBrowserNotice(
      "blocked",
      "Take a fresh snapshot of this page first.",
    );
    assert.ok(notice);
    assert.equal(notice.tone, "warn");
    assert.equal(notice.action, undefined);
  });

  it("surfaces Edit permissions for genuine web/permission denials", () => {
    const notice = classifyBrowserNotice(
      "blocked",
      "Enable Web access on a local bot first.",
    );
    assert.ok(notice);
    assert.deepEqual(notice.action, {
      label: "Edit permissions",
      kind: "permissions",
    });
  });

  it("surfaces Open Connectors when cloud model privacy gate blocks", () => {
    const notice = classifyBrowserNotice(
      "blocked",
      "Authenticated or saved browser sessions cannot send page content to a cloud model unless 'Allow cloud models' is enabled in Settings → Connectors.",
    );
    assert.ok(notice);
    assert.deepEqual(notice.action, {
      label: "Open Connectors",
      kind: "connectors",
    });
  });
});
