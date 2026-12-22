import { useState } from "react";
import type { TransferSnapshot } from "@xshare/types";
import { ExternalLink, FolderOpen } from "lucide-react";
import { useApp } from "./context";
import { formatBytes } from "./format";
import { Icon, ICON } from "./icons";

/**
 * The files of a finished transfer, each with Open and Show in folder when
 * this device knows where it is.
 */
export function FileActions({ t }: { t: TransferSnapshot }) {
  const { bridge } = useApp();
  const [missing, setMissing] = useState<Record<string, boolean>>({});
  const files = t.files.filter((f) => f.location);
  if (t.state !== "completed" || files.length === 0) return null;

  async function attempt(name: string, action: () => Promise<void>) {
    try {
      await action();
    } catch {
      setMissing((m) => ({ ...m, [name]: true }));
    }
  }

  return (
    <ul className="files">
      {files.map((f) => (
        <li key={f.name} aria-label={f.name}>
          <span className="file-name">{f.name}</span>
          <span className="small muted">{formatBytes(f.size)}</span>
          {missing[f.name] ? (
            <span className="small muted">Moved or deleted</span>
          ) : (
            <span className="file-actions">
              <button
                className="button"
                aria-label={`Open ${f.name}`}
                onClick={() => void attempt(f.name, () => bridge.openTransferFile(t.id, f.name))}
              >
                <Icon as={ExternalLink} size={ICON.button} />
                Open
              </button>
              <button
                className="button"
                aria-label={`Show ${f.name} in folder`}
                onClick={() => void attempt(f.name, () => bridge.showTransferFile(t.id, f.name))}
              >
                <Icon as={FolderOpen} size={ICON.button} />
                Show in folder
              </button>
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}
