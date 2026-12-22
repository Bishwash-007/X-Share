import { isTerminal, type TransferSnapshot } from "@xshare/types";
import { useApp } from "./context";
import { deviceName, fileSummary, formatBytes, percent, progressText, stateLabel } from "./format";
import { FolderOpen, RotateCw, X } from "lucide-react";
import { Icon, ICON, TransferStatusIcon } from "./icons";
import { FileActions } from "./FileActions";

export function TransferRow({ t, showPeer = true }: { t: TransferSnapshot; showPeer?: boolean }) {
  const { bridge, state, dispatch, run } = useApp();
  const done = isTerminal(t.state);
  const moving =
    t.state === "transferring" ||
    t.state === "receiving" ||
    t.state === "verifying" ||
    t.state === "finalizing";
  const located = t.files.some((f) => f.location);
  const folder = located ? null : (state.savedTo[t.id] ?? null);
  const canRetry = t.direction === "send" && done && t.state !== "completed";
  const tone =
    t.state === "completed" ? "ok" : t.state === "failed" ? "bad" : done ? "quiet" : "busy";

  return (
    <li className={`transfer tone-${tone}`}>
      <div className="transfer-main">
        <p className="transfer-title">
          <span className="status-icon">
            <TransferStatusIcon t={t} />
          </span>
          {fileSummary(t.files)}
        </p>
        <p className="small muted">
          {showPeer ? `${t.direction === "send" ? "To" : "From"} ${deviceName(t.peer)}, ` : ""}
          {formatBytes(t.totalBytes)}
        </p>
        {moving ? (
          <>
            <progress max={100} value={percent(t)} aria-label={`${percent(t)}% done`} />
            <p className="small muted">{progressText(t)}</p>
          </>
        ) : null}
        <p className="transfer-state small" role="status">
          {stateLabel(t)}
        </p>
        <FileActions t={t} />
      </div>
      <div className="transfer-actions">
        {!done ? (
          <button className="button" onClick={() => void run(() => bridge.cancelTransfer(t.id))}>
            <Icon as={X} size={ICON.button} />
            Cancel
          </button>
        ) : null}
        {canRetry ? (
          <button
            className="button"
            onClick={() =>
              void run(async () => {
                await bridge.retryTransfer(t.id);
                dispatch({
                  type: "notice",
                  tone: "info",
                  text: "Sending again as a new transfer.",
                });
              })
            }
          >
            <Icon as={RotateCw} size={ICON.button} />
            Send again
          </button>
        ) : null}
        {t.direction === "receive" && t.state === "completed" && folder ? (
          <button className="button" onClick={() => void run(() => bridge.showFolder(folder))}>
            <Icon as={FolderOpen} size={ICON.button} />
            Show in folder
          </button>
        ) : null}
      </div>
    </li>
  );
}
