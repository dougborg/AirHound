#!/bin/sh
set -eu
cd "$(dirname "$0")"
swift build -c release
bin_path=$(swift build -c release --show-bin-path)
app=dist/AirHound.app
# Only replace this script's generated bundle; avoid stale resources/signatures.
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin_path/AirHound" "$app/Contents/MacOS/AirHound"
# The app uses its own standard Resources directory; swift run uses Bundle.module.
cp Sources/AirHoundApp/Resources/example.ndjson "$app/Contents/Resources/example.ndjson"
cp Info.plist "$app/Contents/Info.plist"
python3 build-metadata.py "$app/Contents/Info.plist"
# Pass a built backend explicitly; never embed a stale binary by guessing a path.
if [ "$#" -gt 0 ]; then
  test -x "$1" || { printf 'Backend is not executable: %s\n' "$1" >&2; exit 1; }
  service="$app/Contents/MacOS/AirHound Service.app"
  mkdir -p "$service/Contents/MacOS"
  cp "$1" "$service/Contents/MacOS/airhound-hostd"
  cp ../../hostd/macos/Info.plist "$service/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier tools.airhound.service' "$service/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleName AirHound Service' "$service/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c 'Add :CFBundleDisplayName string AirHound Service' "$service/Contents/Info.plist"
  python3 build-metadata.py "$service/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c 'Set :AirHoundBuildComponent macos_service' "$service/Contents/Info.plist"
  codesign --force --sign - "$service"
  if [ "${2:-}" = "--release-archive" ]; then
    # Release archives contain regular files only. The GUI uses the nested
    # service directly and its bundled backend requires macOS 15.
    /usr/libexec/PlistBuddy -c 'Set :LSMinimumSystemVersion 15.0' "$app/Contents/Info.plist"
  else
    # Retain the established CLI path for developer builds.
    mkdir -p "$app/Contents/Helpers"
    ln -s '../MacOS/AirHound Service.app/Contents/MacOS/airhound-hostd' "$app/Contents/Helpers/airhound-hostd"
  fi
fi
codesign --force --sign - "$app"
printf 'Built %s/%s\n' "$PWD" "$app"
