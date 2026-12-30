#!/usr/bin/env bash
# Sourced by review.sh in the isolated signing job.
: "${bundle:?}" "${version:?}" "${build:?}" "${work:?}" "${team:?}"
app_path=.leptoskit/macos/App.app
check_plist() {
	plutil -convert json -o - "$1" | jq -e --arg bundle "$bundle" --arg version "$version" \
		--arg build "$build" --arg category "$MAS_CATEGORY" --argjson encryption "$MAS_ENCRYPTION" '
		.CFBundleIdentifier == $bundle and .CFBundleExecutable == "App" and
		.CFBundleShortVersionString == $version and .CFBundleVersion == $build and
		.CFBundleSupportedPlatforms == ["MacOSX"] and .LSApplicationCategoryType == $category and
		.ITSAppUsesNonExemptEncryption == $encryption and
		(all(keys[]; test("UsageDescription|SMPrivilegedExecutables|NSExtension|MachServices") | not))
	' >/dev/null || fail 'unexpected macOS metadata or permissions'
}

build_unsigned() {
	regular "$MAS_ENTITLEMENTS" || fail 'missing approved entitlements'
	cp "$MAS_ENTITLEMENTS" "$work/Store.entitlements"
	[[ $(digest "$work/Store.entitlements") == "$MAS_ENTITLEMENTS_SHA256" ]] || fail 'wrong entitlements'
	plutil -convert json -o - "$work/Store.entitlements" | jq -e --arg team "$team" --arg bundle "$bundle" \
		--argjson network "$MAS_NETWORK_CLIENT" '
		. == ({"com.apple.security.app-sandbox":true, "com.apple.application-identifier":($team+"."+$bundle),
			"com.apple.developer.team-identifier":$team} +
			if $network then {"com.apple.security.network.client":true} else {} end)
	' >/dev/null || fail 'unaudited sandbox capabilities'
	[[ $(readlink platforms/macos/Info.plist) == ../../.leptoskit/macos/Info.plist &&
		! -L .leptoskit && ! -e .leptoskit/macos && ! -L .leptoskit/macos ]] || fail 'expected clean host'
	export WHELMO_MAC_APP_STORE=true LEPTOSKIT_APP_TARGET=desktop MAS_BUILD="$build"
	jq -n --arg root "$PWD" '{hook:"generate",context:{platform:"macos",$root}}' | platforms/macos/quant-macos-info
	check_plist .leptoskit/macos/Info.plist
	# The widget shares a folder with the app through a sandbox exception that
	# the Mac App Store does not grant.
	lk --app-target desktop native build macos --release --unsigned --without-widgets --build-number "$build"
}

# Fingerprint all bytes across the job step boundary, including resources.
inspect_app() (
	set -e
	local main="$app_path/Contents/MacOS/App" path kind
	regular "$main" || fail 'missing main executable'
	[[ -x $main && ! -L $app_path && $(file -b "$main") == *Mach-O*executable* ]] || fail 'invalid application'
	check_plist "$app_path/Contents/Info.plist"
	find -s "$app_path/Contents" -print0 >"$work/files"
	while IFS= read -r -d '' path; do
		[[ ! -L $path ]] || fail 'unexpected symlink'
		case "$path" in
		*.app | *.appex | *.xpc | *.framework | *.bundle | *.dylib | *.so | */Helpers | */PlugIns | */Library | */Frameworks)
			fail 'unexpected nested code'
			;;
		esac
		[[ ! -d $path ]] || continue
		[[ -f $path ]] || fail 'unexpected file type'
		if [[ $path != "$main" ]]; then
			kind=$(file -b "$path")
			[[ ! -x $path && $kind != *Mach-O* ]] || fail 'unexpected additional executable'
		fi
		shasum -a 256 "$path"
	done <"$work/files" | shasum -a 256 | awk '{print $1}'
)
