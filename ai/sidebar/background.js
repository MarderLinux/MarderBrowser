const requested = new Map();

browser.runtime.onMessage.addListener(async (message, sender) => {
  if (sender.id !== browser.runtime.id || !sender.url?.startsWith(browser.runtime.getURL(""))) {
    return { error: "The sidebar is unavailable." };
  }
  const tabId = message.tabId;
  if (!Number.isInteger(tabId) || !["authorize", "revoke", "capture"].includes(message.kind)) {
    return { error: "The active page is unavailable." };
  }
  const current = await browser.tabs.get(tabId);
  if (typeof message.origin !== "string") return { error: "The provider origin is unavailable." };
  if (!current.active || !/^https?:/.test(current.url)) {
    return { error: "Select a regular web page first." };
  }
  if (typeof message.endpoint !== "string" || typeof message.pageOrigin !== "string") {
    return { error: "The provider address or page origin is missing." };
  }
  const provider = new URL(message.endpoint);
  const loopback = ["127.0.0.1", "localhost", "[::1]"].includes(provider.hostname);
  if (provider.origin !== message.origin ||
      (provider.protocol !== "https:" && !(loopback && provider.protocol === "http:"))) {
    return { error: "The provider origin does not match the endpoint." };
  }
  const permission = message.kind === "capture"
    ? { origins: [message.pageOrigin + "/*"] }
    : { origins: [message.origin + "/*"] };
  if (message.kind === "revoke") {
    const granted = await browser.permissions.contains(permission);
    const removed = granted && await browser.permissions.remove(permission);
    for (const [id, value] of requested) {
      if (value.provider === message.origin) requested.delete(id);
    }
    return { revoked: Boolean(removed) };
  }
  if (message.kind === "authorize") {
    if (provider.protocol !== "https:") {
      const settings = await browser.tabs.get(tabId);
      if (!settings.active || settings.url !== current.url) {
        return { allowed: false, error: "The active page changed." };
      }
      for (const [id, value] of requested) {
        if (value.provider === message.origin) requested.delete(id);
      }
      return { allowed: true };
    }
    const allowed = await browser.permissions.request(permission);
    const confirmed = await browser.tabs.get(tabId);
    const unchanged = allowed && confirmed.active && confirmed.url === current.url;
    if (unchanged) {
      for (const [id, value] of requested) {
        if (value.provider === message.origin) requested.delete(id);
      }
    }
    return { allowed: unchanged };
  }
  if (message.kind === "capture") {
    if (!await browser.permissions.contains(permission)) {
      return { error: "Page reading has not been allowed." };
    }
  }
  if (message.kind !== "capture") {
    return { error: "The selected page permission is unavailable." };
  }
  if (new URL(current.url).origin !== message.pageOrigin ||
      current.url !== await browser.tabs.get(tabId).then(tab => tab.url)) {
    return { error: "The active page changed." };
  }
  if (message.kind === "capture") {
    requested.delete(tabId);
    const confirmed = await browser.tabs.get(tabId);
    if (!confirmed.active || confirmed.url !== current.url) {
      return { error: "The active page changed during permission review." };
    }
  }
  const [page] = await browser.tabs.executeScript(tabId, {
    frameId: 0,
    matchAboutBlank: false,
    runAt: "document_idle",
    code: `(() => {
      const clean = node => {
        const copy = node.cloneNode(true);
        const originals = [node, ...node.querySelectorAll("*")];
        const clones = [copy, ...copy.querySelectorAll("*")];
        originals.forEach((element, index) => {
          if (element.matches("input,textarea,select,button,[contenteditable]")) clones[index]?.remove();
          else if (element.matches("[aria-label],[alt],[title]")) {
            clones[index].removeAttribute("aria-label");
            clones[index].removeAttribute("alt");
            clones[index].removeAttribute("title");
          }
        });
        copy.querySelectorAll('script,style,noscript,svg,[hidden],[aria-hidden="true"],input,textarea,select,iframe,canvas,video,audio,form,button').forEach(item => item.remove());
        copy.querySelectorAll('[contenteditable]').forEach(item => item.removeAttribute('contenteditable'));
        return (copy.innerText || copy.textContent || "").replace(/\s+/g, " ").trim().slice(0, 40000);
      };
      const selection = getSelection()?.toString().trim();
      const inputs = [];
      for (const element of document.querySelectorAll('input:not([type="hidden"]),textarea,[contenteditable="true"]')) {
        const type = (element.getAttribute("type") || "text").toLowerCase();
        if (["password", "email", "tel", "number", "date", "time", "month", "week", "datetime-local", "file"].includes(type)) continue;
        if (element.autocomplete && !["off", "on"].includes(element.autocomplete)) continue;
        if (element.matches('[autocomplete="one-time-code"], [data-secret], [name*="password" i], [name*="email" i], [name*="token" i], [name*="account" i], [name*="card" i]')) continue;
        const label = element.getAttribute("aria-label") || element.labels?.[0]?.innerText || element.getAttribute("placeholder") || "Text field";
        inputs.push({label: label.slice(0, 100), kind: "input"});
        if (inputs.length === 30) break;
      }
      return {
        url: location.href,
        title: document.title.slice(0, 240),
        selection: selection ? selection.slice(0, 12000) : "",
        text: clean(document.body),
        inputs,
      };
    })()`,
  });
  if (!page || typeof page.url !== "string") return { error: "Page read failed." };
  const resolved = new URL(page.url);
  if (resolved.origin !== message.pageOrigin || current.url !== page.url) {
    return { error: "The page changed. Try again on the current page." };
  }
  if (!requested.has(tabId) || requested.get(tabId).url !== page.url ||
      requested.get(tabId).provider !== message.origin) {
    requested.set(tabId, { url: page.url, provider: message.origin });
  }
  return page;
});

browser.tabs.onActivated.addListener(({ tabId }) => requested.delete(tabId));
browser.tabs.onUpdated.addListener((tabId, change) => {
  if (change.url) requested.delete(tabId);
});
browser.tabs.onRemoved.addListener(tabId => requested.delete(tabId));
