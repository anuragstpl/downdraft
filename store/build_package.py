#!/usr/bin/env python3
"""Builds the zip that is uploaded to the Chrome Web Store.

The store refuses a manifest with a `key` field (it assigns its own key, and with it a new
extension ID), so the package is the `extension/` folder with that one field removed.

    python3 store/build_package.py        ->  store/dist/<name>-extension-<version>.zip
"""
import json
import pathlib
import zipfile

root = pathlib.Path(__file__).resolve().parent.parent
src = root / "extension"
manifest = json.loads((src / "manifest.json").read_text(encoding="utf-8"))
manifest.pop("key", None)

slug = manifest.get("short_name", manifest["name"]).lower().replace(" ", "-")
out = root / "store" / "dist" / f"{slug}-extension-{manifest['version']}.zip"
out.parent.mkdir(parents=True, exist_ok=True)

skip = {"EXTENSION_ID", "manifest.json"}
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("manifest.json", json.dumps(manifest, indent=2) + "\n")
    for path in sorted(src.rglob("*")):
        if path.is_file() and path.name not in skip and not path.name.startswith("."):
            z.write(path, path.relative_to(src).as_posix())

print(out)
with zipfile.ZipFile(out) as z:
    for info in z.infolist():
        print(f"  {info.file_size:>7}  {info.filename}")
