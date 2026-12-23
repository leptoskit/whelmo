#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
generated=.leptoskit/watchos
host=platforms/watchos

for file in Info.plist WatchApp.entitlements WatchHost.xcconfig GeneratedPlugins.swift \
    registrant.rs capabilities.json bundle/app.wasm bundle/runtime.json
do
    if [ ! -s "$generated/$file" ]; then
        echo "error: missing $generated/$file from leptoskit native prepare watchos" >&2
        exit 1
    fi
done

temp=$(mktemp -d "$generated/xcode.XXXXXX")
trap 'rm -rf "$temp"' EXIT

mkdir "$temp/swift-sdk"
sh "$host/stage-sdk.sh" "$PWD/$temp/swift-sdk"
rsync -r --delete "$temp/swift-sdk/" "$generated/swift-sdk/"

cp "$generated/Info.plist" "$temp/Quant-Info.plist"
cp "$generated/WatchApp.entitlements" "$temp/Quant.entitlements"

# Keep the SDK's capabilities, identifier, and version and supply Quant's
# user-facing purpose strings. The current extension uses WidgetKit.
for key in CFBundleDisplayName NSHealthShareUsageDescription NSHealthUpdateUsageDescription \
    NSMotionUsageDescription NSLocationWhenInUseUsageDescription \
    NSLocationAlwaysAndWhenInUseUsageDescription NSBluetoothAlwaysUsageDescription
do
    value=$(plutil -extract "$key" raw "$host/Info.plist")
    plutil -replace "$key" -string "$value" "$temp/Quant-Info.plist"
done
if plutil -type CLKComplicationSupportedFamilies "$temp/Quant-Info.plist" >/dev/null 2>&1; then
    plutil -remove CLKComplicationSupportedFamilies "$temp/Quant-Info.plist"
fi
/usr/libexec/PlistBuddy -c "Merge $host/Complication.entitlements" "$temp/Quant.entitlements"

version=$(plutil -extract CFBundleShortVersionString raw "$temp/Quant-Info.plist")
bundle_id=$(plutil -extract CFBundleIdentifier raw "$temp/Quant-Info.plist")
printf 'MARKETING_VERSION = %s\nQUANT_WATCH_BUNDLE_ID = %s\n' "$version" "$bundle_id" \
    > "$temp/Metadata.xcconfig"

for file in Quant-Info.plist Quant.entitlements Metadata.xcconfig; do
    mv "$temp/$file" "$generated/$file"
done
rsync -r --delete --exclude='.*' assets/app/ "$generated/assets/"
