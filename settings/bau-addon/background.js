browser.action.setTitle({ title: browser.i18n.getMessage("open") });

browser.action.onClicked.addListener(async () => {
  try {
    const result = await browser.runtime.sendNativeMessage("org.marderbrowser.bau", { action: "open" });
    if (!result?.ok) throw new Error();
    await browser.action.setBadgeText({ text: "" });
    await browser.action.setTitle({ title: browser.i18n.getMessage("open") });
  } catch {
    await browser.action.setBadgeText({ text: "!" });
    await browser.action.setTitle({ title: browser.i18n.getMessage("failed") });
  }
});
