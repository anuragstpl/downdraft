// End-to-end check of the Chrome extension against a running Slipstream app.
//
//   python3 tools/test_server.py &
//   SLIPSTREAM_DATA_DIR=/tmp/ss-e2e ./target/debug/slipstream --headless &
//   NODE_PATH=$(npm root -g) xvfb-run -a node tools/e2e_extension.mjs /tmp/dl-e2e
//
// Needs Playwright (npm i -g playwright) with its Chromium build.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { fileURLToPath } from "node:url";

// `require` (unlike `import`) also finds a globally installed Playwright via NODE_PATH.
const { chromium } = createRequire(import.meta.url)("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const extensionDir = path.resolve(here, "..", "extension");
const downloadDir = process.argv[2] || "/tmp/dl-e2e";
const expectedId = fs.readFileSync(path.join(extensionDir, "EXTENSION_ID"), "utf8").trim();
const shots = process.argv[3] || "/tmp";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const profile = fs.mkdtempSync(path.join(os.tmpdir(), "ss-profile-"));
const context = await chromium.launchPersistentContext(profile, {
  headless: false,
  args: [`--disable-extensions-except=${extensionDir}`, `--load-extension=${extensionDir}`],
});

let failed = false;
const check = (ok, label, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"}  ${label}${extra ? "  " + extra : ""}`);
  if (!ok) failed = true;
};

try {
  let [worker] = context.serviceWorkers();
  if (!worker) worker = await context.waitForEvent("serviceworker", { timeout: 15000 });
  const id = worker.url().split("/")[2];
  check(id === expectedId, "extension ID is the pinned one", id);

  // 1. The service worker can reach the app on 127.0.0.1.
  const ping = await worker.evaluate(async () => {
    try {
      const res = await fetch("http://127.0.0.1:47615/v1/ping", { method: "POST", cache: "no-store" });
      return await res.json();
    } catch (e) {
      return { error: String(e) };
    }
  });
  check(ping.app === "slipstream" && ping.paired === true, "service worker reaches the app and is paired", JSON.stringify(ping));

  // 2. Popup renders and reports the connection.
  const popup = await context.newPage();
  await popup.setViewportSize({ width: 368, height: 560 });
  await popup.goto(`chrome-extension://${id}/popup.html`);
  await popup.waitForFunction(() => !document.getElementById("status").textContent.includes("Checking"), null, {
    timeout: 5000,
  });
  const status = await popup.textContent("#status");
  check(/Connected to Slipstream/.test(status), "popup shows the connection", status);
  await popup.screenshot({ path: path.join(shots, "popup.png") });

  // 3. A click on a download link is caught and handed to the app.
  const page = await context.newPage();
  // Playwright normally takes over downloads itself, which hides them from extensions.
  // Hand them back to the browser so the extension sees what a real user's Chrome would.
  const cdp = await context.newCDPSession(page);
  await cdp.send("Page.setDownloadBehavior", { behavior: "default" });
  worker.on("console", (m) => console.log("  [sw]", m.text()));
  await page.goto("http://127.0.0.1:8765/dl.html");
  await page.click("#dl");
  const target = path.join(downloadDir, "browser-test.bin");
  let appeared = false;
  for (let i = 0; i < 80 && !appeared; i++) {
    await sleep(250);
    appeared = fs.existsSync(target);
  }
  check(appeared, "the app downloaded the file", target);

  await sleep(500);
  const chromeSide = await worker.evaluate(() => chrome.downloads.search({}));
  const leftovers = chromeSide.filter((d) => d.state !== "interrupted");
  check(leftovers.length === 0, "Chrome's own copy was cancelled", JSON.stringify(chromeSide.map((d) => d.state)));

  const last = await worker.evaluate(() => chrome.storage.local.get("last"));
  check(last.last && last.last.ok === true, "extension recorded a successful hand-over", JSON.stringify(last.last));

  // 4. With capture switched off the browser keeps its download.
  await worker.evaluate(() => chrome.storage.sync.set({ enabled: false }));
  const before = fs.readdirSync(downloadDir).length;
  await page.click("#dl");
  await sleep(2500);
  check(fs.readdirSync(downloadDir).length === before, "capture off → nothing sent to the app");
  await worker.evaluate(() => chrome.storage.sync.set({ enabled: true }));
} catch (e) {
  console.log("ERROR", e.message);
  failed = true;
} finally {
  await context.close();
}
process.exit(failed ? 1 : 0);
