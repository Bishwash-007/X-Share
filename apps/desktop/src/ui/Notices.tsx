import { useEffect } from "react";
import { useApp } from "./context";
import { CircleCheck, Info, TriangleAlert } from "lucide-react";
import { Icon } from "./icons";

export function Notices() {
  const { state, dispatch } = useApp();
  const latest = state.notices.at(-1);
  useEffect(() => {
    if (!latest || latest.tone === "error") return;
    const t = setTimeout(() => dispatch({ type: "dismiss", id: latest.id }), 5000);
    return () => clearTimeout(t);
  }, [latest, dispatch]);
  return (
    <div className="notices" aria-live="polite">
      {state.notices.map((n) => (
        <div
          key={n.id}
          className={`notice notice-${n.tone}`}
          role={n.tone === "error" ? "alert" : "status"}
        >
          <span className="notice-text">
            <Icon
              as={n.tone === "error" ? TriangleAlert : n.tone === "success" ? CircleCheck : Info}
            />
            {n.text}
          </span>
          <button className="link small" onClick={() => dispatch({ type: "dismiss", id: n.id })}>
            Dismiss
          </button>
        </div>
      ))}
    </div>
  );
}
