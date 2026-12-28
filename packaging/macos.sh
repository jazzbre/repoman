#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .temp
export TMPDIR="$PWD/.temp"
export MACOSX_DEPLOYMENT_TARGET=12.0
target="${CARGO_TARGET_DIR:-target}"
bundle="$target/repoman.app"
contents="$bundle/Contents"
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
for architecture in x86_64 aarch64; do
    cargo build --locked --release --target "$architecture-apple-darwin"
done

mkdir -p "$contents/MacOS" "$contents/Resources"
lipo -create "$target/"{x86_64,aarch64}"-apple-darwin/release/repoman" -output "$contents/MacOS/repoman"
lipo "$contents/MacOS/repoman" -verify_arch x86_64 arm64
icons=$(mktemp -d "$TMPDIR/repoman-icons.XXXXXX")
trap 'rm -rf "$icons"' EXIT
mkdir "$icons/repoman.iconset"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ "$scale" == 2 ]]; then suffix="@2x"; fi
        sips -s format png -Z "$((size*scale))" src/ui/repoman.ico \
            --out "$icons/repoman.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil -c icns "$icons/repoman.iconset" -o "$contents/Resources/repoman.icns"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>repoman</string>
    <key>CFBundleIdentifier</key><string>com.ambits.RepoMan</string>
    <key>CFBundleExecutable</key><string>repoman</string>
    <key>CFBundleIconFile</key><string>repoman.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>CFBundleDocumentTypes</key>
    <array><dict>
        <key>CFBundleTypeName</key><string>Repository Folder</string>
        <key>CFBundleTypeRole</key><string>Viewer</string>
        <key>LSHandlerRank</key><string>Alternate</string>
        <key>LSItemContentTypes</key><array><string>public.folder</string></array>
    </dict></array>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"
echo "Built $bundle"
