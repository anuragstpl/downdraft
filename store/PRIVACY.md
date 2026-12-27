# Slipstream privacy policy

_Last updated: 27 December 2026_

Slipstream is a download manager. It has two parts: a desktop app, and a Chrome extension that hands the downloads you start in Chrome to that app. This policy covers both.

**In short: Slipstream has no server. Nothing about you or your downloads is sent to the developer or to any third party.**

## What the Chrome extension handles

When you start a download in Chrome, or choose "Download with Slipstream" from the right-click menu or the popup, the extension passes the following to the Slipstream app running on the same computer, over a connection to `127.0.0.1` that never leaves your machine:

- the address of the file, and the address of the page the link was on
- the file's name, type and size
- your browser's user-agent string
- the cookies Chrome holds for the address of the file, so that a download which needs you to be signed in still works

The extension reads cookies only for the address of the file being downloaded, only at the moment of the download, and does not keep them.

The extension stores your settings (catching on or off, minimum file size, file types to skip, the app's port) in Chrome's extension storage. If you have Chrome sync turned on, Chrome may sync these settings to your Google account, as it does for other extensions. The extension also remembers the name and outcome of the most recent hand-over so the popup can show it.

The extension does not read or change the content of web pages, does not track your browsing, and contains no analytics, advertising or remote code.

## What the desktop app handles

The app keeps a list of your downloads (address, file name, where it was saved, progress) in a file on your computer so that downloads survive a restart. Cookies received from the extension are kept only while a download is unfinished and are removed when it completes. The app also writes a small log of its own start-up steps and errors to a file on your computer.

The app connects only to the servers that host the files you download. It sends nothing to the developer: no usage statistics, no crash reports, no update checks.

The app listens on your own computer only and accepts downloads only from the Slipstream extension you paired it with. Web pages and other computers on the network cannot push files to it.

## Sharing

None. Slipstream does not sell, transfer or share any data, because it does not collect any.

## Deleting your data

Everything Slipstream stores is on your computer. Removing a download in the app removes it from the list. Uninstalling the extension removes its settings, and deleting the app's data folder (`%APPDATA%\Slipstream` on Windows, `~/.config/Slipstream` on Linux, `~/Library/Application Support/Slipstream` on macOS) removes the rest.

## Changes

If this policy changes, the new version is published at the same address with a new date.

## Contact

[[CONTACT EMAIL]]
