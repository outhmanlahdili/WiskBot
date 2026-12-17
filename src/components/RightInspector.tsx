import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  FolderOpen,
  Laptop,
  RotateCcw,
  Save,
  Server,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { formatBackendError, isTauriRuntime, verifyDirectoryPath } from "../api/bots";
import { AVATAR_OPTIONS } from "../assets/avatars";
import type {
  BotDetails,
  DirectoryCheckResult,
  ExecutionTarget,
  InspectorTab,
  PermissionMode,
  UpdateBotConfigRequest,
} from "../types/bot";
import { BotAvatar } from "./BotAvatar";

const PRESET_PROVIDERS = [
  { value: "ollama", label: "Ollama (Local)" },
  { value: "lmstudio", label: "LM Studio (Local)" },
  { value: "google_ai_studio", label: "Google AI Studio" },
  { value: "groq", label: "Groq" },
  { value: "openrouter", label: "OpenRouter" },
];

const TAB_ORDER: InspectorTab[] = ["details", "skill", "memory", "config"];

function normalizeEol(value: string): string {
  return value.replace(/\r\n/g, "\n");
}

interface RightInspectorProps {
  bot: BotDetails | null;
  reloadVersion: number;
  configSyncVersion: number;
  memorySyncVersion: number;
  activeTab: InspectorTab;
  busy: boolean;
  rawConfigError: string | null;
  onTabChange: (tab: InspectorTab) => void;
  onDirtyChange: (dirty: boolean) => void;
  onSaveConfig: (botId: string, update: UpdateBotConfigRequest) => Promise<boolean>;
  onSaveRawConfig: (botId: string, rawJson: string) => Promise<boolean>;
  onSaveSkill: (botId: string, content: string) => Promise<boolean>;
  onSaveMemory: (botId: string, content: string) => Promise<boolean>;
  onDeleteBot: (botId: string) => Promise<void>;
}

export function RightInspector({
  bot,
  reloadVersion,
  configSyncVersion,
  memorySyncVersion,
  activeTab,
  busy,
  rawConfigError,
  onTabChange,
  onDirtyChange,
  onSaveConfig,
  onSaveRawConfig,
  onSaveSkill,
  onSaveMemory,
  onDeleteBot,
}: RightInspectorProps) {
  const [name, setName] = useState("");
  const [role, setRole] = useState("");
  const [description, setDescription] = useState("");
  const [avatarId, setAvatarId] = useState("wisk");
  const [executionTarget, setExecutionTarget] = useState<ExecutionTarget>("local");
  const [provider, setProvider] = useState("ollama");
  const [modelId, setModelId] = useState("llama3.2");
  const [baseUrl, setBaseUrl] = useState("http://localhost:11434");
  const [contextWindow, setContextWindow] = useState("8192");
  const [allowedRoot, setAllowedRoot] = useState("");
  const [readFiles, setReadFiles] = useState(true);
  const [updateMemoryMode, setUpdateMemoryMode] = useState<PermissionMode>("ask");
  const [dirCheck, setDirCheck] = useState<DirectoryCheckResult | null>(null);
  const [checkingDir, setCheckingDir] = useState(false);

  const [skillDraft, setSkillDraft] = useState("");
  const [memoryDraft, setMemoryDraft] = useState("");
  const [rawConfigDraft, setRawConfigDraft] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);

  const syncedFullKeyRef = useRef<string | null>(null);
  const syncedConfigVersionRef = useRef<number>(configSyncVersion);
  const prevDiskMemoryRef = useRef<string>("");
  const verifyReqRef = useRef<number>(0);
  const avatarBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const tabRefs = useRef<Record<InspectorTab, HTMLButtonElement | null>>({
    details: null,
    skill: null,
    memory: null,
    config: null,
  });

  const syncDetailsFromBot = (target: BotDetails) => {
    const cfg = target.config;
    setName(cfg?.name ?? target.id);
    setRole(cfg?.role ?? "Assistant");
    setDescription(cfg?.description ?? "");
    setAvatarId(cfg?.avatar_id ?? "wisk");
    setExecutionTarget(cfg?.execution_target ?? "local");
    setProvider(cfg?.model.provider ?? "ollama");
    setModelId(cfg?.model.model_id ?? "llama3.2");
    setBaseUrl(cfg?.model.base_url ?? "");
    setContextWindow(String(cfg?.model.context_window ?? 8192));
    setAllowedRoot(cfg?.permissions.allowed_root ?? "");
    setReadFiles(cfg?.permissions.read_files ?? true);
    setUpdateMemoryMode(cfg?.permissions.update_memory ?? "ask");
    setDirCheck(null);
    setRawConfigDraft(normalizeEol(target.raw_config));
  };

  // Reset all tab drafts ONLY when switching bots or on explicit workspace reload.
  useEffect(() => {
    setConfirmDelete(false);
    if (!bot) {
      syncedFullKeyRef.current = null;
      return;
    }

    const nextKey = `${bot.id}::${reloadVersion}`;
    if (syncedFullKeyRef.current !== nextKey) {
      syncedFullKeyRef.current = nextKey;
      syncedConfigVersionRef.current = configSyncVersion;
      prevDiskMemoryRef.current = normalizeEol(bot.memory_md);
      verifyReqRef.current += 1;
      syncDetailsFromBot(bot);
      setSkillDraft(normalizeEol(bot.skill_md));
      setMemoryDraft(normalizeEol(bot.memory_md));
    }
  }, [bot, reloadVersion, configSyncVersion]);

  // Sync ONLY Details + rawConfigDraft whenever config.json is saved externally.
  useEffect(() => {
    if (!bot) return;
    if (syncedConfigVersionRef.current !== configSyncVersion) {
      syncedConfigVersionRef.current = configSyncVersion;
      syncDetailsFromBot(bot);
    }
  }, [bot, configSyncVersion]);

  // Sync MEMORY.md draft when `update_memory` tool runs, preserving any unsaved user edits.
  useEffect(() => {
    if (!bot || memorySyncVersion === 0) return;
    const nextDisk = normalizeEol(bot.memory_md);
    if (prevDiskMemoryRef.current !== nextDisk) {
      const wasClean = normalizeEol(memoryDraft) === prevDiskMemoryRef.current;
      prevDiskMemoryRef.current = nextDisk;
      if (wasClean) {
        setMemoryDraft(nextDisk);
      }
    }
  }, [bot, memorySyncVersion, memoryDraft]);

  const detailsDirty = useMemo(() => {
    if (!bot?.config) return false;
    const cfg = bot.config;
    return (
      name !== cfg.name ||
      role !== cfg.role ||
      description !== cfg.description ||
      avatarId !== cfg.avatar_id ||
      executionTarget !== cfg.execution_target ||
      provider !== cfg.model.provider ||
      modelId !== cfg.model.model_id ||
      baseUrl !== (cfg.model.base_url ?? "") ||
      contextWindow !== String(cfg.model.context_window ?? 8192) ||
      allowedRoot !== (cfg.permissions.allowed_root ?? "") ||
      readFiles !== cfg.permissions.read_files ||
      updateMemoryMode !== (cfg.permissions.update_memory ?? "ask")
    );
  }, [
    bot,
    name,
    role,
    description,
    avatarId,
    executionTarget,
    provider,
    modelId,
    baseUrl,
    contextWindow,
    allowedRoot,
    readFiles,
    updateMemoryMode,
  ]);

  const skillDirty = bot ? normalizeEol(skillDraft) !== normalizeEol(bot.skill_md) : false;
  const memoryDirty = bot ? normalizeEol(memoryDraft) !== normalizeEol(bot.memory_md) : false;
  const rawConfigDirty = bot
    ? normalizeEol(rawConfigDraft) !== normalizeEol(bot.raw_config)
    : false;

  const anyDirty = detailsDirty || skillDirty || memoryDirty || rawConfigDirty;

  useEffect(() => {
    onDirtyChange(anyDirty);
  }, [anyDirty, onDirtyChange]);

  const isCustomProvider = useMemo(
    () => provider.trim().length > 0 && !PRESET_PROVIDERS.some((p) => p.value === provider),
    [provider],
  );

  async function saveDetailsNow() {
    if (!bot || !bot.config || busy || !detailsDirty || !name.trim()) return;

    const parsedCtx = Number.parseInt(contextWindow, 10);
    const clampedCtx = Number.isFinite(parsedCtx)
      ? Math.min(2_000_000, Math.max(1024, parsedCtx))
      : bot.config.model.context_window || 8192;

    await onSaveConfig(bot.id, {
      name: name.trim(),
      avatar_id: avatarId,
      description: description.trim(),
      role: role.trim() || "Assistant",
      execution_target: executionTarget,
      model: {
        ...bot.config.model,
        provider: provider.trim() || "ollama",
        model_id: modelId.trim() || "llama3.2",
        base_url: baseUrl.trim() ? baseUrl.trim() : null,
        context_window: clampedCtx,
      },
      permissions: {
        ...bot.config.permissions,
        allowed_root: allowedRoot.trim() ? allowedRoot.trim() : null,
        read_files: readFiles,
        update_memory: updateMemoryMode,
      },
      schedule: bot.config.schedule,
    });
  }

  async function handleSaveDetails(e: React.FormEvent) {
    e.preventDefault();
    await saveDetailsNow();
  }

  function handleFormKeyDown(e: React.KeyboardEvent<HTMLFormElement>) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveDetailsNow();
    }
  }

  function handleEditorKeyDown(
    e: React.KeyboardEvent<HTMLTextAreaElement>,
    onSave: () => void,
  ) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      onSave();
    }
  }

  function handleTabKeyDown(e: React.KeyboardEvent<HTMLButtonElement>, current: InspectorTab) {
    const idx = TAB_ORDER.indexOf(current);
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight") nextIdx = (idx + 1) % TAB_ORDER.length;
    else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + TAB_ORDER.length) % TAB_ORDER.length;
    else if (e.key === "Home") nextIdx = 0;
    else if (e.key === "End") nextIdx = TAB_ORDER.length - 1;

    if (nextIdx !== null) {
      e.preventDefault();
      const nextTab = TAB_ORDER[nextIdx];
      onTabChange(nextTab);
      tabRefs.current[nextTab]?.focus();
    }
  }

  function handleAvatarKeyDown(e: React.KeyboardEvent<HTMLButtonElement>, index: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (index + 1) % AVATAR_OPTIONS.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (index - 1 + AVATAR_OPTIONS.length) % AVATAR_OPTIONS.length;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      setAvatarId(AVATAR_OPTIONS[nextIdx].id);
      avatarBtnRefs.current[nextIdx]?.focus();
    }
  }

  if (!bot) {
    return (
      <aside className="inspector" aria-label="Bot inspector">
        <header className="inspector__header">
          <div className="inspector__header-left">
            <div className="inspector__title-wrap">
              <h2 className="inspector__title">Inspector</h2>
              <p className="inspector__subtitle">Select a bot to inspect local files</p>
            </div>
          </div>
        </header>
      </aside>
    );
  }

  const displayName = bot.config?.name || bot.id;

  return (
    <aside className="inspector" aria-label="Bot inspector">
      <header className="inspector__header">
        <div className="inspector__header-left">
          <BotAvatar avatarId={avatarId} name={displayName} size="sm" decorative />
          <div className="inspector__title-wrap">
            <h2 className="inspector__title">{displayName}</h2>
            <p className="inspector__subtitle">bots/{bot.id}/</p>
          </div>
        </div>
        {anyDirty && <span className="badge">Unsaved</span>}
      </header>

      <div className="inspector__tabs" role="tablist" aria-label="Inspector sections">
        {(
          [
            { id: "details", label: "Details", dirty: detailsDirty },
            { id: "skill", label: "SKILL", dirty: skillDirty },
            { id: "memory", label: "MEMORY", dirty: memoryDirty },
            { id: "config", label: "Config", dirty: rawConfigDirty },
          ] as const
        ).map((tab) => (
          <button
            key={tab.id}
            ref={(el) => {
              tabRefs.current[tab.id] = el;
            }}
            id={`inspector-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={activeTab === tab.id}
            aria-controls={`inspector-panel-${tab.id}`}
            tabIndex={activeTab === tab.id ? 0 : -1}
            className={`tab-btn ${activeTab === tab.id ? "tab-btn--active" : ""}`}
            onClick={() => onTabChange(tab.id)}
            onKeyDown={(e) => handleTabKeyDown(e, tab.id)}
          >
            {tab.label}
            {tab.dirty ? " *" : ""}
          </button>
        ))}
      </div>

      {activeTab === "details" && (
        <form
          id="inspector-panel-details"
          role="tabpanel"
          aria-labelledby="inspector-tab-details"
          className="inspector__body"
          onSubmit={handleSaveDetails}
          onKeyDown={handleFormKeyDown}
        >
          {!bot.config ? (
            <div className="banner banner--error" role="alert">
              <div className="banner__content">
                <AlertTriangle size={15} aria-hidden="true" className="banner__icon" />
                <div>
                  <p className="banner__title">Structured editor unavailable</p>
                  <p className="banner__text">
                    Fix the JSON syntax in the Config tab first. Your existing file was not overwritten.
                  </p>
                </div>
              </div>
              <button type="button" className="btn" onClick={() => onTabChange("config")}>
                Open Config
              </button>
            </div>
          ) : (
            <>
              <div className="field">
                <label className="field__label" htmlFor="bot-name-input">
                  Name
                </label>
                <input
                  id="bot-name-input"
                  className="input"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  required
                />
              </div>

              <div className="field">
                <label className="field__label" htmlFor="bot-role-input">
                  Role
                </label>
                <input
                  id="bot-role-input"
                  className="input"
                  value={role}
                  onChange={(e) => setRole(e.target.value)}
                  placeholder="e.g. Software Engineer & Debugger"
                />
              </div>

              <div className="field">
                <label className="field__label" htmlFor="bot-desc-input">
                  Description
                </label>
                <textarea
                  id="bot-desc-input"
                  className="textarea"
                  value={description}
                  onChange={(e) => setDescription(e.target.value)}
                  placeholder="Short description of what this bot handles"
                />
              </div>

              <div className="field">
                <span className="field__label">Avatar</span>
                <div className="avatar-picker" role="radiogroup" aria-label="Select bot avatar">
                  {AVATAR_OPTIONS.map((opt, idx) => {
                    const selected = avatarId === opt.id;
                    return (
                      <button
                        key={opt.id}
                        ref={(el) => {
                          avatarBtnRefs.current[idx] = el;
                        }}
                        type="button"
                        role="radio"
                        aria-checked={selected}
                        aria-label={opt.label}
                        tabIndex={
                          selected ||
                          (!AVATAR_OPTIONS.some((a) => a.id === avatarId) && idx === 0)
                            ? 0
                            : -1
                        }
                        title={opt.label}
                        className={`avatar-option ${selected ? "avatar-option--selected" : ""}`}
                        onClick={() => setAvatarId(opt.id)}
                        onKeyDown={(e) => handleAvatarKeyDown(e, idx)}
                      >
                        <BotAvatar avatarId={opt.id} name={opt.label} size="sm" decorative />
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="field">
                <span className="field__label" id="inspector-target-label">
                  Execution Target
                </span>
                <div className="segmented" role="group" aria-labelledby="inspector-target-label">
                  <button
                    type="button"
                    aria-pressed={executionTarget === "local"}
                    className={`segmented__btn ${
                      executionTarget === "local" ? "segmented__btn--active" : ""
                    }`}
                    onClick={() => setExecutionTarget("local")}
                  >
                    <Laptop size={13} aria-hidden="true" />
                    <span>Local</span>
                  </button>
                  <button
                    type="button"
                    aria-pressed={executionTarget === "remote"}
                    className={`segmented__btn ${
                      executionTarget === "remote" ? "segmented__btn--active" : ""
                    }`}
                    onClick={() => setExecutionTarget("remote")}
                  >
                    <Server size={13} aria-hidden="true" />
                    <span>24/7 Daemon</span>
                  </button>
                </div>
              </div>

              <div className="divider" />
              <h3 className="section-heading">Model Routing</h3>

              <div className="field-row">
                <div className="field">
                  <label className="field__label" htmlFor="bot-provider-select">
                    Provider
                  </label>
                  <select
                    id="bot-provider-select"
                    className="select"
                    value={provider}
                    onChange={(e) => setProvider(e.target.value)}
                  >
                    {PRESET_PROVIDERS.map((opt) => (
                      <option key={opt.value} value={opt.value}>
                        {opt.label}
                      </option>
                    ))}
                    {isCustomProvider && (
                      <option value={provider}>{provider} (Custom)</option>
                    )}
                  </select>
                </div>

                <div className="field">
                  <label className="field__label" htmlFor="bot-model-input">
                    Model ID
                  </label>
                  <input
                    id="bot-model-input"
                    className="input"
                    value={modelId}
                    onChange={(e) => setModelId(e.target.value)}
                    placeholder="llama3.2"
                  />
                </div>
              </div>

              <div className="field-row">
                <div className="field">
                  <label className="field__label" htmlFor="bot-baseurl-input">
                    Endpoint URL (optional)
                  </label>
                  <input
                    id="bot-baseurl-input"
                    className="input"
                    value={baseUrl}
                    onChange={(e) => setBaseUrl(e.target.value)}
                    placeholder="Provider default"
                  />
                </div>

                <div className="field">
                  <label className="field__label" htmlFor="bot-ctx-input">
                    Context Window
                  </label>
                  <input
                    id="bot-ctx-input"
                    type="number"
                    min={1024}
                    max={2000000}
                    step={1024}
                    className="input"
                    value={contextWindow}
                    onChange={(e) => setContextWindow(e.target.value)}
                  />
                </div>
              </div>

              <div className="divider" />
              <h3 className="section-heading">Workspace & Tool Safety</h3>

              <div className="field">
                <label className="field__label" htmlFor="bot-workspace-input">
                  Allowed Workspace Folder
                </label>
                <div className="key-input-row">
                  <input
                    id="bot-workspace-input"
                    className="input"
                    value={allowedRoot}
                    onChange={(e) => {
                      verifyReqRef.current += 1;
                      setAllowedRoot(e.target.value);
                      setDirCheck(null);
                    }}
                    placeholder="e.g. C:\Users\you\Projects\my-app"
                  />
                  <button
                    type="button"
                    className="btn btn--sm"
                    disabled={checkingDir || !allowedRoot.trim()}
                    onClick={async () => {
                      if (!isTauriRuntime()) {
                        setDirCheck({
                          valid: false,
                          canonical_path: null,
                          message: "Directory verification requires the Tauri desktop runtime.",
                        });
                        return;
                      }
                      const reqId = ++verifyReqRef.current;
                      const inputSnapshot = allowedRoot.trim();
                      setCheckingDir(true);
                      try {
                        const res = await verifyDirectoryPath(inputSnapshot);
                        if (verifyReqRef.current !== reqId) return;
                        setDirCheck(res);
                        if (res.valid && res.canonical_path) {
                          setAllowedRoot(res.canonical_path);
                        }
                      } catch (err) {
                        if (verifyReqRef.current !== reqId) return;
                        setDirCheck({
                          valid: false,
                          canonical_path: null,
                          message: formatBackendError(err),
                        });
                      } finally {
                        if (verifyReqRef.current === reqId) {
                          setCheckingDir(false);
                        }
                      }
                    }}
                  >
                    <FolderOpen size={12} aria-hidden="true" />
                    <span>{checkingDir ? "..." : "Verify"}</span>
                  </button>
                </div>
                {dirCheck ? (
                  <span
                    className={`field__hint ${dirCheck.valid ? "field__hint--ok" : "field__hint--error"}`}
                  >
                    {dirCheck.valid
                      ? detailsDirty
                        ? "Valid directory — click Save Changes to apply."
                        : "Valid directory ready for scoped tools."
                      : dirCheck.message}
                  </span>
                ) : (
                  <span className="field__hint">
                    File and shell tools are strictly restricted to this folder. Leave empty to disable workspace tools.
                  </span>
                )}
              </div>

              <div className="field-row">
                <div className="field">
                  <label className="field__label" htmlFor="bot-read-policy">
                    Read Files / List Dir
                  </label>
                  <select
                    id="bot-read-policy"
                    className="select"
                    value={readFiles ? "auto" : "ask"}
                    onChange={(e) => setReadFiles(e.target.value === "auto")}
                  >
                    <option value="auto">Auto-allow in scope</option>
                    <option value="ask">Ask before reading</option>
                  </select>
                </div>

                <div className="field">
                  <label className="field__label" htmlFor="bot-memory-policy">
                    Update MEMORY.md
                  </label>
                  <select
                    id="bot-memory-policy"
                    className="select"
                    value={updateMemoryMode}
                    onChange={(e) => setUpdateMemoryMode(e.target.value as PermissionMode)}
                  >
                    <option value="ask">Ask (Recommended)</option>
                    <option value="allow">Allow automatically</option>
                    <option value="deny">Deny</option>
                  </select>
                </div>
              </div>

              <div className="safety-strip">
                <ShieldCheck size={14} aria-hidden="true" />
                <span>
                  <strong>Write files</strong> &amp; <strong>Shell commands</strong> always require explicit inline approval.
                </span>
              </div>

              <div className="inspector__footer-bar">
                <button
                  type="button"
                  className="btn"
                  disabled={!detailsDirty || busy}
                  onClick={() => syncDetailsFromBot(bot)}
                >
                  <RotateCcw size={13} aria-hidden="true" />
                  <span>Reset</span>
                </button>

                <button
                  type="submit"
                  className="btn btn--primary"
                  disabled={!detailsDirty || busy || !name.trim()}
                >
                  <Save size={13} aria-hidden="true" />
                  <span>{busy ? "Saving..." : "Save Changes"}</span>
                </button>
              </div>
            </>
          )}

          <div className="divider" />

          <div className="danger-zone">
            <h3 className="danger-zone__title">Delete Bot Folder</h3>
            <p className="danger-zone__desc">
              Permanently removes <code>bots/{bot.id}/</code> including{" "}
              <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
            </p>
            {!confirmDelete ? (
              <div className="danger-zone__actions">
                <button
                  type="button"
                  className="btn btn--danger"
                  disabled={busy}
                  onClick={() => setConfirmDelete(true)}
                >
                  <Trash2 size={13} aria-hidden="true" />
                  <span>Delete Bot</span>
                </button>
              </div>
            ) : (
              <div className="danger-zone__actions">
                <button
                  type="button"
                  className="btn btn--danger"
                  disabled={busy}
                  onClick={() => void onDeleteBot(bot.id)}
                >
                  <Trash2 size={13} aria-hidden="true" />
                  <span>{busy ? "Deleting..." : `Confirm Delete "${displayName}"`}</span>
                </button>
                <button
                  type="button"
                  className="btn"
                  disabled={busy}
                  onClick={() => setConfirmDelete(false)}
                >
                  Cancel
                </button>
              </div>
            )}
          </div>
        </form>
      )}

      {activeTab === "skill" && (
        <div
          id="inspector-panel-skill"
          role="tabpanel"
          aria-labelledby="inspector-tab-skill"
          className="inspector__editor-pane"
        >
          {!bot.has_skill_md && (
            <div className="banner banner--warning" role="status">
              <div className="banner__content">
                <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                <p className="banner__text">
                  <code>SKILL.md</code> is missing on disk. Saving will create it.
                </p>
              </div>
            </div>
          )}
          <div className="editor-meta">
            <span>SKILL.md · Persona & Workflows</span>
            <span>{skillDraft.length} chars</span>
          </div>
          <textarea
            className="code-editor"
            aria-label="SKILL.md editor"
            value={skillDraft}
            onChange={(e) => setSkillDraft(e.target.value)}
            onKeyDown={(e) =>
              handleEditorKeyDown(e, () => {
                if ((skillDirty || !bot.has_skill_md) && !busy) {
                  void onSaveSkill(bot.id, skillDraft);
                }
              })
            }
            spellCheck={false}
          />
          <div className="inspector__footer-bar">
            <button
              type="button"
              className="btn"
              disabled={!skillDirty || busy}
              onClick={() => setSkillDraft(normalizeEol(bot.skill_md))}
            >
              <RotateCcw size={13} aria-hidden="true" />
              <span>Revert</span>
            </button>
            <button
              type="button"
              className="btn btn--primary"
              disabled={(!skillDirty && bot.has_skill_md) || busy}
              onClick={() => void onSaveSkill(bot.id, skillDraft)}
            >
              <Save size={13} aria-hidden="true" />
              <span>{busy ? "Saving..." : "Save SKILL.md"}</span>
            </button>
          </div>
        </div>
      )}

      {activeTab === "memory" && (
        <div
          id="inspector-panel-memory"
          role="tabpanel"
          aria-labelledby="inspector-tab-memory"
          className="inspector__editor-pane"
        >
          {!bot.has_memory_md && (
            <div className="banner banner--warning" role="status">
              <div className="banner__content">
                <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                <p className="banner__text">
                  <code>MEMORY.md</code> is missing on disk. Saving will create it.
                </p>
              </div>
            </div>
          )}
          <div className="editor-meta">
            <span>MEMORY.md · Persistent Local Notes</span>
            <span>{memoryDraft.length} chars</span>
          </div>
          <textarea
            className="code-editor"
            aria-label="MEMORY.md editor"
            value={memoryDraft}
            onChange={(e) => setMemoryDraft(e.target.value)}
            onKeyDown={(e) =>
              handleEditorKeyDown(e, () => {
                if ((memoryDirty || !bot.has_memory_md) && !busy) {
                  void onSaveMemory(bot.id, memoryDraft);
                }
              })
            }
            spellCheck={false}
          />
          <div className="inspector__footer-bar">
            <button
              type="button"
              className="btn"
              disabled={!memoryDirty || busy}
              onClick={() => setMemoryDraft(normalizeEol(bot.memory_md))}
            >
              <RotateCcw size={13} aria-hidden="true" />
              <span>Revert</span>
            </button>
            <button
              type="button"
              className="btn btn--primary"
              disabled={(!memoryDirty && bot.has_memory_md) || busy}
              onClick={() => void onSaveMemory(bot.id, memoryDraft)}
            >
              <Save size={13} aria-hidden="true" />
              <span>{busy ? "Saving..." : "Save MEMORY.md"}</span>
            </button>
          </div>
        </div>
      )}

      {activeTab === "config" && (
        <div
          id="inspector-panel-config"
          role="tabpanel"
          aria-labelledby="inspector-tab-config"
          className="inspector__editor-pane"
        >
          {rawConfigError && (
            <div className="banner banner--error" role="alert">
              <div className="banner__content">
                <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                <p className="banner__text">{rawConfigError}</p>
              </div>
            </div>
          )}
          <div className="editor-meta">
            <span>config.json · Raw Schema</span>
            <span>{rawConfigDraft.length} chars</span>
          </div>
          <textarea
            className="code-editor"
            aria-label="config.json raw editor"
            value={rawConfigDraft}
            onChange={(e) => setRawConfigDraft(e.target.value)}
            onKeyDown={(e) =>
              handleEditorKeyDown(e, () => {
                if (rawConfigDirty && !busy) void onSaveRawConfig(bot.id, rawConfigDraft);
              })
            }
            spellCheck={false}
          />
          {bot.config && (
            <div className="routines-box">
              <strong>Routines (Phase 4 Preview)</strong>
              <span>
                Scheduled: {bot.config.schedule.enabled ? "Enabled" : "Disabled"} · Catch-up:{" "}
                {bot.config.schedule.catch_up_missed ? "On" : "Off"} · Routines:{" "}
                {bot.config.schedule.routines.length}
              </span>
              <span>Last run: {bot.config.schedule.last_run_at ?? "Never"}</span>
            </div>
          )}
          <div className="inspector__footer-bar">
            <button
              type="button"
              className="btn"
              disabled={!rawConfigDirty || busy}
              onClick={() => setRawConfigDraft(normalizeEol(bot.raw_config))}
            >
              <RotateCcw size={13} aria-hidden="true" />
              <span>Revert</span>
            </button>
            <button
              type="button"
              className="btn btn--primary"
              disabled={!rawConfigDirty || busy}
              onClick={() => void onSaveRawConfig(bot.id, rawConfigDraft)}
            >
              <Save size={13} aria-hidden="true" />
              <span>{busy ? "Validating..." : "Validate & Save JSON"}</span>
            </button>
          </div>
        </div>
      )}
    </aside>
  );
}
