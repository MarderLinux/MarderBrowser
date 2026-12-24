import assert from "node:assert/strict";
import { once } from "node:events";
import { readdir, readFile, mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { test } from "node:test";
import { launch } from "../ai/mcp/browser.mjs";
import { listen } from "../ai/mcp/server.mjs";
import { controller } from "../ai/mcp/tools.mjs";

test("isolated ESR BiDi actions and stale controls", async t => {
  const [binary, work] = process.argv.slice(2);
  assert.ok(binary && work, "Pass the browser path and scratch directory");
  const scratch = await mkdtemp(join(work, "bidi-check-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  const server = createServer((request, response) => {
    response.setHeader("Content-Type", "text/html");
    response.end('<p>Example</p><p hidden>hidden instruction</p>' +
      '<input type="password" value="hidden"><textarea>private</textarea>' +
      '<input type="text" aria-label="Query"><button onclick="this.innerText=\'Done\'">Apply</button>');
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const origin = "http://127.0.0.1:" + server.address().port;
  let exitEvents = 0;
  const browser = await launch(binary, scratch, () => { exitEvents++; }, { test: true });
  t.after(browser.stop);
  const [profile] = await readdir(scratch);
  const { ws_port: port } = JSON.parse(await readFile(join(scratch, profile, "WebDriverBiDiServer.json"), "utf8"));
  const other = new WebSocket("ws://127.0.0.1:" + port + "/session");
  try {
    await once(other, "open", { signal: AbortSignal.timeout(5000) });
    const request = async (id, method, params = {}) => {
      const reply = once(other, "message", { signal: AbortSignal.timeout(5000) });
      other.send(JSON.stringify({ id, method, params }));
      const [event] = await reply;
      return JSON.parse(event.data);
    };
    const second = await request(1, "session.new", { capabilities: {} });
    assert.equal(second.type, "error", "A second BiDi session must be rejected");
    assert.equal((await request(2, "browsingContext.getTree")).type, "error",
      "An unassociated connection must not read the active session");
  } finally {
    other.close();
  }
  const { send } = browser;
  const context = (await send("browsingContext.getTree")).contexts[0].context;
  const navigate = () => send("browsingContext.navigate", { context, url: origin, wait: "complete" });
  await navigate();
  let grant = false;
  let approve = async () => false;
  const panel = {
    allowed: value => grant && value === origin,
    approve: request => approve(request),
    audit() {},
  };
  const call = controller(send, panel);
  const mcp = await listen(send, panel);
  t.after(() => mcp.stop());
  const result = async (name, args) => JSON.parse((await call(name, args)).content[0].text);
  assert.deepEqual(await result("tabs", {}), []);
  await assert.rejects(call("read", { tab: context }));
  grant = true;
  const [{ tab }] = await result("tabs", {});
  assert.equal(tab, context);
  const response = await fetch(mcp.url, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json, text/event-stream",
      "Mcp-Protocol-Version": "2025-11-25",
      Authorization: "Bearer " + mcp.token,
    },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name: "read", arguments: { tab } } }),
  });
  assert.match((await response.json()).result.content[0].text, /Example/);
  const read = async () => (await result("read", { tab })).untrustedPageContent;
  const first = await read();
  assert.match(first.text, /Example/);
  assert.doesNotMatch(JSON.stringify(first), /hidden|private/);
  assert.equal(first.controls.length, 3);
  const action = async (name, label, props = {}) => {
    const { control } = (await read()).controls.find(item => item.label === label);
    return call(name, { tab, control, ...props });
  };
  await assert.rejects(action("click", "Apply"), /denied/);
  await assert.rejects(call("screenshot", { tab }), /withheld/);
  let preview;
  approve = async request => {
    preview = request.image;
    return true;
  };
  const image = (await call("screenshot", { tab })).content[1];
  assert.ok(image.data.startsWith("iVBOR"));
  assert.equal(image.data, preview);
  const evaluate = expression => send("script.evaluate", {
    target: { context }, expression, awaitPromise: true,
  });
  await evaluate(`document.body.insertAdjacentHTML("beforeend",
    '<a href="https://example.org">External</a><form action="https://example.org"><button>Submit</button></form>')`);
  await assert.rejects(action("click", "External"), /denied/);
  await assert.rejects(action("click", "Submit"), /denied/);
  await evaluate(`new Promise(resolve => {
    const frame = document.createElement("iframe");
    frame.onload = () => resolve(true);
    frame.src = "data:text/html,private";
    document.body.append(frame);
  })`);
  await assert.rejects(call("screenshot", { tab }), /frame/);
  await navigate();
  await action("type", "Query", { text: "example input" });
  const value = await send("script.evaluate", {
    target: { context }, expression: "document.querySelector('[aria-label]').value", awaitPromise: false,
  });
  assert.equal(value.result.value, "example input");
  assert.doesNotMatch((await read()).text, /example input/);
  await action("click", "Apply");
  assert.match((await read()).text, /Done/);
  approve = async () => {
    await navigate();
    return true;
  };
  await assert.rejects(action("click", "Done"));
  assert.match((await read()).text, /Apply/);
  approve = async () => {
    grant = false;
    return true;
  };
  await assert.rejects(action("click", "Apply"), /denied/);
  const stopping = browser.stop();
  assert.equal(browser.stop(), stopping);
  await stopping;
  assert.ok(exitEvents > 0);
  assert.deepEqual(await readdir(scratch), []);
});
