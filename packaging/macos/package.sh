#!/usr/bin/env bash
set -euo pipefail

version=${RELEASE_VERSION:?}
binary="target/${RUST_TARGET:?}/release/FlexyPad"
output="target/release-assets"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/FlexyPad.app"
iconset="$work/FlexyPad.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset" "$output"
install -m755 "$binary" "$app/Contents/MacOS/FlexyPad"
install -m644 LICENSE "$app/Contents/Resources/LICENSE.txt"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/flexypad.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  doubled=$((size * 2))
  sips -z "$doubled" "$doubled" assets/flexypad.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/FlexyPad.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleExecutable</key><string>FlexyPad</string>
    <key>CFBundleIconFile</key><string>FlexyPad.icns</string>
    <key>CFBundleIdentifier</key><string>com.github.ambyte.flexypad</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>FlexyPad</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"
# Velopack injects its updater before signing. Its 1.2 CLI always requests a
# timestamp, which is not available for our ad-hoc signature.
mkdir "$work/bin"
cat > "$work/bin/codesign" <<'EOF'
#!/usr/bin/env bash
args=()
for arg in "$@"; do
  if [[ "$arg" == --timestamp ]]; then
    args+=(--timestamp=none)
  else
    args+=("$arg")
  fi
done
exec /usr/bin/codesign "${args[@]}"
EOF
chmod +x "$work/bin/codesign"
cat > "$work/flexypad.entitlements" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict/></plist>
EOF
PATH="$work/bin:$PATH" vpk pack --packId FlexyPad --packVersion "$version" --packDir "$app" \
  --runtime "osx-${RELEASE_PLATFORM#macos-}" --channel "$RELEASE_PLATFORM" \
  --packAuthors 'Sergey Gulyaev' \
  --signAppIdentity=- --signEntitlements "$work/flexypad.entitlements" \
  --outputDir "$output"
ditto -x -k "$output/FlexyPad-$RELEASE_PLATFORM-Portable.zip" "$work/verify"
/usr/bin/codesign --verify --deep --strict "$work/verify/FlexyPad.app"
