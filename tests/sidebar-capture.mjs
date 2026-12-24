import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = await readFile(new URL("../ai/sidebar/background.js", import.meta.url), "utf8");

test("capture requires the extension, an active matching tab and host permission", async () => {
  let listener;
  let allowed = true;
  let calls = 0;
  let tab = { id: 7, active: true, url: "http://localhost:9000/page" };
  let resultUrl = tab.url;
  const browser = {
    runtime: { id: "helper", getURL: () => "moz-extension://helper/",
      onMessage: { addListener: fn => { listener = fn; } } },
    tabs: { get: async () => tab },
    permissions: { contains: async value => {
      assert.equal(value.origins[0], "http://localhost/*");
      return allowed;
    } },
    scripting: { executeScript: async value => {
      calls++;
      assert.equal(value.target.tabId, 7);
      return [{ result: { url: resultUrl, title: "Fixture", text: "Page" } }];
    } },
  };
  runInNewContext(source, { browser, URL });
  const message = { kind: "capture", tabId: 7, pageOrigin: "http://localhost:9000" };
  const sender = { id: "helper", url: "moz-extension://helper/sidebar.html" };
  assert.ok((await listener(message, { ...sender, id: "other" })).error);
  assert.ok((await listener({ ...message, pageOrigin: "http://localhost:9001" }, sender)).error);
  allowed = false;
  assert.ok((await listener(message, sender)).error);
  assert.equal(calls, 0);
  allowed = true;
  assert.equal((await listener(message, sender)).text, "Page");
  resultUrl = "http://localhost:9001/other";
  assert.ok((await listener(message, sender)).error);
  tab = { ...tab, active: false };
  assert.ok((await listener(message, sender)).error);
});
