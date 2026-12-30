// The sidebar's Active list: what is on it, in what order, and what is left to the Chats page.
import assert from "node:assert/strict";
import { test } from "node:test";
import { activeRows, chatOf, shownActive } from "../src/lib/active.ts";
import { threadStatus } from "../src/lib/status.ts";

const employees = [{ id: "ana", name: "Ana", live: [] }, { id: "ben", name: "Ben", live: [] }];
const at = (minute) => `2026-03-02T10:${String(minute).padStart(2, "0")}:00Z`;
const run = (id, minute, over = {}) => ({
  id, employeeId: "ana", kind: { type: "task", label: id }, state: "succeeded", createdAt: at(minute), endedAt: at(minute),
  prompt: "", summary: "Done.", needsYou: [], blocked: [], denials: [], cards: [], archivedAt: null, ...over,
});
const live = (id, minute, over = {}) => run(id, minute, { state: "running", endedAt: null, summary: null, ...over });
const card = (over = {}) => ({ message: "Go ahead?", key: "ask:go", ask: { type: "choices", choices: ["Yes"], recommended: 0, details: [] }, answer: null, ...over });
/** An open chat, looked at a minute after everything here happened. */
function chat(root, replies = [], mark = {}) {
  const thread = { root, replies, related: [] };
  const status = threadStatus(thread, true, { marks: { [root.id]: mark }, since: at(59), now: Date.parse(at(59)) });
  return chatOf({ thread, employee: employees[0], title: root.id, status }, thread);
}
const rows = (chats, busy = {}) => activeRows(chats, { employees: employees.map((e) => ({ ...e, live: busy[e.id] ?? [] })), people: [] });

test("what waits on you comes first, then work in the order it started, then the other open chats, newest first", () => {
  const list = rows([
    chat(run("old", 1)), chat(run("new", 9)),
    chat(run("asks", 2, { summary: "Two ways to do it.\nWhich one?" })),
    chat(run("card", 3, { cards: [card()] })), chat(run("talk", 4, { cards: [card({ discussing: true })] })),
    chat(run("told", 0, { cards: [card({ discussing: true, answer: { at: at(0), how: "tapped", text: "Yes", held: false } })] })),
    chat(run("busy", 5), [live("busy-2", 20, { kind: { type: "reply", toRunId: "busy", label: "busy" } })]),
  ], {
    ana: [live("busy-2", 20, { kind: { type: "reply", toRunId: "busy", label: "busy" } })],
    ben: [live("check", 10, { employeeId: "ben", kind: { type: "scheduled", label: "morning check" } }), live("next", 5, { employeeId: "ben", state: "queued", kind: { type: "scheduled", label: "Stock count" } })],
  });
  assert.deepEqual(list.map((r) => [r.id, r.state]), [
    ["talk", "discussing"], ["card", "yours"], ["asks", "yours"], ["check", "working"], ["busy", "working"], ["next", "queued"], ["new", "open"], ["old", "open"], ["told", "open"],
  ]);
  assert.equal(list[3].title, "Morning check");
});

test("only a finished chat that asks nothing can be settled", () => {
  const settles = Object.fromEntries(rows([
    chat(run("done", 1)), chat(live("busy", 2)), chat(run("asks", 3, { summary: "Which one?" })), chat(run("card", 4, { cards: [card()] })),
    chat(run("talk", 5, { cards: [card({ discussing: true })] })), chat(run("broke", 6, { state: "failed" })), chat(run("told", 7, { cards: [card({ ask: { type: "news" } })] })),
  ]).map((r) => [r.id, r.settles]));
  assert.deepEqual(settles, { talk: false, card: false, asks: false, broke: false, busy: false, told: true, done: true });
});

test("a chat put away until later leaves the list, but work going on in it stays", () => {
  const away = { snoozedUntil: "2026-03-03T09:00:00Z" };
  assert.deepEqual(rows([chat(run("away", 1), [], away)]), []);
  const turn = live("away-2", 5, { kind: { type: "reply", toRunId: "away", label: "Summer menu" } });
  assert.deepEqual(rows([chat(run("away", 1), [turn], away)], { ana: [turn] }).map((r) => [r.id, r.title, r.state]), [["away", "Summer menu", "working"]]);
});

test("open chats past the eighth line are left to the Chats page, never work or what waits on you", () => {
  const open = Array.from({ length: 6 }, (_, i) => chat(run(`open-${i}`, i)));
  const busy = Array.from({ length: 5 }, (_, i) => live(`run-${i}`, i, { kind: { type: "scheduled", label: `Job ${i}` } }));
  const some = shownActive(rows(open, { ana: busy }));
  assert.equal(some.shown.length, 8);
  assert.equal(some.more, 3);
  const asking = Array.from({ length: 10 }, (_, i) => chat(run(`asks-${i}`, i, { summary: "Which one?" })));
  const all = shownActive(rows([...asking, ...open]));
  assert.equal(all.shown.length, 10);
  assert.equal(all.more, 6);
});
