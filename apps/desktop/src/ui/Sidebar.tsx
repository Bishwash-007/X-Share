import { isTerminal } from "@xshare/types";
import { useState, type FormEvent } from "react";
import { useApp } from "./context";
import { deviceName, trustLabel } from "./format";
import { Glyph } from "./Glyph";
import { Activity, MonitorSmartphone, Plus, RefreshCw, Settings } from "lucide-react";
import { EmptyState, Icon, ICON, PlatformIcon } from "./icons";

export function Sidebar() {
  const { bridge, state, dispatch, run, snap } = useApp();
  const [address, setAddress] = useState("");
  const [adding, setAdding] = useState(false);

  const paired = snap.devices.filter((d) => d.trust === "trusted");
  const nearby = snap.devices.filter(
    (d) =>
      d.trust !== "trusted" &&
      d.trust !== "blocked" &&
      // An unpaired device that left the network is only noise; it stays
      // reachable through its transfers. Keep it while a transfer runs.
      (d.endpoint !== null ||
        snap.transfers.some((t) => t.peer?.id === d.id && !isTerminal(t.state))),
  );
  const active = snap.transfers.filter(
    (t) => !["completed", "rejected", "expired", "cancelled", "failed"].includes(t.state),
  ).length;
  const selected = state.view.kind === "device" ? state.view.deviceId : null;

  async function addDevice(e: FormEvent) {
    e.preventDefault();
    const device = await run(() => bridge.connectManual(address.trim()));
    if (device) {
      setAddress("");
      setAdding(false);
      dispatch({ type: "view", view: { kind: "device", deviceId: device.id } });
    }
  }

  const list = (title: string, devices: typeof snap.devices, empty: string) => (
    <section className="device-group" aria-label={title}>
      <h2>{title}</h2>
      {devices.length === 0 ? (
        <p className="muted small">{empty}</p>
      ) : (
        <ul>
          {devices.map((d) => (
            <li key={d.id}>
              <button
                className={`device-row${selected === d.id ? " is-selected" : ""}`}
                onClick={() => dispatch({ type: "view", view: { kind: "device", deviceId: d.id } })}
              >
                <Glyph id={d.id} size={28} label={deviceName(d)} />
                <span className="device-row-text">
                  <span className="device-row-name">{deviceName(d)}</span>
                  <span className="device-row-status">
                    <PlatformIcon platform={d.platform} size={14} />
                    {trustLabel(d.trust)}
                    {d.endpoint ? "" : ", not nearby"}
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );

  return (
    <aside className="sidebar">
      <section className="self" aria-label="This device">
        <Glyph id={snap.local.id} size={40} label={snap.local.displayName} />
        <div className="self-text">
          <p className="self-name">{snap.local.displayName}</p>
          <p className="mono small muted">{snap.local.fingerprint}</p>
        </div>
      </section>
      <label className="switch">
        <input
          type="checkbox"
          checked={snap.receiving !== null}
          onChange={(e) => {
            const visible = e.target.checked;
            void run(async () => {
              await bridge.setVisible(visible);
              await bridge.getSnapshot().then((s) => dispatch({ type: "snapshot", snap: s }));
            });
          }}
        />
        <span>
          {snap.receiving ? "Visible to nearby devices" : "Hidden from nearby devices"}
          {snap.receiving ? (
            <span className="mono small muted"> port {snap.receiving.port}</span>
          ) : null}
        </span>
      </label>

      <div className="device-lists">
        {paired.length === 0 && nearby.length === 0 ? (
          <EmptyState icon={MonitorSmartphone}>
            <p>No devices yet. Open XShare on another device, or add one by address.</p>
            <p className="small muted">
              {snap.discovering ? "Looking on this network…" : "Discovery is off."}
            </p>
          </EmptyState>
        ) : (
          <>
            {list("Paired", paired, "Pair a device to recognise it for sure.")}
            {list(
              "Nearby",
              nearby,
              snap.discovering
                ? "Looking for devices on this network…"
                : "Discovery is off. Add a device by address.",
            )}
          </>
        )}
        {adding ? (
          <form className="add-form" onSubmit={(e) => void addDevice(e)}>
            <label htmlFor="address" className="small">
              Address shown on the other device
            </label>
            <input
              id="address"
              className="input mono"
              placeholder="192.168.1.20:47800"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              autoFocus
            />
            <div className="row">
              <button className="button primary" type="submit" disabled={!address.trim()}>
                <Icon as={Plus} size={ICON.button} />
                Add device
              </button>
              <button className="button" type="button" onClick={() => setAdding(false)}>
                Cancel
              </button>
            </div>
          </form>
        ) : (
          <div className="row">
            <button className="link" onClick={() => setAdding(true)}>
              <Icon as={Plus} />
              Add by address
            </button>
            <button className="link" onClick={() => void run(() => bridge.refreshDiscovery())}>
              <Icon as={RefreshCw} />
              Refresh
            </button>
          </div>
        )}
      </div>

      <nav className="nav">
        <button
          className={`nav-item${state.view.kind === "activity" ? " is-selected" : ""}`}
          onClick={() => dispatch({ type: "view", view: { kind: "activity" } })}
        >
          <Icon as={Activity} size={ICON.button} />
          Activity{active > 0 ? <span className="count">{active}</span> : null}
        </button>
        <button
          className={`nav-item${state.view.kind === "settings" ? " is-selected" : ""}`}
          onClick={() => dispatch({ type: "view", view: { kind: "settings" } })}
        >
          <Icon as={Settings} size={ICON.button} />
          Settings
        </button>
      </nav>
    </aside>
  );
}
