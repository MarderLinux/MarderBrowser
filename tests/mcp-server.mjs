import assert from "node:assert/strict";
import { test } from "node:test";
import { listen } from "../ai/mcp/server.mjs";
import { site } from "../ai/mcp/tools.mjs";

const legacy = "2025-11-25";
const modern = "2026-07-28";

async function post(server, method, params = {}, headers = {}) {
  const id = method.startsWith("notifications/") ? undefined : 1;
  return fetch(server.url, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json, text/event-stream",
      Authorization: "Bearer " + server.token,
      "MCP-Protocol-Version": legacy,
      ...headers,
    },
    body: JSON.stringify({ jsonrpc: "2.0", method, id, params }),
  });
}

test("origin matching excludes embedded credentials and internal pages", () => {
  assert.equal(site("https://example.org:8443/path"), "https://example.org:8443");
  for (const url of ["https://user@example.org", "about:logins", "file:///test", "data:,test"]) {
    assert.equal(site(url), null);
  }
});

test("loopback authentication, versioning and redaction", async t => {
  const events = [];
  const panel = { allowed: () => false, audit: (...entry) => events.push(entry) };
  const send = async () => ({ contexts: [{ context: "private", url: "https://example.org/" }] });
  const first = await listen(send, panel);
  first.stop();
  const server = await listen(send, panel);
  t.after(() => server.stop());
  assert.equal(new URL(server.url).hostname, "127.0.0.1");
  for (const authorization of ["", "Bearer invalid", "Bearer " + first.token]) {
    const response = await post(server, "tools/list", {}, { Authorization: authorization });
    assert.equal(response.status, 401);
  }
  assert.equal((await post(server, "tools/list", {}, { Origin: "https://example.org" })).status, 403);
  const init = await post(server, "initialize", { protocolVersion: legacy });
  assert.equal((await init.json()).result.protocolVersion, legacy);
  const params = { _meta: {
    "io.modelcontextprotocol/protocolVersion": modern,
    "io.modelcontextprotocol/clientInfo": { name: "test", version: "1" },
    "io.modelcontextprotocol/clientCapabilities": {},
  } };
  const headers = { "MCP-Protocol-Version": modern, "Mcp-Method": "server/discover" };
  const discovery = await post(server, "server/discover", params, headers);
  const discovered = (await discovery.json()).result;
  assert.deepEqual(discovered.supportedVersions, [modern, legacy]);
  assert.equal(discovered.resultType, "complete");
  assert.equal(discovered._meta["io.modelcontextprotocol/serverInfo"].name, "marder-browser");
  const invalid = await post(server, "server/discover", {
    _meta: { "io.modelcontextprotocol/protocolVersion": modern },
  }, headers);
  assert.equal(invalid.status, 400);
  assert.equal((await invalid.json()).error.code, -32602);
  const modernList = await post(server, "tools/list", params, { ...headers, "Mcp-Method": "tools/list" });
  assert.equal((await modernList.json()).result.tools.length, 5);
  const modernCall = await post(server, "tools/call", { ...params, name: "tabs" }, {
    ...headers, "Mcp-Method": "tools/call", "Mcp-Name": "tabs",
  });
  assert.equal((await modernCall.json()).result.content[0].text, "[]");
  assert.equal((await post(server, "tools/list", params, headers)).status, 400);
  const tools = await post(server, "tools/list");
  assert.deepEqual((await tools.json()).result.tools.map(tool => tool.name),
    ["tabs", "read", "click", "type", "screenshot"]);
  assert.equal((await post(server, "approve")).status, 404);
  assert.equal((await post(server, "tools/call", { name: "tabs", arguments: { extra: true } })).status, 400);
  const list = await post(server, "tools/call", { name: "tabs" });
  assert.equal((await list.json()).result.content[0].text, "[]");
  const denied = await post(server, "tools/call", {
    name: "type", arguments: { tab: "private", control: "unknown", text: "omitted" },
  });
  const result = await denied.json();
  assert.ok(result.result.isError);
  assert.doesNotMatch(JSON.stringify(result), /omitted|private/);
  assert.deepEqual(events, [["tabs", "completed"], ["tabs", "completed"], ["type", "blocked"]]);
});

test("concurrent actions cannot share an approval", async t => {
  const pending = Promise.withResolvers();
  const started = Promise.withResolvers();
  const server = await listen(() => {
    started.resolve();
    return pending.promise;
  }, { audit() {} });
  t.after(() => server.stop());
  const first = post(server, "tools/call", { name: "tabs" });
  await started.promise;
  try {
    assert.equal((await post(server, "tools/call", { name: "tabs" })).status, 409);
    const cancel = await post(server, "notifications/cancelled", { requestId: 1 });
    assert.equal(cancel.status, 202);
  } finally {
    pending.resolve({ contexts: [] });
  }
  assert.equal((await (await first).json()).result.isError, true);
});
