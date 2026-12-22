import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "@fontsource-variable/figtree";
import "./styles/tokens.css";
import "./styles/shadcn.css";
import "./styles/app.css";
import { App } from "./App";

// Apply saved theme synchronously before mount to prevent light/dark flash under strict CSP.
// Dark is the default; only an explicit saved "light" opts out of it.
const initialTheme = window.localStorage.getItem("wiskbot-theme") === "light" ? "light" : "dark";
document.documentElement.setAttribute("data-theme", initialTheme);

const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
