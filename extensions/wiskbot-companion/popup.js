const DEFAULT_PORT = 47835;
const MAX_TEXT_CHARS = 32000;
const MAX_SELECTION_CHARS = 8000;

const statusDot = document.getElementById("statusDot");
const statusLabel = document.getElementById("statusLabel");
const toggleSetupBtn = document.getElementById("toggleSetup");
const setupPanel = document.getElementById("setupPanel");
const tokenInput = document.getElementById("tokenInput");
const portInput = document.getElementById("portInput");
const saveSetupBtn = document.getElementById("saveSetup");
const tabDomain = document.getElementById("tabDomain");
const tabBadge = document.getElementById("tabBadge");
const tabTitle = document.getElementById("tabTitle");
const tabSub = document.getElementById("tabSub");
const botSelect = document.getElementById("botSelect");
const promptInput = document.getElementById("promptInput");
const sendTabBtn = document.getElementById("sendTabBtn");
const askBotBtn = document.getElementById("askBotBtn");
const feedback = document.getElementById("feedback");

let state = {
  token: "",
  port: DEFAULT_PORT,
  connected: false,
  tabPayload: null,
};

function setFeedback(message, kind) {
  feedback.textContent = message || "";
  feedback.className = kind ? `note ${kind}` : "note";
}

function setConnection(kind, label) {
  statusDot.className = kind === "ok" ? "dot ok" : kind === "err" ? "dot err" : "dot";
  statusLabel.textContent = label;
  state.connected = kind === "ok";
  updateButtons();
}

function updateButtons() {
  const ready = state.connected && Boolean(state.tabPayload);
  sendTabBtn.disabled = !ready;
  askBotBtn.disabled = !ready;
}

function normalizePort(raw) {
  const n = Number.parseInt(String(raw || DEFAULT_PORT), 10);
  if (!Number.isFinite(n) || n < 1024 || n > 65535) {
    return DEFAULT_PORT;
  }
  return n;
}

function isHttpUrl(url) {
  if (!url) return false;
  try {
    const parsed = new URL(url);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

function hostFromUrl(url) {
  try {
    return new URL(url).hostname || "tab";
  } catch {
    return "tab";
  }
}

async function loadSettings() {
  const saved = await chrome.storage.local.get(["token", "port"]);
  state.token = typeof saved.token === "string" ? saved.token.trim() : "";
  state.port = normalizePort(saved.port);
  tokenInput.value = state.token;
  portInput.value = String(state.port);
  if (!state.token) {
    setupPanel.classList.remove("hidden");
  }
}

function populateBots(bots) {
  const current = botSelect.value;
  botSelect.textContent = "";
  const defaultOpt = document.createElement("option");
  defaultOpt.value = "";
  defaultOpt.textContent = "Current open bot";
  botSelect.appendChild(defaultOpt);

  if (Array.isArray(bots)) {
    for (const bot of bots) {
      if (!bot || typeof bot.id !== "string") continue;
      const opt = document.createElement("option");
      opt.value = bot.id;
      opt.textContent = bot.name ? `${bot.name} (${bot.id})` : bot.id;
      botSelect.appendChild(opt);
    }
  }
  if (current) {
    botSelect.value = current;
  }
}

async function checkHealth() {
  if (!state.token) {
    setConnection("idle", "Setup required");
    return false;
  }
  setConnection("idle", "Connecting…");
  try {
    const res = await fetch(`http://127.0.0.1:${state.port}/health`, {
      method: "GET",
      headers: {
        Authorization: `Bearer ${state.token}`,
      },
    });
    if (res.status === 401) {
      setConnection("err", "Invalid token");
      setupPanel.classList.remove("hidden");
      setFeedback("Pairing token rejected. Copy the current token from Settings → MCP & Browser.", "err");
      return false;
    }
    if (res.status === 403) {
      setConnection("err", "Origin blocked");
      setFeedback("WiskBot rejected this extension origin.", "err");
      return false;
    }
    if (!res.ok) {
      setConnection("err", `HTTP ${res.status}`);
      setFeedback(`WiskBot bridge returned HTTP ${res.status}.`, "err");
      return false;
    }
    const data = await res.json();
    populateBots(data.active_bots || []);
    setConnection("ok", `Connected · v${data.version || "0.1.0"}`);
    setFeedback("", "");
    return true;
  } catch {
    setConnection("err", "Desktop offline");
    setFeedback(
      `Could not reach WiskBot on 127.0.0.1:${state.port}. Enable Companion Extension in Settings → MCP & Browser.`,
      "err",
    );
    return false;
  }
}

// Runs inside the active tab only on explicit popup open; never reads inputs,
// passwords, cookies, or storage.
function extractVisibleTabContext(maxText, maxSelection) {
  const selectionObj = window.getSelection ? window.getSelection() : null;
  let selection = "";
  if (selectionObj && selectionObj.rangeCount > 0) {
    const anchor = selectionObj.anchorNode;
    const el = anchor && anchor.nodeType === Node.ELEMENT_NODE ? anchor : anchor?.parentElement;
    const tag = el && el.tagName ? el.tagName.toLowerCase() : "";
    const inFormField = tag === "input" || tag === "textarea";
    if (!inFormField) {
      selection = selectionObj.toString().trim().slice(0, maxSelection);
    }
  }

  let text = "";
  if (document.body) {
    const raw = typeof document.body.innerText === "string" ? document.body.innerText : "";
    text = raw.replace(/\r\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim().slice(0, maxText);
  }

  return {
    url: String(window.location.href || ""),
    title: String(document.title || "").trim().slice(0, 200),
    selection,
    text,
  };
}

async function readActiveTab() {
  state.tabPayload = null;
  updateButtons();
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.id || !isHttpUrl(tab.url)) {
      tabDomain.textContent = "Unsupported page";
      tabBadge.textContent = "Blocked";
      tabTitle.textContent = "Open an http:// or https:// tab";
      tabSub.textContent = "Browser internal pages and local files cannot be shared.";
      return;
    }

    const results = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: extractVisibleTabContext,
      args: [MAX_TEXT_CHARS, MAX_SELECTION_CHARS],
    });
    const extracted = results && results[0] && results[0].result;
    if (!extracted || !isHttpUrl(extracted.url)) {
      tabDomain.textContent = hostFromUrl(tab.url);
      tabBadge.textContent = "Unavailable";
      tabTitle.textContent = tab.title || tab.url;
      tabSub.textContent = "Could not read visible text from this tab.";
      return;
    }

    state.tabPayload = extracted;
    tabDomain.textContent = hostFromUrl(extracted.url);
    tabTitle.textContent = extracted.title || extracted.url;
    if (extracted.selection) {
      tabBadge.textContent = "Selection";
      tabSub.textContent = `${extracted.selection.length.toLocaleString()} selected chars (visible text included).`;
    } else {
      tabBadge.textContent = "Visible text";
      tabSub.textContent = `${extracted.text.length.toLocaleString()} chars · skips inputs & cookies.`;
    }
    updateButtons();
  } catch (err) {
    tabDomain.textContent = "Permission blocked";
    tabBadge.textContent = "Blocked";
    tabTitle.textContent = "Could not read this tab";
    tabSub.textContent = err && err.message ? err.message : "Page disallowed script access.";
  }
}

async function sendContext(includePrompt) {
  if (!state.connected || !state.tabPayload) return;
  const prompt = includePrompt ? promptInput.value.trim() : "";
  const body = {
    url: state.tabPayload.url,
    title: state.tabPayload.title,
    selection: state.tabPayload.selection,
    text: state.tabPayload.text,
    bot_id: botSelect.value || null,
    prompt: prompt || null,
  };

  sendTabBtn.disabled = true;
  askBotBtn.disabled = true;
  setFeedback("Sending to WiskBot…", "");

  try {
    const res = await fetch(`http://127.0.0.1:${state.port}/context`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${state.token}`,
      },
      body: JSON.stringify(body),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) {
      setFeedback(data.error || `Failed (HTTP ${res.status}).`, "err");
      updateButtons();
      return;
    }
    setFeedback(
      prompt ? "Sent to WiskBot with your prompt." : "Tab attached above the WiskBot composer.",
      "ok",
    );
    if (prompt) {
      promptInput.value = "";
    }
  } catch {
    setFeedback("Connection dropped while sending tab context.", "err");
  } finally {
    updateButtons();
  }
}

toggleSetupBtn.addEventListener("click", () => {
  setupPanel.classList.toggle("hidden");
});

saveSetupBtn.addEventListener("click", async () => {
  const token = tokenInput.value.trim();
  const port = normalizePort(portInput.value);
  state.token = token;
  state.port = port;
  portInput.value = String(port);
  await chrome.storage.local.set({ token, port });
  const ok = await checkHealth();
  if (ok) {
    setupPanel.classList.add("hidden");
  }
});

sendTabBtn.addEventListener("click", () => {
  void sendContext(false);
});

askBotBtn.addEventListener("click", () => {
  const hasPrompt = promptInput.value.trim().length > 0;
  void sendContext(hasPrompt);
});

(async () => {
  await loadSettings();
  await Promise.all([checkHealth(), readActiveTab()]);
})();
