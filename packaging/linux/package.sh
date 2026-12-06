#!/usr/bin/env bash
# Packages the release binary as enquadre-<version>-linux-<arch>.tar.xz, .AppImage and .flatpak,
# all three from the same staged files.
#   packaging/linux/package.sh <version> <amd64|arm64>
# Needs curl, xz 5.4+, desktop-file-utils, appstream and flatpak with org.freedesktop.Platform//25.08.
set -euo pipefail
version=$1 label=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
app_id=dev.micr.enquadre
runtime=org.freedesktop.Platform
runtime_branch=25.08
# Pinned AppImage tools, checked by SHA-256 (the same releases OpenVector packages with).
appimagetool_version=1.9.1
appimage_runtime_version=20251108
host=$(uname -m)
case "$host" in
  x86_64) tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
  aarch64) tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  *) echo "Unsupported packaging host: $host" >&2; exit 1 ;;
esac
case "$label" in
  amd64)
    arch=x86_64
    filter=--x86
    runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
  arm64)
    arch=aarch64
    filter=--arm64
    runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *) echo "Unsupported package architecture: $label" >&2; exit 1 ;;
esac
binary=$root/target/dist/Enquadre
if [[ $host != "$arch" ]]; then
  binary=$root/target/$arch-unknown-linux-gnu/dist/Enquadre
fi

name=enquadre-$version-linux-$label
temp=$(mktemp -d)
trap 'rm -r "$temp"' EXIT
out=$temp/out
mkdir "$out"

# Stage: the binary, its license, and the desktop entry, icon and AppStream data under share/.
stage=$temp/$name
install -Dm755 "$binary" "$stage/Enquadre"
install -Dm644 "$root/LICENSE" "$stage/LICENSE"
install -Dm644 "$root/packaging/linux/$app_id.desktop" "$stage/share/applications/$app_id.desktop"
install -Dm644 "$root/packaging/linux/$app_id.metainfo.xml" "$stage/share/metainfo/$app_id.metainfo.xml"
install -Dm644 "$root/assets/logo/enquadre-256.png" "$stage/share/icons/hicolor/256x256/apps/$app_id.png"
desktop-file-validate "$stage/share/applications/$app_id.desktop"
appstreamcli validate --no-net "$stage/share/metainfo/$app_id.metainfo.xml"

tar -cf - -C "$temp" "$name" | xz -T1 "$filter" --lzma2=preset=9e,dict=16MiB > "$out/$name.tar.xz"

download() {
  curl --fail --location --silent --show-error "$1" --output "$2"
  printf '%s  %s\n' "$3" "$2" | sha256sum --check
}
cd "$temp"
download "https://github.com/AppImage/appimagetool/releases/download/$appimagetool_version/appimagetool-$host.AppImage" appimagetool "$tool_sha"
download "https://github.com/AppImage/type2-runtime/releases/download/$appimage_runtime_version/runtime-$arch" appimage-runtime "$runtime_sha"
chmod +x appimagetool
appdir=Enquadre.AppDir
mkdir -p "$appdir/usr"
cp "$stage/Enquadre" "$stage/LICENSE" "$appdir/"
cp -a "$stage/share" "$appdir/usr/"
ln -s Enquadre "$appdir/AppRun"
ln -s "usr/share/applications/$app_id.desktop" "$appdir/$app_id.desktop"
ln -s "usr/share/icons/hicolor/256x256/apps/$app_id.png" "$appdir/$app_id.png"
ln -s "$app_id.png" "$appdir/.DirIcon"
# AppStream was validated above; appimagetool only recognizes the older .appdata.xml name.
# Keep fast Zstandard reads when the AppImage runs. Spend more time compressing at release.
ARCH=$arch APPIMAGE_EXTRACT_AND_RUN=1 ./appimagetool --no-appstream --comp zstd \
  --mksquashfs-opt=-b --mksquashfs-opt=1M \
  --mksquashfs-opt=-Xcompression-level --mksquashfs-opt=19 \
  --runtime-file appimage-runtime "$appdir" "$out/$name.AppImage"

# The binary is already built, so the platform serves as both SDK and runtime. Permissions:
# the tray (StatusNotifierItem), notifications, Show in folder, the screenshot portal through
# Wayland and X11, Start at login (autostart), and saving to Pictures.
flatpak build-init --arch="$arch" flatpak-app "$app_id" "$runtime" "$runtime" "$runtime_branch"
install -Dm755 "$stage/Enquadre" flatpak-app/files/bin/Enquadre
cp -a "$stage/share/." flatpak-app/files/share/
install -Dm644 "$stage/LICENSE" "flatpak-app/files/share/licenses/$app_id/LICENSE"
flatpak build-finish --command=Enquadre --share=ipc --socket=wayland --socket=fallback-x11 --socket=pulseaudio --device=dri \
  --talk-name=org.kde.StatusNotifierWatcher --talk-name=org.freedesktop.Notifications \
  --talk-name=org.freedesktop.FileManager1 --filesystem=xdg-pictures \
  --filesystem=xdg-config/autostart:create flatpak-app
flatpak build-export flatpak-repo flatpak-app stable
flatpak build-bundle --arch="$arch" --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
  flatpak-repo "$out/$name.flatpak" "$app_id" stable
mkdir -p "$root/dist/linux"
mv "$out/$name."* "$root/dist/linux/"
ls -l "$root/dist/linux/$name."*
