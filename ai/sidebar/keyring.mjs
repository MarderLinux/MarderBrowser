export async function keyring(operation, endpoint, secret) {
  const result = await browser.runtime.sendNativeMessage("org.marderbrowser.keyring", {
    operation, endpoint, ...(secret === undefined ? {} : { secret }),
  });
  if (!result?.ok) throw new Error("Der Systemschlüsselbund ist nicht verfügbar.");
  return result.secret;
}
