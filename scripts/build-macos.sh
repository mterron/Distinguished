#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || { echo 'Install Rust/Cargo' >&2; exit 1; }

# Format rust code
find . -name '*.rs' -exec rustfmt --edition 2024 --style-edition 2024 {} +

# Build backend
printf '\e[1;4mBuilding backend\e[0m\n'
cargo build --manifest-path backend/Cargo.toml --release

# Build TUI
printf '\n\e[1;4mBuilding TUI\e[0m\n'
cargo build --manifest-path tui/Cargo.toml --release
TUI_BIN="tui/target/release/dn"

# Build GUI
[ "$(uname -s)" = Darwin ] || { echo 'Build requires macOS' >&2; exit 1; }
printf '\n\e[1;4mBuilding GUI\e[0m\n'
cd GUI
swift build -c release
BIN="$(swift build -c release --show-bin-path)/Distinguished"
cd -

# Packaging app
printf '\n\e[1;4mPackaginf app\e[0m\n'
APP="build/Distinguished.app"
rm -rf "$APP"
mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Resources"
cp "$BIN" "${APP}/Contents/MacOS/Distinguished"
cp "$TUI_BIN" "${APP}/Contents/MacOS/dn"
chmod 755 "${APP}/Contents/MacOS/dn"
cp GUI/Info.plist "${APP}/Contents/Info.plist"
command -v xcrun >/dev/null 2>&1 || { echo 'Xcode and xcrun are required' >&2; exit 1; }
test -f GUI/Resources/Distinguished.icon/icon.json || { echo 'Missing Icon Composer document' >&2; exit 1; }
xcrun actool "${PWD}/GUI/Resources/Distinguished.icon" --compile "${APP}/Contents/Resources" --platform macosx --minimum-deployment-target 15.0 --target-device mac --app-icon Distinguished --output-partial-info-plist "${PWD}/build/icon-partial.plist" >/dev/null
test -s "${APP}/Contents/Resources/Assets.car" || { echo 'Missing compiled Assets.car' >&2; exit 1; }
/usr/libexec/PlistBuddy -c 'Print :CFBundleIconName' "${APP}/Contents/Info.plist" | grep -qx 'Distinguished'
codesign --force --sign - "${APP}/Contents/MacOS/dn"
codesign --force --sign - "$APP"
touch "$APP"
echo "Created ${APP}"
