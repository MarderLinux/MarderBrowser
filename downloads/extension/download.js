const $ = id => document.getElementById(id);
document.documentElement.lang = language;
document.querySelectorAll("[data-text]").forEach(node => { node.textContent = text(node.dataset.text); });
const id = location.hash.slice(1);
let polling;
let started = false;
let draft;
const send = (action, cookies) => browser.runtime.sendMessage({
  action, id, name: $("name").value, directory: $("directory").value, cookies, recover: $("recover").checked,
});

function render(result) {
  if (result.error) {
    $("status").textContent = result.error;
    if (!result.state) return;
  }
  const state = result.state;
  $("progress").value = result.percent || 0;
  if (state) $("status").textContent = text(state) + " · " + $("progress").value + "%" +
    (result.error ? " · " + result.error : "");
  $("pause").disabled = state !== "running";
  $("resume").disabled = state !== "paused";
  $("cancel").disabled = !["running", "paused", "failed"].includes(state);
  $("normal").disabled = Boolean(state && state !== "failed");
  if (["complete", "cancelled", "failed"].includes(state)) clearInterval(polling);
}

async function action(name) {
  try { render(await send(name)); }
  catch { $("status").textContent = text("unavailable"); clearInterval(polling); }
}

browser.runtime.sendMessage({ action: "draft", id }).then(result => {
  draft = result;
  $("url").value = draft.url;
  $("name").value = draft.name;
  $("directory").value = draft.directory;
  send("status").then(result => {
    if (result.state) {
      render(result);
      $("start").disabled = true;
      $("name").disabled = $("directory").disabled = true;
      if (!["complete", "cancelled", "failed"].includes(result.state)) polling = setInterval(() => action("status"), 1000);
    }
  }).catch(() => {});
}).catch(() => { $("status").textContent = text("expired"); $("start").disabled = true; });

$("start").onclick = async () => {
  if (started) return;
  started = true;
  try {
    let cookies;
    if ($("cookies").checked) {
      try { cookies = await selectedCookies(draft); }
      catch { $("status").textContent = text("cookieFailure"); return; }
    }
    const result = await send("start", cookies);
    render(result);
    if (result.state) {
      $("start").disabled = true;
      $("normal").disabled = true;
      $("name").disabled = $("directory").disabled = true;
      $("cookies").disabled = true;
      $("recover").disabled = true;
      polling = setInterval(() => action("status"), 1000);
    }
  } catch { $("status").textContent = text("unavailable"); }
  finally { started = false; }
};
$("normal").onclick = async () => {
  try { await send("normal"); $("status").textContent = text("browser"); }
  catch { $("status").textContent = text("failedBrowser"); }
};
for (const name of ["pause", "resume", "cancel"]) {
  $(name).onclick = async () => {
    await action(name);
    if (name === "resume") { clearInterval(polling); polling = setInterval(() => action("status"), 1000); }
  };
}
