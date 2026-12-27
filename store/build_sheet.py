#!/usr/bin/env python3
"""Turns LISTING.md into submit.html: the same text, with a Copy button on every field.

Open store/submit.html in a browser next to the Chrome Web Store developer dashboard and work
through it from top to bottom.

    python3 store/build_sheet.py
"""
import html
import json
import pathlib
import re
import urllib.parse

here = pathlib.Path(__file__).resolve().parent
text = (here / "LISTING.md").read_text(encoding="utf-8")
manifest = json.loads((here.parent / "extension" / "manifest.json").read_text(encoding="utf-8"))
slug = manifest.get("short_name", manifest["name"]).lower().replace(" ", "-")
zip_name = f"{slug}-extension-{manifest['version']}.zip"


def block_after(marker: str) -> str:
    """The first fenced block that follows `marker`."""
    start = text.index(marker)
    match = re.search(r"```\n(.*?)\n```", text[start:], re.S)
    return match.group(1)


def line_after(marker: str) -> str:
    start = text.index(marker) + len(marker)
    return text[start:].splitlines()[0].strip().strip("`")


permissions = []
for row in re.findall(r"^\| (.+?) \| (.+?) \|$", text, re.M):
    if row[0] in ("Permission", "---"):
        continue
    permissions.append((row[0].replace("`", ""), row[1].replace("`", "")))

esc = html.escape
count = 0


def field(label: str, value: str, big: bool = False) -> str:
    global count
    count += 1
    cls = "value big" if big else "value"
    return (
        f'<div class="field"><div class="label">{esc(label)}'
        f'<button data-copy="v{count}">Copy</button></div>'
        f'<pre class="{cls}" id="v{count}">{esc(value)}</pre></div>'
    )


def file_row(label: str, relative: str) -> str:
    return (
        f'<div class="field"><div class="label">{esc(label)}'
        f'<button data-path="{esc(relative)}">Copy file path</button></div>'
        f'<pre class="value file" data-show="{esc(relative)}">{esc(relative)}</pre></div>'
    )


def note(text_: str) -> str:
    return f'<p class="note">{text_}</p>'


version = manifest["version"]
notes = (here.parent / "RELEASE_NOTES.md").read_text(encoding="utf-8").strip()
# The commit the attached Downdraft.exe was built from, so the release tag points at its exact
# source. Empty means "the newest commit".
RELEASE_COMMIT = "540d99e168274b3ab0b7aa204739a19fe6ed4b69"
release_fields = {"tag": f"v{version}", "title": f"Downdraft {version}", "body": notes}
if RELEASE_COMMIT:
    release_fields["target"] = RELEASE_COMMIT
release_link = "https://github.com/anuragstpl/downdraft/releases/new?" + urllib.parse.urlencode(release_fields)

sections = [
    (
        "First: publish the app download on GitHub",
        note("The store listing sends people to the latest GitHub release for the desktop app, so that release has to exist before you submit.")
        + note(f'Open <a href="{esc(release_link)}" target="_blank">this prepared release form</a> (tag, title and description are already filled in), drag the file below onto "Attach binaries", and press <b>Publish release</b>.')
        + file_row("The app to attach", "..\\target\\release-out\\Downdraft.exe"),
    ),
    (
        "Upload the package",
        note('In the <a href="https://chrome.google.com/webstore/devconsole" target="_blank">developer dashboard</a> press <b>New item</b> and choose this file. In the file window you can paste the path into the "File name" box.')
        + file_row("Package", f"dist\\{zip_name}")
        + note("The dashboard now shows the item's <b>ID</b> (32 letters). Keep it: the desktop app has to trust that ID before the store version can talk to it."),
    ),
    (
        "Store listing",
        note(f"Title and summary are filled in from the package: <b>{esc(manifest['name'])}</b>.")
        + field("Description", block_after("**Description:**"), big=True)
        + note("Category: <b>Tools</b> &nbsp;·&nbsp; Language: <b>English</b>")
        + file_row("Store icon (128×128)", "images\\store-icon-128.png")
        + file_row("Screenshot 1 (1280×800)", "images\\screenshot-1-app-1280x800.png")
        + file_row("Screenshot 2 (1280×800)", "images\\screenshot-2-popup-1280x800.png")
        + file_row("Small promo tile (440×280)", "images\\promo-small-440x280.png")
        + field("Homepage URL", line_after("**Homepage URL:**"))
        + field("Support URL", line_after("**Support URL:**")),
    ),
    (
        "Privacy practices",
        field("Single purpose", block_after("**Single purpose:**"))
        + "".join(field(f"Justification: {name}", why) for name, why in permissions)
        + note("Are you using remote code? <b>No, I am not using remote code.</b>")
        + note("Data usage: tick <b>Authentication information</b> and <b>Web history</b>. Then tick the three certifications at the bottom. They are your declarations as the publisher, so read them first.")
        + field("Privacy policy URL", line_after("**Privacy policy URL:**")),
    ),
    (
        "Distribution",
        note("Payments: <b>Free of charge</b> &nbsp;·&nbsp; Visibility: <b>Public</b> &nbsp;·&nbsp; Regions: <b>All regions</b>"),
    ),
    (
        "Test instructions",
        note("This tab tells the reviewer how to try the extension.")
        + field("Additional instructions", block_after("## 5. Test instructions"), big=True),
    ),
    (
        "Submit",
        note("Press <b>Save draft</b>, then <b>Submit for review</b>. An extension that reads cookies on all sites gets a longer review than a simple one."),
    ),
]

body = "".join(
    f'<section><h2><span>{i}</span>{esc(title)}</h2>{content}</section>' for i, (title, content) in enumerate(sections, 1)
)

page = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{esc(manifest['short_name'])}: Chrome Web Store submission</title>
<style>
  :root {{ --ink:#111827; --dim:#5b6478; --line:#e3e6ef; --bg:#f6f7fb; --accent:#ff7a4d; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; background:var(--bg); color:var(--ink); font:15px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif; }}
  main {{ max-width:860px; margin:0 auto; padding:36px 24px 80px; }}
  h1 {{ font-size:26px; margin:0 0 4px; }}
  .lead {{ color:var(--dim); margin:0 0 28px; }}
  section {{ background:#fff; border:1px solid var(--line); border-radius:16px; padding:22px 24px; margin:0 0 18px; }}
  h2 {{ font-size:18px; margin:0 0 14px; display:flex; align-items:center; gap:10px; }}
  h2 span {{ width:28px; height:28px; border-radius:50%; background:var(--accent); color:#fff; font-size:14px;
            display:inline-flex; align-items:center; justify-content:center; }}
  .note {{ color:var(--dim); margin:0 0 14px; }}
  .note b {{ color:var(--ink); }}
  a {{ color:#4f46e5; }}
  .field {{ margin:0 0 14px; }}
  .label {{ display:flex; justify-content:space-between; align-items:center; font-weight:600; font-size:13.5px; margin:0 0 6px; }}
  button {{ font:600 12.5px system-ui,sans-serif; color:#312e81; background:linear-gradient(90deg,#dbeafe,#ede9fe);
           border:1px solid #c7d2fe; border-radius:9px; padding:6px 14px; cursor:pointer; }}
  button:hover {{ border-color:#818cf8; }}
  button.done {{ background:#dcfce7; border-color:#86efac; color:#166534; }}
  pre.value {{ margin:0; padding:11px 13px; background:var(--bg); border:1px solid var(--line); border-radius:10px;
              white-space:pre-wrap; word-break:break-word; font:13px/1.5 ui-monospace,Consolas,monospace; }}
  pre.big {{ max-height:260px; overflow:auto; }}
</style>
</head>
<body>
<main>
  <h1>{esc(manifest['short_name'])}: Chrome Web Store submission</h1>
  <p class="lead">Work from top to bottom. Each Copy button puts that field on the clipboard, ready to paste into the dashboard.</p>
  {body}
</main>
<script>
  // The folder this page sits in, as a Windows path when opened from disk.
  var folder = decodeURIComponent(location.pathname).replace(/\\/[^\\/]*$/, "");
  var windows = /^\\/[A-Za-z]:/.test(folder);
  if (windows) folder = folder.slice(1).replace(/\\//g, "\\\\");
  function full(relative) {{
    return windows ? folder + "\\\\" + relative : folder + "/" + relative.replace(/\\\\/g, "/");
  }}
  document.querySelectorAll("pre[data-show]").forEach(function (el) {{
    if (location.protocol === "file:") el.textContent = full(el.getAttribute("data-show"));
  }});
  function copy(text, button) {{
    function done() {{
      var old = button.textContent;
      button.textContent = "Copied";
      button.classList.add("done");
      setTimeout(function () {{ button.textContent = old; button.classList.remove("done"); }}, 1400);
    }}
    if (navigator.clipboard && navigator.clipboard.writeText) {{
      navigator.clipboard.writeText(text).then(done, fallback);
    }} else {{
      fallback();
    }}
    function fallback() {{
      var area = document.createElement("textarea");
      area.value = text;
      document.body.appendChild(area);
      area.select();
      document.execCommand("copy");
      area.remove();
      done();
    }}
  }}
  document.querySelectorAll("button[data-copy]").forEach(function (button) {{
    button.addEventListener("click", function () {{
      copy(document.getElementById(button.getAttribute("data-copy")).textContent, button);
    }});
  }});
  document.querySelectorAll("button[data-path]").forEach(function (button) {{
    button.addEventListener("click", function () {{ copy(full(button.getAttribute("data-path")), button); }});
  }});
</script>
</body>
</html>
"""
out = here / "submit.html"
out.write_text(page, encoding="utf-8")
print(out, f"({count} fields)")
