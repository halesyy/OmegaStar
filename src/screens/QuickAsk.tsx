// Quick ask: the small box a shortcut opens over any app (src-tauri/src/quick_ask.rs). @ picks who it is for, Enter
// sends it to them as a new conversation, and Esc closes the box with what you typed kept for next time.

import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { call, errorMessage } from "../api/client";
import type { Employee } from "../api/types";
import { Avatar } from "../components/ui";
import { useOrg } from "../lib/hooks";
import "../components/CommandPalette.css";
import "./QuickAsk.css";

async function close() {
  if (!("__TAURI_INTERNALS__" in window)) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().hide();
}

export function QuickAsk() {
  const team = useOrg().snap?.employees ?? [];
  const [text, setText] = useState("");
  const [caret, setCaret] = useState(0);
  const [to, setTo] = useState<Employee | null>(null);
  const [sel, setSel] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const sending = useRef(false);

  /** What follows an @ just before the caret, while it is one word. */
  const query = /(?:^|\s)@(\S*)$/.exec(text.slice(0, caret))?.[1];
  const listed = query === undefined ? [] : team.filter((e) => ` ${e.name}`.toLowerCase().includes(` ${query.toLowerCase()}`));

  useEffect(() => {
    const focus = () => field.current?.focus();
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, []);

  const edit = (value: string, at: number) => {
    setText(value);
    setCaret(at);
    setSel(0);
    setError(null);
  };
  const pick = (who: Employee) => {
    const start = text.lastIndexOf("@", caret - 1);
    flushSync(() => edit(text.slice(0, start) + text.slice(caret), start));
    field.current?.setSelectionRange(start, start);
    setTo(who);
  };
  const send = async () => {
    if (!to || !text.trim() || sending.current) return;
    sending.current = true;
    try {
      await call("start_task", { employeeId: to.id, text: text.trim(), attachments: [] });
      void close();
      edit("", 0);
      setTo(null);
    } catch (e) {
      setError(errorMessage(e));
    }
    sending.current = false;
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const enter = e.key === "Enter" && !e.shiftKey;
    if (e.key === "Escape") void close();
    else if (listed.length && e.key === "ArrowDown") setSel(Math.min(listed.length - 1, sel + 1));
    else if (listed.length && e.key === "ArrowUp") setSel(Math.max(0, sel - 1));
    else if (listed.length && (enter || e.key === "Tab" || (e.key === " " && query))) pick(listed[sel]);
    else if (enter) void send();
    else return;
    e.preventDefault();
  };

  // No spell checking: on a Mac its bubble holds the whole app until the next key, so a box closed under it froze OmegaStar.
  return (
    <div className="qa">
      <textarea
        ref={field} autoFocus spellCheck={false} value={text} placeholder="What do you need?" aria-label="Quick ask"
        role="combobox" aria-expanded={listed.length > 0} aria-controls="qa-people" aria-activedescendant={listed.length ? `qa-${sel}` : undefined}
        onChange={(e) => edit(e.target.value, e.target.selectionStart)} onKeyDown={onKeyDown}
      />
      {listed.length ? (
        <div className="palette-list" id="qa-people" role="listbox">
          {listed.map((e, i) => (
            <button
              key={e.id} id={`qa-${i}`} ref={(el) => { if (i === sel) el?.scrollIntoView({ block: "nearest" }); }}
              role="option" aria-selected={i === sel} className="palette-item"
              onMouseMove={() => setSel(i)} onMouseDown={(ev) => { ev.preventDefault(); pick(e); }}
            >
              <span className="pi-icon"><Avatar name={e.name} hue={e.hue} image={e.image} size={18} /></span>
              <span className="pi-label">{e.name}</span>
              <span className="pi-hint">{e.title}</span>
            </button>
          ))}
        </div>
      ) : null}
      <div className="palette-foot">
        {error ? <span className="qa-error" role="alert">{error}</span>
          : to ? <span>To <Avatar name={to.name} hue={to.hue} image={to.image} size={18} /> <b>{to.name}</b></span>
          : <span>Type @ to pick who it's for</span>}
        <span><span className="kbd">↵</span> send</span>
        <span><span className="kbd">esc</span> close</span>
      </div>
    </div>
  );
}
