browser.action.onClicked.addListener(async () => {
  try {
    const result = await browser.runtime.sendNativeMessage("org.marderbrowser.bau", { action: "open" });
    if (!result?.ok) throw new Error();
    await browser.action.setBadgeText({ text: "" });
    await browser.action.setTitle({ title: "Open Bau window" });
  } catch {
    await browser.action.setBadgeText({ text: "!" });
    await browser.action.setTitle({ title: "Bau could not be opened. Check the launcher installation." });
  }
});
