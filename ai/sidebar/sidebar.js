import { destination, grantPattern, hostPattern, preview } from "./request.mjs";
import { keyring } from "./keyring.mjs";
import { displayError, localize, t } from "./strings.mjs";

localize();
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
let captureSequence = 0;
let draftSequence = 0;
let targetOrigin;

async function refreshTab() {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  activeTab = tab;
}

function clearDraft() {
  draftSequence++;
  draft?.cancel();
  draft = undefined;
  draftNeedsKey = false;
  const previous = targetOrigin;
  targetOrigin = undefined;
  releaseUnused(previous);
  review.hidden = true;
  request.textContent = "";
}

function releaseOrigin(origin) {
  if (!origin) return;
  browser.permissions.remove({ origins: [hostPattern(origin)] }).catch(() => {});
}

function releaseUnused(origin) {
  if (!origin) return;
  const pattern = hostPattern(origin);
  if ([source.dataset.origin, targetOrigin].some(value => value && hostPattern(value) === pattern)) return;
  releaseOrigin(origin);
}

function clearReply() {
  $("reply").textContent = "";
  $("reply").hidden = true;
}

function clearPage() {
  captureSequence++;
  clearDraft();
  page = undefined;
  pageTab = undefined;
  releaseOrigin(source.dataset.origin);
  delete source.dataset.origin;
  source.textContent = t("none");
  clearReply();
}

function updatePrompt() {
  const labels = {
    summarize: [t("pageQuestion"), "", false],
    question: [t("yourQuestion"), t("questionHint"), true],
    translate: [t("language"), t("languageHint"), true],
  };
  const [label, placeholder, visible] = labels[task.value];
  $("prompt-label").textContent = label;
  prompt.placeholder = placeholder;
  prompt.hidden = !visible;
  $("prompt-label").hidden = !visible;
}

async function selectedTab() {
  const tabs = await browser.tabs.query({ active: true, currentWindow: true });
  if (!tabs[0]?.id || !/^https?:/.test(tabs[0].url)) throw new Error(t("noPage"));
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
  clearReply();
  const sequence = ++captureSequence;
  $("capture").disabled = true;
  status.textContent = "";
  let grantedOrigin;
  try {
    const tab = activeTab;
    if (!tab?.url || !/^https?:/.test(tab.url)) throw new Error(t("noPage"));
    const pageOrigin = new URL(tab.url).origin;
    if (!await browser.permissions.request({ origins: [hostPattern(tab.url)] })) {
      throw new Error(t("pageDenied"));
    }
    grantedOrigin = pageOrigin;
    const result = await message(tab, { kind: "capture" });
    if (result.error || result.url !== tab.url || sequence !== captureSequence) throw new Error(t("changed"));
    if (source.dataset.origin && hostPattern(source.dataset.origin) !== hostPattern(pageOrigin)) {
      releaseOrigin(source.dataset.origin);
    }
    page = result;
    pageTab = tab.id;
    source.dataset.origin = pageOrigin;
    source.textContent = `${result.title || t("untitled")} · ${new URL(result.url).origin}`;
    status.textContent = t("pageReady");
  } catch (error) {
    releaseOrigin(grantedOrigin);
    if (source.dataset.origin && source.dataset.origin !== grantedOrigin) releaseOrigin(source.dataset.origin);
    delete source.dataset.origin;
    page = undefined;
    pageTab = undefined;
    source.textContent = t("none");
    status.textContent = displayError(error);
  } finally {
    $("capture").disabled = false;
  }
}

$("capture").addEventListener("click", capture);
$("manage").addEventListener("click", event => {
  event.preventDefault();
  browser.runtime.openOptionsPage();
});
$("forget").addEventListener("click", () => {
  clearPage();
  status.textContent = t("cleared");
});

task.addEventListener("change", () => {
  clearDraft();
  updatePrompt();
});
endpoint.addEventListener("change", clearDraft);
prompt.addEventListener("input", clearDraft);

$("preview").addEventListener("click", async () => {
  clearDraft();
  const sequence = draftSequence;
  try {
    if (!page) throw new Error(t("readFirst"));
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
      throw new Error(t("targetDenied"));
    }
    if (sequence !== draftSequence) {
      releaseUnused(target);
      throw new Error(t("cancelled"));
    }
    targetOrigin = target;
    const tab = await selectedTab();
    if (tab.id !== snapshot.tab || tab.url !== snapshot.url) throw new Error(t("changed"));
    const options = { endpoint: target, model: "", task: snapshot.task, prompt: snapshot.prompt };
    const saved = await browser.storage.local.get("providerConfigs");
    const configured = saved.providerConfigs?.find(item => item.endpoint === target);
    options.model = configured?.model || "";
    if (!configured?.model) throw new Error(t("configure"));
    options.page = snapshot.page;
    const result = preview(options);
    if (sequence !== draftSequence || task.value !== snapshot.task || prompt.value !== snapshot.prompt || endpoint.value !== snapshot.endpoint) {
      result.cancel();
      throw new Error(t("optionsChanged"));
    }
    const check = await message(tab, { kind: "capture" });
    if (sequence !== draftSequence || check.error || check.url !== snapshot.url || (check.selection || check.text) !== snapshot.page) {
      result.cancel();
      throw new Error(t("changed"));
    }
    draft = result;
    draftNeedsKey = Boolean(configured.useKey);
    $("destination").textContent = `${t("recipient")}: ${result.url} · ${t("model")}: ${options.model} · ${t(draftNeedsKey ? "withKey" : "withoutKey")}`;
    request.textContent = result.body;
    review.hidden = false;
    status.textContent = t("reviewHint");
    $("reply").hidden = true;
  } catch (error) {
    if (sequence === draftSequence) {
      clearDraft();
      status.textContent = displayError(error);
    }
  }
});

$("discard").addEventListener("click", () => {
  clearDraft();
  status.textContent = t("cancelled");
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
    if (tab.id !== tabId || tab.url !== sentUrl) throw new Error(t("changed"));
    const permission = { origins: [grantPattern(sentTarget)] };
    if (!await browser.permissions.contains(permission)) throw new Error(t("revoked"));
    const token = draftNeedsKey ? await keyring("lookup", sentTarget) : undefined;
    if (draftNeedsKey && !token) throw new Error(t("missingKey"));
    if (draft !== current) throw new Error(t("cancelled"));
    const result = await current.send(token);
    if (draft !== current) throw new Error(t("cancelled"));
    $("reply").textContent = result;
    $("reply").hidden = false;
    status.textContent = t("received");
    clearDraft();
  } catch (error) {
    if (draft === current) status.textContent = displayError(error);
  } finally {
    $("send").disabled = false;
  }
});

browser.tabs.onActivated.addListener(({ tabId }) => {
  captureSequence++;
  refreshTab();
  if (pageTab !== undefined && tabId !== pageTab) {
    clearPage();
    status.textContent = t("switched");
  }
});
browser.tabs.onUpdated.addListener((tabId, change) => {
  if (change.url) refreshTab();
  if (tabId === pageTab && change.url && change.url !== page?.url) {
    clearPage();
    source.textContent = t("changed");
    status.textContent = t("changed");
  }
});

async function providers() {
  const data = await browser.storage.local.get("providerConfigs");
  const configs = data.providerConfigs || [];
  const selected = endpoint.value;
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
    option.textContent = t("noProviders");
    endpoint.append(option);
    $("preview").disabled = true;
  } else {
    if (Array.from(endpoint.options).some(option => option.value === selected)) endpoint.value = selected;
    $("preview").disabled = false;
  }
}

browser.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && changes.providerConfigs) {
    clearDraft();
    providers().catch(error => { status.textContent = displayError(error); });
  }
});

updatePrompt();
refreshTab();
providers();
