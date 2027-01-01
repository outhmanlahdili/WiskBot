import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "motion/react";
import "@fontsource-variable/inter";
import "@fontsource-variable/figtree";
import "./styles/tokens.css";
import "./styles/shadcn.css";
import "./styles/app.css";
import "./styles/rooms.css";
import { App } from "./App";

// Apply saved theme synchronously before mount to prevent light/dark flash under strict CSP.
const initialTheme = window.localStorage.getItem("wiskbot-theme") === "dark" ? "dark" : "light";
document.documentElement.setAttribute("data-theme", initialTheme);

const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(
    <StrictMode>
      <MotionConfig reducedMotion="user">
        <App />
      </MotionConfig>
    </StrictMode>,
  );
}
