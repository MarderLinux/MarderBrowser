import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { hostPattern } from "../ai/sidebar/request.mjs";

const script = (await readFile(new URL("../ai/sidebar/sidebar.js", import.meta.url), "utf8"))
  .replace(/^import .*;\r?$/gm, "");

function fixture() {
  const nodes = new Map(), removed = [];
  let activated, updated, reply;
  let tab = { id: 1, url: "https://example.org/page" };
  function node(id) {
    if (!nodes.has(id)) nodes.set(id, {
      dataset: {}, value: id === "task" ? "summarize" : "", options: [], handlers: {},
      addEventListener(event, fn) { this.handlers[event] = fn; },
      replaceChildren() { this.options = []; },
      append(item) { this.options.push(item); },
      parentElement: { before() {} },
    });
    return nodes.get(id);
  }
  const browser = {
    tabs: { query: async () => [tab], onActivated: { addListener: fn => { activated = fn; } },
      onUpdated: { addListener: fn => { updated = fn; } } },
    permissions: { request: async () => true, remove: async value => { removed.push(value); } },
    runtime: { sendMessage: async () => reply ? reply() : ({ ...tab, title: "Page", text: "Text" }),
      getURL: value => value },
    storage: { local: { get: async () => ({}) } },
  };
  runInNewContext(script, { browser, URL, hostPattern, localize() {}, t: key => key,
    displayError: error => error.message,
    document: { getElementById: node, createElement: node } });
  return { node, removed, activate: id => activated({ tabId: id }),
    update: (...args) => updated(...args), setReply: fn => { reply = fn; },
    capture: () => node("capture").handlers.click() };
}

test("switching tabs clears the page and releases its permission", async () => {
  const f = fixture();
  await new Promise(setImmediate);
  await f.capture();
  assert.equal(f.node("source").dataset.origin, "https://example.org");
  f.node("reply").textContent = "Previous reply";
  f.activate(2);
  assert.equal(f.node("source").dataset.origin, undefined);
  assert.equal(f.node("reply").textContent, "");
  assert.equal(f.node("reply").hidden, true);
  assert.equal(f.removed[0].origins[0], "https://example.org/*");
});

test("failed and stale captures release the requested permission", async () => {
  const f = fixture();
  await new Promise(setImmediate);
  f.setReply(() => ({ error: "changed" }));
  await f.capture();
  assert.equal(f.removed[0].origins[0], "https://example.org/*");
  assert.equal(f.node("source").dataset.origin, undefined);
  let finish;
  f.setReply(() => new Promise(resolve => { finish = resolve; }));
  const pending = f.capture();
  await new Promise(setImmediate);
  f.activate(2);
  finish({ url: "https://example.org/page", text: "Text" });
  await pending;
  assert.equal(f.node("source").dataset.origin, undefined);
  assert.equal(f.removed.length, 2);
});
