import { DEFAULTS, getSettings, isHttpUrl, pingApp, showAppState } from "./common.js";

const $ = (id) => document.getElementById(id);

async function refreshStatus(port) {
  const state = await pingApp(port);
  const dot = $("dot");
  const status = $("status");
  dot.className = "dot";
  if (!state.running) {
    dot.classList.add("warn");
    status.textContent = "App not running — downloads stay in Chrome";
  } else if (!state.paired) {
    dot.classList.add("bad");
    status.textContent = "Not paired — add this extension's ID in the app";
    document.querySelector("details").open = true;
  } else {
    dot.classList.add("ok");
    status.textContent = `Connected to Downdraft ${state.version}`;
  }
  $("send").disabled = !state.running || !state.paired;
  $("getapp").hidden = state.running;
  showAppState(state);
}

async function init() {
  const settings = await getSettings();
  $("enabled").checked = settings.enabled;
  $("minSize").value = String(settings.minSizeMB);
  $("port").value = settings.port;
  $("skip").value = settings.skipExtensions;
  $("extId").textContent = chrome.runtime.id;

  $("enabled").addEventListener("change", (e) => chrome.storage.sync.set({ enabled: e.target.checked }));
  $("minSize").addEventListener("change", (e) => chrome.storage.sync.set({ minSizeMB: Number(e.target.value) }));
  $("skip").addEventListener("change", (e) => chrome.storage.sync.set({ skipExtensions: e.target.value.trim() }));
  $("port").addEventListener("change", async (e) => {
    const port = Number(e.target.value);
    const valid = Number.isInteger(port) && port >= 1024 && port <= 65535;
    const next = valid ? port : DEFAULTS.port;
    e.target.value = next;
    await chrome.storage.sync.set({ port: next });
    refreshStatus(next);
  });

  $("add").addEventListener("submit", async (e) => {
    e.preventDefault();
    const url = $("url").value.trim();
    const note = $("note");
    if (!isHttpUrl(url)) {
      note.className = "note bad";
      note.textContent = "That does not look like an http(s) link.";
      return;
    }
    $("send").disabled = true;
    const result = await chrome.runtime.sendMessage({ type: "add-url", url });
    $("send").disabled = false;
    if (result && result.ok) {
      note.className = "note ok";
      note.textContent = "Sent to Downdraft.";
      $("url").value = "";
    } else {
      note.className = "note bad";
      note.textContent = (result && result.error) || "Could not reach the app.";
    }
  });

  // Show what happened to the most recent download, if it is fresh.
  const { last } = await chrome.storage.local.get("last");
  if (last && Date.now() - last.at < 60_000 && !last.ok && !last.offline) {
    $("note").className = "note bad";
    $("note").textContent = `Kept in Chrome: ${last.error}`;
  }

  refreshStatus(settings.port);
}

init();
