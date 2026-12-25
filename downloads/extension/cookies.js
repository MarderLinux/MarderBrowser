async function selectedCookies(draft) {
  const url = new URL(draft.url);
  const permission = { permissions: ["cookies"], origins: [url.protocol + "//" + url.hostname + "/*"] };
  if (!await browser.permissions.request(permission)) throw new Error("Permission denied");
  try {
    const stores = await browser.cookies.getAllCookieStores();
    const store = stores.find(item => item.tabIds.includes(draft.sourceTab));
    if (!store) throw new Error("Source tab unavailable");
    const cookies = await browser.cookies.getAll({ url: draft.url, storeId: store.id });
    return cookies.sort((a, b) => b.path.length - a.path.length)
      .map(({ name, value }) => ({ name, value }));
  } finally {
    await browser.permissions.remove(permission);
  }
}
