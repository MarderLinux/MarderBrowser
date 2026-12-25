import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const sources = await Promise.all(["strings.js", "background.js"].map(file =>
  readFile(new URL("../downloads/extension/" + file, import.meta.url), "utf8")));
const cookieSource = await readFile(new URL("../downloads/extension/cookies.js", import.meta.url), "utf8");

test("cookies are requested only on demand and restricted to the source tab", async () => {
  const calls = [];
  const browser = {
    permissions: {
      request: async value => { calls.push(["request", value]); return true; },
      remove: async value => { calls.push(["remove", value]); },
    },
    cookies: {
      getAllCookieStores: async () => [{ id: "other", tabIds: [1] }, { id: "source", tabIds: [2] }],
      getAll: async value => { calls.push(["cookies", value]); return [{ name: "a", value: "b", path: "/" }]; },
    },
  };
  const select = runInNewContext(cookieSource + "; selectedCookies", { browser, URL });
  assert.equal(calls.length, 0);
  const result = await select({ url: "https://example.org:8443/file", sourceTab: 2 });
  assert.deepEqual(JSON.parse(JSON.stringify(result)), [{ name: "a", value: "b" }]);
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [
    ["request", { permissions: ["cookies"], origins: ["https://example.org/*"] }],
    ["cookies", { url: "https://example.org:8443/file", storeId: "source" }],
    ["remove", { permissions: ["cookies"], origins: ["https://example.org/*"] }],
  ]);
  calls.length = 0;
  await assert.rejects(select({ url: "https://example.org/file", sourceTab: 99 }));
  assert.deepEqual(calls.map(item => item[0]), ["request", "remove"]);
});

function fixture(available) {
  const menus = [], calls = [], pages = [];
  let clicked, message, receive;
  const browser = {
    i18n: { getUILanguage: () => "de" },
    runtime: {
      id: "downloads", getURL: name => "moz-extension://downloads/" + name,
      sendNativeMessage: async () => ({ available, directory: "/downloads" }),
      onMessage: { addListener: fn => { message = fn; } },
      connectNative: () => ({
        onMessage: { addListener: fn => { receive = fn; } },
        onDisconnect: { addListener() {} },
        postMessage: value => {
          calls.push(value);
          queueMicrotask(() => receive({ state: "running", percent: 0 }));
        },
      }),
    },
    menus: { create: item => menus.push(item), update() {},
      onClicked: { addListener: fn => { clicked = fn; } } },
    tabs: { create: async item => { pages.push(item); return { id: 1 }; },
      onRemoved: { addListener() {} } },
    downloads: { download: async () => { throw new Error("Unexpected download"); } },
  };
  const context = { browser, URL, crypto: { randomUUID }, queueMicrotask };
  for (const source of sources) runInNewContext(source, context);
  return { menus, calls, pages, click: (...args) => clicked(...args), send: (...args) => message(...args) };
}

test("the menu is absent without the local helper", async () => {
  const f = fixture(false);
  await Promise.resolve();
  assert.equal(f.menus.length, 0);
});

test("a link opens review before starting a local download", async () => {
  const f = fixture(true);
  await Promise.resolve();
  assert.equal(f.menus[0].title, "Schnell laden");
  await f.click({ menuItemId: "marder-fast", linkUrl: "https://example.org/file.bin" }, { incognito: true });
  assert.equal(f.pages.length, 0);
  await f.click({ menuItemId: "marder-fast", linkUrl: "https://example.org/file.bin" }, { incognito: false });
  assert.equal(f.calls.length, 0);
  const id = f.pages[0].url.split("#")[1];
  const sender = { id: "downloads", url: "moz-extension://downloads/download.html", tab: { id: 1 } };
  const draft = await f.send({ action: "draft", id }, sender);
  assert.equal(draft.name, "file.bin");
  assert.equal(draft.directory, "/downloads");
  await assert.rejects(f.send({ action: "start", id }, { id: "other" }));
  await f.send({ action: "start", id, name: "file.bin", directory: "/downloads" }, sender);
  assert.equal(f.calls[0].action, "start");
  assert.equal(f.calls[0].url, "https://example.org/file.bin");
});
