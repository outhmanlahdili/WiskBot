import { useEffect, useRef } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, Check, Info, X } from "@/components/icons";

const TOAST_SPRING = {
  type: "spring" as const,
  stiffness: 420,
  damping: 26,
  mass: 0.75,
};

export type ToastKind = "success" | "error" | "warning" | "info";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: number;
  kind: ToastKind;
  message: string;
  action?: ToastAction;
}

interface ToastCardProps {
  toast: ToastItem;
  onDismiss: (id: number) => void;
}

const DURATION_MS: Record<ToastKind, number> = {
  error: 6500,
  warning: 5000,
  success: 3400,
  info: 3400,
};

function ToastCard({ toast, onDismiss }: ToastCardProps) {
  const timerRef = useRef<number | null>(null);
  const pausedRef = useRef(false);

  const clearTimer = () => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  const startTimer = () => {
    clearTimer();
    if (pausedRef.current) return;
    timerRef.current = window.setTimeout(
      () => onDismiss(toast.id),
      DURATION_MS[toast.kind],
    );
  };

  useEffect(() => {
    startTimer();
    return clearTimer;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [toast.id, toast.kind]);

  const isAlert = toast.kind === "error" || toast.kind === "warning";

  return (
    <motion.div
      layout
      initial={{ opacity: 0, y: -14, scale: 0.92 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: -10, scale: 0.94, transition: { duration: 0.16 } }}
      transition={TOAST_SPRING}
      className={`toast toast--${toast.kind} jx-face`}
      role={isAlert ? "alert" : "status"}
      aria-live={toast.kind === "error" ? "assertive" : "polite"}
      onMouseEnter={() => {
        pausedRef.current = true;
        clearTimer();
      }}
      onMouseLeave={() => {
        pausedRef.current = false;
        startTimer();
      }}
      onFocus={() => {
        pausedRef.current = true;
        clearTimer();
      }}
      onBlur={() => {
        pausedRef.current = false;
        startTimer();
      }}
    >
      <span className="toast__icon" aria-hidden="true">
        {toast.kind === "success" ? (
          <Check size={14} strokeWidth={1.5} />
        ) : toast.kind === "info" ? (
          <Info size={14} strokeWidth={1.5} />
        ) : (
          <AlertTriangle size={14} strokeWidth={1.5} />
        )}
      </span>
      <span className="toast__message jx-tabular">{toast.message}</span>
      {toast.action && (
        <button
          type="button"
          className="toast__action jelly-pressable"
          onClick={() => {
            toast.action?.onClick();
            onDismiss(toast.id);
          }}
        >
          {toast.action.label}
        </button>
      )}
      <button
        type="button"
        className="toast__close jelly-pressable"
        aria-label="Dismiss notification"
        onClick={() => onDismiss(toast.id)}
      >
        <X size={13} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </motion.div>
  );
}

interface ToastViewportProps {
  toasts: ToastItem[];
  onDismiss: (id: number) => void;
}

export function ToastViewport({ toasts, onDismiss }: ToastViewportProps) {
  useEffect(() => {
    if (toasts.length === 0) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (document.querySelector('[data-slot="dialog-content"]')) return;
      const latest = toasts[toasts.length - 1];
      if (latest) onDismiss(latest.id);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [toasts, onDismiss]);

  return (
    <div
      className="toast-viewport"
      aria-label="Notifications"
      aria-hidden={toasts.length === 0 || undefined}
    >
      <AnimatePresence initial={false} mode="popLayout">
        {toasts.map((item) => (
          <ToastCard key={item.id} toast={item} onDismiss={onDismiss} />
        ))}
      </AnimatePresence>
    </div>
  );
}
