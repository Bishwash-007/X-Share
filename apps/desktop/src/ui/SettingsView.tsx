import { isTerminal } from "@xshare/types";
import { useState, type FormEvent } from "react";
import type { Settings } from "../platform";
import { useApp } from "./context";
import { deviceName } from "./format";
import { Glyph } from "./Glyph";
import { ThemePicker } from "./theme";
import { Folder, History } from "lucide-react";
import { AddCodeSection } from "./AddCode";
import { ConfirmButton } from "./Confirm";
import { Icon, ICON } from "./icons";

export function SettingsView() {
  const { bridge, dispatch, run, snap, resync } = useApp();
  const [form, setForm] = useState<Settings>(snap.settings);
  const [saving, setSaving] = useState(false);
  const activeCount = snap.transfers.filter((t) => !isTerminal(t.state)).length;
  const restarts =
    form.displayName !== snap.settings.displayName ||
    form.incomingPolicy !== snap.settings.incomingPolicy ||
    form.receiveDir !== snap.settings.receiveDir;
  const changed = restarts || form.visible !== snap.settings.visible;
  const trusted = snap.devices.filter((d) => d.trust === "trusted" || d.trust === "blocked");

  async function save(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    const next = await run(() =>
      bridge.updateSettings({ ...form, displayName: form.displayName.trim() }),
    );
    setSaving(false);
    if (next) {
      dispatch({ type: "snapshot", snap: next });
      setForm(next.settings);
      dispatch({ type: "notice", tone: "success", text: "Settings saved." });
    }
  }

  return (
    <section className="page">
      <h1>Settings</h1>
      <form className="settings" onSubmit={(e) => void save(e)}>
        <label className="field">
          <span>Name shown to other devices</span>
          <input
            className="input"
            value={form.displayName}
            maxLength={64}
            onChange={(e) => setForm({ ...form, displayName: e.target.value })}
          />
        </label>

        <div className="field">
          <span>Save received files to</span>
          <div className="row">
            <span className="mono small destination-path" title={form.receiveDir}>
              <bdi dir="ltr">{form.receiveDir}</bdi>
            </span>
            <button
              type="button"
              className="button"
              onClick={() =>
                void run(async () => {
                  const picked = await bridge.pickFolder(form.receiveDir);
                  if (picked) setForm({ ...form, receiveDir: picked });
                })
              }
            >
              <Icon as={Folder} size={ICON.button} />
              Change…
            </button>
          </div>
        </div>

        <fieldset className="field">
          <legend>Who can send you files</legend>
          <label className="check">
            <input
              type="radio"
              name="policy"
              checked={form.incomingPolicy === "askEveryone"}
              onChange={() => setForm({ ...form, incomingPolicy: "askEveryone" })}
            />
            <span>Anyone nearby. You're always asked first.</span>
          </label>
          <label className="check">
            <input
              type="radio"
              name="policy"
              checked={form.incomingPolicy === "pairedOnly"}
              onChange={() => setForm({ ...form, incomingPolicy: "pairedOnly" })}
            />
            <span>Only paired devices</span>
          </label>
        </fieldset>

        <label className="check">
          <input
            type="checkbox"
            checked={form.visible}
            onChange={(e) => setForm({ ...form, visible: e.target.checked })}
          />
          <span>Be visible to nearby devices while XShare is open</span>
        </label>

        {restarts && activeCount > 0 ? (
          <p className="trust trust-warn">
            Saving reconnects XShare and cancels{" "}
            {activeCount === 1 ? "the transfer" : `${activeCount} transfers`} in progress.
          </p>
        ) : null}
        <div className="row">
          <button
            className="button primary"
            type="submit"
            disabled={!changed || saving || !form.displayName.trim()}
          >
            Save settings
          </button>
        </div>
      </form>

      <AddCodeSection />

      <h2>Appearance</h2>
      <p className="small muted">Changes apply right away.</p>
      <ThemePicker />

      <h2>Paired and blocked devices</h2>
      {trusted.length === 0 ? (
        <p className="empty">No paired devices yet. Choose a nearby device and pair to trust it.</p>
      ) : (
        <ul className="trusted">
          {trusted.map((d) => (
            <li key={d.id}>
              <Glyph id={d.id} size={28} label={deviceName(d)} />
              <span className="device-row-text">
                <span className="device-row-name">{deviceName(d)}</span>
                <span className="mono small muted">{d.fingerprint}</span>
              </span>
              <span className="small muted">{d.trust === "blocked" ? "Blocked" : "Paired"}</span>
              <button
                className="link"
                onClick={() => void run(() => bridge.forgetDevice(d.id).then(() => undefined))}
              >
                {d.trust === "blocked" ? "Unblock" : "Forget"}
              </button>
            </li>
          ))}
        </ul>
      )}
      <h2>Transfer history</h2>
      <p className="small muted">
        XShare remembers what you sent and received, on this computer only.
      </p>
      <ConfirmButton
        icon={History}
        label="Clear transfer history"
        question="Clear all transfer history? Your files stay where they are."
        confirmLabel="Clear history"
        onConfirm={() =>
          void run(async () => {
            await bridge.clearHistory();
            await resync();
          })
        }
      />

      <p className="small muted settings-foot">
        This device's key pattern and fingerprint ({snap.local.fingerprint}) are how others
        recognise it. Profile: {snap.profile}.
      </p>
    </section>
  );
}
