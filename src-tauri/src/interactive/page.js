// Fixed DOM operations only. Never evaluate a selector or script supplied by a model.
({ action, target, value, option, key, direction, amount, expected, expectedControl, url, uploadPayload }) => {
  const visible = el => {
    if (!el || !el.getClientRects) return false;
    const rects = el.getClientRects();
    if (!rects.length) return false;
    const cs = getComputedStyle(el);
    return cs.visibility === "visible" && cs.display !== "none" && Number(cs.opacity || "1") > 0;
  };
  const sensitive = el => {
    if (!el) return false;
    if (el.type === "password") return true;
    const meta = [el.type, el.name, el.id, el.autocomplete, el.placeholder, el.getAttribute && el.getAttribute("aria-label")].join(" ");
    return /\b(password|passcode|one.?time|otp|captcha|secret|credit.?card|cc-number|cc-csc|cvc|cvv|card.?number|security.?code|pin)\b/i.test(meta);
  };
  const isAuthChallengeIframe = el => {
    const src = (el.getAttribute && el.getAttribute("src")) || el.src || "";
    if (!src) return false;
    if (/recaptcha|hcaptcha|challenges\.cloudflare|turnstile/i.test(src)) return "captcha";
    if (/stripe\.com|paypal\.com|checkout/i.test(src)) return "payment";
    // Treat floating small non-modal callout iframes as promotional nudges, not auth walls.
    if (/auth0|accounts\.google|login|signin/i.test(src)) {
      const r = el.getBoundingClientRect ? el.getBoundingClientRect() : { width: 0, height: 0 };
      const role = (el.getAttribute && el.getAttribute("role")) || "";
      const area = r.width * r.height;
      const vpArea = Math.max(1, window.innerWidth * window.innerHeight);
      if (role === "presentation" || area / vpArea < 0.25) return null;
      return "auth";
    }
    return null;
  };
  const detectSecurityChallenge = () => {
    // 1. Explicit CAPTCHA widgets or bot-challenge pages always pause immediately.
    const captchaEl = [...document.querySelectorAll('[data-sitekey],iframe')].find(el => {
      if (!visible(el)) return false;
      if (el.matches && el.matches('[data-sitekey]')) return true;
      return isAuthChallengeIframe(el) === "captcha";
    });
    if (captchaEl) return { kind: "captcha", reason: "CAPTCHA or bot verification detected. Complete it in the browser, then Hand back." };
    const headText = ((document.title || "") + " " + (document.body ? document.body.innerText : "").slice(0, 900)).toLowerCase();
    if (/verify you are human|checking your browser|just a moment|security check|unusual traffic|enter verification code|complete the captcha|êtes-vous un humain|vérification de sécurité/.test(headText)) {
      return { kind: "captcha", reason: "Security verification challenge detected. Complete it in the browser, then Hand back." };
    }
    // 2. Payment iframes / card fields pause immediately.
    const payEl = [...document.querySelectorAll('iframe')].find(el => visible(el) && isAuthChallengeIframe(el) === "payment");
    if (payEl) return { kind: "payment", reason: "Payment checkout frame detected. Complete payment manually, then Hand back." };
    const hasCardInput = [...document.querySelectorAll('input')].some(el =>
      visible(el) && /\b(cc-number|cc-csc|cvv|cvc|card.?number)\b/i.test([el.name, el.id, el.autocomplete, el.placeholder].join(" "))
    );
    if (hasCardInput) return { kind: "payment", reason: "Payment card field detected. Enter payment details manually, then Hand back." };
    // 3. Dedicated authentication/MFA walls only (NOT mixed-content forms with many ordinary fields).
    const visibleAuthInputs = [...document.querySelectorAll('input')].filter(el =>
      visible(el) && (el.type === "password" || /\b(one.?time|otp|passcode|mfa|2fa)\b/i.test([el.name, el.id, el.autocomplete, el.placeholder].join(" ")))
    );
    if (visibleAuthInputs.length > 0) {
      const ordinaryVisibleInputs = [...document.querySelectorAll('input,textarea,select')].filter(el =>
        visible(el) && !el.disabled && !sensitive(el) && !/^(hidden|submit|button|reset)$/.test(el.type || "")
      );
      const authTitleOrUrl = /sign.?in|log.?in|login|signin|verify|two.?factor|2fa|mfa|connexion|authentification/i.test(
        (document.title || "") + " " + (location.pathname || "")
      );
      const onlyOtp = visibleAuthInputs.every(el => el.type !== "password");
      if (onlyOtp || (ordinaryVisibleInputs.length <= 2 && authTitleOrUrl) || ordinaryVisibleInputs.length === 0) {
        return { kind: "auth", reason: "Sign-in or verification screen detected. Sign in manually in the browser, then Hand back." };
      }
    }
    return null;
  };

  const isSafeDismissLabel = raw => {
    const norm = String(raw || "").trim().toLowerCase();
    if (!norm || norm.length > 48) return false;
    const safe = [
      "×", "✕", "✖", "x", "close", "dismiss", "not now", "no thanks", "no, thanks",
      "maybe later", "later", "stay signed out", "skip", "continue without signing in",
      "don't switch", "fermer", "pas maintenant", "non merci", "non, merci", "plus tard",
      "ignorer", "rester déconnecté", "rester deconnecte", "continuer sans se connecter",
    ];
    // Exact allowlist match only: consent, install, download, sign-in, payment, delete, and submit always return false.
    return safe.includes(norm);
  };

  const findSafePopupDismiss = () => {
    const containers = [...document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"],div,section,aside')]
      .filter(el => {
        if (!visible(el)) return false;
        if (el.matches('dialog[open],[role="dialog"],[aria-modal="true"]')) return true;
        const cs = getComputedStyle(el);
        const z = parseInt(cs.zIndex, 10);
        return (cs.position === "fixed" || cs.position === "sticky") && Number.isFinite(z) && z >= 100;
      });
    for (const box of containers) {
      const boxText = (box.innerText || "").slice(0, 400).toLowerCase();
      // Never auto-dismiss security/CAPTCHA/payment dialogs.
      if (/verify you are human|captcha|security check|two-factor|credit card|cvv/.test(boxText)) continue;
      const btns = [...box.querySelectorAll('button,a,[role="button"],input[type="button"]')].filter(visible);
      for (const btn of btns) {
        const label = (btn.getAttribute("aria-label") || btn.innerText || btn.title || btn.value || "").trim();
        if (isSafeDismissLabel(label)) {
          return { box, btn, label };
        }
      }
    }
    return null;
  };

  const getControls = () => [...document.querySelectorAll('a[href],button,input,textarea,select,[role="button"],[role="combobox"]')]
    .filter(el => visible(el) && !el.disabled && !sensitive(el))
    .slice(0, 100);

  const describe = (el, index) => {
    const tag = (el.tagName || "").toUpperCase();
    const kind = el.type || tag;
    const base = {
      target: index + 1,
      kind,
      name: el.name || "",
      label: (el.getAttribute("aria-label") || (tag === "SELECT" ? "" : el.innerText) || el.placeholder || el.title || el.id || "").trim().slice(0, 240),
      href: tag === "A" ? el.href : undefined,
      accept: el.matches('input[type="file"]') ? (el.accept || "") : undefined,
      multiple: el.matches('input[type="file"]') ? Boolean(el.multiple) : undefined,
    };
    if (tag === "SELECT") {
      base.options = [...el.options].slice(0, 40).map(o => ({
        value: o.value,
        label: (o.text || "").trim().slice(0, 120),
        selected: Boolean(o.selected),
      }));
    }
    if (/^(checkbox|radio)$/i.test(el.type || "")) {
      base.checked = Boolean(el.checked);
    }
    return base;
  };

  if (action === "ready_check") {
    return {
      url: location.href,
      title: (document.title || "").slice(0, 240),
      readyState: document.readyState,
    };
  }
  if (action === "observe_outcome") {
    const statusAlerts = [...document.querySelectorAll('[role="status"],[role="alert"],[aria-live]')]
      .filter(visible)
      .map(el => (el.innerText || "").trim().slice(0, 240))
      .filter(Boolean)
      .slice(0, 5);
    return {
      url: location.href,
      title: (document.title || "").slice(0, 240),
      readyState: document.readyState,
      textSnippet: (document.body ? document.body.innerText : "").slice(0, 1200),
      statusAlerts,
    };
  }
  if (action === "verify_upload") {
    if (location.href !== url || document.readyState === "loading") {
      return { error: "Page changed or still loading during upload verification." };
    }
    const list = getControls();
    let el = target != null ? list[target - 1] : null;
    if ((!el || !el.isConnected || !el.matches('input[type="file"]')) && expectedControl) {
      const matches = list.filter((cand, i) => {
        const d = describe(cand, i);
        return cand.isConnected && cand.matches('input[type="file"]') && d.name === (expectedControl.name || "") && d.label === (expectedControl.label || "");
      });
      el = matches.length === 1 ? matches[0] : null;
    }
    if (!el || !el.isConnected || !el.matches('input[type="file"]')) {
      return { connected: false, isFileInput: false, value: "", files: [] };
    }
    const files = el.files ? [...el.files].map(f => ({ name: f.name, size: f.size })) : [];
    return {
      connected: true,
      isFileInput: true,
      value: String(el.value || ""),
      files,
    };
  }
  if (action === "relocate_control") {
    if (location.href !== url || document.readyState === "loading") {
      return { error: "Page changed or loading. Take a new snapshot." };
    }
    const list = getControls();
    const matches = [];
    for (let i = 0; i < list.length; i++) {
      const d = describe(list[i], i);
      if (
        d.kind === expectedControl.kind &&
        d.name === (expectedControl.name || "") &&
        d.label === (expectedControl.label || "") &&
        (d.href || "") === (expectedControl.href || "")
      ) {
        matches.push(d.target);
      }
    }
    if (matches.length === 1) return { target: matches[0] };
    return { error: matches.length === 0 ? "Control no longer exists on the page." : "Control match is ambiguous; take a fresh snapshot." };
  }

  if (location.href !== url || document.readyState === "loading") {
    return { recoverable: "page_loading", error: "Page changed or loading. Take a new snapshot." };
  }

  const challenge = detectSecurityChallenge();
  if (challenge) {
    return { manual: true, reason: challenge.reason };
  }

  if (action === "dismiss_popup") {
    const found = findSafePopupDismiss();
    if (!found) {
      return { done: true, dismissed: false, message: "No harmless promotional popup detected." };
    }
    try {
      found.btn.click();
    } catch (_) {
      return { error: "Could not dismiss popup control." };
    }
    const stillVisible = visible(found.btn) && visible(found.box);
    return {
      done: true,
      dismissed: !stillVisible,
      dismissedLabel: found.label,
      message: stillVisible ? "Popup button clicked but overlay remained visible." : `Dismissed popup (${found.label}).`,
    };
  }

  if (action === "scroll") {
    const dist = Number.isFinite(amount) ? Math.max(50, Math.min(4000, amount)) : Math.round(window.innerHeight * 0.75);
    if (direction === "top") window.scrollTo({ top: 0, behavior: "instant" });
    else if (direction === "bottom") window.scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" });
    else if (direction === "up") window.scrollBy({ top: -dist, behavior: "instant" });
    else window.scrollBy({ top: dist, behavior: "instant" });
    const maxScrollY = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    return { done: true, scrollY: Math.round(window.scrollY), maxScrollY: Math.round(maxScrollY) };
  }

  const controls = getControls();
  if (action === "snapshot") {
    const seenLinks = new Set();
    const links = [];
    for (const a of document.querySelectorAll('a[href]')) {
      if (!visible(a) || !a.href || !/^https?:/i.test(a.href)) continue;
      if (seenLinks.has(a.href)) continue;
      seenLinks.add(a.href);
      links.push({
        label: (a.getAttribute("aria-label") || a.innerText || a.title || a.href).trim().slice(0, 120),
        href: a.href,
      });
      if (links.length >= 40) break;
    }
    const popup = findSafePopupDismiss();
    return {
      url,
      title: (document.title || "").slice(0, 240),
      text: document.body ? document.body.innerText.slice(0, 6000) : "",
      links,
      hasPopup: Boolean(popup),
      popupLabel: popup ? popup.label : undefined,
      controls: controls.map(describe),
    };
  }

  const el = target != null ? controls[target - 1] : document.activeElement;
  if (!el || (target != null && !controls[target - 1])) {
    return { recoverable: "stale_control", error: "Control unavailable. Take a new snapshot." };
  }
  const controlIndex = target != null ? target - 1 : Math.max(0, controls.indexOf(el));
  const control = describe(el, controlIndex);
  if (sensitive(el)) {
    return { manual: true, reason: "Selected control is a sensitive credential or payment field. Complete it manually." };
  }
  if (/captcha|verify (you are|you're)|i.?m not a robot|two.factor|2fa/i.test(control.label)) {
    return { manual: true, reason: "Verification control requires manual interaction." };
  }

  const isFileInput = el.matches && el.matches('input[type="file"]');
  if (action === "upload") {
    if (!isFileInput) {
      return { manual: true, reason: "Target is not a standard file input. Take over to select the file manually." };
    }
    if (el.multiple) {
      return { manual: true, reason: "Multi-file inputs require manual file selection." };
    }
  } else if (isFileInput) {
    return { error: "Use upload action for file inputs." };
  }
  if (action === "fill" && (!el.matches("input,textarea") || el.readOnly || !/^(text|search|email|url|tel|number|textarea)$/.test(el.type))) {
    return { error: "Only ordinary text fields can be filled." };
  }
  if (action === "select" && el.tagName !== "SELECT") {
    return { error: "Target is not a dropdown (<select>) control." };
  }
  if (action === "click" && el.matches("input,textarea") && !/^(submit|checkbox|radio|button|reset)$/.test(el.type)) {
    return { error: "Use fill for text fields." };
  }

  const form = el.form || (el.closest && el.closest("form"));
  const isSubmitControl = el.matches && (
    el.matches('input[type="submit"],button[type="submit"]') ||
    (el.tagName === "BUTTON" && Boolean(form) && !el.hasAttribute("type"))
  );
  const labelLower = (control.label || "").toLowerCase();
  const isSensitiveLabel = /pay|purchase|buy now|checkout|place order|charge|subscribe|delete|remove|destroy|erase|purge|revoke|permanently|publish|post|deploy|broadcast|share publicly|send|submit|confirm|payer|acheter|commander|supprimer|effacer|publier|envoyer|soumettre|valider/.test(labelLower);

  if (action === "download") {
    if (!el.matches("a[href],button,[role='button']")) {
      return { error: "Choose a visible download link or button." };
    }
    if (isSubmitControl || (el.tagName !== "A" && isSensitiveLabel)) {
      return { error: "Download cannot target a form submission or sensitive action. Use click for submissions." };
    }
    if (el.tagName === "A" && isSensitiveLabel && !el.hasAttribute("download")) {
      return { error: "Download cannot target a sensitive action link without explicit download semantics. Use click instead." };
    }
  }

  // Never submit a form containing non-empty sensitive fields (regardless of GET or POST).
  const isKeySubmit = action === "press_key" && (key === "Enter" || key === "Space") && Boolean(form);
  if ((action === "click" && isSubmitControl && form) || isKeySubmit) {
    const filledSensitive = [...form.elements].some(f => sensitive(f) && String(f.value || "").length > 0);
    if (filledSensitive) {
      return { manual: true, reason: "Form contains entered sensitive credentials. Review and submit manually." };
    }
  }

  const fields = [];
  if ((action === "click" && !control.href) || isKeySubmit) {
    const inputs = form ? [...form.elements] : [];
    for (const field of inputs) {
      if (field.disabled || (field.tagName === "BUTTON" && field !== el)) continue;
      // Never read hidden inputs or sensitive field values, and never block safe forms because of them.
      if (field.type === "hidden" || !visible(field) || sensitive(field)) continue;
      if (field.type === "file") {
        const attached = field.files && field.files.length > 0 ? `${field.files[0].name} (${field.files[0].size} B)` : "(no file)";
        fields.push({ name: field.name || field.id || field.getAttribute("aria-label") || "file", value: attached });
        continue;
      }
      if (field.multiple) return { manual: true, reason: "Multi-value form control requires manual review." };
      if (/^(radio|checkbox)$/.test(field.type) && !field.checked && field !== el) continue;
      fields.push({
        name: field.name || field.id || field.getAttribute("aria-label") || field.type,
        value: field.value ?? field.innerText,
        checked: field === el && /^(radio|checkbox)$/.test(field.type) ? !field.checked : undefined,
      });
    }
  }

  const getFormAction = f => {
    if (!f) return url;
    const raw = f.getAttribute && f.getAttribute("action");
    if (!raw) return location.href;
    try { return new URL(raw, location.href).href; } catch (_) { return location.href; }
  };
  const getFormMethod = f => {
    if (!f) return "GET";
    const raw = f.getAttribute && f.getAttribute("method");
    return raw ? String(raw) : "GET";
  };
  const isGetSearch = Boolean(form)
    && getFormMethod(form).toLowerCase() === "get"
    && !isSensitiveLabel
    && (el.type === "search" || /\b(q|query|search|search_query)\b/i.test([el.name, el.id, el.getAttribute("aria-label"), el.placeholder].join(" ")));
  const submit = ((action === "click" && Boolean(form) && isSubmitControl) || (action === "press_key" && key === "Enter" && Boolean(form))) && !isGetSearch;
  const destination = submit || isGetSearch
    ? (el.hasAttribute && el.hasAttribute("formaction") ? el.formAction : getFormAction(form))
    : action === "upload"
      ? getFormAction(form)
      : control.href || url;
  const method = submit || isGetSearch
    ? (el.getAttribute && el.getAttribute("formmethod") || getFormMethod(form))
    : action === "upload" && form
      ? getFormMethod(form)
      : undefined;
  const suggestedFilename = action === "download"
    ? (el.getAttribute("download") || (control.href ? control.href.split("/").pop().split("?")[0] : "") || "")
    : undefined;
  const sensitiveKind = action === "upload"
    ? "upload"
    : action === "download"
      ? "download"
      : (action !== "click" && action !== "press_key")
        ? "ordinary"
        : /pay|purchase|buy now|checkout|place order|charge|subscribe|payer|acheter|commander/.test(labelLower)
          ? "payment"
          : /delete|remove|destroy|erase|purge|revoke|permanently|supprimer|effacer/.test(labelLower)
            ? "delete"
            : /publish|post|deploy|broadcast|share publicly|send|publier|envoyer/.test(labelLower)
              ? "publish"
              : (submit || /submit|confirm|soumettre|valider/.test(labelLower) || /post|delete|put/i.test(method || ""))
                ? "submit"
                : "ordinary";

  const preview = {
    url,
    page_origin: location.origin,
    action,
    control,
    destination,
    method,
    fields,
    sensitive_kind: sensitiveKind,
    suggested_filename: suggestedFilename,
  };
  if (!expected) return { preview };

  const stable = obj => JSON.stringify(obj, (_, item) =>
    item && typeof item === "object" && !Array.isArray(item)
      ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b))) : item);
  if (stable(preview) !== stable(expected)) {
    return { recoverable: "stale_control", error: "Page or payload changed. Request a fresh approval." };
  }

  // Ensure control is scrolled into view before checking overlay interception or acting.
  if (el.scrollIntoView) {
    el.scrollIntoView({ block: "center", inline: "nearest" });
  }

  if (action === "click" || action === "download") {
    const rect = el.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height / 2;
      const hit = document.elementFromPoint(cx, cy);
      if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) {
        return { recoverable: "blocked_by_overlay", error: "Control is covered by an overlay or popup." };
      }
    }
  }

  if (action === "upload") {
    if (!uploadPayload || typeof uploadPayload.base64 !== "string") {
      return { manual: true, reason: "Missing verified upload payload. Take over to attach manually." };
    }
    try {
      const bin = atob(uploadPayload.base64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      const file = new File([bytes], uploadPayload.name, {
        type: uploadPayload.mime || "application/octet-stream",
      });
      const dt = new DataTransfer();
      dt.items.add(file);
      el.files = dt.files;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
      if (!el.isConnected) {
        return { error: "Upload target input was removed from the page after attachment." };
      }
      const attached = el.files && el.files.length === 1 ? el.files[0] : null;
      if (!attached || attached.name !== uploadPayload.name || attached.size !== uploadPayload.expectedSize) {
        const count = el.files ? el.files.length : 0;
        return { error: `File input did not retain '${uploadPayload.name}' (${uploadPayload.expectedSize} B); live input has ${count} file(s).` };
      }
      return { done: true, attached: true, filename: attached.name, size: attached.size };
    } catch (_) {
      return { manual: true, reason: "Browser blocked attaching the file programmatically. Take over to select it manually." };
    }
  }

  if (action === "select") {
    const wanted = String(option || "").trim();
    const match = [...el.options].find(o => o.value === wanted)
      || [...el.options].find(o => (o.text || "").trim() === wanted)
      || [...el.options].find(o => (o.text || "").trim().toLowerCase() === wanted.toLowerCase());
    if (!match) {
      return { error: `Dropdown option '${wanted}' not found.` };
    }
    el.value = match.value;
    match.selected = true;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    if (el.value !== match.value) {
      return { error: "Could not verify dropdown selection changed." };
    }
    return { done: true, selectedLabel: (match.text || match.value).trim().slice(0, 120), selectedValue: match.value };
  }

  if (action === "press_key") {
    if (el.focus) el.focus();
    const keyVal = key === "Space" ? " " : key;
    const isSensitiveSubmit = sensitiveKind === "submit" || sensitiveKind === "publish" || sensitiveKind === "delete" || sensitiveKind === "payment";
    const before = {
      url: location.href,
      title: (document.title || "").slice(0, 240),
      textSnippet: (document.body ? document.body.innerText : "").slice(0, 1200),
    };
    const evOpts = { key: keyVal, code: key, bubbles: true, cancelable: true };
    const downNotCancelled = el.dispatchEvent(new KeyboardEvent("keydown", evOpts));
    el.dispatchEvent(new KeyboardEvent("keypress", evOpts));
    el.dispatchEvent(new KeyboardEvent("keyup", evOpts));
    if (downNotCancelled && key === "Enter" && form && (isGetSearch || submit)) {
      if (typeof form.requestSubmit === "function") form.requestSubmit();
      else form.submit();
      return { dispatched: true, sensitive_kind: sensitiveKind, isGetSearch, before };
    }
    if (isSensitiveSubmit) {
      return { dispatched: true, sensitive_kind: sensitiveKind, before };
    }
    return { done: true, key, sensitive_kind: sensitiveKind };
  }

  const isSensitiveClick = action === "click" &&
    (sensitiveKind === "submit" || sensitiveKind === "publish" || sensitiveKind === "delete" || sensitiveKind === "payment");
  if (isSensitiveClick) {
    const before = {
      url: location.href,
      title: (document.title || "").slice(0, 240),
      textSnippet: (document.body ? document.body.innerText : "").slice(0, 1200),
    };
    el.click();
    return { dispatched: true, sensitive_kind: sensitiveKind, before };
  }

  if (action === "click" || action === "download") {
    const wasCheck = /^(checkbox|radio)$/i.test(el.type || "");
    const beforeChecked = Boolean(el.checked);
    el.click();
    if (action === "click" && wasCheck) {
      return { done: true, checked: Boolean(el.checked), changed: Boolean(el.checked) !== beforeChecked, sensitive_kind: sensitiveKind };
    }
  } else {
    if (el.focus) el.focus();
    const proto = el.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    if (el.value !== value) {
      return { error: "Could not verify input value was applied." };
    }
  }
  return { done: true, sensitive_kind: sensitiveKind };
}
