#!/bin/sh
# Copies the Leptoskit Swift packages the watch project links into the empty
# directory $1, from the release Cargo.lock pins, and applies the watch fixes.
# Cargo's own copies are shared between checkouts, so they are never edited.
set -eu

destination=$1
cd "$(dirname "$0")/../.."

metadata=$(cargo metadata --locked --format-version 1 --filter-platform arm64_32-apple-watchos)

for package in leptoskit_bridge_ffi leptoskit_sensor leptoskit_plugin_battery \
    leptoskit_plugin_ble leptoskit_plugin_health leptoskit_plugin_location \
    leptoskit_plugin_pedometer leptoskit_plugin_secure_store leptoskit_plugin_sensors \
    leptoskit_plugin_thermal leptoskit_plugin_watch_sync leptoskit_plugin_wearable
do
    # Cargo names a crates.io package's folder after its version as well.
    manifest=$(
        printf '%s\n' "$metadata" | jq -r --arg name "$package" \
            '.packages[] | select(.name == $name) | .manifest_path'
    )
    source=${manifest%/Cargo.toml}
    if [ ! -f "$source/Package.swift" ]; then
        echo "error: no Swift package for $package in '$source'" >&2
        exit 1
    fi
    mkdir "$destination/$package"
    rsync -r --exclude='.*' "$source/" "$destination/$package/"
done

if ! patch -d "$destination" -p1 -F0 -s -f < platforms/watchos/sdk-watchos.patch; then
    echo "error: platforms/watchos/sdk-watchos.patch does not fit the pinned Leptoskit release" >&2
    exit 1
fi
