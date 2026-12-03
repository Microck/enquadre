<div align="center">
  <img src=".github/assets/enquadre-logo.png" width="128" height="128" alt="enquadre logo">
  <h1>enquadre</h1>
  <p>a fast, offline screenshot tool for windows, macos and linux that refuses to turn into a bloated suite.</p>
  <p>
    <a href="https://github.com/Microck/enquadre/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/release/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=dark"><img src="https://shieldcn.dev/github/release/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=light" alt="release"></picture></a>
    <a href="https://github.com/Microck/enquadre/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/downloads/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=dark"><img src="https://shieldcn.dev/github/downloads/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=light" alt="total downloads"></picture></a>
    <a href="https://github.com/Microck/enquadre/actions/workflows/release.yml"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/ci/Microck/enquadre.svg?workflow=release.yml&amp;branch=main&amp;variant=secondary&amp;size=xs&amp;logo=false&amp;mode=dark"><img src="https://shieldcn.dev/github/ci/Microck/enquadre.svg?workflow=release.yml&amp;branch=main&amp;variant=secondary&amp;size=xs&amp;logo=false&amp;mode=light" alt="ci status"></picture></a>
    <a href="LICENSE"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/license/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=dark"><img src="https://shieldcn.dev/github/license/Microck/enquadre.svg?variant=secondary&amp;size=xs&amp;logo=false&amp;mode=light" alt="license"></picture></a>
  </p>
</div>

---

most screenshot tools eventually grow into 500 mb suites with accounts, cloud drives and background processes sitting in ram all day. enquadre stays a screenshot tool: press a shortcut, drag a region or click a window, then copy it, save it or open it in the editor. it works offline, needs no account and sends no telemetry. direct installs check github releases once a day for a newer version without downloading anything (turn it off in settings; package-manager installs skip checks), and nothing else touches the network unless you set up an after-capture command.

[documentation](https://enquadre.micr.dev/docs) | [benchmarks](https://enquadre.micr.dev/benchmarks/) | [releases](https://github.com/Microck/enquadre/releases) | [changelog](CHANGELOG.md)

## why

on one windows pc running 13 screenshot tools with default settings, enquadre 0.1.9 showed the frozen capture in 64.8 ms, faster than ksnip (120.6 ms), snipaste (135.6 ms), flameshot (136.1 ms), sharex (194.1 ms) and picpick (842 ms). on a macbook it took 45.3 ms against shottr's 53.3 ms and cleanshot x's 58.3 ms, and in an ubuntu vm 67.6 ms against ksnip's 137.4 ms and flameshot's 202.5 ms. sitting idle in the windows tray it used 1.2 MiB of ram against 5.4 to 162 MiB for the rest, and shipped as a 1.9 mb x64 installer compared to sharex's 168 mb. the tray is plain native code with no ui framework loaded, and the editor spawns in its own process and exits when closed. every measurement and raw run is on the [benchmarks page](https://enquadre.micr.dev/benchmarks/).

- press a shortcut to drag a region or click a window, with snapping to windows and panes and a magnifier for pixel-exact edges
- pick copy, save or edit from a small bar under the selection, or skip the bar with quick copy and quick save
- mark up captures in the editor with arrows, text, rectangles, highlights, redaction, crop, numbered steps, spotlight, pasted images and a background frame
- copy text from a capture with system ocr or the optional offline PaddleOCR download
- run your own shell command after every capture, for example an upload that puts the returned link on your clipboard

## scope

a screenshot tool should be obvious the first time you press the shortcut and stay simple for good. updates fix bugs, cut latency or footprint, and add small quality-of-life refinements. enquadre will not add cloud accounts, built-in upload hosting, screen recording suites or ai gimmicks.

## install

download the build for windows, macos or linux from [releases](https://github.com/Microck/enquadre/releases/latest).

| platform | package | default shortcut |
| --- | --- | --- |
| windows 10 and 11, x64 and arm64 | installer (`-Setup.exe`) or portable zip | **Ctrl+PrtSc** |
| macos 12+, apple silicon | `.dmg` (arm64) | **Cmd+Shift+1** |
| macos 12+, intel | `.dmg` (x64) | **Cmd+Shift+1** |
| linux, amd64 and arm64 | AppImage, Flatpak or `.tar.xz` | **Ctrl+Shift+F9** (X11) |

release files follow `enquadre-<version>-<platform>-<arch>`, and each release includes `SHA256SUMS.txt`. the x64 windows installer is 1.9 mb and needs no admin rights. the portable zip holds the same executable, and both read settings from the same folder. macos builds are signed and notarized.

the first launch opens a welcome window where you set the shortcut and turn on start at login. on macos it also asks for screen recording permission.

on linux, the tray requires a statusnotifieritem host such as kde, xfce, cinnamon or gnome with the appindicator extension. wayland does not provide global shortcuts to apps, so bind a key to `Enquadre --capture` in your desktop keyboard settings. the welcome window shows the exact command for your install. update checks on direct linux installs (AppImage and `.tar.xz`) require `curl`; Flatpak and distro packages defer to their package manager.

## capture

| key | action |
| --- | --- |
| drag | select a region |
| click | select the window under the pointer |
| Ctrl+C (Cmd+C on macos) | copy the selection |
| enter | activate the focused action (copy by default) |
| tab, space | move between copy, save and edit, and press the focused one |
| arrows | move the selection by a pixel (Ctrl: 10 px) |
| Shift+arrows | resize the selection by a pixel (Ctrl: 10 px) |
| space while dragging | move the selection instead of resizing it |
| r | bring back the last region |
| w | turn window snapping on or off |
| m | turn the magnifier on or off |
| esc | cancel and return to the previous window |

**quick copy** and **quick save** skip the bar under the selection and run as soon as you release the mouse button, on either the main shortcut or their own. **delay before capture** counts down 1 to 10 seconds first so you can open a menu or hover over a button. click the "saved" notification or pick **show last saved file** from the tray menu to find a saved file.

## edit

the editor runs in its own process so the tray stays small while idle. every drawing stays editable until you copy or save, so you can select it to move, resize, restyle, reorder, duplicate or delete it. press **Ctrl+Shift+C** to copy text from the capture using system ocr or the optional PaddleOCR download. see the [docs](https://enquadre.micr.dev/docs/editor) for the full shortcut list.

## after capture

enquadre sends no telemetry and never uploads captures on its own, but it can run your command after every copy or save. set the command in **settings...** or `settings.txt`:

```text
after curl -s -F file=@{file} https://example.com/upload
```

enquadre replaces `{file}` with the quoted path to the image. when the command prints a link, enquadre puts that link on the clipboard in place of the image.

## settings

open **settings...** in the tray menu to change any option. enquadre stores settings as plain text in `settings.txt` inside `%LOCALAPPDATA%\Enquadre` on windows, `~/Library/Application Support/Enquadre` on macos or `~/.config/Enquadre` on linux.

## building from source

```bash
git clone https://github.com/Microck/enquadre.git
cd enquadre
cargo build --release --locked
```

windows builds need the msvc toolchain and the windows sdk. linux builds need the gpui system libraries and a one-line `xattr` patch. the [build guide](https://enquadre.micr.dev/docs/building) has the steps.

## credits

the editor layout follows [edit.here](https://github.com/opencoredev/edit.here), licensed under mit. icons come from [hugeicons](https://hugeicons.com) free icons under mit, and the inter and [ioskeley mono](https://github.com/ahatem/IoskeleyMono/releases/tag/v2.2.0) fonts use the sil open font license. the app bundles a subset of ioskeley mono medium based on the previous bundled font’s character map.

## license

copyright (c) 2026 Microck.

enquadre is licensed under the [GNU Affero General Public License, version 3 only](LICENSE). third-party components keep their own licenses.
