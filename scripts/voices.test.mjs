import assert from "node:assert/strict";
import { readdirSync, statSync } from "node:fs";
import { afterEach, beforeEach, test } from "node:test";
import { createServer } from "vite";
import { samplePlayer } from "../src/lib/samplePlayer.ts";
import { VOICE_COLUMNS, VOICES, voiceBeside, voiceOf } from "../src/lib/voices.ts";

const samples = new URL("../src/assets/voices/", import.meta.url);
const SAMPLE = "data:audio/mpeg;base64,SUQz";

/** The sounds the page has made, oldest first. */
let players = [];
/** A player as the page has it. */
class Player extends EventTarget {
  playing = false;
  loads = 0;
  constructor(src) { super(); this.src = src; players.push(this); }
  play() { this.playing = true; return this.refuses ? Promise.reject(new Error("no")) : Promise.resolve(); }
  pause() { this.playing = false; }
  removeAttribute() { this.src = null; }
  load() { this.loads += 1; }
}
/** The voice shown as playing, and how often one would not play. */
let now, failures, player;
beforeEach(() => {
  players = [];
  [now, failures] = [null, 0];
  globalThis.Audio = Player;
  player = samplePlayer((id) => { now = id; }, () => { failures += 1; });
});
afterEach(() => { delete globalThis.Audio; });

test("every voice has its own short sample, small enough to come with the app", () => {
  const files = readdirSync(samples);
  assert.deepEqual(files.sort(), VOICES.map((v) => `${v.id}.mp3`).sort());
  const bytes = files.reduce((sum, f) => sum + statSync(new URL(f, samples)).size, 0);
  assert.ok(bytes < 400_000, `${bytes} bytes`);
});

test("the picker shows every voice once, four under each heading", () => {
  const groups = VOICE_COLUMNS.flat();
  assert.deepEqual(groups.map((g) => [g.label, g.voices.length]), [["American women", 4], ["British women", 4], ["American men", 4], ["British men", 4]]);
  assert.deepEqual(groups.flatMap((g) => g.voices.map((v) => v.id)).sort(), VOICES.map((v) => v.id).sort());
});

test("someone with no voice, or one this version does not know, has the default", () => {
  assert.equal(voiceOf(null).name, "Reuben");
  assert.equal(voiceOf("nobody").name, "Reuben");
  assert.equal(voiceOf("maeve").name, "Maeve");
});

test("arrow keys move through the voices and stay inside them", () => {
  const [women, men] = VOICE_COLUMNS.map((groups) => groups.flatMap((g) => g.voices.map((v) => v.id)));
  assert.equal(voiceBeside(women[0], "ArrowDown"), women[1]);
  assert.equal(voiceBeside(women[3], "ArrowDown"), women[4], "from the American voices into the British ones");
  assert.equal(voiceBeside(women[2], "ArrowRight"), men[2]);
  assert.equal(voiceBeside(men[2], "ArrowLeft"), women[2]);
  assert.equal(voiceBeside(women[0], "ArrowUp"), women[0]);
  assert.equal(voiceBeside(men[7], "ArrowDown"), men[7]);
  assert.equal(voiceBeside(men[7], "ArrowRight"), men[7]);
  assert.equal(voiceBeside(men[4], "Home"), men[0]);
  assert.equal(voiceBeside(men[4], "End"), men[7]);
  assert.equal(voiceBeside(men[4], "Enter"), null);
});

test("playing a voice stops the one before it", () => {
  player.play("maeve", SAMPLE);
  player.play("hugh", SAMPLE);
  assert.deepEqual(players.map((p) => p.playing), [false, true]);
  assert.equal(now, "hugh");
  players[0].dispatchEvent(new Event("ended"));
  assert.equal(now, "hugh", "an old sample's end says nothing about the new one");
});

test("a voice that ends or is stopped lets its file go", () => {
  player.play("maeve", SAMPLE);
  players[0].dispatchEvent(new Event("ended"));
  player.play("hugh", SAMPLE);
  player.stop();
  assert.equal(now, null);
  assert.deepEqual(players.map((p) => [p.playing, p.src, p.loads]), [[false, null, 1], [false, null, 1]]);
});

test("a voice that can't be played says so once, and one stopped as it starts says nothing", async () => {
  Player.prototype.refuses = true;
  player.play("maeve", SAMPLE);
  players[0].dispatchEvent(new Event("error"));
  await new Promise(setImmediate);
  assert.deepEqual([now, failures], [null, 1]);
  player.play("hugh", SAMPLE);
  player.stop();
  await new Promise(setImmediate);
  delete Player.prototype.refuses;
  assert.equal(failures, 1);
});

test("choosing a voice saves it, and the next change to them keeps it", async (t) => {
  // The office behind the page: one employee, who is what the last save said.
  let robin = { id: "robin", name: "Robin Vale", hue: 40, voice: null };
  const office = { org: () => ({ employees: [robin] }), update_employee: ({ draft }) => (robin = { id: robin.id, ...draft }) };
  globalThis.window = {
    __TAURI_INTERNALS__: { invoke: async (name, args) => office[name](args) },
    setTimeout: (run, ms) => setTimeout(run, ms).unref(),
  };
  const vite = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", logLevel: "error" });
  t.after(async () => { await vite.close(); delete globalThis.window; });
  const [{ refreshOrg }, { saveDetails }] = await Promise.all([vite.ssrLoadModule("/src/lib/hooks.ts"), vite.ssrLoadModule("/src/components/panel/saveProfile.ts")]);
  refreshOrg();
  await new Promise(setImmediate);
  assert.ok(await saveDetails("robin", { voice: "maeve" }, "Robin sounds like Maeve now"));
  assert.equal(robin.voice, "maeve");
  assert.ok(await saveDetails("robin", { effort: "high" }, "Effort is high now"));
  assert.deepEqual([robin.voice, robin.effort], ["maeve", "high"]);
});
