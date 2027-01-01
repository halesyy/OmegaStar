// What is active: the sidebar's list, in what order and when a chat leaves it, and which conversations are current
// rather than earlier ones.
import assert from "node:assert/strict";
import { test } from "node:test";
import { activeRows, chatOf, goingOn, isCurrent, withFinished } from "../src/lib/active.ts";
import { keptMarks } from "../src/lib/marks.ts";
import { threadStatus } from "../src/lib/status.ts";
import { archivable, settleHeld, threadFocus } from "../src/lib/threads.ts";

const employees = [{ id: "ana", name: "Ana", live: [] }, { id: "ben", name: "Ben", live: [] }];
const at = (minute) => `2026-03-02T10:${String(minute).padStart(2, "0")}:00Z`;
const run = (id, minute, over = {}) => ({
  id, employeeId: "ana", kind: { type: "task", label: id }, state: "succeeded", createdAt: at(minute), endedAt: at(minute),
  prompt: "", summary: "Done.", needsYou: [], blocked: [], denials: [], cards: [], archivedAt: null, ...over,
});
const live = (id, minute, over = {}) => run(id, minute, { state: "running", endedAt: null, summary: null, ...over });
const card = (over = {}) => ({ message: "Go ahead?", key: "ask:go", ask: { type: "choices", choices: ["Yes"], recommended: 0, details: [] }, answer: null, ...over });
/** An open chat, looked at a minute after everything here happened. Anything after `since` is new to you. */
function chat(root, replies = [], mark = {}, since = at(59)) {
  const thread = { root, replies, related: [] };
  const status = threadStatus(thread, true, { marks: { [root.id]: mark }, since, now: Date.parse(at(59)) });
  return chatOf({ thread, employee: employees[0], title: root.id, status }, thread);
}
const unread = (root) => chat(root, [], {}, at(0));
/** A day after the chats here last moved, so one you have read is no longer kept for being recent. */
const DAY_LATER = Date.parse("2026-03-03T11:00:00Z");
const rows = (chats, busy = {}, focus = null, now = DAY_LATER) =>
  activeRows(chats, { employees: employees.map((e) => ({ ...e, live: busy[e.id] ?? [] })), people: [] }, focus, now);

test("what waits on you comes first, then work in the order it started, and chats quiet for a day are left out", () => {
  const list = rows([
    chat(run("old", 1)), chat(run("new", 9)), unread(run("reply", 8)),
    chat(run("asks", 2, { summary: "Two ways to do it.\nWhich one?" })),
    chat(run("card", 3, { cards: [card()] })), chat(run("talk", 4, { cards: [card({ discussing: true })] })),
    chat(run("asked", 6, { cards: [card()] }), [live("asked-2", 15, { kind: { type: "reply", toRunId: "asked", label: "asked" }, aboutCard: true })]),
    chat(run("told", 0, { cards: [card({ discussing: true, answer: { at: at(0), how: "tapped", text: "Yes", held: false } })] })),
    chat(run("busy", 5), [live("busy-2", 20, { kind: { type: "reply", toRunId: "busy", label: "busy" } })]),
  ], {
    ana: [live("busy-2", 20, { kind: { type: "reply", toRunId: "busy", label: "busy" } })],
    ben: [live("check", 10, { employeeId: "ben", kind: { type: "scheduled", label: "morning check" } }), live("next", 5, { employeeId: "ben", state: "queued", kind: { type: "scheduled", label: "Stock count" } })],
  });
  assert.deepEqual(list.map((r) => [r.id, r.state]), [
    ["reply", "unread"], ["talk", "yours"], ["card", "yours"], ["asks", "yours"], ["check", "working"], ["asked", "working"], ["busy", "working"], ["next", "queued"],
  ]);
  assert.equal(list[4].title, "Morning check");
});

test("only a chat that asks nothing can be settled, and one you are talking a card over in still asks", () => {
  const settles = Object.fromEntries(rows([
    unread(run("done", 1)), chat(live("busy", 2)), chat(run("asks", 3, { summary: "Which one?" })), chat(run("card", 4, { cards: [card()] })),
    chat(run("talk", 5, { cards: [card({ discussing: true })] })), chat(run("broke", 6, { state: "failed" })), unread(run("told", 7, { cards: [card({ ask: { type: "news" } })] })),
  ]).map((r) => [r.id, r.settles]));
  assert.deepEqual(settles, { talk: false, card: false, asks: false, broke: false, busy: false, told: true, done: true });
});

test("a card you are talking over holds up Archive in the Inbox, but not Settle in its chat", () => {
  const holds = (...cards) => { const t = { root: run("root", 1, { cards }), replies: [], related: [] }; return [settleHeld(t, t), !archivable(t, t)]; };
  const answered = card({ discussing: true, answer: { at: at(2), how: "settled", text: "", held: false } });
  assert.deepEqual([holds(card({ discussing: true })), holds(card({ discussing: true }), card()), holds(answered)], [[false, true], [true, true], [false, false]]);
});

test("a chat put away until later leaves the list, but work going on in it stays", () => {
  const away = { snoozedUntil: "2026-03-03T09:00:00Z" };
  assert.deepEqual(rows([chat(run("away", 1), [], away)], {}, null, Date.parse(at(59))), []);
  const turn = live("away-2", 5, { kind: { type: "reply", toRunId: "away", label: "Summer menu" } });
  assert.deepEqual(rows([chat(run("away", 1), [turn], away)], { ana: [turn] }).map((r) => [r.id, r.title, r.state]), [["away", "Summer menu", "working"]]);
});

test("a chat you have read stays until it has been quiet for a day, in the list and out of the Archive", () => {
  const c = chat(run("root", 1), [run("reply", 30, { kind: { type: "reply", toRunId: "root", label: "root" } })]);
  const places = (now) => [rows([c], {}, null, now).map((r) => r.state), isCurrent(c, now), withFinished([], [c], now).length];
  const day = Date.parse("2026-03-03T10:30:00Z");
  assert.deepEqual(places(day - 1), [["read"], true, 0]);
  assert.deepEqual(places(day), [[], false, 1]);
  const routine = chat(run("routine", 30, { kind: { type: "scheduled", scheduleId: "s", label: "Weekly review" } }));
  assert.equal(isCurrent(routine, Date.parse(at(59))), false, "a routine's report is no chat");
  const lead = run("lead", 1, { kind: { type: "scheduled", scheduleId: "s", label: "Weekly review" } });
  const filed = { ...chat(lead), thread: { root: lead, replies: [], related: [c.thread] } };
  assert.equal(isCurrent(filed, day - 1), true, "its row stays while a chat filed with it does");
});

test("a chat quiet for a day leaves the list once you have read it and moved on, and comes back when it moves", () => {
  const states = (c, focus) => rows([c], {}, focus).map((r) => r.state);
  assert.deepEqual(states(unread(run("root", 1)), null), ["unread"]);
  assert.deepEqual(states(chat(run("root", 1)), threadFocus("root")), ["read"], "the one on screen stays");
  assert.deepEqual(states(chat(run("root", 1)), threadFocus("other")), []);
  assert.deepEqual(states(chat(run("root", 1), [live("reply", 20, { kind: { type: "reply", toRunId: "root", label: "root" } })]), null), ["working"]);
  const order = (first) => rows([first, chat(run("asks", 3, { summary: "Which one?" }))], {}, threadFocus("root")).map((r) => r.id);
  assert.deepEqual(order(chat(run("root", 5))), order(unread(run("root", 5))), "it keeps its place as you read it");
});

test("a conversation is still going while someone is on it or it waits on you, and is an earlier one after that", () => {
  const away = { snoozedUntil: "2026-03-03T09:00:00Z" };
  const reply = (over) => live("reply", 20, { kind: { type: "reply", toRunId: "root", label: "root" }, ...over });
  const cases = [
    [chat(run("root", 1)), null],
    [chat(run("root", 1, { cards: [card({ ask: { type: "news" } })] })), null],
    [chat(run("root", 1), [], away), null],
    [chat(run("root", 1, { cards: [card({ discussing: true })] }), [], away), null],
    [chat(run("root", 1), [reply()]), "working"],
    [chat(run("root", 1), [reply()], away), "working"],
    [chat(run("root", 1), [reply({ state: "queued" })]), "queued"],
    [chat(run("root", 1, { summary: "Which one?" })), "needsYou"],
    [chat(run("root", 1, { cards: [card()] })), "needsYou"],
    [chat(run("root", 1, { state: "failed" })), "needsYou"],
    [chat(run("root", 1, { cards: [card({ discussing: true })] })), "needsYou"],
    [chat(run("root", 1, { cards: [card({ discussing: true })] }), [reply()]), "working"],
  ];
  assert.deepEqual(cases.map(([c]) => goingOn(c)), cases.map(([, want]) => want));
  const thread = { root: run("root", 1), replies: [], related: [] };
  const unread = threadStatus(thread, false, { marks: {}, since: at(0), now: Date.parse(at(59)) });
  assert.equal(goingOn({ thread, status: unread }), "needsYou", "a reply you have not read waits on you");
});

test("the Archive holds each finished conversation once, settled or not, and none that is going or put away until later", () => {
  const settled = { root: run("settled", 1, { archivedAt: at(30) }), replies: [], related: [{ root: run("filed", 2), replies: [], related: [] }] };
  const open = [
    chat(run("finished", 40)), chat(run("older", 3)), chat(run("filed", 2)), chat(run("asks", 5, { summary: "Which one?" })), chat(live("busy", 6)),
    chat(run("away", 7), [], { snoozedUntil: "2026-03-03T09:00:00Z" }),
  ];
  assert.deepEqual(withFinished([settled], open, DAY_LATER).map((t) => t.root.id), ["finished", "settled", "older"]);
});

test("a row waits on you, or is being worked on, for as long as any conversation filed with it does", () => {
  const row = (others, mark = {}, otherSeen = at(59)) => {
    const root = run("review", 9);
    const thread = { root, replies: [], related: [others].flat().map((o) => (o.root ? o : { root: o, replies: [], related: [] })) };
    return { thread, status: threadStatus(thread, true, { marks: { review: { seenAt: at(59), ...mark }, other: { seenAt: otherSeen } }, since: at(0), now: Date.parse(at(59)) }) };
  };
  const report = (id, over = {}) => run(id, 1, { kind: { type: "scheduled", scheduleId: "s", label: "Weekly review" }, ...over });
  const answered = { root: report("other"), replies: [run("answer", 20, { kind: { type: "reply", toRunId: "other", label: "other" } })], related: [] };
  const broke = (id) => report(id, { state: "failed" });
  const cases = [
    [row(report("other")), null],
    [row(answered, {}, at(10)), "needsYou"],
    [row(answered), null],
    [row(broke("one")), null],
    [row([broke("one"), broke("two"), broke("three")]), "needsYou"],
    [row(report("other", { cards: [card({ ask: { type: "news" } })] })), null],
    [row(run("other", 1, { cards: [card()], archivedAt: at(2) })), null],
    [row(run("other", 1, { cards: [card()] })), "needsYou"],
    [row(run("other", 1, { summary: "Which one?" })), "needsYou"],
    [row(run("other", 1, { state: "failed" })), "needsYou"],
    [row(run("other", 1, { cards: [card({ discussing: true })] })), "needsYou"],
    [row(live("other", 1)), "working"],
    [row(run("other", 1, { cards: [card()] }), { snoozedUntil: "2026-03-03T09:00:00Z" }), null],
  ];
  assert.deepEqual(cases.map(([c]) => goingOn(c)), cases.map(([, want]) => want));
  const filed = cases.map(([c]) => withFinished([], [c], DAY_LATER).length === 1);
  assert.deepEqual(filed, cases.map(([c, want]) => !want && c.status.state === "idle"), "only a row with nothing left in it is an earlier one");
});

test("a conversation filed in another's row keeps when you read it, and is never put away where no list has it", () => {
  const mark = { seenAt: at(5), snoozedUntil: "2026-03-03T09:00:00Z" };
  const kept = keptMarks({ lead: mark, other: mark, away: { snoozedUntil: mark.snoozedUntil }, gone: mark }, new Set(["lead"]), new Set(["other", "away"]));
  assert.deepEqual(kept, { lead: mark, other: { seenAt: at(5) } });
});
