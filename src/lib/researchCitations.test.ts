import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { ResearchCitationCoordinator } from "./researchCitations.ts";

const sampleSources = [
  { url: "https://tauri.app/v2", visited: true },
  { url: "https://example.org/notes", visited: false },
];

describe("ResearchCitationCoordinator", () => {
  it("validates once when registerSources arrives before recordDone", () => {
    const coord = new ResearchCitationCoordinator();
    assert.equal(coord.registerSources("s1", sampleSources), null);

    const job = coord.recordDone("s1", "m1", "See https://tauri.app/v2", false);
    assert.deepEqual(job, {
      streamId: "s1",
      messageId: "m1",
      content: "See https://tauri.app/v2",
      sources: sampleSources,
    });
    // Tombstone remains (payload dropped) to block late duplicate events.
    assert.equal(coord.recordDone("s1", "m1", "Dup", false), null);
    assert.equal(coord.registerSources("s1", sampleSources), null);
    assert.equal(coord.size, 0);
  });

  it("validates once when fast stream recordDone arrives before registerSources", () => {
    const coord = new ResearchCitationCoordinator();
    assert.equal(coord.recordDone("s2", "m2", "Report text", false), null);

    const job = coord.registerSources("s2", sampleSources);
    assert.deepEqual(job, {
      streamId: "s2",
      messageId: "m2",
      content: "Report text",
      sources: sampleSources,
    });
    assert.equal(coord.registerSources("s2", sampleSources), null);
    assert.equal(coord.size, 0);
  });

  it("deduplicates repeated done or registerSources calls", () => {
    const coord = new ResearchCitationCoordinator();
    assert.equal(coord.registerSources("s3", sampleSources), null);
    const first = coord.recordDone("s3", "m3", "First", false);
    assert.ok(first);
    assert.equal(coord.recordDone("s3", "m3", "Duplicate", false), null);
    assert.equal(coord.registerSources("s3", sampleSources), null);
    assert.equal(coord.size, 0);
  });

  it("handles cancellation before and after registerSources cleanly", () => {
    const coord = new ResearchCitationCoordinator();
    // Cancel after sources registered -> clears immediately.
    coord.registerSources("s4", sampleSources);
    assert.equal(coord.recordDone("s4", "m4", "Partial", true), null);
    assert.equal(coord.size, 0);

    // Cancel before sources registered -> suppresses late registerSources and clears.
    assert.equal(coord.recordDone("s5", "m5", "Partial", true), null);
    assert.equal(coord.registerSources("s5", sampleSources), null);
    assert.equal(coord.size, 0);
  });

  it("handles stream errors before and after registerSources cleanly", () => {
    const coord = new ResearchCitationCoordinator();
    coord.registerSources("s6", sampleSources);
    coord.recordError("s6");
    assert.equal(coord.size, 0);

    coord.recordError("s7");
    assert.equal(coord.registerSources("s7", sampleSources), null);
    assert.equal(coord.size, 0);
  });

  it("evicts oldest stale entries when cap is exceeded", () => {
    const coord = new ResearchCitationCoordinator(3);
    coord.registerSources("old1", sampleSources);
    coord.registerSources("old2", sampleSources);
    coord.registerSources("keep1", sampleSources);
    coord.registerSources("keep2", sampleSources);

    assert.equal(coord.size, 3);
    assert.equal(coord.recordDone("old1", "m1", "stale", false), null);
    const keepJob = coord.recordDone("keep2", "m2", "fresh", false);
    assert.ok(keepJob);
    assert.equal(keepJob.messageId, "m2");
  });
});
