import { describe, expect, it } from "vitest";
import {
  addNeedsReviewToast,
  addToast,
  dismissToast,
  errorHint,
  isRetryable,
  NEEDS_REVIEW_TOAST_ID,
  toastLifetimeMs,
} from "./toasts";

describe("toasts", () => {
  it("keeps error toasts persistent and auto-expires info/success", () => {
    expect(toastLifetimeMs("error")).toBeNull();
    expect(toastLifetimeMs("info")).toBe(5000);
    expect(toastLifetimeMs("success")).toBe(5000);
  });

  it("moves duplicate kind+text to front without stacking", () => {
    let list = addToast([], { id: "a", kind: "info", text: "First" });
    list = addToast(list, { id: "b", kind: "error", text: "Second" });
    list = addToast(list, { kind: "info", text: "First" });

    expect(list).toHaveLength(2);
    expect(list[0].text).toBe("First");
    expect(list[1].text).toBe("Second");
  });

  it("leaves list unchanged when dismissing an unknown id", () => {
    const list = addToast([], { id: "a", kind: "success", text: "Moved" });
    expect(dismissToast(list, "missing")).toEqual(list);
    expect(dismissToast(list, "a")).toEqual([]);
  });

  it("marks only transient I/O/lock/watcher/state errors retryable and gives clear hints", () => {
    expect(isRetryable("file_locked")).toBe(true);
    expect(isRetryable("io")).toBe(true);
    expect(isRetryable("watcher")).toBe(true);
    expect(isRetryable("state_lock")).toBe(true);

    expect(isRetryable("undo_conflict")).toBe(false);
    expect(isRetryable("path_escape")).toBe(false);
    expect(isRetryable("invalid_folder_name")).toBe(false);
    expect(isRetryable(null)).toBe(false);

    expect(errorHint("file_locked")).toBe("Close the app using it, then retry.");
    expect(errorHint("file_not_found")).toBe("It may have been moved or deleted.");
    expect(errorHint("io")).toBe("Check folder permissions, then retry.");
    expect(errorHint("path_escape")).toBeNull();
  });

  it("merges multiple Not sure notices into a single counted toast", () => {
    const onReview = () => {};
    let list = addToast([], { id: "err-1", kind: "error", text: "Locked" });
    list = addNeedsReviewToast(list, onReview);
    expect(list).toHaveLength(2);
    expect(list[0].id).toBe(NEEDS_REVIEW_TOAST_ID);
    expect(list[0].text).toBe("Moved 1 file to Not sure.");

    list = addNeedsReviewToast(list, onReview);
    list = addNeedsReviewToast(list, onReview);
    expect(list).toHaveLength(2);
    expect(list[0].text).toBe("Moved 3 files to Not sure.");
    expect(list[1].id).toBe("err-1");
  });
});
