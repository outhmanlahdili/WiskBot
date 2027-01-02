import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  completeOnboardingFlow,
  resolveOnboardingCloudModel,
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

  it("never saves a 404 model when pre-save verification fails", async () => {
    const calls: string[] = [];
    const res = await completeOnboardingFlow({
      selectedModel: {
        provider: "google_ai_studio",
        modelId: "unavailable-preview-model",
        mode: "cloud",
        verified: false,
      },
      targetBotId: "wisk",
      verifyCloudModelBeforeSave: async (_p, m) => ({
        ok: false,
        error: `'${m}' returned HTTP 404 on chat.`,
      }),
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

    assert.equal(res.ok, false);
    assert.match(res.error ?? "", /404/);
    assert.deepEqual(calls, []);
  });
});

describe("resolveOnboardingCloudModel", () => {
  const healthOk = {
    provider: "google_ai_studio",
    base_url: "https://generativelanguage.googleapis.com",
    available: true,
    auth_error: false,
    status_message: "Connected · 2 models",
    models: ["first-model-404", "second-model-ok"],
    requires_api_key: true,
    has_api_key: true,
    key_source: "keyring",
  };

  it("skips a listed model that returns 404 on chat and selects the next verified model", async () => {
    let seenCandidates: string[] = [];
    const result = await resolveOnboardingCloudModel({
      provider: "google_ai_studio",
      checkHealth: async () => healthOk,
      verifyCandidates: async (candidates) => {
        seenCandidates = candidates;
        return {
          verified: true,
          verified_model: "second-model-ok",
          attempted_models: ["first-model-404", "second-model-ok"],
          unavailable_models: ["first-model-404"],
          status_message: "Verified 'second-model-ok' (skipped unavailable: first-model-404).",
        };
      },
      formatError: (e) => String(e),
    });

    assert.deepEqual(seenCandidates, ["first-model-404", "second-model-ok"]);
    assert.equal(result.ok, true);
    assert.equal(result.verifiedModel, "second-model-ok");
    assert.deepEqual(result.unavailableModels, ["first-model-404"]);
  });

  it("refuses to select or save any model when listing succeeds but chat returns 404", async () => {
    const resolved = await resolveOnboardingCloudModel({
      provider: "google_ai_studio",
      checkHealth: async () => healthOk,
      verifyCandidates: async () => ({
        verified: false,
        verified_model: null,
        attempted_models: ["first-model-404", "second-model-ok"],
        unavailable_models: ["first-model-404", "second-model-ok"],
        status_message: "No listed model answered chat (HTTP 404).",
        error_kind: "model_unavailable",
        recovery_hint: "Select another model and retry.",
      }),
      formatError: (e) => String(e),
    });

    assert.equal(resolved.ok, false);
    assert.equal(resolved.verifiedModel, null);
    assert.match(resolved.error ?? "", /404/);

    let savedDefault = false;
    let completed = false;
    if (resolved.ok && resolved.verifiedModel) {
      await completeOnboardingFlow({
        selectedModel: {
          provider: "google_ai_studio",
          modelId: resolved.verifiedModel,
          mode: "cloud",
          verified: true,
        },
        targetBotId: "wisk",
        saveWorkspaceDefault: async () => {
          savedDefault = true;
        },
        saveBotLocalOverride: async () => {},
        refreshWorkspace: async () => {},
        refreshProviderHealth: () => {},
        persistCompleted: async () => {
          completed = true;
        },
        formatError: (e) => String(e),
      });
    }
    assert.equal(savedDefault, false);
    assert.equal(completed, false);
  });
});
