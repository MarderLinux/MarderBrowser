import { t } from "./strings.mjs";

export async function keyring(operation, endpoint, secret) {
  const result = await browser.runtime.sendNativeMessage("org.marderbrowser.keyring", {
    operation, endpoint, ...(secret === undefined ? {} : { secret }),
  });
  if (!result?.ok) throw new Error(t("keyring"));
  return result.secret;
}
