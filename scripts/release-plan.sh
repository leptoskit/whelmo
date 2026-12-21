#!/usr/bin/env bash
# Opt in per protected signing environment once the pinned CLI supports plans.
set -euo pipefail
case ${WHELMO_RELEASE_PLAN:-} in
'' | false) exit 0 ;;
true) ;;
*)
	echo 'invalid WHELMO_RELEASE_PLAN setting' >&2; exit 1
	;;
esac

source scripts/release-common.sh
target=$1
[[ $# == 1 || (($target == android || $target == desktop) && $# == 2) ]] || exit 1
case "$target" in
ios)
	platform=ios
	distribution=app-store
	;;
android)
	platform=android
	distribution=${2-google-play}
	case "$distribution" in
	google-play | solana-dapp-store) ;;
	*)
		echo 'unsupported Android store distribution' >&2; exit 1
		;;
	esac
	;;
desktop)
	platform=macos
	distribution=${2-direct}
	[[ $distribution == direct || $distribution == mac-app-store ]] || exit 1
	;;
*) exit 1 ;;
esac

[[ $(git rev-parse HEAD) == "$GITHUB_SHA" ]]
version=$(read_workspace_version Cargo.toml)
build=$(read_build_number build.json)
[[ $RELEASE_TAG == "v$version" ]]
input=$(mktemp)
trap 'rm -f "$input"' EXIT
jq -n --arg target "$target" --arg platform "$platform" --arg distribution "$distribution" \
	--arg commit "$GITHUB_SHA" --arg version "$version" --argjson build "$build" '
	{app_id:"dev.leptoskit.quant", $target, $platform, $distribution, intent:"bootstrap",
		candidate:{$commit, $version, $build}, shipped:null}' >"$input"
lk release plan --input "$input" | jq -es --slurpfile request "$input" '
	length == 1 and (.[0] |
		.route == "store" and (.release_id | type == "string" and test("\\S")) and
		has("shipped") and
		({app_id, target, platform, distribution, intent, candidate, shipped} == $request[0])
	)' >/dev/null || {
	echo 'a matching store bootstrap plan is required; OTA is disabled' >&2
	exit 1
}
