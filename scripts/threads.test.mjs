import assert from "node:assert/strict";
import test from "node:test";
import { activityAt, askedText, asks } from "../src/lib/threads.ts";

// The same cases as the Rust test of `asks_back` in `office/inbox.rs`.
test("a question mark anywhere in your own words asks something, except inside a link", () => {
  const cases = [
    ["What did the last boost get us? I liked it.", true],
    ["Fine by me.\nBut why now? Friday is busy", true],
    ["Really?! Go ahead then.", true],
    ["Go (or is it too soon?).", true],
    ["Is it like https://example.com/a?b=1 or not? Go if so.", true],
    ["Did you mean https://example.com/a?b=1?", true],
    ["Use https://example.com/a?b=1 for it.", false],
    ["Use (www.example.com/a?b=1&c=é), please.", false],
    ["Use example.com/a?b=1", false],
    ["Go ahead.", false],
  ];
  for (const [text, waits] of cases) assert.equal(asks(text), waits, text);
});

test("card questions omit the prompt prefix, including on older multi-card replies", () => {
  const single = 'About your card "Renew?", which stays open until I answer it:\n\nWhen is it due?';
  const older = 'About your cards "Renew?" and "Cancel?", which stay open until I answer them:\n\nWhich matters more?';
  assert.equal(askedText({ prompt: single }), "When is it due?");
  assert.equal(askedText({ prompt: single + "\n\n" + older }), "Which matters more?");
  assert.equal(askedText({ prompt: "Just a question?" }), "Just a question?");
});

const run = (endedAt, cards = []) => ({ createdAt: "2026-03-01T09:00:00Z", endedAt, cards });

test("a line put on an old turn moves its conversation, wherever the turn is", () => {
  const line = { saidAt: "2026-03-04T10:00:00Z" };
  const [old, newer] = ["2026-03-01T09:10:00Z", "2026-03-02T11:00:00Z"];
  assert.equal(activityAt({ root: run(old), replies: [run(newer)], related: [] }), newer);
  assert.equal(activityAt({ root: run(old), replies: [run(newer, [{ saidAt: null }, line])], related: [] }), line.saidAt);
  assert.equal(activityAt({ root: run(old, [line]), replies: [run(newer)], related: [] }), line.saidAt);
});
