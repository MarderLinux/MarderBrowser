const messages = {
  en: {
    fast: "Fast download", active: "Marder download", intro: "Optional download with up to four connections. Cookies are not transferred.",
    url: "Address", name: "File name", directory: "Destination folder (absolute path)", normal: "Download normally",
    pause: "Pause", resume: "Resume", cancel: "Cancel", running: "Downloading", pausing: "Pausing",
    paused: "Paused", cancelling: "Cancelling", cancelled: "Cancelled", complete: "Complete", failed: "Failed",
    expired: "This request expired.", unavailable: "The local helper is unavailable.",
    browser: "Browser download started.", failedBrowser: "Could not start the browser download.",
  },
  de: {
    fast: "Schnell laden", active: "Marder Download", intro: "Optionaler Download mit bis zu vier Verbindungen. Cookies werden nicht übertragen.",
    url: "Adresse", name: "Dateiname", directory: "Zielordner (absoluter Pfad)", normal: "Normal laden",
    pause: "Anhalten", resume: "Fortsetzen", cancel: "Abbrechen", running: "Lädt", pausing: "Wird angehalten",
    paused: "Angehalten", cancelling: "Wird abgebrochen", cancelled: "Abgebrochen", complete: "Fertig", failed: "Fehlgeschlagen",
    expired: "Diese Anfrage ist abgelaufen.", unavailable: "Der lokale Helfer ist nicht erreichbar.",
    browser: "Browser-Download gestartet.", failedBrowser: "Download konnte nicht gestartet werden.",
  },
};
const language = browser.i18n.getUILanguage().toLowerCase().startsWith("de") ? "de" : "en";
const text = key => messages[language][key] || key;
