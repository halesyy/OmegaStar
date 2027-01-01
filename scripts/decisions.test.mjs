import assert from "node:assert/strict";
import test from "node:test";
import { chatQuestion, isChat, repliedTo } from "../src/lib/threads.ts";
import { reviewDraft, reviewNotes, saveReview } from "../src/lib/reviewDrafts.ts";
import { threadStatus } from "../src/lib/status.ts";
import { decisions, entryFor, inInbox, inboxLists, rowsOf } from "../src/lib/decisions.ts";

const choices = (...labels) => ({ type: "choices", choices: labels, recommended: 0, details: [] });
const card = (key, ask) => ({ message: `${key}?`, key: `ask:${key}`, ask, answer: null, brief: [], images: [], files: [] });
/** A row holding one finished run that raised `cards`. */
const row = (id, ...cards) => ({
  thread: { root: { id, employeeId: id, kind: { type: "manual" }, state: "succeeded", createdAt: "2026-11-05T01:00:00Z", endedAt: "2026-11-05T01:05:00Z", summary: "", needsYou: [], blocked: [], denials: [], cards }, replies: [], related: [] },
});

test("Later on a set takes the rows of everyone whose question shows in it", () => {
  const set = row("set", card("price", choices("Now", "In May")), card("title", choices("Short", "Long")));
  const same = row("same", card("title", choices("Short", "Long")));
  const other = row("other", card("price", choices("Now", "Never")));
  const [d, ...rest] = decisions([set, same, other]);
  assert.equal(rest.length, 0);
  assert.deepEqual(d.differ.map((c) => c.run.id), ["other"]);
  assert.deepEqual(rowsOf(d), ["set", "same", "other"]);
});

test("a row that also waits on something else stays when a set goes to Later", () => {
  const set = row("set", card("price", choices("Now", "In May")), card("title", choices("Short", "Long")));
  const busy = row("busy", card("price", choices("Now", "Never")));
  busy.thread.replies = [{ ...row("reply", card("refund", choices("Refund", "Keep"))).thread.root, employeeId: "busy" }];
  const [d, own] = decisions([set, busy]);
  assert.equal(own.run.id, "reply");
  assert.deepEqual(rowsOf(d), ["set"]);
});

const placed = (item) => {
  const id = item.thread.root.id;
  const ctx = { marks: { [id]: { seenAt: "2026-11-06T00:00:00Z" } }, since: "", now: 0 };
  return { ...item, status: threadStatus(item.thread, true, ctx) };
};

test("a chat that waits on your reply is listed until you answer, read or not, across a handoff", () => {
  const item = row("plan");
  item.thread.root.kind = { type: "task" };
  item.thread.root.chatPlan = { steps: ["Review"], question: "Which audience?" };
  item.thread.replies.push({ ...row("report").thread.root, kind: { type: "answered" } });
  item.thread.replies.push({ ...row("note").thread.root, kind: { type: "reply" }, prompt: "Shared note (for discussion only)\nPlease double-check." });
  const placedChat = placed(item);
  assert.equal(placedChat.status.unread, false);
  assert.equal(placedChat.status.reason, "Which audience?");
  assert.equal(placedChat.status.inbox, true);
  assert.deepEqual(inInbox([placedChat]).map((d) => [d.type, d.question]), [["chat", "Which audience?"]]);
  const next = { ...row("next").thread.root, kind: { type: "reply" }, state: "running", endedAt: null, summary: null };
  item.thread.replies.push(next);
  assert.deepEqual(inInbox([placed(item)]), [], "it is their turn while they work");
  Object.assign(next, { state: "succeeded", endedAt: next.createdAt, summary: "Updated." });
  assert.equal(chatQuestion([item.thread.root, ...item.thread.replies]), null);
  assert.deepEqual(inInbox([placed(item)]), []);
});

test("a decision and a material update on the same run have independent entries", () => {
  const item = row("release", card("publish", choices("Publish")), card("pilot", { type: "news" }));
  const active = inInbox([placed(item)]);
  const lists = inboxLists(active);
  assert.equal(lists.decisions.length, 1);
  assert.equal(lists.updates.length, 1);
  assert.equal(entryFor(active, item.thread.root, true), lists.updates[0].id);
  item.thread.root.cards[0].discussing = true;
  assert.equal(isChat(item.thread), true);
  const discussed = inboxLists(inInbox([placed(item)]));
  assert.equal(discussed.decisions.length, 1, "talking it over does not take it off the list");
  assert.equal(discussed.updates.length, 1);
  item.thread.root.cards[1].answer = { how: "tapped" };
  assert.equal(inInbox([placed(item)])[0].id, lists.decisions[0].id);
});

test("a card you asked about leaves the list while they answer, and comes back with the answer", () => {
  for (const [name, over, about] of [["asked", {}, true], ["discussed", { discussing: true }, false]]) {
    const item = row("release", { ...card("publish", choices("Publish")), ...over });
    const id = inInbox([placed(item)])[0].id;
    const reply = { ...row("reply").thread.root, kind: { type: "reply" }, aboutCard: about, state: "running", endedAt: null };
    item.thread.replies.push(reply);
    assert.deepEqual(inInbox([placed(item)]), [], name);
    Object.assign(reply, { state: "succeeded", endedAt: reply.createdAt, summary: "It can wait a week." });
    assert.deepEqual(inInbox([placed(item)]).map((d) => d.id), [id], name);
  }
});

test("a decision you reply to in your own words leaves the list while they work, and comes back if they did not take it as an answer", () => {
  const typed = { kind: { type: "reply" }, createdAt: "2026-11-05T01:10:00Z", state: "running", endedAt: null };
  const wrote = { ...typed, kind: { type: "answered" }, steered: true };
  for (const [name, over] of [["a reply", typed], ["a reply still in the queue", { ...typed, state: "queued" }], ["typed into a turn at work", wrote]]) {
    const item = row("archive", card("films", choices("Bin them")), card("backup", choices("Back it up")));
    const [before] = inInbox([placed(item)]);
    assert.deepEqual(before.cards.map((c) => c.card.key), ["ask:films", "ask:backup"], "both decisions are listed");
    const reply = { ...row("next").thread.root, ...over };
    item.thread.replies.push(reply);
    assert.deepEqual(inInbox([placed(item)]), [], name);
    Object.assign(reply, { state: "succeeded", endedAt: reply.createdAt, summary: "Which films do you mean." });
    assert.deepEqual(inInbox([placed(item)]).map((d) => d.id), [before.id], name);
  }
});

test("a decision stays listed while they work on something you did not write, and so does a chore you reply to", () => {
  const on = (ask, over, askedAt) => {
    const item = row("archive", { ...card("films", ask), askedAt });
    item.thread.replies.push({ ...row("next").thread.root, createdAt: "2026-11-05T01:10:00Z", state: "running", endedAt: null, ...over });
    return inInbox([placed(item)]).length;
  };
  assert.equal(on(choices("Bin them"), { kind: { type: "reply" }, omegaWrote: true }), 1, "a check that came due");
  assert.equal(on(choices("Bin them"), { kind: { type: "answered" } }), 1, "a colleague's answer");
  assert.equal(on(choices("Bin them"), { kind: { type: "reply" }, createdAt: "2026-11-05T01:04:00Z" }), 1, "your reply from before they asked");
  assert.equal(on(choices("Bin them"), { kind: { type: "reply" }, createdAt: "2026-11-05T01:04:00Z" }, "2026-11-05T01:03:00Z"), 0, "your reply from after the card went up, as their turn closed");
  assert.equal(on(choices("Bin them"), { kind: { type: "reply" }, createdAt: "2026-11-05T01:04:00Z" }, "2026-11-05T01:04:30Z"), 1, "your reply from before the card went up");
  assert.equal(on({ type: "task", steps: "Unplug the drive." }, { kind: { type: "reply" } }), 1, "only you can do it, so only Done settles it");
});

test("a decision folds on your reply even while the turn that asked it waits to carry on", () => {
  const films = { ...card("films", choices("Bin them")), askedAt: "2026-11-05T01:03:00Z" };
  const asking = { ...row("archive", films).thread.root, state: "queued", endedAt: null };
  const reply = { ...row("next").thread.root, kind: { type: "reply" }, createdAt: "2026-11-05T01:04:00Z", state: "queued", endedAt: null };
  assert.equal(repliedTo([asking, reply], asking, films), true);
  assert.equal(repliedTo([{ ...asking, steered: true }], { ...asking, steered: true }, films), false, "what you typed into it may be from before it asked");
});

test("a chat that ends on a question is one entry with the card you are talking over in it", () => {
  const item = row("release", { ...card("publish", choices("Publish")), discussing: true });
  item.thread.replies.push({ ...row("reply").thread.root, kind: { type: "reply" }, summary: "Two dates work.\nShall I book Monday?" });
  assert.deepEqual(inInbox([placed(item)]).map((d) => [d.type, d.question]), [["chat", "Shall I book Monday?"]]);
});

test("a new draft on a working turn stays out of an existing Inbox entry until the turn completes", () => {
  const item = row("existing", card("status", { type: "news" }));
  const next = row("next", card("delivery", choices("Send"))).thread.root;
  item.thread.replies.push({ ...next, state: "running", endedAt: null });
  const lists = inboxLists(inInbox([placed(item)]));
  assert.equal(lists.decisions.length, 0);
  assert.equal(lists.updates.length, 1);
  item.thread.replies = [next];
  assert.equal(inboxLists(inInbox([placed(item)])).decisions.length, 1);
});

test("the chat link resolves the grouped decision and keeps updates with the same topic separate", () => {
  const a = row("a", card("release", choices("Ship")));
  const b = row("b", card("release", choices("Ship")));
  const news = row("c", card("release", { type: "news" }));
  const items = inInbox([a, b, news].map(placed));
  assert.equal(items.length, 2);
  assert.equal(entryFor(items, a.thread.root, false), entryFor(items, b.thread.root, false));
  assert.equal(inboxLists(items).updates.length, 1);
});

test("discussion can include current comments without sharing ticks or carrying them into a revision", (t) => {
  const values = new Map();
  globalThis.window = { localStorage: { getItem: (k) => values.get(k), setItem: (k, v) => values.set(k, v) } };
  t.after(() => { delete globalThis.window; });
  const list = card("release", { type: "items", items: [{ id: "Pilot" }, { id: "Public" }] });
  const run = row("original", list).thread.root;
  saveReview(run.id, 0, { ticks: { Public: true }, notes: { Pilot: " Check the title. ", Removed: "Outdated" } });
  assert.equal(reviewNotes([run]), "Pilot · Check the title.");
  assert.deepEqual(reviewDraft(run.id, 0).ticks, { Public: true });
  assert.deepEqual(reviewDraft("revised", 0), {});
  list.answer = { how: "replaced" };
  assert.equal(reviewNotes([run]), "");
  saveReview(run.id, 0, null);
  assert.deepEqual(reviewDraft(run.id, 0), {});
});
