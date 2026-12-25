const host = "org.marderbrowser.downloads";
const drafts = new Map();
let activeId;
let activeTab;
let defaultDirectory = "";
let port;
let pending = [];

function native(action, fields = {}) {
  if (!port) {
    port = browser.runtime.connectNative(host);
    port.onMessage.addListener(message => pending.shift()?.resolve(message));
    port.onDisconnect.addListener(() => {
      port = undefined;
      for (const request of pending.splice(0)) request.reject(new Error("Local helper disconnected."));
    });
  }
  return new Promise((resolve, reject) => {
    pending.push({ resolve, reject });
    try {
      port.postMessage({ action, ...fields });
    } catch (error) {
      pending.pop();
      reject(error);
    }
  });
}

function address(value) {
  const url = new URL(value);
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) {
    throw new Error("Use an HTTP or HTTPS address without credentials.");
  }
  url.hash = "";
  return url.href;
}

function suggestedName(value) {
  try {
    const name = decodeURIComponent(new URL(value).pathname.split("/").pop());
    if (name && name.length <= 180 && !/[<>:"/\\|?*\x00-\x1f]/.test(name) &&
        !/[. ]$/.test(name) && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(name)) return name;
  } catch { /* Use the safe default. */ }
  return "download";
}

browser.runtime.sendNativeMessage(host, { action: "probe" }).then(result => {
  defaultDirectory = result.directory || "";
  if (result.available) {
    browser.menus.create({
      id: "marder-fast", title: text("fast"), contexts: ["link"],
      targetUrlPatterns: ["http://*/*", "https://*/*"],
    });
    browser.menus.create({ id: "marder-active", title: text("active"), contexts: ["tools_menu"], visible: false });
  }
}).catch(() => {});

browser.menus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "marder-active" && activeId) {
    const page = await browser.tabs.create({ url: browser.runtime.getURL("download.html") + "#" + activeId });
    activeTab = page.id;
    return;
  }
  if (info.menuItemId !== "marder-fast" || tab?.incognito) return;
  try {
    const url = address(info.linkUrl);
    const id = crypto.randomUUID();
    drafts.set(id, { url, name: suggestedName(url), sourceTab: tab?.id });
    const page = await browser.tabs.create({ url: browser.runtime.getURL("download.html") + "#" + id });
    drafts.get(id).tab = page.id;
  } catch { /* Invalid links are left to the browser. */ }
});

browser.tabs.onRemoved.addListener(async tab => {
  for (const [id, draft] of drafts) {
    if (draft.tab !== tab || id === activeId) continue;
    drafts.delete(id);
  }
  if (tab === activeTab && activeId) {
    activeTab = undefined;
    try { await native("pause"); } catch { /* The job may already have stopped. */ }
  }
});

browser.runtime.onMessage.addListener(async (message, sender) => {
  if (sender.id !== browser.runtime.id || !sender.url?.startsWith(browser.runtime.getURL("download.html"))) {
    throw new Error("Invalid sender.");
  }
  if (message.action === "draft") {
    const draft = drafts.get(message.id);
    if (!draft) throw new Error("This download request has expired.");
    return { ...draft, directory: defaultDirectory };
  }
  if (message.action === "start") {
    const draft = drafts.get(message.id);
    if (!draft || (activeId && activeId !== message.id)) throw new Error("Another download is active.");
    const result = await native("start", {
      url: draft.url, name: message.name, directory: message.directory, cookies: message.cookies,
      recover: message.recover === true,
    });
    if (!result.error) {
      activeId = message.id;
      activeTab = sender.tab?.id;
      browser.menus.update("marder-active", { visible: true });
    }
    return result;
  }
  if (["status", "pause", "resume", "cancel"].includes(message.action)) {
    if (message.id !== activeId) throw new Error("Download unavailable.");
    const result = await native(message.action);
    if (["complete", "cancelled"].includes(result.state)) {
      drafts.delete(activeId);
      activeId = activeTab = undefined;
      browser.menus.update("marder-active", { visible: false });
    }
    return result;
  }
  if (message.action === "normal") {
    const draft = drafts.get(message.id);
    if (!draft) throw new Error("This download request has expired.");
    if (message.id === activeId) {
      const state = await native("status");
      if (state.state !== "failed") throw new Error("Stop the active download first.");
      await native("cancel");
      activeId = activeTab = undefined;
      browser.menus.update("marder-active", { visible: false });
    }
    await browser.downloads.download({ url: draft.url, saveAs: true });
    drafts.delete(message.id);
    return { state: "browser" };
  }
  throw new Error("Invalid action.");
});
