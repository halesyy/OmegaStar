// The sidebar's Active list: your recent chats, those that wait on you and whatever anyone is working on.
import type { ActiveRow } from "../lib/active";
import { firstName } from "../lib/format";
import { openChat, type Route } from "../lib/router";
import { threadFocus } from "../lib/threads";
import { useSettle } from "./conversation/ConversationHeader";
import { Icon } from "./Icon";
import { Avatar } from "./ui";

/** Each state's word, and its dot on the employee's face. */
const LOOK: Record<ActiveRow["state"], { word: string; dot: "attn" | "live" | "wait" } | null> = {
  yours: { word: "Your turn", dot: "attn" },
  discussing: { word: "Discussing", dot: "attn" },
  unread: { word: "New reply", dot: "attn" },
  read: null,
  working: { word: "Working", dot: "live" },
  queued: { word: "Up next", dot: "wait" },
};

/** The list under its heading, or nothing when nothing is active. A chat that asks nothing has Settle on it when you point
 *  at it. */
export function ActiveList({ rows, route }: { rows: ActiveRow[]; route: Route }) {
  const settle = useSettle();
  if (!rows.length) return null;
  return (
    <>
      <div className="side-label">Active</div>
      {rows.map(({ id, employee: e, title, tip, state, settles }) => {
        const focus = threadFocus(id);
        const selected = route.page === "chat" && route.focus === focus;
        const look = LOOK[state];
        return (
          <div key={id} className="side-row">
            <button className={`side-item side-member side-chat ${selected ? "side-item-on" : ""}`} onClick={() => openChat(e.id, focus)} data-tip={tip} aria-current={selected ? "page" : undefined}>
              <span className="side-member-av">
                <Avatar name={e.name} hue={e.hue} image={e.image} size={22} />
                {look ? <span className={`side-dot side-dot-${look.dot}`} /> : null}
              </span>
              <span className="side-text">{title}<small>{firstName(e.name)}{look ? ` · ${look.word}` : ""}</small></span>
            </button>
            {settles ? (
              <button className="side-settle" aria-label={`Settle ${title}`} data-tip="Settle" onClick={() => void settle(e.id, id, title)}><Icon name="check" size={14} /></button>
            ) : null}
          </div>
        );
      })}
    </>
  );
}
