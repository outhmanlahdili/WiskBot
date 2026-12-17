import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, X } from "lucide-react";
import {
  createBot,
  deleteBot,
  formatBackendError,
  getBot,
  getWorkspaceInfo,
  isTauriRuntime,
  listBots,
  saveMemory,
  saveRawConfig,
  saveSkill,
  updateBotConfig,
} from "./api/bots";
import { CenterWorkspace } from "./components/CenterWorkspace";
import { NewBotModal } from "./components/NewBotModal";
import { RightInspector } from "./components/RightInspector";
import { Sidebar } from "./components/Sidebar";
import type {
  BotDetails,
  BotSummary,
  CreateBotRequest,
  InspectorTab,
  UpdateBotConfigRequest,
  WorkspaceInfo,
} from "./types/bot";

interface ToastState {
  kind: "success" | "error";
  message: string;
}

type PendingNavigation =
  | { type: "select"; botId: string }
  | { type: "refresh" };

export function App() {
  const [theme, setTheme] = useState<"light" | "dark">(() => {
    const saved = window.localStorage.getItem("wiskbot-theme");
    return saved === "dark" ? "dark" : "light";
  });

  const [workspaceInfo, setWorkspaceInfo] = useState<WorkspaceInfo | null>(null);
  const [bots, setBots] = useState<BotSummary[]>([]);
  const [selectedBotId, setSelectedBotId] = useState<string | null>(null);
  const [activeBot, setActiveBot] = useState<BotDetails | null>(null);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("details");
  const [inspectorDirty, setInspectorDirty] = useState(false);
  const [rawConfigError, setRawConfigError] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");

  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [modalError, setModalError] = useState<string | null>(null);
  const [pendingNav, setPendingNav] = useState<PendingNavigation | null>(null);
  const [runtimeWarning, setRuntimeWarning] = useState<string | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);

  const selectReqRef = useRef(0);
  const searchInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("wiskbot-theme", theme);
  }, [theme]);

  useEffect(() => {
    if (!toast) return;
    const timeoutMs = toast.kind === "error" ? 6000 : 3200;
    const timer = window.setTimeout(() => setToast(null), timeoutMs);
    return () => window.clearTimeout(timer);
  }, [toast]);

  const showToast = useCallback((kind: "success" | "error", message: string) => {
    setToast({ kind, message });
  }, []);

  const refreshWorkspace = useCallback(
    async (preferredBotId?: string | null) => {
      if (!isTauriRuntime()) {
        setRuntimeWarning(
          "Tauri desktop runtime was not detected. Run `npm run tauri dev` to read and edit local bot folders on disk.",
        );
        setLoading(false);
        return;
      }

      const reqId = ++selectReqRef.current;
      setRuntimeWarning(null);
      setRawConfigError(null);
      setLoading(true);
      try {
        const [info, botList] = await Promise.all([getWorkspaceInfo(), listBots()]);
        if (reqId !== selectReqRef.current) return;

        setWorkspaceInfo(info);
        setBots(botList);

        const targetId =
          preferredBotId && botList.some((b) => b.id === preferredBotId)
            ? preferredBotId
            : botList[0]?.id ?? null;

        setSelectedBotId(targetId);
        if (targetId) {
          const details = await getBot(targetId);
          if (reqId !== selectReqRef.current) return;
          setActiveBot(details);
          setReloadVersion((v) => v + 1);
          if (details.status.kind === "invalid_config") {
            setInspectorTab("config");
          }
        } else {
          setActiveBot(null);
        }
      } catch (err) {
        if (reqId === selectReqRef.current) {
          showToast("error", formatBackendError(err));
        }
      } finally {
        if (reqId === selectReqRef.current) {
          setLoading(false);
        }
      }
    },
    [showToast],
  );

  useEffect(() => {
    void refreshWorkspace();
  }, [refreshWorkspace]);

  const executeSelectBot = useCallback(
    async (botId: string) => {
      const reqId = ++selectReqRef.current;
      const previousId = selectedBotId;
      setSelectedBotId(botId);
      setRawConfigError(null);

      if (!isTauriRuntime()) return;

      try {
        const details = await getBot(botId);
        if (reqId !== selectReqRef.current) return;
        setActiveBot(details);
        if (details.status.kind === "invalid_config") {
          setInspectorTab("config");
        }
      } catch (err) {
        if (reqId === selectReqRef.current) {
          setSelectedBotId(previousId);
          showToast("error", formatBackendError(err));
        }
      }
    },
    [selectedBotId, showToast],
  );

  const handleRequestSelectBot = useCallback(
    (botId: string) => {
      if (botId === selectedBotId) return;
      if (inspectorDirty) {
        setPendingNav({ type: "select", botId });
        return;
      }
      void executeSelectBot(botId);
    },
    [selectedBotId, inspectorDirty, executeSelectBot],
  );

  const handleRequestRefresh = useCallback(() => {
    if (inspectorDirty) {
      setPendingNav({ type: "refresh" });
      return;
    }
    void refreshWorkspace(selectedBotId);
  }, [inspectorDirty, refreshWorkspace, selectedBotId]);

  const confirmDiscardAndProceed = useCallback(() => {
    const action = pendingNav;
    setPendingNav(null);
    setInspectorDirty(false);
    if (!action) return;
    if (action.type === "select") {
      void executeSelectBot(action.botId);
    } else {
      void refreshWorkspace(selectedBotId);
    }
  }, [pendingNav, executeSelectBot, refreshWorkspace, selectedBotId]);

  const handleCreateBot = useCallback(
    async (request: CreateBotRequest) => {
      if (!isTauriRuntime()) {
        setModalError("Creating local bot folders requires the Tauri desktop app.");
        return;
      }

      setBusy(true);
      setModalError(null);
      try {
        const created = await createBot(request);
        setModalOpen(false);
        setInspectorTab("details");
        await refreshWorkspace(created.id);
        showToast("success", `Created bots/${created.id}/`);
      } catch (err) {
        setModalError(formatBackendError(err));
      } finally {
        setBusy(false);
      }
    },
    [refreshWorkspace, showToast],
  );

  const handleSaveConfig = useCallback(
    async (botId: string, update: UpdateBotConfigRequest): Promise<boolean> => {
      setBusy(true);
      setRawConfigError(null);
      try {
        const updated = await updateBotConfig(botId, update);
        setActiveBot(updated);
        const botList = await listBots();
        setBots(botList);
        showToast("success", "Saved config.json");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [showToast],
  );

  const handleSaveRawConfig = useCallback(
    async (botId: string, rawJson: string): Promise<boolean> => {
      setBusy(true);
      setRawConfigError(null);
      try {
        const updated = await saveRawConfig(botId, rawJson);
        setActiveBot(updated);
        const botList = await listBots();
        setBots(botList);
        showToast("success", "Validated and saved config.json");
        return true;
      } catch (err) {
        const msg = formatBackendError(err);
        setRawConfigError(msg);
        showToast("error", msg);
        return false;
      } finally {
        setBusy(false);
      }
    },
    [showToast],
  );

  const handleSaveSkill = useCallback(
    async (botId: string, content: string): Promise<boolean> => {
      setBusy(true);
      try {
        const updated = await saveSkill(botId, content);
        setActiveBot(updated);
        showToast("success", "Saved SKILL.md");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [showToast],
  );

  const handleSaveMemory = useCallback(
    async (botId: string, content: string): Promise<boolean> => {
      setBusy(true);
      try {
        const updated = await saveMemory(botId, content);
        setActiveBot(updated);
        showToast("success", "Saved MEMORY.md");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [showToast],
  );

  const handleDeleteBot = useCallback(
    async (botId: string) => {
      setBusy(true);
      try {
        await deleteBot(botId);
        setInspectorDirty(false);
        await refreshWorkspace(null);
        setInspectorTab("details");
        showToast("success", `Deleted bots/${botId}/`);
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setBusy(false);
      }
    },
    [refreshWorkspace, showToast],
  );

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && pendingNav) {
        setPendingNav(null);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        setModalError(null);
        setModalOpen(true);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pendingNav]);

  return (
    <div className="workspace-shell">
      <Sidebar
        bots={bots}
        selectedBotId={selectedBotId}
        searchQuery={searchQuery}
        searchInputRef={searchInputRef}
        theme={theme}
        workspaceInfo={workspaceInfo}
        onSearchChange={setSearchQuery}
        onSelectBot={handleRequestSelectBot}
        onOpenNewBot={() => {
          setModalError(null);
          setModalOpen(true);
        }}
        onToggleTheme={() => setTheme((prev) => (prev === "light" ? "dark" : "light"))}
      />

      <CenterWorkspace
        bot={activeBot}
        loading={loading}
        runtimeWarning={runtimeWarning}
        onRefresh={handleRequestRefresh}
        onOpenNewBot={() => {
          setModalError(null);
          setModalOpen(true);
        }}
        onOpenInspectorTab={(tab) => setInspectorTab(tab)}
      />

      <RightInspector
        bot={activeBot}
        reloadVersion={reloadVersion}
        activeTab={inspectorTab}
        busy={busy}
        rawConfigError={rawConfigError}
        onTabChange={setInspectorTab}
        onDirtyChange={setInspectorDirty}
        onSaveConfig={handleSaveConfig}
        onSaveRawConfig={handleSaveRawConfig}
        onSaveSkill={handleSaveSkill}
        onSaveMemory={handleSaveMemory}
        onDeleteBot={handleDeleteBot}
      />

      <NewBotModal
        open={modalOpen}
        busy={busy}
        error={modalError}
        onClose={() => setModalOpen(false)}
        onCreate={handleCreateBot}
      />

      {pendingNav && (
        <div
          className="modal-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setPendingNav(null);
          }}
        >
          <div
            className="modal modal--compact"
            role="dialog"
            aria-modal="true"
            aria-labelledby="unsaved-modal-title"
          >
            <header className="modal__header">
              <h2 id="unsaved-modal-title" className="modal__title">
                Unsaved changes
              </h2>
              <button
                type="button"
                className="btn btn--icon"
                onClick={() => setPendingNav(null)}
                aria-label="Cancel"
              >
                <X size={15} aria-hidden="true" />
              </button>
            </header>
            <div className="modal__body">
              <p className="banner__text">
                You have unsaved edits in the inspector. Discard them and continue?
              </p>
            </div>
            <footer className="modal__footer">
              <button type="button" className="btn" onClick={() => setPendingNav(null)}>
                Stay & Edit
              </button>
              <button
                type="button"
                className="btn btn--danger"
                onClick={confirmDiscardAndProceed}
              >
                Discard & Continue
              </button>
            </footer>
          </div>
        </div>
      )}

      {toast && (
        <div
          className={`toast ${toast.kind === "error" ? "toast--error" : "toast--success"}`}
          role={toast.kind === "error" ? "alert" : "status"}
          aria-live={toast.kind === "error" ? "assertive" : "polite"}
        >
          {toast.kind === "error" ? (
            <AlertTriangle size={14} aria-hidden="true" />
          ) : (
            <Check size={14} aria-hidden="true" />
          )}
          <span>{toast.message}</span>
          <button
            type="button"
            className="btn btn--ghost-icon"
            aria-label="Dismiss notification"
            onClick={() => setToast(null)}
          >
            <X size={13} aria-hidden="true" />
          </button>
        </div>
      )}
    </div>
  );
}
