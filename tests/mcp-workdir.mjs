import assert from "node:assert/strict";
import { test } from "node:test";
import { validateWorkDirectory } from "../ai/mcp/browser.mjs";

test("work directory must be a private directory on systems with user IDs", () => {
  const directory = { isDirectory: () => true, uid: 42, mode: 0o40700 };
  assert.doesNotThrow(() => validateWorkDirectory(directory, 42));
  assert.throws(() => validateWorkDirectory({ ...directory, mode: 0o40755 }, 42));
  assert.throws(() => validateWorkDirectory(directory, 43));
  assert.throws(() => validateWorkDirectory({ ...directory, isDirectory: () => false }, 42));
  assert.doesNotThrow(() => validateWorkDirectory(directory, undefined));
});
