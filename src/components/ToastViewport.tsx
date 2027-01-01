import { useEffect, useRef } from "react";
import { AlertTriangle, Check, Info, X } from "@/components/icons";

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
    <div
      className={`toast toast--${toast.kind}`}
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
      <span className="toast__message">{toast.message}</span>
      {toast.action && (
        <button
          type="button"
          className="toast__action"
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
        className="toast__close"
        aria-label="Dismiss notification"
        onClick={() => onDismiss(toast.id)}
      >
        <X size={13} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </div>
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

  if (toasts.length === 0) return null;

  return (
    <div className="toast-viewport" aria-label="Notifications">
      {toasts.map((item) => (
        <ToastCard key={item.id} toast={item} onDismiss={onDismiss} />
      ))}
    </div>
  );
}
