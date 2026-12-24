import assert from "node:assert/strict";
import { test } from "node:test";

test("sidebar selects German or English and hides unexpected error details", async () => {
  const previous = globalThis.browser;
  try {
    globalThis.browser = { i18n: { getUILanguage: () => "de-DE" } };
    const german = await import("../ai/sidebar/strings.mjs?de");
    assert.equal(german.t("save"), "Speichern");
    assert.equal(german.displayError(new Error("private detail")), german.t("failed"));
    globalThis.browser = { i18n: { getUILanguage: () => "fr" } };
    const fallback = await import("../ai/sidebar/strings.mjs?fallback");
    assert.equal(fallback.t("save"), "Save");
    assert.equal(fallback.displayError(new Error("Use HTTPS or a local loopback endpoint.")),
      fallback.t("invalidAddress"));
  } finally {
    if (previous === undefined) delete globalThis.browser;
    else globalThis.browser = previous;
  }
});
