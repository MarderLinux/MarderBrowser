import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = await readFile(new URL("../settings/bau-addon/background.js", import.meta.url), "utf8");
const manifest = JSON.parse(await readFile(new URL("../settings/bau-addon/manifest.json", import.meta.url), "utf8"));

test("Bau action labels are available in German and English", async () => {
  assert.equal(manifest.default_locale, "en");
  for (const language of ["de", "en"]) {
    const messages = JSON.parse(await readFile(
      new URL(`../settings/bau-addon/_locales/${language}/messages.json`, import.meta.url), "utf8"));
    for (const key of ["description", "open", "failed"]) assert.ok(messages[key]?.message);
  }
});

test("Bau launches only after a click and reports host failures", async () => {
  let click;
  let calls = 0;
  let fail = false;
  let badge;
  let title;
  const browser = {
    i18n: { getMessage: key => key },
    action: {
      onClicked: { addListener: fn => { click = fn; } },
      setBadgeText: async value => { badge = value.text; },
      setTitle: async value => { title = value.title; },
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
  assert.equal(title, "open");
  fail = true;
  await click();
  assert.equal(badge, "!");
  assert.equal(title, "failed");
});
