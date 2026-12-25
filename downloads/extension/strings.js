const messages = {
  en: {
    fast: "Fast download", active: "Marder download", intro: "Optional download with up to four connections. Cookies require your permission.",
    url: "Address", name: "File name", directory: "Destination folder (absolute path)", normal: "Download normally",
    pause: "Pause", resume: "Resume", cancel: "Cancel", running: "Downloading", pausing: "Pausing",
    paused: "Paused", cancelling: "Cancelling", cancelled: "Cancelled", complete: "Complete", failed: "Failed",
    expired: "This request expired.", unavailable: "The local helper is unavailable.",
    browser: "Browser download started.", failedBrowser: "Could not start the browser download.",
    cookies: "Use cookies for this address", cookieFailure: "Cookies could not be read safely. Use the normal download.",
    recover: "Resume a matching interrupted download. Only use if the source file is unchanged.",
  },
  de: {
    fast: "Schnell laden", active: "Marder Download", intro: "Optionaler Download mit bis zu vier Verbindungen. Cookies brauchen deine Erlaubnis.",
    url: "Adresse", name: "Dateiname", directory: "Zielordner (absoluter Pfad)", normal: "Normal laden",
    pause: "Anhalten", resume: "Fortsetzen", cancel: "Abbrechen", running: "Lädt", pausing: "Wird angehalten",
    paused: "Angehalten", cancelling: "Wird abgebrochen", cancelled: "Abgebrochen", complete: "Fertig", failed: "Fehlgeschlagen",
    expired: "Diese Anfrage ist abgelaufen.", unavailable: "Der lokale Helfer ist nicht erreichbar.",
    browser: "Browser-Download gestartet.", failedBrowser: "Download konnte nicht gestartet werden.",
    cookies: "Cookies für diese Adresse verwenden", cookieFailure: "Cookies konnten nicht sicher gelesen werden. Bitte normal laden.",
    recover: "Passenden unterbrochenen Download fortsetzen. Nur bei unveränderter Quelldatei verwenden.",
  },
};
const language = browser.i18n.getUILanguage().toLowerCase().startsWith("de") ? "de" : "en";
const text = key => messages[language][key] || key;
