import assert from "node:assert/strict";
import test from "node:test";
import { isLocal, linkPath } from "../src/lib/localPath.ts";

test("a path on another computer is never a local one", () => {
  for (const path of ["//host/share/a.png", String.raw`/\host\share\a.png`, String.raw`\\host\share\a.png`, "~//host/share/a.png", String.raw`~/\\host\share\a.png`]) {
    assert.equal(isLocal(path), false, path);
  }
  for (const path of ["/Users/me/a.png", "~/a.png", "C:/a.png", String.raw`C:\a.png`, String.raw`C:\\a.png`]) {
    assert.equal(isLocal(path), true, path);
  }
});

test("a link leads to a local path only after its spaces and slashes are decoded", () => {
  assert.equal(linkPath("/Users/me/Application%20Support/a.md"), "/Users/me/Application Support/a.md");
  assert.equal(linkPath("file:///Users/me/a.md"), "/Users/me/a.md");
  assert.equal(linkPath("file:///C:/notes.md"), "C:/notes.md");
  for (const href of ["https://example.com/a.md", "file://host/share/a.md", "file:////host/share/a.md", "//host/share/a.md", "/%2Fhost/share/a.md", "~/%5C%5Chost/a.md", "%2F%2Fhost/share/a.md"]) {
    assert.equal(linkPath(href), null, href);
  }
});
