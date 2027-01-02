import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  completeOnboardingFlow,
  validateCloudTestInput,
} from "./onboardingFlow.ts";

describe("validateCloudTestInput", () => {
  it("requires an API key when none is saved in the OS keyring", () => {
    const err = validateCloudTestInput("   ", false);
    assert.ok(err);
    assert.match(err, /API key/i);
    assert.match(err, /keyring/i);
  });

  it("allows testing with an existing keyring key or newly entered key", () => {
    assert.equal(validateCloudTestInput("", true), null);
    assert.equal(validateCloudTestInput("sk-test-123", false), null);
  });
});

describe("completeOnboardingFlow", () => {
  it("persists cloud default, refreshes workspace routing, and completes", async () => {
    const calls: string[] = [];
    const res = await completeOnboardingFlow({
      selectedModel: {
        provider: "openrouter",
        modelId: "openrouter/free",
        mode: "cloud",
      },
      targetBotId: "wisk",
      saveWorkspaceDefault: async (provider, modelId) => {
        calls.push(`default:${provider}:${modelId}`);
      },
      saveBotLocalOverride: async () => {
        calls.push("local");
      },
      refreshWorkspace: async (id) => {
        calls.push(`refresh:${id ?? ""}`);
      },
      refreshProviderHealth: (provider) => {
        calls.push(`health:${provider}`);
      },
      persistCompleted: async () => {
        calls.push("complete");
      },
      formatError: (e) => String(e),
    });

    assert.deepEqual(res, { ok: true });
    assert.deepEqual(calls, [
      "default:openrouter:openrouter/free",
      "refresh:wisk",
      "health:openrouter",
      "complete",
    ]);
  });

  it("aborts completion when saving cloud default fails", async () => {
    const calls: string[] = [];
    const res = await completeOnboardingFlow({
      selectedModel: {
        provider: "google_ai_studio",
        modelId: "gemini-2.5-flash",
        mode: "cloud",
      },
      targetBotId: "wisk",
      saveWorkspaceDefault: async () => {
        calls.push("default");
        throw new Error("Invalid cloud provider");
      },
      saveBotLocalOverride: async () => {
        calls.push("local");
      },
      refreshWorkspace: async () => {
        calls.push("refresh");
      },
      refreshProviderHealth: () => {
        calls.push("health");
      },
      persistCompleted: async () => {
        calls.push("complete");
      },
      formatError: (e) => (e instanceof Error ? e.message : String(e)),
    });

    assert.deepEqual(res, { ok: false, error: "Invalid cloud provider" });
    assert.deepEqual(calls, ["default"]);
  });

  it("updates only target bot for local mode and leaves cloud default untouched", async () => {
    const calls: string[] = [];
    const res = await completeOnboardingFlow({
      selectedModel: {
        provider: "ollama",
        modelId: "llama3.2",
        mode: "local",
      },
      targetBotId: "code",
      saveWorkspaceDefault: async () => {
        calls.push("default");
      },
      saveBotLocalOverride: async (botId, provider, modelId) => {
        calls.push(`local:${botId}:${provider}:${modelId}`);
      },
      refreshWorkspace: async (id) => {
        calls.push(`refresh:${id ?? ""}`);
      },
      refreshProviderHealth: () => {
        calls.push("health");
      },
      persistCompleted: async () => {
        calls.push("complete");
      },
      formatError: (e) => String(e),
    });

    assert.deepEqual(res, { ok: true });
    assert.deepEqual(calls, [
      "local:code:ollama:llama3.2",
      "refresh:code",
      "complete",
    ]);
  });

  it("aborts completion when saving local bot override fails", async () => {
    let completed = false;
    const res = await completeOnboardingFlow({
      selectedModel: {
        provider: "lmstudio",
        modelId: "local-model",
        mode: "local",
      },
      targetBotId: "wisk",
      saveWorkspaceDefault: async () => {},
      saveBotLocalOverride: async () => {
        throw new Error("Disk read-only");
      },
      refreshWorkspace: async () => {},
      refreshProviderHealth: () => {},
      persistCompleted: async () => {
        completed = true;
      },
      formatError: (e) => (e instanceof Error ? e.message : String(e)),
    });

    assert.deepEqual(res, { ok: false, error: "Disk read-only" });
    assert.equal(completed, false);
  });

  it("completes Explore mode without touching model settings", async () => {
    const calls: string[] = [];
    const res = await completeOnboardingFlow({
      selectedModel: null,
      targetBotId: "wisk",
      saveWorkspaceDefault: async () => {
        calls.push("default");
      },
      saveBotLocalOverride: async () => {
        calls.push("local");
      },
      refreshWorkspace: async () => {
        calls.push("refresh");
      },
      refreshProviderHealth: () => {
        calls.push("health");
      },
      persistCompleted: async () => {
        calls.push("complete");
      },
      formatError: (e) => String(e),
    });

    assert.deepEqual(res, { ok: true });
    assert.deepEqual(calls, ["complete"]);
  });
});
