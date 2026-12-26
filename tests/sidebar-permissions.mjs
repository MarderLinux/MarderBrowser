import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { destination, grantPattern, hostPattern } from "../ai/sidebar/request.mjs";

const script = (await readFile(new URL("../ai/sidebar/sidebar.js", import.meta.url), "utf8"))
  .replace(/^import .*;\r?$/gm, "");

function fixture(configs = []) {
  const nodes = new Map(), removed = [];
  let activated, updated, reply, permissionRequest, storageChanged;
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
    permissions: { request: async () => permissionRequest ? permissionRequest() : true,
      remove: async value => { removed.push(value); } },
    runtime: { sendMessage: async () => reply ? reply() : ({ ...tab, title: "Page", text: "Text" }),
      getURL: value => value },
    storage: { local: { get: async () => ({ providerConfigs: configs }) },
      onChanged: { addListener: fn => { storageChanged = fn; } } },
  };
  runInNewContext(script, { browser, URL, hostPattern, destination, grantPattern,
    preview: options => ({ url: options.endpoint, body: "request", cancel() {} }),
    localize() {}, t: key => key,
    displayError: error => error.message,
    document: { getElementById: node, createElement: () => ({}) } });
  return { node, removed, activate: id => activated({ tabId: id }),
    changeConfigs: values => { configs = values; storageChanged({ providerConfigs: {} }, "local"); },
    update: (...args) => updated(...args), setReply: fn => { reply = fn; },
    setPermissionRequest: fn => { permissionRequest = fn; },
    capture: () => node("capture").handlers.click(),
    preview: () => node("preview").handlers.click(), discard: () => node("discard").handlers.click() };
}

test("provider changes refresh the open sidebar and disable preview when empty", async () => {
  const first = "https://first.example/v1/chat/completions";
  const second = "https://second.example/v1/chat/completions";
  const f = fixture();
  await new Promise(setImmediate);
  assert.equal(f.node("preview").disabled, true);
  f.changeConfigs([{ endpoint: first, model: "one" }, { endpoint: second, model: "two" }]);
  await new Promise(setImmediate);
  assert.equal(f.node("preview").disabled, false);
  assert.deepEqual(f.node("provider").options.map(option => option.value), [first, second]);
  f.node("provider").value = second;
  f.changeConfigs([{ endpoint: second, model: "updated" }]);
  await new Promise(setImmediate);
  assert.equal(f.node("provider").value, second);
  f.changeConfigs([]);
  await new Promise(setImmediate);
  assert.equal(f.node("preview").disabled, true);
});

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

test("discard releases the provider permission while retaining the page permission", async () => {
  const endpoint = "https://provider.example/v1/chat/completions";
  const f = fixture([{ endpoint, model: "test" }]);
  await new Promise(setImmediate);
  await f.capture();
  f.node("provider").value = endpoint;
  await f.preview();
  f.discard();
  assert.deepEqual(f.removed.map(item => item.origins[0]), ["https://provider.example/*"]);
  f.activate(2);
  assert.equal(f.removed[1].origins[0], "https://example.org/*");
});

test("a provider on the page host retains the page permission until cleared", async () => {
  const endpoint = "https://example.org/v1/chat/completions";
  const f = fixture([{ endpoint, model: "test" }]);
  await new Promise(setImmediate);
  await f.capture();
  f.node("provider").value = endpoint;
  await f.preview();
  f.discard();
  assert.equal(f.removed.length, 0);
  f.activate(2);
  assert.equal(f.removed[0].origins[0], "https://example.org/*");
});

test("failed and cancelled previews release the provider permission", async () => {
  const endpoint = "https://provider.example/v1/chat/completions";
  const f = fixture();
  await new Promise(setImmediate);
  await f.capture();
  f.node("provider").value = endpoint;
  await f.preview();
  assert.equal(f.removed[0].origins[0], "https://provider.example/*");
  let grant;
  f.setPermissionRequest(() => new Promise(resolve => { grant = resolve; }));
  const pending = f.preview();
  f.discard();
  grant(true);
  await pending;
  assert.equal(f.removed[1].origins[0], "https://provider.example/*");
  assert.equal(f.node("review").hidden, true);
});
