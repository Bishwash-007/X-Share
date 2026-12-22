import { useApp } from "./context";
import { deviceName } from "./format";
import { Glyph } from "./Glyph";
import { groupByPeer, isTerminal, newestFirst } from "@xshare/types";
import { TransferRow } from "./TransferRow";
import { Inbox } from "lucide-react";
import { EmptyState } from "./icons";

export function ActivityView() {
  const { snap } = useApp();
  const transfers = snap.transfers;
  const active = newestFirst(transfers.filter((t) => !isTerminal(t.state)));
  const groups = groupByPeer(transfers.filter((t) => isTerminal(t.state)));
  return (
    <section className="page">
      <h1>Activity</h1>
      {transfers.length === 0 ? (
        <EmptyState icon={Inbox}>
          <p className="empty">
            Nothing sent or received yet. Choose a device on the left to send files, or keep this
            window open to receive them.
          </p>
        </EmptyState>
      ) : (
        <>
          {active.length > 0 ? (
            <>
              <h2>In progress</h2>
              <ul className="transfers">
                {active.map((t) => (
                  <TransferRow key={t.id} t={t} />
                ))}
              </ul>
            </>
          ) : null}
          {groups.map((g) => (
            <section key={g.key} aria-label={deviceName(g.peer)} className="peer-group">
              <h2 className="peer-heading">
                {g.peer ? <Glyph id={g.peer.id} size={24} label={deviceName(g.peer)} /> : null}
                {deviceName(g.peer)}
              </h2>
              <ul className="transfers">
                {g.transfers.map((t) => (
                  <TransferRow key={t.id} t={t} showPeer={false} />
                ))}
              </ul>
            </section>
          ))}
        </>
      )}
    </section>
  );
}
