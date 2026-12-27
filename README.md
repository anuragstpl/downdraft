# Downdraft

A fast download manager written in Rust, with a Chrome extension that catches downloads in the browser and hands them to the app.

![Downdraft](docs/screenshot.png)

_Downdraft was called Slipstream until version 1.1. Installing 1.1 over it carries the settings and the download list across, removes the old program, and keeps an already loaded browser extension working._

## What it does

- **Many connections per file.** Every download is split into parts that are fetched in parallel (8 by default, up to 32).
- **No idle connections.** A connection that finishes its part takes over half of the largest unfinished part, so all connections stay busy until the last megabyte.
- **No merge step.** Each connection writes straight to its own offset in the final file. On NTFS the file is marked sparse first, so a multi-gigabyte download starts instantly instead of waiting for Windows to zero-fill it.
- **Catches browser downloads.** The extension intercepts downloads in Chrome, Edge and Brave, including the cookies, referrer and user agent the server expects.
- **Never loses a download.** Before the browser lets go of a file, the app proves it can fetch the same file. If it cannot (a link that only works inside the browser session, a login page), the browser simply keeps the download.
- **Pause, resume, survive restarts.** Progress is saved every few seconds; unfinished downloads continue when the app opens again.
- **Queue, speed limit, search, file-type filters, right-click menu, live speed graphs.**

How much faster it is depends on the server. On servers that throttle each connection the gain is close to linear: the bundled test server caps a connection at 2 MB/s, and the same 64 MB file takes 32 s with 1 connection, 4 s with 8 and 2 s with 16. On a server that already fills your line with one connection, there is nothing left to gain.

## Download

**Windows:** download [Downdraft.exe](https://github.com/anuragstpl/downdraft/raw/main/downloads/Downdraft.exe) and start it. It is a single file and needs no installation. Windows may ask for confirmation the first time, because the file is not code-signed. Its checksum is in `downloads/Downdraft.exe.sha256`.

**Linux and macOS:** build it from source, see below.

Then connect Chrome as described under [Connect Chrome](#connect-chrome). What the app and the extension do with your data is in the [privacy policy](PRIVACY.md).

## Run it from source

You need [Rust](https://rustup.rs) (stable). On Windows that includes the Visual Studio C++ build tools rustup asks for.

```
cargo run --release
```

The first build takes a few minutes. The finished program is `target/release/downdraft` (`downdraft.exe` on Windows) and needs nothing else next to it: fonts, icons and the browser extension are inside the executable.

### Install on Windows

Double-click `install.cmd`. It builds the app, copies it to `%LOCALAPPDATA%\Programs\Downdraft`, adds a Start menu shortcut and starts it. No administrator rights are needed; what it did is written to `install-log.txt`. `uninstall.cmd` removes it again.

### Connect Chrome

1. In the app open **Settings → Browser** and press **Set up**. The app writes the extension to its data folder, opens that folder and copies `chrome://extensions` to the clipboard.
2. In Chrome, paste `chrome://extensions` into the address bar and switch on **Developer mode** (top right).
3. Press **Load unpacked** and choose the folder that opened.

You can also load the `extension/` folder of this repository directly; it is the same extension. Edge and Brave work the same way (`edge://extensions`, `brave://extensions`).

The extension's popup shows whether the app is reachable, lets you switch catching on and off, and sets the smallest file size worth handing over (1 MB by default).

## Use it

| | |
|---|---|
| Add a link | **Add download**, `Ctrl+N`, or just `Ctrl+V` in the window with a link on the clipboard |
| Several links | One per line in the Add dialog |
| From the browser | Download as usual, or right-click a link → **Download link with Downdraft** |
| Pause / resume | Buttons on each row, `Space` for the selected row, or the two buttons in the top bar for everything |
| Details | Click a row: link, target file, connections, average speed and a speed graph |
| Remove | `×` on the row or `Delete`; finished files stay on disk unless you tick the box |

### Settings

- **Connections per download** (1–32) and **downloads at the same time** (1–10).
- **Speed limit** in KB/s across all downloads.
- **Continue unfinished downloads on launch.**
- **Start with Windows**, so the browser can always hand downloads over.
- **Browser**: port of the local bridge (47615), whether the window comes to the front on a caught download, and which extension IDs are trusted.

### Command line

```
downdraft --cli <URL> [-o FOLDER] [-n NAME] [-c CONNECTIONS] [--limit KB/s]
downdraft --headless        # engine + browser bridge, no window
downdraft --minimized       # what "Start with Windows" uses
```

`cargo build --release --no-default-features` builds a small command-line-only binary without the window.

## How the browser hand-over works

The app listens on `127.0.0.1:47615` only. When Chrome is about to save a file, the extension sends the app the final URL, file name, size, cookies, referrer and user agent. The app requests the first byte with exactly those headers; if the answer is the expected file, it replies "ok", the extension cancels Chrome's copy, and the download continues in the app. Otherwise Chrome carries on as if nothing happened.

The bridge accepts downloads only from requests whose `Origin` is a trusted extension. Browsers set that header themselves and web pages cannot forge it, so a website cannot push files onto your machine through the bridge. The bundled extension has a fixed ID (`nlhkbgabegfpjjodalaegfcaappbeoch`, pinned by the `key` in its manifest) that the app trusts out of the box. If you publish the extension to the Chrome Web Store it gets a new ID (the store does not accept the `key` field); add that ID under **Settings → Browser**.

Session cookies are kept on disk only while a download is unfinished, so it can resume after a restart, and are dropped the moment it completes.

## What it does not do

- Streaming video that the page assembles itself (HLS/DASH, `blob:` links) is not a file download and is not caught.
- Downloads that a site only releases after a form submission stay in the browser, by design (see above).
- Servers without byte-range support are downloaded over a single connection and restart from zero if interrupted. The row says so.
- The browser can only reach the app while the app is running. Use **Start with Windows**, or the download stays in Chrome.

## Project layout

```
src/
  main.rs            entry point: window, --headless, --cli
  applog.rs          downdraft.log: start-up steps and crash reasons
  native_crash.rs    Windows: records native crashes (driver faults) in the log
  config.rs          settings, data folder, start with Windows
  bridge.rs          local HTTP bridge for the extension
  util.rs            file names, formatting, categories
  engine/
    mod.rs           Manager: queue, commands, snapshots for the UI
    task.rs          one download: probe, connections, retries, finalize
    segments.rs      segment table and work stealing
    store.rs         saves the list so downloads survive restarts
    limiter.rs       global speed cap
    fsx.rs           sparse files on NTFS, patient rename
  ui/
    mod.rs           window start-up (renderer choice and fallback), layout, list, cards, toasts
    dialogs.rs       add download, settings, confirm
    widgets.rs       painted buttons, toggles, bars, sparkline
    theme.rs         colours, fonts, style
extension/           Chrome extension (Manifest V3)
assets/logo/         the logo as SVG (full, small, and grey "app not running" versions)
store/               Chrome Web Store submission: package builder, listing text, copy-and-paste sheet, images
downloads/           the ready-built Windows app
tools/
  test_server.py     local server that mimics throttled, flaky and range-less hosts
  e2e_extension.mjs  drives a real Chromium with the extension against the app
  make_icons.sh      regenerates every icon (app, .ico, extension) from assets/logo
```

## Tests

```
cargo test                                   # unit tests

python3 tools/test_server.py &               # then, in another terminal:
cargo test --no-default-features -- --ignored --test-threads 1    # engine against the test server
```

`tools/e2e_extension.mjs` (needs Playwright) loads the extension into Chromium, clicks a download link and checks that the app received the file and Chrome's copy was cancelled.

## Troubleshooting

- **The window does not open.** Every start writes a few lines to `downdraft.log` in the data folder, and a crash leaves its reason there. On Windows the window is drawn with Direct3D 12 only; Vulkan is deliberately not probed, because an outdated Vulkan driver can take the app down before its window exists. If Direct3D fails, or a start dies before the window is up, the app switches to OpenGL by itself (at the latest on the next start) and remembers that in `renderer.txt`; delete that file to start over. `DOWNDRAFT_RENDERER=wgpu` or `glow` forces one. On Windows, `diagnose.cmd` collects the process, port and crash-log details into `diagnose-log.txt`.
- **The extension says "App not running".** Start the app, and check that the port in the popup (Advanced) matches **Settings → Browser**.
- **"Not paired".** The extension was loaded with a different ID. Copy the ID from the popup (Advanced) into **Settings → Browser → Trusted extension IDs**.
- **Data folder.** `%APPDATA%\Downdraft` on Windows, `~/.config/Downdraft` on Linux, `~/Library/Application Support/Downdraft` on macOS. Open it from **Settings → About**.

## Licence

MIT. The Inter typeface (`assets/fonts`) is under the SIL Open Font License; the icons are [Phosphor](https://phosphoricons.com) (MIT).
