import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const defaults = {
  "signon.rememberSignons": false,
  "signon.autofillForms": false,
  "extensions.formautofill.addresses.enabled": false,
  "extensions.formautofill.creditCards.enabled": false,
  "browser.formfill.enable": false,
  "browser.sessionstore.resume_from_crash": false,
  "browser.shell.checkDefaultBrowser": false,
  "browser.aboutwelcome.enabled": false,
  "browser.startup.page": 0,
  "browser.startup.homepage": "about:blank",
  "browser.download.useDownloadDir": false,
  "identity.fxaccounts.enabled": false,
  "permissions.default.geo": 2,
  "permissions.default.camera": 2,
  "permissions.default.microphone": 2,
  "permissions.default.desktop-notification": 2,
};

async function endpoint(profile, child) {
  const file = join(profile, "WebDriverBiDiServer.json");
  for (let attempt = 0; attempt < 300; attempt++) {
    if (child.exitCode !== null || child.signalCode) throw new Error("Browser exited");
    try {
      const { ws_port: port } = JSON.parse(await readFile(file, "utf8"));
      if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("Invalid port");
      return "ws://127.0.0.1:" + port + "/session";
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      await delay(100);
    }
  }
  throw new Error("Browser startup timed out");
}

function connect(socket, stop) {
  let sequence = 0;
  const pending = new Map();
  socket.addEventListener("message", event => {
    const message = JSON.parse(event.data);
    const task = pending.get(message.id);
    if (!task) return;
    if (message.type === "success") task.resolve(message.result);
    else task.reject(new Error("Browser command failed: " + task.method));
  });
  socket.addEventListener("close", () => {
    for (const task of pending.values()) task.reject(new Error("Browser closed"));
    stop();
  });
  return async function send(method, params = {}) {
    const id = ++sequence;
    const task = Promise.withResolvers();
    pending.set(id, { ...task, method });
    const timer = setTimeout(() => {
      task.reject(new Error("Browser timed out"));
      stop();
    }, 15000);
    try {
      socket.send(JSON.stringify({ id, method, params }));
      return await task.promise;
    } finally {
      clearTimeout(timer);
      pending.delete(id);
    }
  };
}

export async function launch(binary, work, onExit, { test = false } = {}) {
  const profile = await mkdtemp(join(resolve(work), "marder-agent-"));
  let child;
  let socket;
  let closing;
  const close = async () => {
    socket?.close();
    if (child?.pid && child.exitCode === null && !child.signalCode) {
      const exited = once(child, "exit");
      child.kill();
      await exited;
    }
    await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  };
  const stop = () => closing ??= close();
  try {
    const prefs = { ...defaults };
    const args = ["-no-remote", "-profile", profile, "--remote-debugging-port", "0"];
    if (test) {
      args.push("-headless");
      Object.assign(prefs, {
        "network.proxy.type": 1,
        "network.proxy.http": "127.0.0.1",
        "network.proxy.http_port": 1,
        "network.proxy.ssl": "127.0.0.1",
        "network.proxy.ssl_port": 1,
        "network.proxy.no_proxies_on": "127.0.0.1",
      });
    }
    const lines = Object.entries(prefs).map(([name, value]) =>
      "user_pref(" + JSON.stringify(name) + ", " + JSON.stringify(value) + ");");
    await writeFile(join(profile, "user.js"), lines.join("\n"), { flag: "wx" });
    child = spawn(resolve(binary), args, {
      stdio: "ignore", windowsHide: true,
      env: { ...process.env, MOZ_CRASHREPORTER_DISABLE: "1" },
    });
    await once(child, "spawn");
    child.once("exit", onExit);
    socket = new WebSocket(await endpoint(profile, child));
    await once(socket, "open", { signal: AbortSignal.timeout(10000) });
    const send = connect(socket, onExit);
    await send("session.new", { capabilities: {} });
    return { send, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}
