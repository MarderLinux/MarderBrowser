import { launch } from "./browser.mjs";
import { openPanel } from "./panel.mjs";
import { listen } from "./server.mjs";

const [binary, work] = process.argv.slice(2);
let browser;
let panel;
let server;
let stopped = false;
const startup = new AbortController();

async function shutdown() {
  stopped = true;
  startup.abort();
  server?.stop();
  panel?.stop();
  try {
    await browser?.stop();
  } catch {
    console.error("Could not remove the temporary browser profile.");
    process.exitCode = 1;
  }
}

process.once("SIGINT", shutdown);
process.once("SIGTERM", shutdown);
if (!binary || !work) {
  console.error("Usage: node main.mjs BROWSER WORK_DIRECTORY");
  process.exitCode = 1;
} else {
  try {
    panel = await openPanel(shutdown);
    if (!stopped) browser = await launch(binary, work, shutdown, { signal: startup.signal });
    if (!stopped) server = await listen(browser.send, panel);
    if (stopped) await shutdown();
    else panel.start(server);
  } catch {
    if (!stopped) {
      console.error("Could not start the control panel or browser.");
      process.exitCode = 1;
    }
    await shutdown();
  }
}
