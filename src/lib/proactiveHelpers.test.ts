import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  computeSnoozeUntil,
  isValidHHMM,
  sourceRefDestination,
  sourceStatusLabel,
} from "./proactiveHelpers.ts";

describe("proactiveHelpers", () => {
  it("computes snooze targets accurately for minutes, hours, and tomorrow 09:00", () => {
    const base = new Date("2027-01-04T10:30:00.000Z");
    assert.equal(computeSnoozeUntil("15m", base), "2027-01-04T10:45:00.000Z");
    assert.equal(computeSnoozeUntil("1h", base), "2027-01-04T11:30:00.000Z");
    assert.equal(computeSnoozeUntil("2h", base), "2027-01-04T12:30:00.000Z");
    const tomorrow = new Date(computeSnoozeUntil("tomorrow_9am", base));
    assert.equal(tomorrow.getHours(), 9);
    assert.equal(tomorrow.getMinutes(), 0);
    assert.ok(tomorrow.getTime() > base.getTime());
  });

  it("validates HH:MM quiet hours format strictly", () => {
    assert.equal(isValidHHMM("22:00"), true);
    assert.equal(isValidHHMM("00:05"), true);
    assert.equal(isValidHHMM("23:59"), true);
    assert.equal(isValidHHMM("24:00"), false);
    assert.equal(isValidHHMM("9:00"), false);
    assert.equal(isValidHHMM("bad"), false);
  });

  it("maps source references and watched-source statuses cleanly", () => {
    assert.equal(sourceRefDestination("files:memory"), "memory");
    assert.equal(sourceRefDestination("routines:daily"), "routines");
    assert.equal(sourceRefDestination("chat:msg_1"), "chat");
    assert.equal(sourceRefDestination("review"), "review");
    assert.equal(sourceRefDestination(null), "chat");
    assert.equal(sourceStatusLabel("active"), "Active");
    assert.equal(sourceStatusLabel("privacy_blocked"), "Blocked");
    assert.equal(sourceStatusLabel("off"), "Off");
  });
});
