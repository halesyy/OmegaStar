// The sidebar's Active list: the chats you have not settled and whatever else anyone is working on.
import { shownActive, type ActiveRow } from "../lib/active";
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
  working: { word: "Working", dot: "live" },
  queued: { word: "Up next", dot: "wait" },
  open: null,
};

/** The list under its heading, or nothing when nothing is active. A finished chat has Settle on it when you point at it;
 *  the open chats that don't fit are a link to the Chats page. */
export function ActiveList({ rows, route }: { rows: ActiveRow[]; route: Route }) {
  const settle = useSettle();
  if (!rows.length) return null;
  const { shown, more } = shownActive(rows);
  return (
    <>
      <div className="side-label">Active</div>
      {shown.map(({ id, employee: e, title, tip, state, unread, settles }) => {
        const focus = threadFocus(id);
        const selected = route.page === "chat" && route.focus === focus;
        const look = LOOK[state];
        const word = look?.word ?? (unread ? "New reply" : null);
        return (
          <div key={id} className="side-row">
            <button className={`side-item side-member side-chat ${selected ? "side-item-on" : ""}`} onClick={() => openChat(e.id, focus)} data-tip={tip} aria-current={selected ? "page" : undefined}>
              <span className="side-member-av">
                <Avatar name={e.name} hue={e.hue} image={e.image} size={22} />
                {look ? <span className={`side-dot side-dot-${look.dot}`} /> : null}
              </span>
              <span className="side-text">{title}<small>{firstName(e.name)}{word ? ` · ${word}` : ""}</small></span>
            </button>
            {settles ? (
              <button className="side-settle" aria-label={`Settle ${title}`} data-tip="Settle" onClick={() => void settle(e.id, id, title)}><Icon name="check" size={14} /></button>
            ) : null}
          </div>
        );
      })}
      {more ? <a className="side-more" href="#/chats">{more} more open {more === 1 ? "chat" : "chats"}</a> : null}
    </>
  );
}
