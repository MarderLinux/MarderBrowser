import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { controller } from "../ai/mcp/tools.mjs";

test("reading bounds inspection of hidden controls and text", async () => {
  let controls = 0;
  let textNodes = 0;
  const element = { isConnected: true, getBoundingClientRect() {
    controls++;
    return { width: 0, height: 0 };
  } };
  const walker = { nextNode() { textNodes++; return true; },
    currentNode: { parentElement: { closest: () => ({}) } } };
  const window = {};
  window.top = window;
  const context = {
    window, location: { origin: "https://example.org", href: "https://example.org/" },
    document: { body: {}, querySelectorAll: () => Array(3000).fill(element),
      createTreeWalker: () => walker },
    NodeFilter: { SHOW_TEXT: 4 },
  };
  async function send(method, params) {
    if (method === "browsingContext.getTree") {
      return { contexts: [{ context: "tab", url: "https://example.org/" }] };
    }
    assert.equal(method, "script.callFunction");
    context.args = params.arguments.map(argument => argument.value);
    const value = runInNewContext(`(${params.functionDeclaration})(...args)`, context);
    return { type: "success", realm: "realm", result: { type: "string", value } };
  }
  const call = controller(send, { allowed: () => true });
  const result = await call("read", { tab: "tab" });
  assert.deepEqual(JSON.parse(result.content[0].text).untrustedPageContent, { text: "", controls: [] });
  assert.equal(controls, 2000);
  assert.equal(textNodes, 20000);
});
