import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { site } from "./tools.mjs";

export async function openPanel(onStop) {
  const script = fileURLToPath(new URL("./panel.py", import.meta.url));
  const child = spawn(process.platform === "win32" ? "python" : "python3", ["-I", "-B", script], {
    stdio: ["pipe", "pipe", "ignore"], windowsHide: true,
  });
  const allowed = new Set();
  const ready = Promise.withResolvers();
  let stopped = false;
  let pending;
  function show(message) {
    if (!stopped) child.stdin.write(JSON.stringify(message) + "\n");
  }
  function finish(ok) {
    if (!pending) return;
    clearTimeout(pending.timer);
    pending.resolve(ok);
    pending = undefined;
    show({ event: "clear" });
  }
  function stop() {
    if (stopped) return;
    stopped = true;
    allowed.clear();
    finish(false);
    child.stdin.end();
    ready.reject(new Error("Panel closed"));
    onStop();
  }
  child.once("error", stop);
  child.once("exit", stop);
  child.stdin.on("error", stop);
  const lines = createInterface({ input: child.stdout });
  lines.on("line", line => {
    if (stopped) return;
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return stop();
    }
    switch (message.event) {
      case "ready":
        ready.resolve();
        break;
      case "grant": {
        const origin = site(message.origin);
        if (!origin || origin !== message.origin) {
          show({ event: "invalid" });
          break;
        }
        allowed.add(origin);
        show({ event: "sites", sites: [...allowed] });
        break;
      }
      case "revoke":
        allowed.delete(message.origin);
        finish(false);
        show({ event: "sites", sites: [...allowed] });
        break;
      case "decision":
        if (pending && message.id === pending.id) finish(message.allow === true);
        break;
      case "stop":
        stop();
        break;
    }
  });
  const timer = setTimeout(stop, 15000);
  try {
    await ready.promise;
  } finally {
    clearTimeout(timer);
  }
  return {
    start: ({ url, token }) => show({ event: "start", url, token }),
    allowed: origin => !stopped && allowed.has(origin),
    approve(action, signal) {
      if (stopped || pending || signal?.aborted || !allowed.has(action.origin)) return false;
      const id = randomUUID();
      return new Promise(resolve => {
        pending = { id, resolve, timer: setTimeout(() => finish(false), 60000) };
        signal?.addEventListener("abort", () => {
          if (pending?.id === id) finish(false);
        }, { once: true });
        show({ event: "approve", id, ...action });
      });
    },
    audit: (name, status) => show({ event: "audit", name, status }),
    stop,
  };
}
