import { useState } from "react";
import type { EmployeeView } from "../api/types";
import { firstName, relTime } from "../lib/format";
import { openChat } from "../lib/router";
import { threadFocus } from "../lib/threads";
import { Avatar } from "../components/ui";
import { Icon } from "../components/Icon";
import type { recentChats } from "../components/conversation/useStatuses";
import "./Chats.css";

export function Chats({ chats, employees, loading }: {
  chats: ReturnType<typeof recentChats>; employees: EmployeeView[]; loading: boolean;
}) {
  const [filter, setFilter] = useState("");
  const query = filter.trim().toLowerCase();
  const matches = chats.filter((c) => [c.title, c.employee.name, c.question].some((v) => v?.toLowerCase().includes(query)));
  const awaiting = matches.filter((c) => c.question);
  const recent = matches.filter((c) => !c.question);
  const section = (heading: string, rows: typeof chats) => rows.length ? (
    <section>
      <h2>{heading}</h2>
      {rows.map(({ employee: e, title, thread, question, paused, status, at }) => {
        const last = thread.replies[thread.replies.length - 1] ?? thread.root;
        const state = status.state === "working" ? "Working…" : status.state === "queued" ? "Queued" : paused ? "Decision paused" : null;
        return <button className="chats-row" key={thread.root.id} onClick={() => openChat(e.id, threadFocus(thread.root.id))}>
          <Avatar name={e.name} hue={e.hue} image={e.image} size={36} />
          <span className="chats-text"><strong>{title}</strong>
            <span>{firstName(e.name)} · {question || state || last.summary || "Open conversation"}</span>
          </span>
          {status.unread ? <span className="chats-unread" aria-label="Unread" /> : null}
          <time dateTime={at}>{relTime(at)}</time>
          <Icon name="chevronRight" size={14} />
        </button>;
      })}
    </section>
  ) : null;
  return <div className="chats" aria-busy={loading}>
    <header className="convo-head"><h1 className="convo-title">Chats</h1></header>
    <div className="chats-scroll"><div className="chats-page">
      <label className="chats-search"><Icon name="search" size={16} />
        <input aria-label="Find a chat" placeholder="Search topics, teammates and questions" value={filter} onChange={(e) => setFilter(e.target.value)} />
      </label>
      <section>
        <h2>Start a chat</h2>
        <div className="chats-team">{employees.map((e) => <button className="btn" key={e.id} onClick={() => openChat(e.id)} title={e.title}>
          <Avatar name={e.name} hue={e.hue} image={e.image} size={22} />{e.name}
        </button>)}</div>
        {!employees.length && <a href="#/org">Add a teammate in the org chart</a>}
      </section>
      {section("Your turn", awaiting)}
      {section("Recent chats", recent)}
      {!loading && !matches.length ? <p>{query ? "No matching chats." : "Choose a teammate to start a conversation."}</p> : null}
    </div></div>
  </div>;
}
