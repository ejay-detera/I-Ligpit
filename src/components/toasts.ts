export type ToastKind = "success" | "info" | "error";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: string;
  kind: ToastKind;
  text: string;
  count?: number;
  hint?: string | null;
  onRetry?: () => void;
  action?: ToastAction;
}

export const NEEDS_REVIEW_TOAST_ID = "needs-review-summary";

export function addNeedsReviewToast(list: ToastItem[], onReview: () => void): ToastItem[] {
  const existing = list.find((item) => item.id === NEEDS_REVIEW_TOAST_ID);
  const count = (existing?.count ?? 0) + 1;
  const entry: ToastItem = {
    id: NEEDS_REVIEW_TOAST_ID,
    kind: "info",
    text:
      count === 1
        ? "Moved 1 file to Not sure."
        : `Moved ${count} files to Not sure.`,
    count,
    hint: null,
    action: {
      label: "Review",
      onClick: onReview,
    },
  };
  const rest = list.filter((item) => item.id !== NEEDS_REVIEW_TOAST_ID);
  return [entry, ...rest];
}

export type NewToast = Omit<ToastItem, "id"> & { id?: string };

let nextToastSeq = 1;

export function addToast(list: ToastItem[], toast: NewToast): ToastItem[] {
  const existing = list.find((item) => item.kind === toast.kind && item.text === toast.text);
  const id = toast.id ?? existing?.id ?? `toast-${nextToastSeq++}`;
  const entry: ToastItem = {
    id,
    kind: toast.kind,
    text: toast.text,
    hint: toast.hint ?? null,
    onRetry: toast.onRetry,
    action: toast.action,
  };
  const rest = list.filter((item) => !(item.kind === toast.kind && item.text === toast.text));
  return [entry, ...rest];
}

export function dismissToast(list: ToastItem[], id: string): ToastItem[] {
  return list.filter((item) => item.id !== id);
}

export function toastLifetimeMs(kind: ToastKind): number | null {
  return kind === "error" ? null : 5000;
}

export function errorHint(errorKind: string | null | undefined): string | null {
  switch (errorKind) {
    case "file_locked":
      return "Close the app using it, then retry.";
    case "file_not_found":
      return "It may have been moved or deleted.";
    case "io":
      return "Check folder permissions, then retry.";
    default:
      return null;
  }
}

export function isRetryable(errorKind: string | null | undefined): boolean {
  return (
    errorKind === "io" ||
    errorKind === "file_locked" ||
    errorKind === "watcher" ||
    errorKind === "state_lock"
  );
}
