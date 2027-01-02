// Fixed DOM operations only. Never evaluate a selector or script supplied by a model.
({ action, target, value, expected, url, uploadPayload }) => {
  if (action === "ready_check") {
    return {
      url: location.href,
      title: (document.title || "").slice(0, 240),
      readyState: document.readyState,
    };
  }
  if (action === "observe_outcome") {
    const visibleObs = el => !!el.getClientRects().length && getComputedStyle(el).visibility === "visible";
    const statusAlerts = [...document.querySelectorAll('[role="status"],[role="alert"],[aria-live]')]
      .filter(visibleObs)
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
  if (location.href !== url || document.readyState === "loading") {
    return { error: "Page changed or loading. Take a new snapshot." };
  }
  const visible = el => !!el.getClientRects().length && getComputedStyle(el).visibility === "visible";
  const sensitive = el => /password|passcode|one.?time|otp|captcha|secret|token|credit.?card|cc-|cvc|cvv|card.?number|pin\b/i.test(
    [el.type, el.name, el.id, el.autocomplete, el.placeholder, el.getAttribute("aria-label")].join(" ")
  );
  if ([...document.querySelectorAll('input,textarea,iframe,[data-sitekey]')].some(el =>
    visible(el) && (sensitive(el) || el.matches('[data-sitekey]') || /captcha|challenges\.cloudflare|auth0|accounts\.google|stripe\.com|paypal\.com|checkout|oauth|signin|log.?in/i.test(el.src || "")))
    || /verify you are human|checking your browser|just a moment|security check|enter verification code/i.test(document.title + " " + document.body.innerText.slice(0, 800))) {
    return { manual: true };
  }
  const controls = [...document.querySelectorAll('a[href],button,input,textarea,[role="button"]')]
    .filter(el => visible(el) && !el.disabled && !sensitive(el))
    .slice(0, 100);
  const describe = (el, index) => ({
    target: index + 1,
    kind: el.type || el.tagName,
    name: el.name || "",
    label: (el.getAttribute("aria-label") || el.innerText || el.placeholder || el.title || el.id || "").trim().slice(0, 240),
    href: el.tagName === "A" ? el.href : undefined,
    accept: el.matches('input[type="file"]') ? (el.accept || "") : undefined,
    multiple: el.matches('input[type="file"]') ? Boolean(el.multiple) : undefined,
  });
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
    return {
      url,
      title: (document.title || "").slice(0, 240),
      text: document.body.innerText.slice(0, 6000),
      links,
      controls: controls.map(describe),
    };
  }
  const el = controls[target - 1];
  if (!el) return { error: "Control unavailable. Take a new snapshot." };
  const control = describe(el, target - 1);
  if (/captcha|verify (you are|you're)|i.?m not a robot|sign in|log in|two.factor/i.test(control.label)) {
    return { manual: true };
  }
  const isFileInput = el.matches('input[type="file"]');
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
  if (action === "click" && el.matches("input,textarea") && !/^(submit|checkbox|radio|button|reset)$/.test(el.type)) {
    return { error: "Use fill for text fields." };
  }

  const form = el.form || el.closest("form");
  const isSubmitControl = el.matches('input[type="submit"],button[type="submit"]') ||
    (el.tagName === "BUTTON" && Boolean(form) && !el.hasAttribute("type"));
  const labelLower = (control.label || "").toLowerCase();
  const isSensitiveLabel = /pay|purchase|buy now|checkout|place order|charge|subscribe|delete|remove|destroy|erase|purge|revoke|permanently|publish|post|deploy|broadcast|share publicly|send|submit|confirm/.test(labelLower);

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

  const fields = [];
  if (action === "click" && !control.href) {
    // Include editable SPA fields as well as ordinary form data. Never return credentials.
    const inputs = form ? [...form.elements] : [...document.querySelectorAll("input,textarea,select,[contenteditable=true]")];
    for (const field of inputs) {
      if (field.disabled || (field.tagName === "BUTTON" && field !== el)) continue;
      if (field.type === "hidden" || !visible(field)) {
        if (form && field.name && field.value) return { manual: true };
        continue;
      }
      if (sensitive(field)) return { manual: true };
      if (field.type === "file") {
        const attached = field.files && field.files.length > 0 ? `${field.files[0].name} (${field.files[0].size} B)` : "(no file)";
        fields.push({ name: field.name || field.id || field.getAttribute("aria-label") || "file", value: attached });
        continue;
      }
      if (field.multiple) return { manual: true };
      if (/^(radio|checkbox)$/.test(field.type) && !field.checked && field !== el) continue;
      fields.push({
        name: field.name || field.id || field.getAttribute("aria-label") || field.type,
        value: field.value ?? field.innerText,
        checked: field === el && /^(radio|checkbox)$/.test(field.type) ? !field.checked : undefined,
      });
    }
  }

  // formAction defaults to the current URL even when the button has no override.
  const submit = action === "click" && Boolean(form) && isSubmitControl;
  const destination = submit
    ? (el.hasAttribute("formaction") ? el.formAction : form.action)
    : action === "upload"
      ? (form ? form.action : url)
      : control.href || url;
  const method = submit
    ? (el.getAttribute("formmethod") || form.method)
    : action === "upload" && form
      ? form.method
      : undefined;
  const suggestedFilename = action === "download"
    ? (el.getAttribute("download") || (control.href ? control.href.split("/").pop().split("?")[0] : "") || "")
    : undefined;
  const sensitiveKind = action === "upload"
    ? "upload"
    : action === "download"
      ? "download"
      : action !== "click"
        ? "ordinary"
        : /pay|purchase|buy now|checkout|place order|charge|subscribe/.test(labelLower)
          ? "payment"
          : /delete|remove|destroy|erase|purge|revoke|permanently/.test(labelLower)
            ? "delete"
            : /publish|post|deploy|broadcast|share publicly|send/.test(labelLower)
              ? "publish"
              : (submit || /submit|confirm/.test(labelLower) || /post|delete|put/i.test(method || ""))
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

  // Compare the live target, destination, and fields in the same task that performs the action.
  const stable = obj => JSON.stringify(obj, (_, item) =>
    item && typeof item === "object" && !Array.isArray(item)
      ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b))) : item);
  if (stable(preview) !== stable(expected)) {
    return { error: "Page or payload changed. Request a fresh approval." };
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
      const attached = el.files && el.files.length === 1 ? el.files[0] : null;
      if (!attached || attached.name !== uploadPayload.name || attached.size !== uploadPayload.expectedSize) {
        return { manual: true, reason: "Could not verify the attached file in the page input. Take over to complete upload manually." };
      }
      return { done: true, attached: true, filename: attached.name, size: attached.size };
    } catch (_) {
      return { manual: true, reason: "Browser blocked attaching the file programmatically. Take over to select it manually." };
    }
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
    el.click();
  } else {
    const proto = el.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }
  return { done: true, sensitive_kind: sensitiveKind };
}
