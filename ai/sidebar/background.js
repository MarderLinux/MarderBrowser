function capturePage() {
  const body = document.body?.cloneNode(true);
  if (!body) return null;
  body.querySelectorAll('script,style,noscript,svg,[hidden],[aria-hidden="true"],input,textarea,select,iframe,canvas,video,audio,form,button,[contenteditable]').forEach(node => node.remove());
  const text = body.textContent.replace(/\s+/g, " ").trim().slice(0, 40000);
  return { url: location.href, title: document.title.slice(0, 240), text };
}

browser.runtime.onMessage.addListener(async (message, sender) => {
  if (sender.id !== browser.runtime.id || !sender.url?.startsWith(browser.runtime.getURL("")) ||
      message.kind !== "capture" || !Number.isInteger(message.tabId)) {
    return { error: "The sidebar is unavailable." };
  }
  const tab = await browser.tabs.get(message.tabId);
  if (!tab.active || !/^https?:/.test(tab.url) || new URL(tab.url).origin !== message.pageOrigin) {
    return { error: "The active page changed." };
  }
  const url = new URL(tab.url);
  const permission = { origins: [url.protocol + "//" + url.hostname + "/*"] };
  if (!await browser.permissions.contains(permission)) {
    return { error: "Page reading has not been allowed." };
  }
  const [result] = await browser.scripting.executeScript({
    target: { tabId: tab.id, frameIds: [0] },
    func: capturePage,
  });
  const page = result?.result;
  if (!page || page.url !== tab.url || new URL(page.url).origin !== message.pageOrigin) {
    return { error: "The page changed. Try again." };
  }
  const current = await browser.tabs.get(tab.id);
  if (!current.active || current.url !== page.url) return { error: "The active page changed." };
  return page;
});
