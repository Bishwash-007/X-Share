import { useState } from "react";
import { useApp } from "./context";
import { deviceName, formatBytes } from "./format";
import { Glyph } from "./Glyph";
import { Check, Folder, X } from "lucide-react";
import { Icon, ICON } from "./icons";

/** Shows the oldest incoming request waiting for an answer. */
export function IncomingDialog() {
  const { bridge, dispatch, run, snap } = useApp();
  const request = snap.transfers.find(
    (t) => t.direction === "receive" && t.state === "awaitingUser",
  );
  const [folder, setFolder] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (!request) return null;

  const peer = request.peer;
  const name = deviceName(peer);
  const target = folder ?? snap.settings.receiveDir;
  const shown = request.files.slice(0, 6);

  const id = request.id;
  async function answer(accept: boolean) {
    setBusy(true);
    const ok = await run(async () => {
      if (accept) {
        await bridge.acceptTransfer(id, folder);
        dispatch({ type: "savedTo", transferId: id, folder: target });
      } else {
        await bridge.rejectTransfer(id);
      }
      return true;
    });
    setBusy(false);
    if (ok) setFolder(null);
  }

  return (
    <div className="scrim">
      <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="incoming-title">
        <header className="dialog-header">
          <Glyph id={peer?.id ?? ""} size={40} label={name} />
          <div>
            <h2 id="incoming-title">
              {name} wants to send you{" "}
              {request.filesTotal === 1 ? "a file" : `${request.filesTotal} files`}
            </h2>
            <p className="small muted">
              {formatBytes(request.totalBytes)} in total
              {peer ? <span className="mono"> from {peer.fingerprint}</span> : null}
            </p>
          </div>
        </header>
        {peer?.trust !== "trusted" ? (
          <p className="trust trust-warn">
            {name} isn't paired, so the name isn't confirmed. Only accept files you expect.
          </p>
        ) : null}
        <ul className="incoming-files">
          {shown.map((f) => (
            <li key={f.name}>
              <span className="draft-name">{f.name}</span>
              <span className="small muted">{formatBytes(f.size)}</span>
            </li>
          ))}
          {request.files.length > shown.length ? (
            <li className="small muted">and {request.files.length - shown.length} more</li>
          ) : null}
        </ul>
        <div className="destination">
          <span className="small">Save to</span>
          <span className="mono small destination-path" title={target}>
            <bdi dir="ltr">{target}</bdi>
          </span>
          <button
            className="link small"
            onClick={() =>
              void run(async () => {
                const picked = await bridge.pickFolder(target);
                if (picked) setFolder(picked);
              })
            }
          >
            <Icon as={Folder} />
            Change…
          </button>
        </div>
        <div className="row end">
          <button className="button" disabled={busy} onClick={() => void answer(false)}>
            <Icon as={X} size={ICON.button} />
            Decline
          </button>
          <button className="button primary" disabled={busy} onClick={() => void answer(true)}>
            <Icon as={Check} size={ICON.button} />
            Save files
          </button>
        </div>
      </div>
    </div>
  );
}
