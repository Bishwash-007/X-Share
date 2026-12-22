import { useState } from "react";
import { useApp } from "./context";
import { deviceName, formatBytes } from "./format";
import { Glyph } from "./Glyph";
import { TransferRow } from "./TransferRow";
import { ConfirmButton } from "./Confirm";
import { newestFirst } from "@xshare/types";
import {
  Ban,
  FolderOpen,
  Link,
  Paperclip,
  Plus,
  Send,
  ShieldAlert,
  ShieldCheck,
  ShieldX,
  Trash2,
  History,
} from "lucide-react";
import { Icon, ICON, PlatformIcon } from "./icons";

export function DevicePanel({ deviceId }: { deviceId: string }) {
  const { bridge, state, dispatch, run, snap, resync } = useApp();
  const device = snap.devices.find((d) => d.id === deviceId);
  const [confirmUnpaired, setConfirmUnpaired] = useState(false);
  const [sending, setSending] = useState(false);
  if (!device) return null;

  const name = deviceName(device);
  const draft = state.drafts[deviceId] ?? [];
  const files = draft.filter((f) => !f.isDir);
  const folders = draft.filter((f) => f.isDir);
  const total = files.reduce((n, f) => n + f.size, 0);
  const what = [
    files.length > 0 ? `${files.length} ${files.length === 1 ? "file" : "files"}` : null,
    folders.length > 0 ? `${folders.length} ${folders.length === 1 ? "folder" : "folders"}` : null,
  ]
    .filter(Boolean)
    .join(" and ");
  const paired = device.trust === "trusted";
  const blocked = device.trust === "blocked";
  const reachable = device.endpoint !== null;
  const history = newestFirst(snap.transfers.filter((t) => t.peer?.id === deviceId));

  async function chooseFolder() {
    const path = await run(() => bridge.pickFolderToSend());
    if (path) await add([path]);
  }

  async function choose() {
    const paths = await run(() => bridge.pickFiles());
    if (paths && paths.length > 0) await add(paths);
  }

  async function add(paths: string[]) {
    const picked = await run(() => bridge.describeFiles(paths));
    if (!picked) return;
    const known = new Set(draft.map((f) => f.path));
    dispatch({
      type: "draft",
      deviceId,
      files: [...draft, ...picked.filter((f) => !known.has(f.path))],
    });
  }

  async function send() {
    setSending(true);
    const id = await run(() =>
      bridge.sendFiles(
        deviceId,
        draft.map((f) => f.path),
        !paired && confirmUnpaired,
      ),
    );
    setSending(false);
    if (id) {
      dispatch({ type: "draft", deviceId, files: [] });
      setConfirmUnpaired(false);
    }
  }

  async function pair() {
    const challenge = await run(() => bridge.beginPairing(deviceId));
    if (challenge) dispatch({ type: "pairing", pairing: { challenge, phase: "compare" } });
  }

  return (
    <section className="page device-page">
      <header className="device-header">
        <Glyph id={device.id} size={56} label={name} />
        <div>
          <h1>{name}</h1>
          <p className="small muted device-meta">
            <PlatformIcon platform={device.platform} />
            <span className="mono">{device.fingerprint}</span>
          </p>
        </div>
      </header>

      {paired ? (
        <p className="trust trust-ok">
          <Icon as={ShieldCheck} />
          Paired. You confirmed this device's code, so it's really {name}.
        </p>
      ) : blocked ? (
        <p className="trust trust-bad">
          <Icon as={ShieldX} />
          Blocked. Its connections are refused.
        </p>
      ) : (
        <div className="trust trust-warn">
          <p>
            <Icon as={ShieldAlert} />
            Not paired. Anyone on this network can call their device “{name}”. Pair to confirm it's
            really them.
          </p>
          <button className="button" onClick={() => void pair()} disabled={!reachable}>
            <Icon as={Link} size={ICON.button} />
            Pair
          </button>
        </div>
      )}

      {!blocked ? (
        <div className={`dropzone${state.dragging ? " is-active" : ""}`}>
          {draft.length === 0 ? (
            <>
              <p>Drop files or folders here to send them to {name}.</p>
              <div className="row">
                <button className="button primary" onClick={() => void choose()}>
                  <Icon as={Paperclip} size={ICON.button} />
                  Choose files…
                </button>
                <button className="button" onClick={() => void chooseFolder()}>
                  <Icon as={FolderOpen} size={ICON.button} />
                  Choose folder…
                </button>
              </div>
            </>
          ) : (
            <>
              <ul className="draft">
                {draft.map((f) => (
                  <li key={f.path}>
                    <span className="draft-name">{f.name}</span>
                    <span className="small muted">{f.isDir ? "Folder" : formatBytes(f.size)}</span>
                    <button
                      className="link small"
                      aria-label={`Remove ${f.name}`}
                      onClick={() =>
                        dispatch({
                          type: "draft",
                          deviceId,
                          files: draft.filter((x) => x.path !== f.path),
                        })
                      }
                    >
                      Remove
                    </button>
                  </li>
                ))}
              </ul>
              {!paired && draft.length > 0 ? (
                <label className="check">
                  <input
                    type="checkbox"
                    checked={confirmUnpaired}
                    onChange={(e) => setConfirmUnpaired(e.target.checked)}
                  />
                  <span>Send to {name} without pairing</span>
                </label>
              ) : null}
              <div className="row">
                <button
                  className="button primary"
                  disabled={
                    draft.length === 0 || sending || !reachable || (!paired && !confirmUnpaired)
                  }
                  onClick={() => void send()}
                >
                  <Icon as={Send} size={ICON.button} />
                  {`Send ${what}`}
                  {files.length > 0 ? ` (${formatBytes(total)})` : ""}
                </button>
                <button className="button" onClick={() => void choose()}>
                  <Icon as={Plus} size={ICON.button} />
                  Add files…
                </button>
                <button className="button" onClick={() => void chooseFolder()}>
                  <Icon as={FolderOpen} size={ICON.button} />
                  Add folder…
                </button>
              </div>
              {!reachable ? (
                <p className="small muted">
                  {name} isn't nearby right now. Ask them to open XShare.
                </p>
              ) : null}
            </>
          )}
        </div>
      ) : null}

      {history.length > 0 ? (
        <>
          <h2>With {name}</h2>
          <ul className="transfers">
            {history.map((t) => (
              <TransferRow key={t.id} t={t} showPeer={false} />
            ))}
          </ul>
          <ConfirmButton
            icon={History}
            label="Clear history with this device"
            question={`Forget what you sent to and received from ${name}? Your files stay where they are.`}
            confirmLabel="Clear history"
            onConfirm={() =>
              void run(async () => {
                await bridge.forgetHistory(deviceId);
                await resync();
              })
            }
          />
        </>
      ) : null}

      {paired || blocked ? (
        <div className="row danger-row">
          <button
            className="link"
            onClick={() =>
              void run(async () => {
                await bridge.forgetDevice(deviceId);
                dispatch({
                  type: "notice",
                  tone: "info",
                  text: `Forgot ${name}. Pair again to trust it.`,
                });
              })
            }
          >
            <Icon as={Trash2} />
            {blocked ? "Unblock" : "Forget this device"}
          </button>
          {paired ? (
            <button
              className="link danger"
              onClick={() => void run(() => bridge.blockDevice(deviceId))}
            >
              <Icon as={Ban} />
              Block
            </button>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
