import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = await readFile(new URL("../settings/bau-addon/background.js", import.meta.url), "utf8");

test("Bau launches only after a click and reports host failures", async () => {
  let click;
  let calls = 0;
  let fail = false;
  let badge;
  const browser = {
    action: {
      onClicked: { addListener: fn => { click = fn; } },
      setBadgeText: async value => { badge = value.text; },
      setTitle: async () => {},
    },
    runtime: { sendNativeMessage: async (name, message) => {
      calls++;
      assert.equal(name, "org.marderbrowser.bau");
      assert.equal(message.action, "open");
      if (fail) throw new Error("Unavailable");
      return { ok: true };
    } },
  };
  runInNewContext(source, { browser });
  assert.equal(calls, 0);
  await click();
  assert.equal(calls, 1);
  assert.equal(badge, "");
  fail = true;
  await click();
  assert.equal(badge, "!");
});
