#!/usr/bin/env bash
# Builds Enquadre.app and enquadre-<version>-macos-<arch>.dmg for one architecture, signing and
# notarizing when credentials are present. Used by the release workflow; runs on any Mac with
# Xcode and dmgbuild 1.6.7, after `cargo build --profile dist --target <aarch64|x86_64>-apple-darwin`.
#
#   packaging/macos/bundle.sh <version> <arm64|x64>
#
# Signing uses the environment the workflow sets: MACOS_CERTIFICATE (base64 .p12),
# MACOS_CERTIFICATE_PASSWORD, APPLE_API_KEY (.p8 contents), APPLE_API_KEY_ID, APPLE_API_ISSUER.
# Without them the app is ad-hoc signed, which runs after a right-click > Open.
set -euo pipefail
version=$1 arch=$2
case "$arch" in
  arm64) target=aarch64-apple-darwin ;;
  x64) target=x86_64-apple-darwin ;;
  *) echo "Unsupported macOS architecture: $arch" >&2; exit 1 ;;
esac
root=$(cd "$(dirname "$0")/../.." && pwd)
out=$root/dist/macos
app=$out/Enquadre.app
rm -rf "$out" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

cp "$root/target/$target/dist/Enquadre" "$app/Contents/MacOS/Enquadre"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
sed "s/VERSION/$version/g" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"

# App icon from the 1024 px tile.
iconset=$out/Enquadre.iconset && mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size "$root/assets/logo/enquadre-1024.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$root/assets/logo/enquadre-1024.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Enquadre.icns"
rm -rf "$iconset"

if [[ -n "${MACOS_CERTIFICATE:-}" ]]; then
  signing_dir=$(mktemp -d)
  keychain=$signing_dir/signing.keychain-db
  previous=()
  while IFS= read -r line; do
    line=${line#*\"}
    previous+=("${line%\"*}")
  done < <(security list-keychains -d user)
  cleanup_signing() {
    security delete-keychain "$keychain" 2>/dev/null || true
    security list-keychains -d user -s "${previous[@]}"
    rm -r "$signing_dir"
  }
  trap cleanup_signing EXIT
  password=$(openssl rand -hex 16)
  security create-keychain -p "$password" "$keychain"
  security set-keychain-settings -lut 3600 "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  echo "$MACOS_CERTIFICATE" | base64 --decode > "$signing_dir/certificate.p12"
  security import "$signing_dir/certificate.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
  security list-keychains -d user -s "$keychain" "${previous[@]}"
  identity=$(security find-identity -v -p codesigning "$keychain" | awk -F'"' '/Developer ID Application/ {print $2; exit}')
  codesign --force --options runtime --timestamp --entitlements "$root/packaging/macos/entitlements.plist" --sign "$identity" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"

pii_src=$root/target/$target/dist/enquadre-pii
if [[ -f "$pii_src" ]]; then
  pii_stage=$out/pii-stage && mkdir -p "$pii_stage"
  cp "$pii_src" "$pii_stage/enquadre-pii"
  if [[ -n "${MACOS_CERTIFICATE:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$identity" "$pii_stage/enquadre-pii"
  else
    codesign --force --sign - "$pii_stage/enquadre-pii"
  fi
  codesign --verify --strict "$pii_stage/enquadre-pii"
  tar -czf "$out/enquadre-pii-$version-macos-$arch.tar.gz" -C "$pii_stage" enquadre-pii
  rm -rf "$pii_stage"
fi

# dmgbuild writes the Finder layout without opening a window. ULMO requires macOS 10.15,
# below the app's macOS 12 minimum. Both resolutions of the background are included.
dmg=$out/enquadre-$version-macos-$arch.dmg
dmgbuild -s "$root/packaging/macos/dmg-settings.py" -D "app=$app" -D "art=$root/assets/dmg" Enquadre "$dmg"

if [[ -n "${MACOS_CERTIFICATE:-}" ]]; then
  codesign --force --timestamp --sign "$identity" "$dmg"
fi
if [[ -n "${MACOS_CERTIFICATE:-}" && -n "${APPLE_API_KEY:-}" ]]; then
  key=$RUNNER_TEMP/notary.p8 && (umask 077 && printf '%s' "$APPLE_API_KEY" > "$key")
  xcrun notarytool submit "$dmg" --key "$key" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER" --wait --timeout 30m
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
  rm -f "$key"
fi
echo "$dmg"
