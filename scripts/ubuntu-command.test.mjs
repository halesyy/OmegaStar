import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { ALLOW_UBUNTU } from "../src/lib/claudeCode.ts";

test("the command for Ubuntu copies no rule when its package doesn't install", { skip: process.platform === "win32" }, () => {
  const { stdout } = spawnSync("sh", ["-c", `sudo() { echo "$*"; return 1; }; apt() { sudo apt "$@"; }; ${ALLOW_UBUNTU}`], { encoding: "utf8" });
  assert.deepEqual(stdout.trim().split("\n"), ["apt update", "apt install -y bubblewrap"]);
});
