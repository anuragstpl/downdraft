// Shared by the service worker and the popup.

export const DEFAULTS = {
  enabled: true, // hand downloads over to the app
  port: 47615, // must match Settings → Browser in the app
  minSizeMB: 1, // smaller files stay in the browser (0 = send everything)
  skipExtensions: "", // comma separated, e.g. "pdf, torrent"
};

export async function getSettings() {
  const stored = await chrome.storage.sync.get(DEFAULTS);
  return { ...DEFAULTS, ...stored };
}

function endpoint(port, path) {
  return `http://127.0.0.1:${port}/v1/${path}`;
}

async function request(port, path, options = {}, timeoutMs = 1500) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const res = await fetch(endpoint(port, path), { ...options, signal: controller.signal, cache: "no-store" });
    let body = null;
    try {
      body = await res.json();
    } catch {
      /* not JSON */
    }
    return { status: res.status, body };
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Is the desktop app there?
 * → { running: false } | { running: true, paired: boolean, version: string }
 */
export async function pingApp(port) {
  try {
    // POST, because Chrome only attaches the Origin header (how the app recognises this
    // extension) to non-GET requests made from an extension.
    const { status, body } = await request(port, "ping", { method: "POST" }, 900);
    if (status === 200 && body && body.app === "slipstream") {
      return { running: true, paired: body.paired !== false, version: body.version || "" };
    }
  } catch {
    /* not running */
  }
  return { running: false };
}

/**
 * Hand one download to the app.
 * → { ok: true, id } | { ok: false, error, offline?: true }
 */
export async function sendToApp(port, payload) {
  try {
    const { status, body } = await request(
      port,
      "download",
      { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) },
      // With `verify` the app contacts the file server before answering.
      payload.verify ? 15000 : 4000,
    );
    if (body && typeof body.ok === "boolean") return body;
    return { ok: false, error: `Slipstream answered ${status}.` };
  } catch {
    return { ok: false, offline: true, error: "The Slipstream app is not running." };
  }
}

/** Cookies the browser would send to this URL, as a Cookie header value. */
export async function cookieHeader(url) {
  try {
    const cookies = await chrome.cookies.getAll({ url });
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

export function isHttpUrl(url) {
  return /^https?:\/\//i.test(url || "");
}

/** Toolbar icon: in colour while the app is reachable, grey while it is not. */
export function showAppState(state) {
  const ok = state && state.running;
  chrome.action.setIcon({
    path: ok ? { 16: "icons/16.png", 32: "icons/32.png" } : { 16: "icons/16-off.png", 32: "icons/32-off.png" },
  });
  chrome.action.setTitle({ title: ok ? "Slipstream — connected" : "Slipstream — app not running" });
}
