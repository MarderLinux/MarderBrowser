function capturePage() {
  const body = document.body;
  if (!body) return null;
  const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  const lines = [];
  let length = 0;
  let visited = 0;
  while (length < 40000 && visited++ < 20000 && walker.nextNode()) {
    const parent = walker.currentNode.parentElement;
    if (!parent || parent.closest('script,style,noscript,svg,[hidden],[aria-hidden="true"],input,textarea,select,iframe,canvas,video,audio,form,button,[contenteditable]') ||
        !parent.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const line = walker.currentNode.data.replace(/\s+/g, " ").trim().slice(0, 40000 - length);
    if (line) {
      lines.push(line);
      length += line.length + 1;
    }
  }
  const text = lines.join(" ").slice(0, 40000);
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
