# Chrome Web Store submission

Everything to paste into the developer dashboard, in the order the dashboard asks for it.

The quickest way to use this is `store/submit.html`: open it in a browser next to the dashboard and it gives every field below a Copy button.

## 0. Publish the app download first

The listing sends people to the latest GitHub release for the desktop app, so publish that before submitting: on GitHub open **Releases → Draft a new release**, choose the tag `v1.1.0`, paste `RELEASE_NOTES.md` as the description, attach `Downdraft.exe`, and press **Publish release**. `store/submit.html` has a link that fills the form in.

## 1. Upload

Dashboard → **New item** → upload `store/dist/downdraft-extension-1.1.0.zip`
(build it with `python3 store/build_package.py`; it is the `extension/` folder without the `key` field, which the store refuses).

After the upload the dashboard shows the item's **ID** (32 letters). The desktop app only accepts downloads from extension IDs it trusts, so that ID has to be added to the app (Settings → Browser → Trusted extension IDs, or built in as a default) before the store version can talk to it.

## 2. Store listing tab

**Title** (comes from the manifest): Downdraft Download Accelerator

**Summary** (comes from the manifest): Hands your downloads to the Downdraft desktop app, which fetches them over many connections at once.

**Category:** Tools

**Language:** English

**Description:**

```
Downdraft sends the downloads you start in Chrome to the Downdraft desktop app. The app fetches each file over several connections at once and joins the parts on disk, so large files usually arrive several times faster, and an interrupted download continues where it stopped instead of starting over.

HOW IT WORKS
• Click a download link as usual. The extension hands the file to the Downdraft app and removes the copy from Chrome's download bar.
• If the app is not running, or it cannot fetch the file, the download simply stays in Chrome. Nothing is lost.
• Right-click a link, image, video or audio file and choose "Download with Downdraft" to send one file by hand.
• The toolbar button shows whether the app is connected. From there you can pause catching, set a minimum file size, and list file types that should stay in Chrome.

THIS EXTENSION NEEDS THE DESKTOP APP
The extension does not download anything itself. It is the browser half of Downdraft, a download manager for your computer. Get the app here:
https://github.com/anuragstpl/downdraft/releases/latest

PRIVACY
• The extension talks only to the Downdraft app on your own computer (127.0.0.1). There is no server, no account, no analytics and no advertising.
• For each download it gives the app the link, the page the link was on, the file name, type and size, and the cookies of the site the file comes from, so that downloads which need you to be signed in still work.
• The app uses those cookies only to fetch that one file and forgets them when the download has finished.
• Nothing is sent to the developer or to anyone else.
```

**Store icon:** `store/images/store-icon-128.png`

**Screenshots (1280×800):**
1. `store/images/screenshot-1-app-1280x800.png`
2. `store/images/screenshot-2-popup-1280x800.png`

**Small promo tile (440×280):** `store/images/promo-small-440x280.png`

**Homepage URL:** https://github.com/anuragstpl/downdraft

**Support URL:** https://github.com/anuragstpl/downdraft/issues

## 3. Privacy practices tab

**Single purpose:**

```
Hands downloads started in Chrome to the Downdraft desktop download manager running on the same computer, which fetches each file over multiple connections.
```

**Permission justifications:**

| Permission | Justification |
|---|---|
| `downloads` | Needed to notice when a download starts, read its address, file name, type and size, and to cancel and remove Chrome's own copy once the desktop app has confirmed it can fetch the same file. Also used to start a normal Chrome download as a fallback when the app is not available. |
| `cookies` | Many files can only be fetched while signed in. The extension reads the cookies for the address of the file being downloaded and passes them to the Downdraft app on the same computer (127.0.0.1) so the app can fetch that file. The extension does not store cookies and never sends them anywhere else. |
| `contextMenus` | Adds "Download link with Downdraft" and "Download with Downdraft" to the right-click menu of links, images, video and audio. |
| `storage` | Saves the user's own settings (catching on/off, minimum file size, file types to skip, the app's port) and the result of the most recent hand-over, which the popup shows. |
| `alarms` | Once a minute, checks whether the desktop app is running so the toolbar icon is in colour while it is and grey while it is not. A service worker cannot keep a timer alive otherwise. |
| Host permission (`<all_urls>`) | A download can come from any site, and `chrome.cookies.getAll` only returns cookies for hosts the extension has access to. Access to all URLs is therefore needed to read the cookies of the file's site. It also lets the extension reach the app at `http://127.0.0.1`. The extension injects no scripts and reads no page content. |

**Are you using remote code?** No. All code is in the package.

**Data usage.** The extension handles two kinds of user data, both only to hand a download to the app on the same computer:

- **Authentication information**: the cookies of the site a file is downloaded from.
- **Web history**: the address of the file and of the page the link was on.

Tick those two, then tick the three certifications, which are true for this extension:

- I do not sell or transfer user data to third parties, outside of the approved use cases.
- I do not use or transfer user data for purposes that are unrelated to my item's single purpose.
- I do not use or transfer user data to determine creditworthiness or for lending purposes.

These are declarations you make as the publisher, so read them before ticking.

**Privacy policy URL:** https://github.com/anuragstpl/downdraft/blob/main/PRIVACY.md

## 4. Distribution tab

- **Payments:** Free of charge
- **Visibility:** Public (or Unlisted for a first trial: only people with the link can install it)
- **Regions:** All regions

## 5. Test instructions tab (for the reviewer)

```
This extension is the browser half of a desktop download manager and needs the desktop app to do anything.

1. Install the Downdraft app from https://github.com/anuragstpl/downdraft/releases/latest and start it.
2. In the app, open Settings → Browser and add this extension's ID to "Trusted extension IDs" (the ID is shown in the extension popup under Advanced).
3. Start any file download larger than 1 MB in Chrome. The download leaves Chrome's download bar and appears in the Downdraft window.

Without the app running, the popup shows "App not running — downloads stay in Chrome" and Chrome downloads files normally.

No account or login is needed.
```

## 6. Submit

**Submit for review.** A review with access to all sites and cookies usually takes longer than a simple one.
