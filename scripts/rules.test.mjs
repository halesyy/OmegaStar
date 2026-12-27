import assert from "node:assert/strict";
import test from "node:test";
import { ruleWords } from "../src/lib/rules.ts";

test("a rule for one file, skill or site says it covers no other", () => {
  assert.equal(ruleWords("Edit(//Users/me/plan (2).md)"), "Reading, changing or deleting this file, and no other");
  assert.equal(ruleWords("Read(//c/notes/plan.md)"), "Reading this file, and no other");
  assert.equal(ruleWords("Read(//c/notes/**)"), "Reading every file in this folder");
  assert.equal(ruleWords("Skill(plant-beds)"), "Using this skill, and no other");
  assert.equal(ruleWords("WebFetch(domain:example.com)"), "Opening any page on example.com");
});

test("a rule for a whole tool says how far it reaches", () => {
  for (const tool of ["Write", "Edit", "NotebookEdit"]) assert.equal(ruleWords(tool), "Changing any file on this computer");
  assert.equal(ruleWords("Read"), "Reading any file on this computer");
  assert.equal(ruleWords("Skill"), "Using any skill");
  assert.equal(ruleWords("WebFetch"), "Opening any page on the web");
  assert.equal(ruleWords("mcp__newsletter__create_campaign"), "Any use of this tool");
  assert.equal(ruleWords("mcp__claude_ai_Microsoft_365__*"), "Using every Microsoft 365 tool");
});

test("a rule for commands says it gives your own access to the computer", () => {
  assert.equal(ruleWords("Bash(npm:*)"), "Any command that starts with npm, with the same access to this computer as you");
  assert.equal(ruleWords("Bash((cd:*)"), "Any command that starts with (cd, with the same access to this computer as you");
  assert.equal(ruleWords("Bash"), "Any command, with the same access to this computer as you");
});
