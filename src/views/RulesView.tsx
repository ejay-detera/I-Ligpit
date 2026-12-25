import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IconAlert, IconClose, IconFolder, IconPlus } from "../components/Icons";
import { Modal } from "../components/Modal";
import {
  AppSnapshot,
  formatIpcError,
  RestoreCommandResult,
  RulePreviewResult,
  SubjectFolderInfo,
  SubjectRule,
} from "../types";
import { EMPTY_DRAFT, RuleDraft } from "./viewUtils";

function parseCsv(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

interface RulesViewProps {
  rules: SubjectRule[];
  subjectFolders: string[];
  destRoot: string;
  draft: RuleDraft;
  setDraft: React.Dispatch<React.SetStateAction<RuleDraft>>;
  ruleFormOpen: boolean;
  setRuleFormOpen: React.Dispatch<React.SetStateAction<boolean>>;
  busyId: string | null;
  setBusyId: (id: string | null) => void;
  setSnapshot: (snap: AppSnapshot) => void;
  setInfoNotice: (msg: string | null) => void;
  onRunCommand: (id: string, fn: () => Promise<AppSnapshot>) => Promise<void>;
  onRuleSavedWithPendingReview: () => void;
}

export function RulesView({
  rules,
  subjectFolders,
  destRoot,
  draft,
  setDraft,
  ruleFormOpen,
  setRuleFormOpen,
  busyId,
  setBusyId,
  setSnapshot,
  setInfoNotice,
  onRunCommand,
  onRuleSavedWithPendingReview,
}: RulesViewProps) {
  const [sandboxName, setSandboxName] = useState("");
  const [sandboxResult, setSandboxResult] = useState<RulePreviewResult | null>(null);
  const [sandboxError, setSandboxError] = useState<string | null>(null);
  const [ruleError, setRuleError] = useState<string | null>(null);
  const [newFolderName, setNewFolderName] = useState("");
  const [folderError, setFolderError] = useState<string | null>(null);
  const [folderDeleteTarget, setFolderDeleteTarget] = useState<SubjectFolderInfo | null>(null);
  const [folderDeleteError, setFolderDeleteError] = useState<string | null>(null);
  const [confirmDeleteRuleId, setConfirmDeleteRuleId] = useState<string | null>(null);
  const ruleFormRef = useRef<HTMLFormElement | null>(null);
  const ruleNameInputRef = useRef<HTMLInputElement | null>(null);
  const cancelDeleteFolderRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    setRuleError(null);
  }, [ruleFormOpen, draft.id]);

  useEffect(() => {
    if (!ruleFormOpen) return;
    ruleFormRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
    ruleNameInputRef.current?.focus();
  }, [ruleFormOpen, draft.id]);

  useEffect(() => {
    if (!sandboxName.trim()) {
      setSandboxResult(null);
      setSandboxError(null);
      return;
    }
    const timer = window.setTimeout(() => {
      void invoke<RulePreviewResult>("preview_rule_match", {
        sampleFilename: sandboxName,
      })
        .then((res) => {
          setSandboxResult(res);
          setSandboxError(null);
        })
        .catch((err) => {
          setSandboxResult(null);
          setSandboxError(formatIpcError(err));
        });
    }, 100);
    return () => window.clearTimeout(timer);
  }, [sandboxName, rules]);

  async function handleOpenDeleteFolder(name: string) {
    setFolderError(null);
    setFolderDeleteError(null);
    setBusyId(`inspect-${name}`);
    try {
      const info = await invoke<SubjectFolderInfo>("inspect_subject_folder", { name });
      setFolderDeleteTarget(info);
    } catch (err) {
      setFolderError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmDeleteFolderRecycle() {
    if (!folderDeleteTarget) return;
    const targetName = folderDeleteTarget.name;
    setFolderDeleteError(null);
    setBusyId("delete-folder-recycle");
    try {
      const snap = await invoke<AppSnapshot>("delete_subject_folder", { name: targetName });
      setSnapshot(snap);
      setFolderDeleteTarget(null);
      setInfoNotice(`Moved "${targetName}" to Windows Recycle Bin.`);
    } catch (err) {
      setFolderDeleteError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmRestoreAndDeleteFolder() {
    if (!folderDeleteTarget) return;
    const targetName = folderDeleteTarget.name;
    setFolderDeleteError(null);
    setBusyId("delete-folder-restore");
    try {
      const res = await invoke<RestoreCommandResult>("restore_and_delete_subject_folder", {
        name: targetName,
      });
      setSnapshot(res.snapshot);
      if (res.errors.length > 0) {
        setFolderDeleteError(
          `Moved ${res.moved} file${res.moved === 1 ? "" : "s"}, but ${res.errors.length} failed: ${res.errors[0]}`,
        );
      } else {
        setFolderDeleteTarget(null);
        setInfoNotice(
          `Put ${res.moved} file${res.moved === 1 ? "" : "s"} back${res.removed_folder ? " and removed the folder" : ""}. Sorting is paused so they stay there.`,
        );
      }
    } catch (err) {
      setFolderDeleteError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleCreateFolder(e: React.FormEvent) {
    e.preventDefault();
    setFolderError(null);
    const trimmed = newFolderName.trim();
    if (!trimmed) {
      setFolderError("Enter a folder name first.");
      return;
    }
    setBusyId("create-folder");
    try {
      const snap = await invoke<AppSnapshot>("create_subject_folder", { name: trimmed });
      setSnapshot(snap);
      setNewFolderName("");
    } catch (err) {
      setFolderError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleSaveRule(e: React.FormEvent) {
    e.preventDefault();
    setRuleError(null);
    const rule: SubjectRule = {
      id: draft.id ?? `rule-${Date.now()}`,
      name: draft.name.trim(),
      folder: draft.folder.trim() || draft.name.trim(),
      keywords: parseCsv(draft.keywords),
      extensions: parseCsv(draft.extensions),
      enabled: draft.enabled,
    };
    setBusyId("save-rule");
    try {
      const command = draft.id ? "update_rule" : "add_rule";
      const snap = await invoke<AppSnapshot>(command, { rule });
      setSnapshot(snap);
      setDraft(EMPTY_DRAFT);
      setRuleFormOpen(false);
      if (snap.pending_review_count > 0) {
        onRuleSavedWithPendingReview();
      }
    } catch (err) {
      setRuleError(formatIpcError(err));
    } finally {
      setBusyId(null);
    }
  }

  function startEditRule(rule: SubjectRule) {
    setRuleError(null);
    setDraft({
      id: rule.id,
      name: rule.name,
      folder: rule.folder,
      keywords: rule.keywords.join(", "),
      extensions: rule.extensions.join(", "),
      enabled: rule.enabled,
    });
    setRuleFormOpen(true);
  }

  return (
    <div className="section-stack">
      <section className="sandbox-panel" aria-label="Rule test sandbox">
        <label className="sr-only" htmlFor="rule-sandbox-input">
          Test a sample filename
        </label>
        <input
          id="rule-sandbox-input"
          className="sandbox-input"
          placeholder="Test a filename, e.g. midterm_math_notes.pdf"
          value={sandboxName}
          onChange={(e) => setSandboxName(e.target.value)}
        />
        {sandboxResult && (
          <p
            className={`sandbox-result ${sandboxResult.matched ? "sandbox-hit" : "sandbox-miss"}`}
            role="status"
          >
            {sandboxName.trim()} → {sandboxResult.folder ?? "Not sure"} ({sandboxResult.reason})
          </p>
        )}
        {sandboxError && (
          <p className="inline-error" role="alert">
            Preview failed: {sandboxError}
          </p>
        )}
      </section>

      {ruleFormOpen && (
        <form ref={ruleFormRef} className="panel form-grid" onSubmit={(e) => void handleSaveRule(e)}>
          <div className="field">
            <label htmlFor="rule-name">Rule name</label>
            <input
              ref={ruleNameInputRef}
              id="rule-name"
              className="input"
              placeholder="e.g. IT-301"
              value={draft.name}
              onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
            />
          </div>
          <div className="field">
            <label htmlFor="rule-folder">Destination folder (inside I-Ligpit)</label>
            <input
              id="rule-folder"
              className="input"
              placeholder="Defaults to rule name"
              value={draft.folder}
              onChange={(e) => setDraft((d) => ({ ...d, folder: e.target.value }))}
            />
          </div>
          <div className="field field-full">
            <label htmlFor="rule-keywords">Keywords (comma-separated)</label>
            <input
              id="rule-keywords"
              className="input"
              placeholder="e.g. it-301, algorithms, database"
              value={draft.keywords}
              onChange={(e) => setDraft((d) => ({ ...d, keywords: e.target.value }))}
            />
            <span className="field-hint">
              Matched case-insensitively against filenames, PDF text, and on-device OCR.
            </span>
          </div>
          <div className="field field-full">
            <label htmlFor="rule-ext">Extensions (optional, comma-separated)</label>
            <input
              id="rule-ext"
              className="input"
              placeholder="e.g. pdf, pptx, docx (leave blank for any file type)"
              value={draft.extensions}
              onChange={(e) => setDraft((d) => ({ ...d, extensions: e.target.value }))}
            />
          </div>
          <div className="form-actions">
            <div>{ruleError && <p className="inline-error">{ruleError}</p>}</div>
            <div className="row-actions">
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setRuleFormOpen(false);
                  setDraft(EMPTY_DRAFT);
                  setRuleError(null);
                }}
              >
                Cancel
              </button>
              <button
                type="submit"
                className="btn btn-primary"
                disabled={busyId === "save-rule"}
              >
                {draft.id ? "Save changes" : "Create rule"}
              </button>
            </div>
          </div>
        </form>
      )}

      <section className="panel" aria-label="Configured rules">
        {rules.length === 0 ? (
          <div className="empty-state">
            <h2>No sorting rules active</h2>
            <p>
              All incoming non-duplicate files go to {destRoot}\Not sure until you add a
              subject rule.
            </p>
          </div>
        ) : (
          <div className="row-list">
            {rules.map((rule) => (
              <div key={rule.id} className={`row ${rule.enabled ? "" : "rule-row-off"}`}>
                <div className="row-main">
                  <span className="row-filename">
                    {rule.name} — {rule.folder}/
                  </span>
                  <div className="row-meta">
                    <span>
                      {rule.keywords.length > 0 ? rule.keywords.join(", ") : "No keywords"}
                    </span>
                    {rule.extensions.length > 0 && (
                      <span>.{rule.extensions.join(", .")}</span>
                    )}
                  </div>
                </div>
                <div className="row-actions">
                  <button
                    type="button"
                    className={`btn btn-sm ${rule.enabled ? "btn-rule-on" : "btn-rule-off"}`}
                    disabled={busyId === rule.id}
                    aria-pressed={rule.enabled}
                    onClick={() =>
                      void onRunCommand(rule.id, () =>
                        invoke<AppSnapshot>("update_rule", {
                          rule: { ...rule, enabled: !rule.enabled },
                        }),
                      )
                    }
                  >
                    {rule.enabled ? "On" : "Off"}
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => startEditRule(rule)}
                  >
                    Edit
                  </button>
                  {confirmDeleteRuleId === rule.id ? (
                    <>
                      <button
                        type="button"
                        className="btn btn-sm btn-danger-solid"
                        disabled={busyId === rule.id}
                        onClick={() =>
                          void onRunCommand(rule.id, async () => {
                            const snap = await invoke<AppSnapshot>("delete_rule", {
                              ruleId: rule.id,
                            });
                            setConfirmDeleteRuleId(null);
                            return snap;
                          })
                        }
                      >
                        Confirm
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={busyId === rule.id}
                        onClick={() => setConfirmDeleteRuleId(null)}
                      >
                        Cancel
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-sm btn-danger"
                      disabled={busyId === rule.id}
                      onClick={() => setConfirmDeleteRuleId(rule.id)}
                    >
                      Delete
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <section>
        <div className="section-header">
          <h2>Folders in I-Ligpit</h2>
        </div>
        <div className="panel">
          <div className="folder-list">
            {subjectFolders.length === 0 ? (
              <span className="field-hint">No custom subject folders created yet.</span>
            ) : (
              subjectFolders.map((folder) => (
                <span key={folder} className="folder-item">
                  <IconFolder />
                  <span>{folder}</span>
                  <button
                    type="button"
                    className="folder-delete-btn"
                    title={`Delete folder ${folder}`}
                    aria-label={`Delete folder ${folder}`}
                    disabled={busyId === `inspect-${folder}`}
                    onClick={() => void handleOpenDeleteFolder(folder)}
                  >
                    <IconClose />
                  </button>
                </span>
              ))
            )}
            <form className="assign-bar" onSubmit={(e) => void handleCreateFolder(e)}>
              <label className="sr-only" htmlFor="standalone-new-folder">
                New subject folder name
              </label>
              <input
                id="standalone-new-folder"
                className="input input-sm"
                placeholder="New folder (e.g. Math)"
                value={newFolderName}
                onChange={(e) => setNewFolderName(e.target.value)}
              />
              <button type="submit" className="btn btn-sm" disabled={busyId === "create-folder"}>
                <IconPlus />
                <span>Create</span>
              </button>
            </form>
          </div>
          {folderError && (
            <div style={{ padding: "0 16px 12px" }}>
              <p className="inline-error" role="alert">
                {folderError}
              </p>
            </div>
          )}
        </div>
      </section>

      {folderDeleteTarget && (
        <Modal
          labelledBy="delete-folder-title"
          dismissible={!busyId}
          initialFocusRef={cancelDeleteFolderRef}
          onClose={() => {
            setFolderDeleteTarget(null);
            setFolderDeleteError(null);
          }}
        >
          <div className="scan-modal-head">
            <div>
              <div className="scan-modal-title-row">
                <IconAlert />
                <h2 id="delete-folder-title">
                  {folderDeleteTarget.file_count > 0 || folderDeleteTarget.folder_count > 0
                    ? `Delete the "${folderDeleteTarget.name}" folder?`
                    : `Delete the empty "${folderDeleteTarget.name}" folder?`}
                </h2>
              </div>
              <p className="scan-modal-sub">
                {folderDeleteTarget.file_count > 0 || folderDeleteTarget.folder_count > 0
                  ? `Choose what happens to its ${folderDeleteTarget.file_count} file${folderDeleteTarget.file_count === 1 ? "" : "s"}${folderDeleteTarget.folder_count > 0 ? ` and ${folderDeleteTarget.folder_count} subfolder${folderDeleteTarget.folder_count === 1 ? "" : "s"}` : ""}.`
                  : "It goes to the Windows Recycle Bin."}
              </p>
            </div>
            <button
              type="button"
              className="btn btn-quiet btn-sm"
              aria-label="Close delete folder dialog"
              disabled={Boolean(busyId)}
              onClick={() => {
                setFolderDeleteTarget(null);
                setFolderDeleteError(null);
              }}
            >
              <IconClose />
            </button>
          </div>

          {rules.some(
            (r) => r.folder.toLowerCase() === folderDeleteTarget.name.toLowerCase(),
          ) && (
            <div className="modal-warn-box">
              A subject rule still points to <strong>{folderDeleteTarget.name}/</strong>. Future
              matching files will recreate it unless you edit or delete that rule.
            </div>
          )}

          {folderDeleteTarget.file_count > 0 && (
            <p className="field-hint">
              Put files back returns each file to the folder it came from, or Downloads if that
              folder is gone. Sorting pauses so they stay there.
            </p>
          )}

          {folderDeleteError && (
            <p className="inline-error" role="alert">
              {folderDeleteError}
            </p>
          )}

          <div className="scan-modal-actions">
            <button
              ref={cancelDeleteFolderRef}
              type="button"
              className="btn btn-sm"
              disabled={Boolean(busyId)}
              onClick={() => {
                setFolderDeleteTarget(null);
                setFolderDeleteError(null);
              }}
            >
              Cancel
            </button>
            {folderDeleteTarget.file_count > 0 && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={Boolean(busyId)}
                onClick={() => void handleConfirmRestoreAndDeleteFolder()}
              >
                {busyId === "delete-folder-restore"
                  ? "Putting back..."
                  : "Put files back & delete"}
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm btn-danger-solid"
              disabled={Boolean(busyId)}
              onClick={() => void handleConfirmDeleteFolderRecycle()}
            >
              {busyId === "delete-folder-recycle"
                ? "Deleting..."
                : folderDeleteTarget.file_count > 0
                  ? `Recycle ${folderDeleteTarget.file_count} file${folderDeleteTarget.file_count === 1 ? "" : "s"}`
                  : "Delete folder"}
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
