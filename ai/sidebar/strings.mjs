const messages = {
  en: {
    helper: "Marder Helper", service: "AI service", page: "Page content",
    permission: "Browser permission covers the host on all ports. Reading is limited to the active page.",
    capture: "Read current page", forget: "Clear", none: "No page selected",
    task: "Task", summarize: "Summarize", question: "Question", translate: "Translate",
    pageQuestion: "Question about the page", yourQuestion: "Your question",
    questionHint: "What would you like to know about the page?", language: "Target language",
    languageHint: "English", preview: "Review request", review: "This request goes to the AI",
    send: "Send now", discard: "Discard", setup: "Set up an AI service", manage: "Manage services",
    setupTitle: "Set up Marder Helper", setupHelp: "Addresses and models are stored locally in the browser profile.",
    keyLabel: "API key (optional)", keyHelp: "Keys are stored only in the system keyring.",
    name: "Display name", local: "Local service", address: "Service address", model: "Model name",
    save: "Save", saved: "Address and model saved locally.", providers: "Saved services", remove: "Delete",
    noPage: "Open a normal webpage first.", pageDenied: "Page access was denied.",
    targetDenied: "Access to this recipient was denied.", changed: "The page changed. Read it again.",
    readFirst: "Read a page first.", configure: "Set up an address and model in settings first.",
    optionsChanged: "Request options changed during approval.", pageReady: "Page ready. Review the text before sending.",
    cleared: "Page and reply cleared.", discarded: "Request discarded.",
    reviewHint: "Review the recipient and the complete request.", received: "Reply received. Review the AI content.",
    recipient: "Recipient", withKey: "With system keyring credential", withoutKey: "Without a key",
    missingKey: "The credential is missing from the keyring.", keyring: "The system keyring is unavailable.",
    modelRequired: "Enter a model name.", tooMany: "Too many or overly long settings.",
    savedFailure: "The credential could not be deleted.", failed: "The operation could not be completed.",
    cancelled: "Request discarded.", switched: "Tab changed. Review the source again.",
    revoked: "Recipient permission was revoked.", noProviders: "Set up a service in settings",
    untitled: "Untitled", invalidAddress: "Use a complete HTTPS or local chat completions address.",
    invalidFields: "Check the required fields and text lengths.", providerFailed: "The service did not return a usable reply.",
  },
  de: {
    helper: "Marder Helfer", service: "KI-Dienst", page: "Seiteninhalt",
    permission: "Die Browserfreigabe gilt für den Host auf allen Ports. Gelesen wird nur die aktive Seite.",
    capture: "Aktuelle Seite lesen", forget: "Löschen", none: "Keine Seite ausgewählt",
    task: "Aufgabe", summarize: "Zusammenfassen", question: "Frage", translate: "Übersetzen",
    pageQuestion: "Frage zur Seite", yourQuestion: "Deine Frage",
    questionHint: "Was möchtest du über die Seite wissen?", language: "Zielsprache",
    languageHint: "Deutsch", preview: "Anfrage prüfen", review: "Diese Anfrage geht an die KI",
    send: "Jetzt senden", discard: "Verwerfen", setup: "KI-Dienst einrichten", manage: "Dienste verwalten",
    setupTitle: "Marder Helfer einrichten", setupHelp: "Adressen und Modelle werden lokal im Browser-Profil gespeichert.",
    keyLabel: "API-Schlüssel (optional)", keyHelp: "Schlüssel werden nur im Systemschlüsselbund gespeichert.",
    name: "Anzeigename", local: "Lokaler Dienst", address: "Adresse des Dienstes", model: "Modellname",
    save: "Speichern", saved: "Adresse und Modell wurden lokal gespeichert.", providers: "Gespeicherte Dienste", remove: "Löschen",
    noPage: "Öffne zuerst eine normale Webseite.", pageDenied: "Zugriff auf diese Seite wurde verweigert.",
    targetDenied: "Zugriff auf diesen Empfänger wurde verweigert.", changed: "Die Seite hat sich geändert. Lies sie erneut ein.",
    readFirst: "Lies zuerst eine Seite ein.", configure: "Lege zuerst Modell und Adresse in den Einstellungen fest.",
    optionsChanged: "Die Anfrageoptionen haben sich während der Freigabe geändert.", pageReady: "Seite bereit. Prüfe den Text vor dem Senden.",
    cleared: "Seiteninhalt und Antwort gelöscht.", discarded: "Anfrage verworfen.",
    reviewHint: "Prüfe Empfänger und vollständige Anfrage.", received: "Antwort empfangen. Prüfe den KI-Inhalt.",
    recipient: "Empfänger", withKey: "Mit Schlüssel aus dem Systemschlüsselbund", withoutKey: "Ohne Schlüssel",
    missingKey: "Im Schlüsselbund fehlt der Schlüssel.", keyring: "Der Systemschlüsselbund ist nicht verfügbar.",
    modelRequired: "Trage einen Modellnamen ein.", tooMany: "Zu viele oder zu lange Einstellungen.",
    savedFailure: "Der Schlüssel konnte nicht gelöscht werden.", failed: "Der Vorgang konnte nicht abgeschlossen werden.",
    cancelled: "Anfrage verworfen.", switched: "Tab gewechselt. Prüfe die Quelle erneut.",
    revoked: "Die Freigabe für den Empfänger wurde zurückgezogen.", noProviders: "Dienst in Einstellungen anlegen",
    untitled: "Ohne Titel", invalidAddress: "Nutze eine vollständige HTTPS- oder lokale Chat-Completions-Adresse.",
    invalidFields: "Prüfe Pflichtfelder und Textlängen.", providerFailed: "Der Dienst lieferte keine nutzbare Antwort.",
  },
};

const language = globalThis.browser?.i18n?.getUILanguage().toLowerCase().startsWith("de") ? "de" : "en";
export const t = key => messages[language][key] || messages.en[key] || key;

export function displayError(error) {
  const message = error?.message;
  if (Object.values(messages[language]).includes(message)) return message;
  if (["Use HTTPS or a local loopback endpoint.",
    "Use a chat completions URL without credentials, query or fragment."].includes(message)) return t("invalidAddress");
  if (message === "Check the required fields and text lengths.") return t("invalidFields");
  if (message === "The provider did not return a usable reply.") return t("providerFailed");
  return t("failed");
}

export function localize() {
  document.documentElement.lang = language;
  document.querySelectorAll("[data-i18n]").forEach(node => { node.textContent = t(node.dataset.i18n); });
  document.querySelectorAll("[data-i18n-placeholder]").forEach(node => { node.placeholder = t(node.dataset.i18nPlaceholder); });
}
