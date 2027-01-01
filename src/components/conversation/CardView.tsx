import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { call, errorMessage } from "../../api/client";
import type { Card, CardAnswer, CardItem, CardReply, EmployeeView, LabelledFile, Proposal, Run } from "../../api/types";
import { reviewDraft, saveReview } from "../../lib/reviewDrafts";
import { answerCard, backDay, onCard, undoAnswer, usePendingAnswers, type PendingAnswer } from "../../lib/cardAnswers";
import { splitFrontmatter } from "../../lib/frontmatter";
import { registerEditBox, saveBox, saveEdit } from "../../lib/cardEdits";
import { firstName, MOD } from "../../lib/format";
import { useQuery } from "../../lib/hooks";
import { openInApp, textFile } from "../../lib/reader";
import { aboutWork, asks, fromOffice, isLive, isOpen, repliedTo } from "../../lib/threads";
import { Diff } from "../Diff";
import { Icon } from "../Icon";
import { ID_PATTERN, Markdown } from "../Markdown";
import { CardImages } from "./CardImages";
import { CardMedia, mediaKind } from "./CardMedia";
import { CardLink, openWeb, webUrl } from "./CardLink";
import "./Cards.css";

/** Ids like INV-2291 or PR-88 kept whole, never broken at their hyphen. */
function keepIds(text: string): ReactNode {
  const parts = text.split(ID_PATTERN);
  return parts.length === 1 ? text : parts.map((p, i) => (i % 2 ? <span key={i} className="nowrap">{p}</span> : p));
}

/** What became of an answered card, as one line. */
function answered(c: Card, a: CardAnswer): string {
  const tail = a.held ? ". Sends when the rest are answered." : "";
  if (c.parked) return `Parked${tail}`;
  // Put off to a day still ahead when you answered: Later, not an answer given once it came back.
  if (c.backAt && Date.parse(c.backAt) > Date.parse(a.at)) return `Later: back on ${backDay(c.backAt)}${tail}`;
  if (c.ask.type === "news" && a.how !== "typed" && a.how !== "replaced") return "Archived";
  // A piece of work picked up, left, closed or stopped: OmegaStar did it, and the employee heard it in other words.
  if (aboutWork(c) && a.how === "tapped") return /^(Parked|Dropped|Left|Marked done|Stopped)/.test(a.text) ? a.text : `Picking it up${tail || "."}`;
  switch (a.how) {
    // OmegaStar puts a rewritten page in itself, so nothing was sent.
    case "tapped": return a.held ? `${a.text} Sends when the rest are answered.` : a.text ? `Sent: ${a.text}` : "Used";
    // A dismissed chore sends nothing and does not come back.
    case "dismissed": return `Not now${a.text ? " (back in a day)" : ""}${tail}`;
    case "rejected": return `${c.ask.type === "task" ? "Can't do this" : c.proposal?.type === "resume" ? "Dismissed" : "No"}${tail}`;
    case "replaced": return "A newer card replaced this one";
    case "typed": return a.held ? `"${a.text}" Sends when the rest are answered.` : `Sent: "${a.text}"`;
    case "withdrawn": return a.text ? `Withdrawn: ${a.text}` : aboutWork(c) ? "OmegaStar withdrew it" : "They withdrew it";
    case "settled": return "Settled without an answer";
  }
}

/** What an open card asks of you, over it in a chat. */
const ASKS: Partial<Record<Card["ask"]["type"], string>> = { choices: "Your decision", items: "Your OK", task: "For you to do", chore: "For you to do", question: "Your answer" };

/** A run's cards in its conversation: the same cards the Inbox shows, answered in either, and a line for each one
 *  answered. An update is a line too, with Archive until you have put it away. A decision you replied to in the chat
 *  folds to a line while they work on your reply (`repliedTo`), and opens to answer here instead. `turns` are the
 *  conversation's. */
export function RunCards({ run, e, turns }: { run: Run; e: EmployeeView; turns: Run[] }) {
  const going = usePendingAnswers();
  if (!run.cards.length) return null;
  const name = firstName(e.name);
  const answer = (index: number, reply: CardReply) => answerCard(run, index, reply, name, { quiet: true }).then(() => {});
  return <>
    {run.cards.map((card, index) => {
      if (card.answer && !card.parked) {
        return <div className="chat-record" key={index}><Icon name="checkCircle" size={14} /><span>{card.message} · {answered(card, card.answer)}</span></div>;
      }
      if (card.ask.type === "news") {
        const gone = going.some(onCard(run.id, index));
        return <div className="chat-record" key={index}>
          <Icon name="inbox" size={14} /><span>{card.message}{card.why ? <> · {card.why}</> : null}</span>
          {gone ? null : <button type="button" className="btn btn-ghost btn-sm" onClick={() => void answer(index, { type: "seen" })}>Archive update</button>}
        </div>;
      }
      const list = <CardList runId={run.id} cards={[{ card, index }]} e={e} working={isLive(run)} onAnswer={answer} />;
      if (repliedTo(turns, run, card)) {
        return <details key={index} className="chat-replied">
          <summary className="chat-record"><Icon name="inbox" size={14} /><span>{card.message} · {name} has your reply</span><Icon name="chevronRight" size={13} className="chat-replied-chev" /></summary>
          <div className="chat-card">{list}</div>
        </details>;
      }
      // OmegaStar, not the employee, asks what to do with a piece of work that stopped or stands still.
      const head = aboutWork(card) ? "OmegaStar asks" : ASKS[card.ask.type];
      return <section key={index} className="chat-card" aria-label={head}>
        <p className="chat-card-head"><Icon name="inbox" size={14} />{head}{card.parked ? " · parked in Later" : card.discussing ? " · talking it over" : ""}</p>
        {list}
      </section>;
    })}
  </>;
}

/** Some of a run's cards, each with its work, question, context and answer controls. */
export function CardList({ runId, cards, e, working, onAnswer }: {
  runId: string;
  cards: { card: Card; index: number }[];
  e: EmployeeView;
  working: boolean;
  onAnswer: (index: number, reply: CardReply) => Promise<void | boolean>;
}) {
  return cards.map(({ card, index }) => (
    <div key={index} className="cv-ask">
      <CardWork card={card} runId={runId} index={index} name={firstName(e.name)} working={working} />
      <div className="card-q">{keepIds(card.message)}</div>
      {card.why ? <div className="card-why">{keepIds(card.why)}</div> : null}
      {card.brief.length ? (
        <details className="card-context">
          <summary>Context</summary>
          <dl>{card.brief.map((row, i) => <Fragment key={i}><dt>{row.label}</dt><dd><Markdown text={row.text} breaks /></dd></Fragment>)}</dl>
        </details>
      ) : null}
      <CardView card={card} runId={runId} index={index} e={e} working={working} onAnswer={(reply) => onAnswer(index, reply)} />
    </div>
  ));
}

/** Answer controls and the record of a pending or completed answer. Under them, a line for your own words: they answer
 *  the card, or asked as a question leave it open for the reply. The Inbox handles Later. */
export function CardView({ card, runId, index, e, working, onAnswer, actionsSlot, compact = false, under, inBar = false }: {
  /** With `actionsSlot`, a choice is answered in the answer row alone: the pick first, the other choices beside it,
   *  and no rows to choose from on the page. */
  inBar?: boolean;
  /** A to-do on one line beside its question: Open and Done, no steps. */
  compact?: boolean;
  /** For a list, what goes under an item, by its id (a to-do that belongs to it). */
  under?: (id: string) => ReactNode;
  card: Card;
  runId: string;
  index: number;
  e: EmployeeView;
  working: boolean;
  onAnswer: (reply: CardReply) => Promise<void | boolean>;
  /** Where the card's answer buttons go when given (the Inbox's answer row), through a portal; inline otherwise. Enter
   *  presses the main one there, so it carries the key. */
  actionsSlot?: HTMLElement | null;
}) {
  const [sending, setSending] = useState(false);
  // Your words on the reply line, kept here so Undo gives them back.
  const [text, setText] = useState("");
  const [pick, setPick] = useState(card.ask.type === "choices" ? card.ask.recommended : 0);
  const going = usePendingAnswers().find(onCard(runId, index));
  const ask = card.ask;
  const link = webUrl(card.link);
  const thumbs = card.images.length ? <CardImages paths={card.images.slice(0, 3)} captions={ask.type === "choices" && ask.choices.length === Math.min(3, card.images.length) ? ask.choices.slice(0, 3) : undefined} /> : null;
  const about = link || thumbs ? <div className="card-about">{link ? <CardLink url={link} /> : null}{thumbs}</div> : null;
  // Answered, or on its way: the card stays as the record. Its link stays, and a choice keeps its options with the one
  // you chose filled and ticked, the others quiet. A parked card stays answerable: its Not now is only a placeholder.
  if ((card.answer && !card.parked) || going) {
    const said = going ? going.said : card.answer?.how === "tapped" ? card.answer.text : null;
    const chosen = ask.type === "choices" && said !== null ? ask.choices.indexOf(said) : -1;
    return (
      <div className="cv-card">
        {about}
        {chosen >= 0 && ask.type === "choices" ? (
          <div className="card-choices" aria-label="Your answer">
            {ask.choices.map((c, i) => (
              <span key={i} className={`card-opt ${i === chosen ? "card-chosen" : ""}`}>{i === chosen ? <Icon name="check" size={13} /> : null}{c}</span>
            ))}
          </div>
        ) : null}
        {going ? <Sending p={going} short={chosen >= 0} />
          : <p className="card-answered"><Icon name="check" size={13} />{chosen >= 0 ? (card.answer?.held ? "Sends when the rest are answered." : "Sent") : answered(card, card.answer!)}</p>}
      </div>
    );
  }
  const name = firstName(e.name);
  const busy = sending || working;
  const send = async (reply: CardReply): Promise<boolean> => {
    setSending(true);
    try { return (await saveEdit(runId, index)) && (await onAnswer(reply)) !== false; } finally { setSending(false); }
  };
  /** The key that presses the main button, where there is one. */
  const enter = actionsSlot ? <span className="kc">↵</span> : null;
  /** No, in the card's own words, with what it does as its tip. */
  const decline = (no: string, does = "They drop it and don't ask again") => (
    <button className="btn btn-ghost btn-sm" data-card-no title={does} disabled={busy} onClick={() => void send({ type: "reject" })}>
      {no}
    </button>
  );
  // The page a to-do or a chore is done on, opened in your browser: the first step until you have done it.
  const url = ask.type === "task" || ask.type === "chore" ? webUrl(ask.url) : null;
  const open = (label: string, primary = true) => url ? (
    <button className={`btn btn-sm ${primary ? "btn-primary" : ""}`} title={url.href} onClick={() => openWeb(url)}><Icon name="external" size={12} /> {label}{primary ? enter : null}</button>
  ) : null;
  const did = (title: string, primary = !url) => (
    <button className={`btn btn-sm ${primary ? "btn-primary" : ""}`} title={title} disabled={busy} onClick={() => void send({ type: "done" })}>
      Done{primary ? enter : null}
    </button>
  );
  const toSlot = (node: ReactNode) => (actionsSlot ? createPortal(node, actionsSlot) : node);
  const office = fromOffice(card);
  // Dropping a piece of work is one of its card's own choices, so it has no No beside them.
  const no = aboutWork(card) ? null : office ? decline("Dismiss", "Nothing more runs") : decline("No");
  // What each choice means, read on the card before you press one.
  const notes = ask.type === "choices" ? ask.choices.flatMap((c, i) => (ask.details[i] ? [{ i, c, detail: ask.details[i] }] : [])) : [];
  const means = notes.length ? (
    <dl className="card-choice-notes">
      {notes.map((n) => <div key={n.i}><dt>{n.c}</dt><dd>{n.detail}</dd></div>)}
    </dl>
  ) : null;
  const answer = (): ReactNode => {
    switch (ask.type) {
      case "choices": if (actionsSlot) {
        const chosen = pick < ask.choices.length ? pick : ask.recommended;
        // The other choices carry no number key, so a key press never answers what you have not read. What each choice
        // means shows on the card above the answer row, so you read it before you press.
        if (inBar) {
          return (
          <>
            {means}
            {toSlot(<div className="card-choices">
              <button type="button" className="btn btn-primary btn-sm" data-main disabled={busy} onClick={() => void send({ type: "choice", index: ask.recommended })}>
                {ask.choices[ask.recommended]}{enter}
              </button>
              {ask.choices.map((c, i) => (i === ask.recommended ? null : (
                <button key={i} type="button" className="btn btn-sm" disabled={busy} onClick={() => void send({ type: "choice", index: i })}>{c}</button>
              )))}
              {no}
            </div>)}
          </>
          );
        }
        return (
        <>
          <ChoiceRows
            label={card.message} pick={chosen} onPick={setPick} disabled={busy}
            options={choiceOptions(card, runId, index)}
          />
          {toSlot(<div className="card-choices">
            <button type="button" className="btn btn-primary btn-sm" data-main disabled={busy} onClick={() => void send({ type: "choice", index: chosen })}>
              {ask.choices[chosen]}{enter}
            </button>
            {no}
          </div>)}
        </>
        );
      }
      // No option looks chosen before you choose: the employee's pick is outlined and labelled, not filled.
      return (<>
        {means}
        <div className="card-choices">
          {ask.choices.map((c, i) => (
            <button
              key={i} className={`btn btn-sm ${i === ask.recommended ? "card-pick" : ""}`} disabled={busy}
              data-card-choice={i} onClick={() => void send({ type: "choice", index: i })}
            >
              {c}{i === ask.recommended && !office ? <span className="card-rec">{name}'s pick</span> : null}
            </button>
          ))}
          {no}
        </div>
      </>);
      case "items": return <ItemsCard key={`${runId}:${index}`} runId={runId} index={index} verb={ask.verb} items={ask.items} name={name} editable={!working && !card.proposal} sending={busy} send={send} decline={<>{decline("No")}</>} slot={actionsSlot} under={under} />;
      case "task": return compact ? <div className="card-choices">{open("Open", false)}{did(`Tells ${name} you did it`, false)}</div> : (
        <>
          {ask.steps.trim() ? <div className="card-steps"><Markdown text={ask.steps.trim()} breaks /></div> : null}
          {toSlot(<div className="card-choices">
            {open("Open")}
            {did(`Tells ${name} you did it`)}
            <button className="btn btn-ghost btn-sm" title={`Tells ${name} you can't do it`} disabled={busy} data-card-no onClick={() => void send({ type: "cant" })}>Can't do this</button>
          </div>)}
        </>
      );
      case "question": return <CardText text={text} setText={setText} sending={busy} main onText={(t) => void send({ type: "text", text: t })} />;
      case "news": return (
        <button className="btn btn-ghost btn-sm" disabled={busy} onClick={() => void send({ type: "seen" })}>
          <Icon name="archive" size={14} /> Archive update
        </button>
      );
      case "chore": return (
        <div className="card-choices">
          {open(ask.subject.startsWith("sign-in:") ? "Open sign-in page" : "Open")}
          {did("You did it. Every run waiting on this carries on.")}
          <button className="btn btn-ghost btn-sm" title="Nothing runs now, and it doesn't come back" disabled={busy} data-card-no onClick={() => void send({ type: "dismiss" })}>Not now</button>
        </div>
      );
    }
  };
  // Tasks, lists and choices place their own buttons in the slot so their content stays on the card.
  const answerEl = answer();
  const split = ask.type === "task" || ask.type === "items" || ask.type === "choices";
  if (compact) return <div className="cv-card">{answerEl}</div>;
  return (
    <div className="cv-card">
      {about}
      <CardProposal proposal={card.proposal} />
      {working ? <p className="card-wait">Waiting for {name} to finish</p> : null}
      {split ? answerEl : toSlot(answerEl)}
      {ask.type === "question" || ask.type === "news" || working ? null : (
        <CardText
          text={text} setText={setText} sending={busy}
          onText={(t) => void send({ type: "text", text: t })} onAsk={(t) => void send({ type: "ask", text: t }).then((went) => { if (went) setText(""); })}
        />
      )}
    </div>
  );
}

/** One way to answer a choice, as a row: its words, one line on what it means, the file it stands for with the word that
 *  opens it, and a mark at the end. */
type ChoiceOption<K> = { key: K; label: string; detail?: string | null; tag?: string | null; file?: ReactNode; opens?: string };

/** Whether the files `card` compares are its choices themselves: they carry the choices' own labels. Then each choice
 *  opens its file, and the files are not shown again above them. A card with a brief keeps the layout it was written
 *  for. */
export function filesAreChoices(card: Card): boolean {
  const { ask, files, brief } = card;
  return ask.type === "choices" && files.length > 0 && !brief.length && files.every((f) => ask.choices.includes(f.label));
}

/** A choice card's options for `ChoiceRows`, each with its own file when the card's files are the choices themselves. */
export function choiceOptions(card: Card, runId: string, index: number): ChoiceOption<number>[] {
  if (card.ask.type !== "choices") return [];
  const { choices, details } = card.ask;
  const own = filesAreChoices(card);
  return choices.map((label, key) => {
    const n = own ? card.files.findIndex((f) => f.label === label) : -1;
    if (n < 0) return { key, label, detail: details[key] };
    const path = card.files[n].path;
    return { key, label, detail: details[key], opens: mediaKind(path) ? "Play it" : "Read it", file: <Attachment runId={runId} index={index} slot={`files/${n}`} path={path} label={label} /> };
  });
}

/** A choice's options as rows: a radio, the option in bold and one line on what it means. An option with a file of its
 *  own opens it in place, under the row. Picking one only chooses it; the button that sends it is elsewhere. Keys 1 to 4
 *  pick by place. */
export function ChoiceRows<K extends number | "no">({ label, options, pick, onPick, disabled }: {
  label: string;
  options: ChoiceOption<K>[];
  pick: K;
  onPick: (key: K) => void;
  disabled: boolean;
}) {
  const [reading, setReading] = useState<K | null>(null);
  return (
    <div className="card-options" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <div key={o.key} className="card-option-w">
          <button
            type="button" role="radio" aria-checked={pick === o.key} className="card-option" disabled={disabled}
            data-card-choice={typeof o.key === "number" ? o.key : undefined} onClick={() => onPick(o.key)}
          >
            <span className="card-option-rd" aria-hidden />
            <b>{o.label}</b>
            {o.detail ? <span className="card-option-t">{o.detail}</span> : null}
            {o.tag ? <span className="card-option-tag">{o.tag}</span> : null}
          </button>
          {o.file ? (
            <button type="button" className="card-option-read" aria-expanded={reading === o.key} aria-label={`${o.opens}: ${o.label}`} onClick={() => setReading(reading === o.key ? null : o.key)}>
              {reading === o.key ? "Close" : o.opens}
            </button>
          ) : null}
          {o.file && reading === o.key ? <div className="cv-work">{o.file}</div> : null}
        </div>
      ))}
    </div>
  );
}

/** The line a company-page proposal adds, and the heading it goes under: what Add it does. A line that replaces
 *  bullets already on the page shows as the change, those bullets out and the line in. */
export function CardProposal({ proposal }: { proposal: Proposal | null }) {
  if (proposal?.type !== "companyLine") return null;
  return (
    <div className="card-proposal">
      {proposal.replaces.length ? (
        <>
          <p className="card-proposal-head">Updates the company page under <b>{proposal.section}</b>:</p>
          <Diff before={proposal.replaces.join("\n")} after={proposal.line} numbered={false} />
        </>
      ) : (
        <>
          <p className="card-proposal-head">Adds to the company page under <b>{proposal.section}</b>:</p>
          <div className="card-proposal-line"><Markdown text={proposal.line} /></div>
        </>
      )}
    </div>
  );
}

/** What a proposal's file holds, as its label: the version it proposes. */
function proposedVersion(p: Proposal | null, name: string): string | undefined {
  if (p?.type === "owns") return `Proposed version of what ${name} owns`;
  if (p?.type === "reference") return `New shared file ${p.name}`;
  if (p?.type === "referenceChange") return `Change to the shared file ${p.name}`;
  return p?.type === "profile" ? `Proposed update to ${name}'s profile` : undefined;
}

/** An answer on its way, in place of the card's buttons, with Undo until it goes. */
function Sending({ p, short = false }: { p: PendingAnswer; short?: boolean }) {
  return (
    <p className="card-answered card-sending" role="status">
      <span className="card-sending-said">{short ? "Sending" : `Sending: ${p.said}`}</span>
      {p.going ? null : (
        <>
          <span aria-hidden="true">·</span>
          <button type="button" className="card-undo" aria-label={`Undo ${p.said}`} onClick={() => undoAnswer(p.runId, p.index)}>Undo</button>
        </>
      )}
    </p>
  );
}

/** A press on a line's disabled button (a second click while it sends) leaves the typing focus in the line; the
 *  enabled ones put it back themselves. */
const keepFocus = (ev: PointerEvent) => { if (ev.target instanceof Element && ev.target.closest("button:disabled")) ev.preventDefault(); };

/** A card's line for your own words. On a card that asks for words it is the answer (`main`). On any other it answers the
 *  card in place of its buttons; with a question mark in them (`asks`), Enter asks (`onAsk`), which answers nothing and
 *  keeps the card open, and the answer is a second button. */
function CardText({ text, setText, sending, onText, onAsk, main = false }: {
  text: string; setText: (text: string) => void; sending: boolean; main?: boolean; onText: (text: string) => void; onAsk?: (text: string) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const said = text.trim();
  const question = !!onAsk && asks(said);
  const go = (to: (text: string) => void) => {
    input.current?.focus();
    if (!sending && said) to(said);
  };
  const hint = main ? "Your answer" : "Or answer in your own words, or ask about it";
  return <div className={`card-text ${main ? "" : "card-text-quiet"}`} onPointerDown={keepFocus}>
    <input ref={input} className="input" value={text} readOnly={sending} placeholder={hint} aria-label={hint} data-card-reply
      onChange={(ev) => setText(ev.target.value)}
      onKeyDown={(ev) => { if (ev.key === "Enter" && !ev.nativeEvent.isComposing) { ev.preventDefault(); go(question ? onAsk : onText); } }} />
    {question ? <button type="button" className="btn btn-sm" disabled={sending} title="The card stays open for your answer (Enter)" onClick={() => go(onAsk)}>Ask</button> : null}
    {main || said ? <button type="button" className={`btn btn-sm ${main ? "btn-primary" : question ? "btn-ghost" : ""}`} disabled={sending || !said} title="Answers the card and closes it" onClick={() => go(onText)}>Send answer</button> : null}
  </div>;
}

/** The same line under a question whose buttons are somewhere else, as in a set of them. */
export function OwnWords({ sending, onAnswer }: { sending: boolean; onAnswer: (reply: CardReply) => Promise<void | boolean> }) {
  const [text, setText] = useState("");
  return <div className="cv-card"><CardText text={text} setText={setText} sending={sending}
    onText={(t) => void onAnswer({ type: "text", text: t })} onAsk={(t) => void onAnswer({ type: "ask", text: t }).then(() => setText(""))} /></div>;
}

/** The work a card is about, above its question, so you review it first: its file (a draft, a video or a recording),
 *  or the files it compares. Nothing when it has neither. `name`: the employee's first name. */
export function CardWork({ card, runId, index, name, working }: { card: Card; runId: string; index: number; name: string; working: boolean }) {
  const going = usePendingAnswers().some(onCard(runId, index));
  if (card.files.length) return <div className="cv-work"><CardFiles runId={runId} index={index} files={card.files} /></div>;
  if (!card.file) return null;
  if (card.proposal?.type === "companyPage") return <div className="cv-work"><CardPageDiff runId={runId} index={index} path={card.file} /></div>;
  const label = proposedVersion(card.proposal, name);
  if (mediaKind(card.file)) return <div className="cv-work"><Attachment runId={runId} index={index} slot="file" path={card.file} label={label} /></div>;
  const editable = !working && !going && !card.proposal && (isOpen(card) || card.parked);
  return <div className="cv-work"><CardFile runId={runId} index={index} path={card.file} label={label} edited={card.edited} editable={editable} /></div>;
}

/** The files a card compares, each under its label: two side by side, more one at a time with Previous and Next. */
function CardFiles({ runId, index, files }: { runId: string; index: number; files: LabelledFile[] }) {
  const [at, setAt] = useState(0);
  if (files.length <= 2) {
    return <div className="card-compare">{files.map((f, n) => <Attachment key={n} runId={runId} index={index} slot={`files/${n}`} path={f.path} label={f.label} />)}</div>;
  }
  const n = Math.min(at, files.length - 1);
  return (
    <div className="card-stepper">
      <div className="card-step" role="group" aria-label="Files to compare">
        <button className="btn btn-ghost btn-sm" disabled={n === 0} onClick={() => setAt(n - 1)}><Icon name="arrowLeft" size={13} /> Previous</button>
        <span className="card-step-count num" aria-live="polite">{n + 1} of {files.length}</span>
        <button className="btn btn-ghost btn-sm" disabled={n === files.length - 1} onClick={() => setAt(n + 1)}>Next <Icon name="arrowRight" size={13} /></button>
      </div>
      <Attachment key={n} runId={runId} index={index} slot={`files/${n}`} path={files[n].path} label={files[n].label} />
    </div>
  );
}

/** One of a card's files as it shows: a video or recording plays, any other is read as text. */
function Attachment({ unless, ...p }: { runId: string; index: number; slot: string; path: string; label?: string; unless?: string[] }) {
  // Keyed by its path, so a card changed in place to another video gets a fresh player.
  return mediaKind(p.path) ? <CardMedia key={p.path} {...p} /> : <CardFile {...p} unless={unless} />;
}

/** The file a card is about, e.g. a draft, read as it is now so you see what would go out: its first lines, and the
 *  rest on Show all. Read again whenever a run changes, so a draft the employee reworked shows the new version.
 *  `slot`: which of the card's files (`file`, `files/<n>` or `item/<n>`). `label`: what it is, in place of its name,
 *  such as "Before" or the version a proposal would put in place. `unless`: texts it need not repeat, so a file that says
 *  just one of them (trimmed) shows nothing. */
function CardFile({ runId, index, path, label, slot = "file", unless, editable = false, edited = false }: {
  runId: string; index: number; path: string; label?: string; slot?: string; unless?: string[]; editable?: boolean; edited?: boolean;
}) {
  const file = useQuery(() => call("card_file", { runId, card: index, slot }), [runId, index, slot, path], ["run:updated"]);
  const [all, setAll] = useState(false);
  const [long, setLong] = useState(false);
  const [edit, setEdit] = useState<Edit>();
  const body = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (body.current && !all) setLong(body.current.scrollHeight > body.current.clientHeight + 1);
  }, [file.data, all]);
  useEditBox(runId, index, "file", !!edit, () => saveWords(edit, setEdit, async (base, text) => {
    await call("save_card_file", { runId, card: index, base, text });
    file.set(text);
  }));
  const current = file.data;
  if (unless && !file.error && (current === undefined || unless.some((t) => t.trim() === current.trim()))) return null;
  const canEdit = editable && !edit && !file.error && current !== undefined;
  return (
    <div className="card-file">
      <FileHead path={path} label={label} edited={edited} onEdit={canEdit ? () => setEdit(startEdit(current)) : undefined} />
      {edit ? (
        <div className="card-file-editing">
          <EditBox
            what={label ?? path.split("/").pop() ?? path} edit={edit} onText={(text) => setEdit({ ...edit, text })}
            onSave={() => void saveBox(runId, index, "file")} onCancel={() => setEdit(undefined)}
          />
        </div>
      ) : file.error ? <p className="card-file-note">{file.error}</p> : file.data === undefined ? null : (
        <>
          <div ref={body} className={`card-file-body ${all ? "" : "card-file-clip"} ${long && !all ? "card-file-fade" : ""}`}>
            <FileText path={path} text={file.data} />
          </div>
          {long ? <button className="btn btn-ghost btn-sm card-file-more" onClick={() => setAll(!all)}>{all ? "Show less" : "Show all"}</button> : null}
        </>
      )}
    </div>
  );
}

/** Words of a card being edited: what they were, what you have typed, and why the last save was refused. */
type Edit = { base: string; text: string; saving: boolean; error: string | null };

const startEdit = (base: string): Edit => ({ base, text: base, saving: false, error: null });

/** Saves `edit` with `write` when you changed it, and closes it. A refusal keeps it open, with your words and why. */
async function saveWords(edit: Edit | undefined, set: (edit: Edit | undefined) => void, write: (base: string, text: string) => Promise<void>): Promise<boolean> {
  if (!edit) return true;
  // A text box hands back every line break as \n, so words written with \r\n get their own breaks back.
  const text = edit.base.includes("\r\n") ? edit.text.replace(/\r?\n/g, "\r\n") : edit.text;
  if (text !== edit.base) {
    set({ ...edit, saving: true, error: null });
    try {
      await write(edit.base, text);
    } catch (err) {
      set({ ...edit, saving: false, error: errorMessage(err) });
      return false;
    }
  }
  set(undefined);
  return true;
}

/** While `open`, any answer to the card saves this box first (`saveEdit`). */
function useEditBox(runId: string, index: number, slot: string, open: boolean, save: () => Promise<boolean>) {
  const saveNow = useRef(save);
  saveNow.current = save;
  useEffect(() => (open ? registerEditBox(runId, index, slot, () => saveNow.current()) : undefined), [open, runId, index, slot]);
}

function EditBox({ what, edit, onText, onSave, onCancel }: { what: string; edit: Edit; onText: (text: string) => void; onSave: () => void; onCancel: () => void }) {
  return (
    <>
      <textarea
        className="input card-file-edit" value={edit.text} readOnly={edit.saving} autoFocus aria-label={`Edit ${what}`} onChange={(ev) => onText(ev.target.value)}
        ref={(el) => { if (el) { el.style.height = "auto"; el.style.height = `${el.scrollHeight + 2}px`; } }}
      />
      <div className="card-file-edit-row">
        {/* Never disabled: that drops the focus, and the next Enter would answer the card. A second press joins the first. */}
        <button className="btn btn-sm" onClick={onSave}>Save</button>
        <button className="btn btn-ghost btn-sm" disabled={edit.saving} onClick={onCancel}>Cancel</button>
        {edit.error ? <span className="card-file-edit-error" role="alert">{edit.error}</span> : null}
      </div>
    </>
  );
}

function FileHead({ path, label, edited = false, onEdit }: { path: string; label?: string; edited?: boolean; onEdit?: () => void }) {
  return (
    <div className="card-file-head">
      <Icon name="file" size={13} />
      <span className={label ? "card-file-label" : "card-file-name"} title={path}>{label ?? path.split("/").pop()}</span>
      {edited ? <span className="card-file-edited">Edited by you</span> : null}
      <span className="grow" />
      {onEdit ? <button className="btn btn-ghost btn-sm" title="Change the draft yourself" onClick={onEdit}><Icon name="edit" size={12} /> Edit</button> : null}
      <button className="btn btn-ghost btn-sm" title="Open in its app" onClick={() => void openInApp(path)}><Icon name="external" size={12} /> Open</button>
    </div>
  );
}

/** A proposed company page (the card's file at `path`) as what it changes on the page as it is now, so you read the
 *  difference, not the whole page. Open still opens the whole version. Once the two read the same (you used it), or
 *  either can't be read, the version itself shows, as any card file does. */
function CardPageDiff({ runId, index, path }: { runId: string; index: number; path: string }) {
  const file = useQuery(() => call("card_file", { runId, card: index, slot: "file" }), [runId, index, path], ["run:updated"]);
  const page = useQuery(() => call("company_page"), [], ["run:updated"]);
  if (file.error || page.error || (file.data !== undefined && file.data === page.data?.text)) {
    return <CardFile runId={runId} index={index} path={path} label="Proposed version of the company page" />;
  }
  return (
    <div className="card-file">
      <FileHead path={path} label="Changes to the company page" />
      {file.data === undefined || page.data === undefined ? null : <Diff before={page.data.text} after={file.data} />}
    </div>
  );
}

/** A file's text as a card or the reader shows it: plain text as written, anything else as markdown. A skill's page
 *  opens with what it is for, as the skill's own page shows it, not with its frontmatter. */
export function FileText({ path, text }: { path: string; text: string }) {
  if (textFile(path) === "txt") return <pre className="card-file-text">{text}</pre>;
  const { meta, body } = splitFrontmatter(text);
  if (!meta.description) return <Markdown text={text} breaks />;
  return <><p className="card-file-about">{meta.description}</p><Markdown text={body} breaks /></>;
}

/** A list to approve one by one, what the employee recommends ticked already: one row an item, opened in place,
 *  a note or your own words on any item, then Send. On a focused item, arrows move, Space ticks, Enter opens it and N
 *  adds a note; Cmd or Ctrl + Enter sends. `under`: what goes under an item, by its id. */
function ItemsCard({ runId, index, verb, items: asked, name, editable, sending, send, decline, slot, under }: {
  slot?: HTMLElement | null;
  runId: string;
  /** The card's place in the run's cards, for each item's own file. */
  index: number;
  verb: string;
  items: CardItem[];
  name: string;
  editable: boolean;
  sending: boolean;
  send: (reply: CardReply) => Promise<unknown>;
  decline: ReactNode;
  under?: (id: string) => ReactNode;
}) {
  const [draft] = useState(() => reviewDraft(runId, index));
  const [ticks, setTicks] = useState<Record<string, boolean>>(() => draft.ticks ?? Object.fromEntries(asked.map((i) => [i.id, i.recommended])));
  const [notes, setNotes] = useState<Record<string, string | undefined>>(draft.notes ?? {});
  useEffect(() => { saveReview(runId, index, { ticks, notes }); }, [runId, index, ticks, notes]);
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  // Open edits, kept here so they outlast their closed rows, and the words just saved, shown until the card is read again.
  const [edits, setEdits] = useState<Record<string, Edit | undefined>>({});
  const [saved, setSaved] = useState<Record<string, { was: string; text?: string } | undefined>>({});
  useEffect(() => setSaved((x) => {
    const read = asked.filter((i) => x[i.id]?.text !== undefined && x[i.id]?.was !== i.text);
    return read.length ? { ...x, ...Object.fromEntries(read.map((i) => [i.id, { was: x[i.id]!.was }])) } : x;
  }), [asked]);
  const items = asked.map((i) => {
    const s = saved[i.id];
    return s?.text !== undefined && s.was === i.text ? { ...i, text: s.text, edited: true } : i;
  });
  const setEdit = (id: string, edit: Edit | undefined) => setEdits((x) => ({ ...x, [id]: edit }));
  const saveItem = async (id: string) => {
    const ok = await saveWords(edits[id], (edit) => setEdit(id, edit), async (base, text) => {
      await call("save_card_item", { runId, card: index, item: id, base, text });
      if (text.trim() !== base) setSaved((x) => ({ ...x, [id]: { was: base, text: text.trim() } }));
    });
    if (!ok) setOpened((x) => ({ ...x, [id]: true }));
    return ok;
  };
  const list = useRef<HTMLUListElement>(null);
  const ticked = items.filter((i) => ticks[i.id]).length;
  const noted = items.some((i) => notes[i.id]?.trim());
  const ready = !sending && ticked > 0;
  const go = () => {
    if (ready) void send({ type: "items", picks: items.map((i) => ({ id: i.id, tick: !!ticks[i.id], note: notes[i.id]?.trim() || null })) });
  };
  return (
    <div className="card-items" onKeyDown={(ev) => { if (ev.key === "Enter" && (ev.metaKey || ev.ctrlKey)) { ev.preventDefault(); go(); } }}>
      <ul ref={list}>
        {items.map((i, n) => (
          <ItemRow
            key={i.id} item={i} runId={runId} index={index} under={under?.(i.id)} verb={verb} name={name} sending={sending} ticked={!!ticks[i.id]} note={notes[i.id]}
            file={i.file ? <Attachment runId={runId} index={index} slot={`item/${n}`} path={i.file} unless={[i.text, saved[i.id]?.was ?? i.text]} /> : null}
            open={!!opened[i.id]} setOpen={(open) => setOpened((x) => ({ ...x, [i.id]: open }))}
            editable={editable} edit={edits[i.id]} onEdit={(edit) => setEdit(i.id, edit)} onSave={() => saveItem(i.id)}
            onTick={() => setTicks((t) => ({ ...t, [i.id]: !t[i.id] }))}
            onNote={(note) => setNotes((x) => ({ ...x, [i.id]: note }))}
            onMove={(by) => (list.current?.children[n + by] as HTMLElement | undefined)?.focus()}
          />
        ))}
      </ul>
      {noted ? <div className="card-wait">Your comments go with your answer. To talk them over first, add them to a message in the chat.</div> : null}
      {(() => {
        const foot = (
          <div className="card-items-foot">
            <button className="btn btn-primary btn-sm" disabled={!ready} onClick={go}>
              {ticked ? `${verb} ${ticked}` : verb}{slot ? <span className="kc">↵</span> : <span className="card-kbd">{MOD} ↵</span>}
            </button>
            {decline}
          </div>
        );
        return slot ? createPortal(foot, slot) : foot;
      })()}
    </div>
  );
}

/** One item as a row: its tick, its id and when, what it is about on the line under, and the button that opens it.
 *  Opened (a click on the row or Enter) it shows the text that would go out in full, its own file when that says more
 *  than the text, Edit and Note. `note`: undefined until you add one. `edit`: your open edit of its text. `under`: what
 *  belongs under it, such as a to-do for it. */
function ItemRow({ item, runId, index, file, under, verb, name, open, setOpen, editable, edit, sending, ticked, note, onEdit, onSave, onTick, onNote, onMove }: {
  item: CardItem;
  runId: string;
  index: number;
  /** The item's own file, shown inside it, so you watch and tick in one place. */
  file: ReactNode;
  under: ReactNode;
  verb: string;
  name: string;
  open: boolean;
  setOpen: (open: boolean) => void;
  editable: boolean;
  edit: Edit | undefined;
  sending: boolean;
  ticked: boolean;
  note: string | undefined;
  onEdit: (edit: Edit | undefined) => void;
  onSave: () => Promise<boolean>;
  onTick: () => void;
  onNote: (note: string | undefined) => void;
  onMove: (by: 1 | -1) => void;
}) {
  const row = useRef<HTMLLIElement>(null);
  const slot = `item:${item.id}`;
  useEditBox(runId, index, slot, !!edit, onSave);
  const noteInput = useRef<HTMLInputElement>(null);
  const addNote = () => { setOpen(true); if (note === undefined) onNote(""); else noteInput.current?.focus(); };
  const onKey = (ev: KeyboardEvent<HTMLLIElement>) => {
    if (ev.target !== ev.currentTarget || ev.metaKey || ev.ctrlKey || ev.altKey || sending) return;
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") onMove(ev.key === "ArrowDown" ? 1 : -1);
    else if (ev.key === " ") onTick();
    else if (ev.key === "Enter") setOpen(!open);
    else if (ev.key.toLowerCase() === "n") addNote();
    else return;
    ev.preventDefault();
  };
  const about = item.about ?? (open ? null : item.text);
  const opens = open ? "Close" : editable ? "Read or edit" : "Read";
  return (
    <li ref={row} className={`card-item ${open ? "card-item-open" : ""}`} tabIndex={0} onKeyDown={onKey}>
      <div className="card-item-row" onClick={() => setOpen(!open)}>
        <label className="card-check" onClick={(ev) => ev.stopPropagation()}>
          <input type="checkbox" tabIndex={-1} checked={ticked} disabled={sending} aria-label={`${verb} ${item.id}`} onChange={onTick} />
          <span className="card-check-box" aria-hidden><Icon name="check" size={11} strokeWidth={2} /></span>
        </label>
        <div className="card-item-words">
          <span className="card-item-head">
            <b className="card-item-id" title={item.id}>{item.id}</b>
            {item.when ? <span className="card-item-when">{item.when}</span> : null}
            {item.edited ? <span className="card-file-edited">Edited by you</span> : null}
          </span>
          {about ? <span className="card-item-about">{about}</span> : null}
        </div>
        {/* The row's own click opens it: the button says so, and takes the keyboard. */}
        <button type="button" className="btn btn-ghost btn-sm" aria-expanded={open} aria-label={`${opens} ${item.id}`}>{opens}</button>
      </div>
      {open ? (
        <div className="card-item-body">
          {edit ? (
            <div className="card-item-editing">
              <EditBox
                what={item.id} edit={edit} onText={(text) => onEdit({ ...edit, text })}
                onSave={() => void saveBox(runId, index, slot).then((ok) => { if (ok) row.current?.focus(); })}
                onCancel={() => { onEdit(undefined); row.current?.focus(); }}
              />
            </div>
          ) : <div className="card-item-text">{item.text}</div>}
          {file ? <div className="card-item-file">{file}</div> : null}
          {!edit && (editable || note === undefined) ? (
            <div className="card-item-acts">
              {editable ? <button className="btn btn-ghost btn-sm" title="Change the words yourself" disabled={sending} onClick={() => onEdit(startEdit(item.text))}><Icon name="edit" size={12} /> Edit</button> : null}
              {note === undefined ? <button className="btn btn-ghost btn-sm" disabled={sending} onClick={addNote}>Note</button> : null}
            </div>
          ) : null}
        </div>
      ) : null}
      {note !== undefined ? (
        <input
          ref={noteInput} className="input card-item-noted" autoFocus maxLength={300} placeholder={`Note for ${name} (optional)`} value={note} disabled={sending}
          onChange={(ev) => onNote(ev.target.value)}
          onKeyDown={(ev) => { if (ev.key === "Escape" && !note) { ev.preventDefault(); onNote(undefined); row.current?.focus(); } }}
        />
      ) : null}
      {under}
    </li>
  );
}
