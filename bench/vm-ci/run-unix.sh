#!/usr/bin/env bash
set -euo pipefail

platform=$1
mkdir -p bench-out
read -r version filename package_sha exe_sha < <(python3 - <<'PY'
import json, os
from pathlib import Path
meta = json.loads(Path("pkg/metadata.json").read_text())
if meta["commit"] != os.environ["BENCH_SHA"] or meta["version"] != os.environ["VERSION"]:
    raise SystemExit("Package commit or version differs from the requested build")
print(meta["version"], meta["package_file"], meta["package_sha256"], meta["exe_sha256"])
PY
)
package="pkg/$filename"
printf '%s  %s\n' "$package_sha" "$package" | shasum -a 256 -c -
case "$platform" in
  macos)
    bash bench/mac-latency/build.sh
    harness=bench/mac-latency/MacBench.app
    swift - <<'SWIFT'
import AppKit
func inspectDock() {
    for w in CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as! [[String: Any]] where w["kCGWindowOwnerName"] as? String == "Dock" {
        print(w["kCGWindowName"] ?? "", w["kCGWindowLayer"] ?? "", w["kCGWindowBounds"] ?? "")
    }
}
inspectDock()
let screen = CGDisplayBounds(CGMainDisplayID())
CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: screen.midX, y: screen.midY), mouseButton: .left)?.post(tap: .cghidEventTap)
Thread.sleep(forTimeInterval: 0.5)
inspectDock()
SWIFT
    mkdir mount
    hdiutil attach -nobrowse -readonly -mountpoint "$PWD/mount" "$package"
    trap 'hdiutil detach "$PWD/mount"' EXIT
    app=Enquadre.app
    ditto "mount/$app" "$app"
    hdiutil detach "$PWD/mount"
    trap - EXIT
    codesign --verify --deep --strict "$app"
    executable="$app/Contents/MacOS/Enquadre"
    installed="$app"
    keys=cmd+shift+1
    action=shift+tab,return
    command=(python3)
    ;;
  linux)
    bash bench/vm-ci/setup-linux.sh
    harness="$RUNNER_TEMP/linux-latency"
    installed=app
    mkdir "$installed"
    tar -xf "$package" -C "$installed"
    app="$installed/enquadre-$version-linux-arm64/Enquadre"
    executable="$app"
    keys=ctrl+shift+F9
    action=shift+Tab,return
    command=(xvfb-run -s '-screen 0 1920x1080x24' dbus-run-session -- bash bench/vm-ci/linux-desktop.sh python3)
    ;;
  *) exit 2 ;;
esac
printf '%s  %s\n' "$exe_sha" "$executable" | shasum -a 256 -c -
trial="bench-out/$platform-trial"
"${command[@]}" bench/vm-ci/unix.py --app "$app" --harness "$harness" \
  --output "$trial" --keys "$keys" --action "$action"
python3 bench/vm-ci/receipts.py "$platform" enquadre "$version" arm64 --package "$package" \
  --installed "$installed" --output "bench-out/$platform-candidate.json" "$trial"
