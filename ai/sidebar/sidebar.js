import { destination, grantPattern, hostPattern, preview } from "./request.mjs";
import { keyring } from "./keyring.mjs";

const $ = id => document.getElementById(id);
const endpoint = $("provider");
const source = $("source");
const prompt = $("prompt");
const task = $("task");
const status = $("status");
const review = $("review");
const request = $("request");
let page;
let draft;
let pageTab;
let activeTab;
let draftNeedsKey = false;

async function refreshTab() {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  activeTab = tab;
}

function clearDraft() {
  draft?.cancel();
  draft = undefined;
  draftNeedsKey = false;
  review.hidden = true;
  request.textContent = "";
}

function updatePrompt() {
  const labels = {
    summarize: ["Frage zur Seite", "", false],
    question: ["Deine Frage", "Was möchtest du über die Seite wissen?", true],
    translate: ["Zielsprache", "Deutsch", true],
  };
  const [label, placeholder, visible] = labels[task.value];
  $("prompt-label").textContent = label;
  prompt.placeholder = placeholder;
  prompt.hidden = !visible;
  $("prompt-label").hidden = !visible;
}

async function selectedTab() {
  const tabs = await browser.tabs.query({ active: true, currentWindow: true });
  if (!tabs[0]?.id || !/^https?:/.test(tabs[0].url)) throw new Error("Öffne zuerst eine normale Webseite.");
  return tabs[0];
}

async function message(tab, value) {
  return browser.runtime.sendMessage({
    ...value,
    tabId: tab.id,
    pageOrigin: new URL(tab.url).origin,
  });
}

async function capture() {
  clearDraft();
  status.textContent = "";
  try {
    const tab = activeTab;
    if (!tab?.url || !/^https?:/.test(tab.url)) throw new Error("Öffne zuerst eine normale Webseite.");
    const pageOrigin = new URL(tab.url).origin;
    if (!await browser.permissions.request({ origins: [hostPattern(tab.url)] })) {
      throw new Error("Zugriff auf diese Seite wurde nicht freigegeben.");
    }
    const result = await message(tab, { kind: "capture" });
    if (result.error) throw new Error(result.error);
    page = result;
    pageTab = tab.id;
    source.dataset.origin = pageOrigin;
    source.textContent = `${result.title || "Ohne Titel"} · ${new URL(result.url).origin}`;
    status.textContent = result.selection
      ? "Markierten Text erkannt. Du kannst ihn unten auswählen."
      : "Seiteninhalt bereit. Prüfe den gesendeten Text vor der Anfrage.";
  } catch (error) {
    delete source.dataset.origin;
    page = undefined;
    pageTab = undefined;
    source.textContent = "Keine Seite ausgewählt";
    status.textContent = error.message;
  }
}

$("capture").addEventListener("click", capture);
$("forget").addEventListener("click", () => {
  clearDraft();
  page = undefined;
  pageTab = undefined;
  if (source.dataset.origin) {
    browser.permissions.remove({ origins: [hostPattern(source.dataset.origin)] });
    delete source.dataset.origin;
  }
  source.textContent = "Keine Seite ausgewählt";
  $("reply").textContent = "";
  $("reply").hidden = true;
  status.textContent = "Seiteninhalt und Antwort gelöscht.";
});

task.addEventListener("change", () => {
  clearDraft();
  updatePrompt();
});
endpoint.addEventListener("change", clearDraft);
prompt.addEventListener("input", clearDraft);

$("preview").addEventListener("click", async () => {
  clearDraft();
  try {
    if (!page) throw new Error("Lies zuerst eine Seite ein.");
    const snapshot = {
      tab: pageTab,
      url: page.url,
      task: task.value,
      prompt: prompt.value,
      endpoint: endpoint.value,
      page: page.selection || page.text,
    };
    const target = destination(snapshot.endpoint);
    if (!await browser.permissions.request({ origins: [grantPattern(target)] })) {
      throw new Error("Zugriff auf diesen Empfänger wurde nicht freigegeben.");
    }
    const tab = await selectedTab();
    if (tab.id !== snapshot.tab || tab.url !== snapshot.url) throw new Error("Die Seite hat sich geändert. Lies sie bitte erneut ein.");
    const options = { endpoint: target, model: "", task: snapshot.task, prompt: snapshot.prompt };
    const saved = await browser.storage.local.get("providerConfigs");
    const configured = saved.providerConfigs?.find(item => item.endpoint === target);
    options.model = configured?.model || "";
    if (!configured?.model) throw new Error("Lege zuerst Modell und Adresse in den Einstellungen fest.");
    options.page = snapshot.page;
    const result = preview(options);
    if (task.value !== snapshot.task || prompt.value !== snapshot.prompt || endpoint.value !== snapshot.endpoint) {
      result.cancel();
      throw new Error("Die Anfrageoptionen haben sich während der Freigabe geändert.");
    }
    const check = await message(tab, { kind: "capture" });
    if (check.error || check.url !== snapshot.url || (check.selection || check.text) !== snapshot.page) {
      result.cancel();
      throw new Error("Die Seite hat sich während der Freigabe geändert.");
    }
    draft = result;
    draftNeedsKey = Boolean(configured.useKey);
    $("destination").textContent = `Empfänger: ${result.url} · Modell: ${options.model} · ${draftNeedsKey ? "Mit Schlüssel aus dem Systemschlüsselbund" : "Ohne Schlüssel"}`;
    request.textContent = result.body;
    review.hidden = false;
    status.textContent = "Prüfe Empfänger und jeden gesendeten Satz.";
    $("reply").hidden = true;
  } catch (error) {
    status.textContent = error.message;
  }
});

$("discard").addEventListener("click", () => {
  clearDraft();
  status.textContent = "Anfrage verworfen.";
});

$("send").addEventListener("click", async event => {
  if (!draft) return;
  const current = draft;
  const tabId = pageTab;
  const sentUrl = page?.url;
  const sentTarget = current.url;
  $("send").disabled = true;
  try {
    const tab = await selectedTab();
    if (tab.id !== tabId || tab.url !== sentUrl) throw new Error("Die Seite hat sich geändert. Prüfe eine neue Anfrage.");
    const permission = { origins: [grantPattern(sentTarget)] };
    if (!await browser.permissions.contains(permission)) throw new Error("Die Freigabe für den Empfänger wurde zurückgezogen.");
    const token = draftNeedsKey ? await keyring("lookup", sentTarget) : undefined;
    if (draftNeedsKey && !token) throw new Error("Im Schlüsselbund fehlt der Schlüssel.");
    if (draft !== current) throw new Error("Anfrage verworfen.");
    const result = await current.send(token);
    if (draft !== current) throw new Error("Anfrage verworfen.");
    $("reply").textContent = result;
    $("reply").hidden = false;
    status.textContent = "Antwort empfangen. Behandle sie als KI-Inhalt und prüfe sie.";
    clearDraft();
  } catch (error) {
    if (draft === current) status.textContent = error.message;
  } finally {
    $("send").disabled = false;
  }
});

browser.tabs.onActivated.addListener(({ tabId }) => {
  refreshTab();
  if (pageTab !== undefined && tabId !== pageTab) {
    clearDraft();
    status.textContent = "Tab gewechselt. Prüfe die Quelle erneut.";
  }
});
browser.tabs.onUpdated.addListener((tabId, change) => {
  if (change.url) refreshTab();
  if (tabId === pageTab && change.url && change.url !== page?.url) {
    clearDraft();
    page = undefined;
    if (source.dataset.origin) {
      browser.permissions.remove({ origins: [hostPattern(source.dataset.origin)] });
      delete source.dataset.origin;
    }
    source.textContent = "Seite geändert. Bitte erneut einlesen.";
    status.textContent = "Anfrage abgebrochen, weil sich die Seite geändert hat.";
  }
});

async function providers() {
  const data = await browser.storage.local.get("providerConfigs");
  const configs = data.providerConfigs || [];
  endpoint.replaceChildren();
  for (const item of configs) {
    try {
      destination(item.endpoint);
      if (!item.model) continue;
      const option = document.createElement("option");
      option.value = item.endpoint;
      option.textContent = `${item.name || new URL(item.endpoint).host} · ${item.model}`;
      endpoint.append(option);
    } catch { /* Invalid stored addresses stay out of the selection. */ }
  }
  if (!endpoint.options.length) {
    const option = document.createElement("option");
    option.textContent = "Dienst in Einstellungen anlegen";
    endpoint.append(option);
    $("preview").disabled = true;
    const link = document.createElement("a");
    link.href = browser.runtime.getURL("settings.html");
    link.textContent = "KI-Dienst einrichten";
    link.addEventListener("click", event => {
      event.preventDefault();
      browser.runtime.openOptionsPage();
    });
    $("capture").parentElement.before(link);
  }
}

updatePrompt();
refreshTab();
providers();
