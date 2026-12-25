import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { formatIpcError } from "../types";
import { BrandMark, IconClose } from "./Icons";
import { Modal } from "./Modal";
import { Box, highlightBox, placeTip, TourStep } from "./tour";

interface SpotlightTourProps {
  steps: TourStep[];
  required: boolean;
  onFinish: () => Promise<void>;
  onClose: () => void;
}

interface Layout {
  box: Box | null;
  left: number;
  top: number;
}

function scrollMainTo(target: Element | undefined) {
  const main = document.querySelector<HTMLElement>("main.main");
  if (!main) return;
  if (!target || !main.contains(target)) {
    main.scrollTop = 0;
    return;
  }
  const { top } = target.getBoundingClientRect();
  if (top < 12) main.scrollTop += top - 12;
  else if (top > window.innerHeight - 260) main.scrollTop += top - 240;
}

export function SpotlightTour({ steps, required, onFinish, onClose }: SpotlightTourProps) {
  const [index, setIndex] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [layout, setLayout] = useState<Layout | null>(null);
  const tipRef = useRef<HTMLDivElement | null>(null);
  const nextRef = useRef<HTMLButtonElement | null>(null);

  const step = steps[index];
  const isWelcome = step.targets.length === 0;
  const isLast = index === steps.length - 1;

  useLayoutEffect(() => {
    const measure = () => {
      const tip = tipRef.current;
      if (!tip) return;
      const viewport = { width: window.innerWidth, height: window.innerHeight };
      let box: Box | null = null;
      if (step.targets.length === 0) scrollMainTo(undefined);
      for (const name of step.targets) {
        const elements = Array.from(document.querySelectorAll(`[data-tour="${name}"]`));
        scrollMainTo(elements[0]);
        box = highlightBox(
          elements.map((el) => el.getBoundingClientRect()),
          viewport,
        );
        if (box) break;
      }
      const size = { width: tip.offsetWidth, height: tip.offsetHeight };
      setLayout({ box, ...placeTip(box, size, viewport, step.side) });
    };
    measure();
    window.addEventListener("resize", measure);
    document.addEventListener("animationend", measure, true);
    return () => {
      window.removeEventListener("resize", measure);
      document.removeEventListener("animationend", measure, true);
    };
  }, [step.id, step.text, error]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (!required) onClose();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [required, onClose]);

  async function advance() {
    if (saving) return;
    if (!isLast) {
      setIndex(index + 1);
      return;
    }
    if (!required) {
      onClose();
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await onFinish();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSaving(false);
    }
  }

  const box = layout?.box;

  return (
    <Modal
      className="tour"
      labelledBy="tour-title"
      dismissible={false}
      onClose={onClose}
      initialFocusRef={nextRef}
      focusKey={`${index}:${error ?? ""}`}
    >
      <div
        className={`tour-spot ${box ? "" : "is-empty"}`}
        style={box ?? { left: "50%", top: "50%", width: 0, height: 0 }}
        aria-hidden="true"
      />
      <div
        ref={tipRef}
        className={`tour-tip ${isWelcome ? "is-welcome" : ""}`}
        style={{ left: layout?.left ?? 0, top: layout?.top ?? 0 }}
      >
        {!required && (
          <button
            type="button"
            className="btn btn-quiet btn-sm tour-close"
            aria-label="Close tutorial"
            onClick={onClose}
          >
            <IconClose />
          </button>
        )}
        {isWelcome && <BrandMark className="tour-face" />}
        <div aria-live="polite">
          <h2 id="tour-title">{step.title}</h2>
          <p>{step.text}</p>
        </div>
        {error && (
          <p className="inline-error" role="alert">
            Could not save that you finished the tutorial: {error}
          </p>
        )}
        <div className="tour-foot">
          <span className="sr-only">
            Step {index + 1} of {steps.length}
          </span>
          <div className="tour-dots" aria-hidden="true">
            {steps.map((item, i) => (
              <i key={item.id} className={i === index ? "is-current" : ""} />
            ))}
          </div>
          <div className="row-actions">
            {error && (
              <button type="button" className="btn btn-sm" onClick={onClose}>
                Close
              </button>
            )}
            {index > 0 && !error && (
              <button type="button" className="btn btn-sm" onClick={() => setIndex(index - 1)}>
                Back
              </button>
            )}
            <button
              ref={nextRef}
              type="button"
              className="btn btn-sm btn-primary"
              aria-disabled={saving}
              onClick={() => void advance()}
            >
              {saving ? "Saving..." : error ? "Retry" : isLast ? "Finish" : "Next"}
            </button>
          </div>
        </div>
      </div>
    </Modal>
  );
}
