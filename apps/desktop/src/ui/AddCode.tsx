import { useEffect, useState } from "react";
import QRCode from "qrcode";
import { useApp } from "./context";

/** The addresses inside an add code, for showing as text. */
export function codeAddresses(code: string): string[] {
  const query = code.slice(code.indexOf("?") + 1);
  return new URLSearchParams(query).getAll("a");
}

/** Black squares on white, whatever the theme, so every camera can read it. */
function QrPicture({ text, label }: { text: string; label: string }) {
  const { modules } = QRCode.create(text, { errorCorrectionLevel: "M" });
  const quiet = 4;
  const span = modules.size + quiet * 2;
  const rects = [];
  for (let y = 0; y < modules.size; y++) {
    for (let x = 0; x < modules.size; x++) {
      if (modules.get(y, x)) {
        rects.push(<rect key={`${x}-${y}`} x={x + quiet} y={y + quiet} width={1} height={1} />);
      }
    }
  }
  return (
    <svg
      className="qr"
      role="img"
      aria-label={label}
      viewBox={`0 0 ${span} ${span}`}
      width={200}
      height={200}
      shapeRendering="crispEdges"
    >
      <rect width={span} height={span} fill="#ffffff" />
      <g fill="#000000">{rects}</g>
    </svg>
  );
}

/** "Your code": lets a phone add this computer by scanning. */
export function AddCodeSection() {
  const { bridge, snap } = useApp();
  const [code, setCode] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const receivingAt = snap.receiving?.address ?? null;

  useEffect(() => {
    let live = true;
    bridge.myAddCode().then(
      (c) => {
        if (!live) return;
        setCode(c);
        setProblem(null);
      },
      (e: unknown) => {
        if (!live) return;
        setCode(null);
        const message = (e as { message?: unknown }).message;
        setProblem(typeof message === "string" ? message : "Couldn't get your code.");
      },
    );
    return () => {
      live = false;
    };
  }, [bridge, receivingAt]);

  return (
    <>
      <h2>Your code</h2>
      {code ? (
        <div className="add-code">
          <QrPicture text={code} label={`QR code to add ${snap.local.displayName}`} />
          <div>
            <p className="small">
              On your phone, open XShare, tap + and scan this code. Pairing still asks you to
              compare a 6-digit code.
            </p>
            <p className="small muted">Or type the address:</p>
            <ul className="mono small">
              {codeAddresses(code).map((a) => (
                <li key={a}>{a}</li>
              ))}
            </ul>
          </div>
        </div>
      ) : (
        <p className="small muted">{problem ?? "Getting your code…"}</p>
      )}
    </>
  );
}
