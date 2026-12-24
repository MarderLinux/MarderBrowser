import assert from "node:assert/strict";
import { once } from "node:events";
import { readdir, mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { test } from "node:test";
import { launch } from "../ai/mcp/browser.mjs";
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
  const browser = await launch(binary, scratch, () => {}, { test: true });
  t.after(browser.stop);
  const { send } = browser;
  const context = (await send("browsingContext.getTree")).contexts[0].context;
  const navigate = () => send("browsingContext.navigate", { context, url: origin, wait: "complete" });
  await navigate();
  let grant = false;
  let approve = async () => false;
  const call = controller(send, {
    allowed: value => grant && value === origin,
    approve: request => approve(request),
  });
  const result = async (name, args) => JSON.parse((await call(name, args)).content[0].text);
  assert.deepEqual(await result("tabs", {}), []);
  await assert.rejects(call("read", { tab: context }));
  grant = true;
  const [{ tab }] = await result("tabs", {});
  assert.equal(tab, context);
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
  await browser.stop();
  assert.deepEqual(await readdir(scratch), []);
});
