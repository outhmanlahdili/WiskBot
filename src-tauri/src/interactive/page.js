// Fixed DOM operations only. Never evaluate a selector or script supplied by a model.
({ action, target, value, expected, url }) => {
  if (location.href !== url || document.readyState === "loading") return { error: "Page changed or loading. Take a new snapshot." };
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
    .filter(el => visible(el) && !el.disabled && !sensitive(el) && !el.matches('input[type=file]')).slice(0, 100);
  const describe = (el, index) => ({
    target: index + 1, kind: el.type || el.tagName, name: el.name || "",
    label: (el.getAttribute("aria-label") || el.innerText || el.placeholder || el.title || el.id || "").trim().slice(0, 240),
    href: el.tagName === "A" ? el.href : undefined,
  });
  if (action === "snapshot") {
    return { url, text: document.body.innerText.slice(0, 6000), controls: controls.map(describe) };
  }
  const el = controls[target - 1];
  if (!el) return { error: "Control unavailable. Take a new snapshot." };
  const control = describe(el, target - 1);
  if (/captcha|verify (you are|you're)|i.?m not a robot|sign in|log in|two.factor/i.test(control.label)) return { manual: true };
  if (action === "fill" && (!el.matches("input,textarea") || el.readOnly || !/^(text|search|email|url|tel|number|textarea)$/.test(el.type))) {
    return { error: "Only ordinary text fields can be filled." };
  }
  if (action === "click" && el.matches("input,textarea") && !/^(submit|checkbox|radio|button|reset)$/.test(el.type)) {
    return { error: "Use fill for text fields." };
  }
  const form = el.form || el.closest("form");
  const fields = [];
  if (action === "click" && !control.href) {
    // Include editable SPA fields as well as ordinary form data. Never return credentials.
    const inputs = form ? [...form.elements] : [...document.querySelectorAll("input,textarea,select,[contenteditable=true]")];
    for (const field of inputs) {
      if (field.disabled || field.tagName === "BUTTON" && field !== el) continue;
      if (field.type === "hidden" || !visible(field)) {
        if (form && field.name && field.value) return { manual: true };
        continue;
      }
      if (sensitive(field) || field.type === "file" || field.multiple) return { manual: true };
      if (/^(radio|checkbox)$/.test(field.type) && !field.checked && field !== el) continue;
      fields.push({ name: field.name || field.id || field.getAttribute("aria-label") || field.type,
        value: field.value ?? field.innerText, checked: field === el && /^(radio|checkbox)$/.test(field.type) ? !field.checked : undefined });
    }
  }
  // formAction defaults to the current URL even when the button has no override.
  const submit = action === "click" && form && el.type === "submit";
  const destination = submit ? (el.hasAttribute("formaction") ? el.formAction : form.action) : control.href || url;
  const preview = { url, action, control, destination,
    method: submit ? (el.getAttribute("formmethod") || form.method) : undefined, fields };
  if (!expected) return { preview };
  // Compare the live target and fields in the same task that performs the action.
  const stable = obj => JSON.stringify(obj, (_, item) =>
    item && typeof item === "object" && !Array.isArray(item)
      ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b))) : item);
  if (stable(preview) !== stable(expected)) {
    return { error: "Page or payload changed. Request a fresh approval." };
  }
  if (action === "click") {
    el.click();
  } else {
    const proto = el.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }
  return { done: true };
}
