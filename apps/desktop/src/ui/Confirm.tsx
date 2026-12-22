import { useState, type ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { Icon, ICON } from "./icons";

/** A button that asks before doing something that can't be undone. */
export function ConfirmButton({
  icon,
  label,
  question,
  confirmLabel,
  onConfirm,
}: {
  icon: LucideIcon;
  label: string;
  question: ReactNode;
  confirmLabel: string;
  onConfirm: () => void;
}) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return (
      <button className="button" onClick={() => setAsking(true)}>
        <Icon as={icon} size={ICON.button} />
        {label}
      </button>
    );
  }
  return (
    <div className="confirm" role="group" aria-label={label}>
      <p className="small">{question}</p>
      <div className="row">
        <button
          className="button danger"
          onClick={() => {
            setAsking(false);
            onConfirm();
          }}
        >
          {confirmLabel}
        </button>
        <button className="button" onClick={() => setAsking(false)}>
          Keep it
        </button>
      </div>
    </div>
  );
}
