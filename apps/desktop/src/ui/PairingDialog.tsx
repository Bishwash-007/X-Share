import { useApp } from "./context";
import { Glyph } from "./Glyph";
import { Check, X } from "lucide-react";
import { Icon, ICON } from "./icons";

/** Shows the shared code; both people confirm it matches. */
export function PairingDialog() {
  const { bridge, state, dispatch, run, snap } = useApp();
  const pairing = state.pairing;
  if (!pairing) return null;
  const { challenge, phase } = pairing;
  const me = snap.local;
  const code = `${challenge.code.slice(0, 3)} ${challenge.code.slice(3)}`;

  async function answer(confirm: boolean) {
    dispatch({ type: "pairing", pairing: { challenge, phase: "waiting" } });
    const result = await run(() => bridge.confirmPairing(challenge.deviceId, confirm));
    dispatch({ type: "pairing", pairing: null });
    if (result?.type === "paired") {
      dispatch({ type: "view", view: { kind: "device", deviceId: challenge.deviceId } });
    }
  }

  return (
    <div className="scrim">
      <div className="dialog pairing" role="dialog" aria-modal="true" aria-labelledby="pair-title">
        <h2 id="pair-title">
          {challenge.incoming
            ? `${challenge.displayName} wants to pair`
            : `Pair with ${challenge.displayName}`}
        </h2>
        <div className="pair-glyphs" aria-hidden>
          <Glyph id={me.id} size={48} label={me.displayName} />
          <span className="pair-link" />
          <Glyph id={challenge.deviceId} size={48} label={challenge.displayName} />
        </div>
        <p className="pair-code mono" aria-label={`Code ${challenge.code.split("").join(" ")}`}>
          {code}
        </p>
        <p className="pair-help">
          Check that {challenge.displayName} shows the same code. If it's different, someone may be
          in between: choose “They don't match”.
        </p>
        {phase === "compare" ? (
          <div className="row end">
            <button className="button" onClick={() => void answer(false)}>
              <Icon as={X} size={ICON.button} />
              They don't match
            </button>
            <button className="button primary" onClick={() => void answer(true)}>
              <Icon as={Check} size={ICON.button} />
              Codes match
            </button>
          </div>
        ) : (
          <p className="muted" role="status">
            Waiting for {challenge.displayName} to confirm…
          </p>
        )}
      </div>
    </div>
  );
}
