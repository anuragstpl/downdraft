// Slipstream service worker: catches downloads and hands them to the desktop app.

import { cookieHeader, getSettings, isHttpUrl, pingApp, sendToApp, showAppState } from "./common.js";

// URLs the user explicitly sent back to the browser; let Chrome handle them once.
const bypassOnce = new Set();

// ---------------------------------------------------------------------------------------------
// Catching downloads
// ---------------------------------------------------------------------------------------------

chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  // Chrome has the response headers at this point (final URL, size, type, file name) and waits
  // for `suggest()` before it shows anything to the user — the ideal moment to take over.
  takeOver(item)
    .catch(() => false)
    .then(() => {
      try {
        suggest();
      } catch {
        /* the download was already cancelled */
      }
    });
  return true; // suggest() will be called asynchronously
});

async function takeOver(item) {
  const settings = await getSettings();
  if (!settings.enabled) return false;

  const url = item.finalUrl || item.url;
  if (!isHttpUrl(url)) return false; // blob:, data:, file: … only exist inside the browser
  if (item.byExtensionId === chrome.runtime.id) return false;
  if (bypassOnce.delete(url) || bypassOnce.delete(item.url)) return false;

  const size = item.fileSize > 0 ? item.fileSize : item.totalBytes > 0 ? item.totalBytes : -1;
  if (size >= 0 && size < settings.minSizeMB * 1024 * 1024) return false;

  const fileName = baseName(item.filename);
  if (isSkippedType(fileName, settings.skipExtensions)) return false;

  const result = await sendToApp(settings.port, {
    url,
    filename: fileName,
    referrer: item.referrer || "",
    cookies: await cookieHeader(url),
    userAgent: navigator.userAgent,
    fileSize: size,
    mime: item.mime || "",
    // The app first proves it can fetch the very same file. Only then do we let go of
    // Chrome's copy — so a link that only works inside the browser session is never lost.
    verify: true,
  });

  if (!result.ok) {
    await remember({ ok: false, name: fileName, error: result.error, offline: !!result.offline });
    if (!result.offline) flashBadge("!", "#e11d48");
    return false; // Chrome simply carries on with the download
  }

  try {
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
  } catch {
    /* already gone */
  }
  await remember({ ok: true, name: fileName });
  flashBadge("↓", "#4f46e5");
  return true;
}

function baseName(path) {
  return (path || "").split(/[\\/]/).pop() || "";
}

function isSkippedType(fileName, list) {
  const ext = (fileName.split(".").pop() || "").toLowerCase();
  if (!ext || !list) return false;
  return list
    .split(/[\s,;]+/)
    .map((e) => e.replace(/^\./, "").toLowerCase())
    .filter(Boolean)
    .includes(ext);
}

// ---------------------------------------------------------------------------------------------
// Right-click → Download with Slipstream
// ---------------------------------------------------------------------------------------------

chrome.runtime.onInstalled.addListener(() => {
  startHeartbeat();
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "slipstream-link",
      title: "Download link with Slipstream",
      contexts: ["link"],
    });
    chrome.contextMenus.create({
      id: "slipstream-media",
      title: "Download with Slipstream",
      contexts: ["image", "video", "audio"],
    });
  });
});

chrome.contextMenus.onClicked.addListener(async (info) => {
  const url = info.menuItemId === "slipstream-link" ? info.linkUrl : info.srcUrl;
  if (!isHttpUrl(url)) return;
  const settings = await getSettings();
  const result = await sendToApp(settings.port, {
    url,
    referrer: info.pageUrl || "",
    cookies: await cookieHeader(url),
    userAgent: navigator.userAgent,
    verify: false,
  });
  if (result.ok) {
    await remember({ ok: true, name: url });
    flashBadge("↓", "#4f46e5");
  } else {
    // App closed or refused: fall back to a normal browser download.
    await remember({ ok: false, name: url, error: result.error, offline: !!result.offline });
    flashBadge("!", "#e11d48");
    bypassOnce.add(url);
    chrome.downloads.download({ url });
  }
});

// ---------------------------------------------------------------------------------------------
// Heartbeat: tells the app Chrome is there, and greys out the toolbar icon when the app is not
// ---------------------------------------------------------------------------------------------

function startHeartbeat() {
  chrome.alarms.create("heartbeat", { periodInMinutes: 1 });
  heartbeat();
}

async function heartbeat() {
  const settings = await getSettings();
  showAppState(await pingApp(settings.port));
}

chrome.runtime.onStartup.addListener(startHeartbeat);
chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === "heartbeat") heartbeat();
});

// ---------------------------------------------------------------------------------------------
// Messages from the popup
// ---------------------------------------------------------------------------------------------

chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  if (message && message.type === "add-url") {
    (async () => {
      const settings = await getSettings();
      const result = await sendToApp(settings.port, {
        url: message.url,
        cookies: await cookieHeader(message.url),
        userAgent: navigator.userAgent,
        verify: false,
      });
      respond(result);
    })();
    return true;
  }
  return false;
});

// ---------------------------------------------------------------------------------------------
// Small feedback helpers
// ---------------------------------------------------------------------------------------------

async function remember(entry) {
  await chrome.storage.local.set({ last: { ...entry, at: Date.now() } });
}

let badgeTimer = null;
function flashBadge(text, color) {
  chrome.action.setBadgeBackgroundColor({ color });
  chrome.action.setBadgeText({ text });
  clearTimeout(badgeTimer);
  badgeTimer = setTimeout(() => chrome.action.setBadgeText({ text: "" }), 2500);
}
