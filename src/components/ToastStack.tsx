import { useEffect, useState } from "react";
import { IconCheck, IconClose } from "./Icons";
import { ToastItem } from "./toasts";

interface ToastStackProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
}

export function ToastStack({ toasts, onDismiss }: ToastStackProps) {
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    if (toasts.length <= 3 && expanded) {
      setExpanded(false);
    }
  }, [toasts.length, expanded]);

  if (toasts.length === 0) return null;

  const visible = expanded ? toasts : toasts.slice(0, 3);
  const hiddenCount = toasts.length - visible.length;

  return (
    <div className="toast-stack" aria-label="Messages">
      {visible.map((toast) => (
        <div
          key={toast.id}
          className={`toast toast-${toast.kind}`}
          role={toast.kind === "error" ? "alert" : "status"}
        >
          <span className="toast-icon" aria-hidden="true">
            {toast.kind === "error" ? "!" : toast.kind === "success" ? <IconCheck /> : "i"}
          </span>
          <span className="toast-text">
            {toast.text}
            {toast.hint ? ` ${toast.hint}` : ""}
          </span>
          {toast.onRetry && (
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => {
                onDismiss(toast.id);
                toast.onRetry?.();
              }}
            >
              Retry
            </button>
          )}
          {toast.action && (
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => {
                onDismiss(toast.id);
                toast.action?.onClick();
              }}
            >
              {toast.action.label}
            </button>
          )}
          <button
            type="button"
            className="btn btn-quiet btn-sm"
            aria-label="Dismiss message"
            onClick={() => onDismiss(toast.id)}
          >
            <IconClose />
          </button>
        </div>
      ))}
      {toasts.length > 3 && (
        <button
          type="button"
          className="toast-more"
          onClick={() => setExpanded((prev) => !prev)}
        >
          {expanded ? "Show fewer" : `+${hiddenCount} more`}
        </button>
      )}
    </div>
  );
}
