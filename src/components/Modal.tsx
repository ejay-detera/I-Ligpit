import { useEffect, useLayoutEffect, useRef } from "react";

interface ModalProps {
  labelledBy: string;
  onClose: () => void;
  dismissible: boolean;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  focusKey?: string | number | boolean;
  className?: string;
  children: React.ReactNode;
}

export function Modal({
  labelledBy,
  onClose,
  dismissible,
  initialFocusRef,
  focusKey,
  className,
  children,
}: ModalProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);

  useLayoutEffect(() => {
    const el = dialogRef.current;
    if (!el) return;
    if (!el.open && typeof el.showModal === "function") {
      el.showModal();
    }
    initialFocusRef?.current?.focus();
    return () => {
      if (el.open && typeof el.close === "function") {
        el.close();
      }
    };
  }, []);

  useEffect(() => {
    if (focusKey === undefined) return;
    initialFocusRef?.current?.focus();
  }, [focusKey]);

  return (
    <dialog
      ref={dialogRef}
      className={className ? `scan-modal ${className}` : "scan-modal"}
      aria-labelledby={labelledBy}
      onCancel={(e) => {
        e.preventDefault();
        if (dismissible) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          if (dismissible) onClose();
        }
      }}
    >
      {children}
    </dialog>
  );
}
