import { destination } from "./request.mjs";
import { keyring } from "./keyring.mjs";

const $ = id => document.getElementById(id);
const form = $("settings");
const list = $("providers");
const status = $("status");

function render(configs) {
  list.replaceChildren();
  for (const item of configs) {
    const row = document.createElement("li");
    const description = document.createElement("span");
    description.textContent = `${item.name || new URL(item.endpoint).host} · ${item.model}`;
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Löschen";
    remove.addEventListener("click", async () => {
      try {
        if (item.useKey) await keyring("delete", item.endpoint);
        const current = await browser.storage.local.get("providerConfigs");
        await browser.storage.local.set({ providerConfigs: current.providerConfigs.filter(saved => saved.endpoint !== item.endpoint) });
        await load();
      } catch {
        status.textContent = "Der Schlüssel konnte nicht gelöscht werden.";
      }
    });
    row.append(description, remove);
    list.append(row);
  }
}

async function load() {
  const saved = await browser.storage.local.get("providerConfigs");
  render(saved.providerConfigs || []);
}

form.addEventListener("submit", async event => {
  event.preventDefault();
  try {
    const address = destination($("endpoint").value.trim());
    const model = $("model").value.trim();
    if (!model || model.length > 160) throw new Error("Trage einen Modellnamen ein.");
    const data = await browser.storage.local.get("providerConfigs");
    const configs = data.providerConfigs || [];
    const suppliedKey = $("secret").value;
    const previous = configs.find(item => item.endpoint === address);
    const next = configs.filter(item => item.endpoint !== address);
    next.push({
      name: $("name").value.trim().slice(0, 80),
      endpoint: address,
      model,
      useKey: Boolean(suppliedKey || previous?.useKey),
    });
    if (JSON.stringify(next).length > 16000) throw new Error("Zu viele oder zu lange Einstellungen.");
    if (suppliedKey) await keyring("store", address, suppliedKey);
    await browser.storage.local.set({ providerConfigs: next });
    form.reset();
    status.textContent = "Adresse und Modell wurden lokal gespeichert.";
    await load();
  } catch (error) {
    status.textContent = error.message;
  }
});

load();
