Downdraft is a download manager for Windows with a Chrome extension. Every download is fetched over several connections at once and joined on disk.

**Install:** download `Downdraft.exe` below and start it. It is a single file; there is nothing to install. Windows may ask for confirmation the first time because the file is not code-signed.

**Then connect Chrome:** in the app, open Settings → Browser → Set up and follow the three steps in the [README](https://github.com/anuragstpl/downdraft#connect-chrome).

In this version:

- Renamed from Slipstream to Downdraft, with a new logo. Settings and the download list are carried over.
- Finished downloads have a Play / Open button.
- Fixed: the app could close the moment it started on PCs with an older Intel Vulkan driver. On Windows it now draws with Direct3D only and falls back to OpenGL by itself.
- Every start is written to `downdraft.log` in the data folder, so a failed start leaves a reason behind.
