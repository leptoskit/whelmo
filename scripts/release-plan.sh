#!/usr/bin/env bash
# A third argument selects protected review on the already verified private mount.
# Only legacy signing-only callers may omit it and use the optional bootstrap gate.
set -euo pipefail
fail() {
	echo "release plan: $*" >&2; exit 1
}
case ${WHELMO_RELEASE_PLAN:-} in
'' | false)
	(($# < 3)) || fail 'protected review requires the planner'
	exit 0
	;;
true) ;;
*) fail 'invalid WHELMO_RELEASE_PLAN setting' ;;
esac

source scripts/release-common.sh
target=$1
case "$target" in
ios)
	platform=ios
	distribution=app-store
	app_id=com.whelmo.app
	[[ $# == 1 || ($# == 3 && $2 == app-store) ]] || exit 1
	;;
android)
	platform=android
	distribution=${2-google-play}
	app_id=com.whelmo.android
	[[ $distribution == google-play || $distribution == solana-dapp-store ]] || exit 1
	;;
desktop)
	platform=macos
	distribution=${2-direct}
	app_id=dev.leptoskit.quant
	[[ $distribution == direct || $distribution == mac-app-store ]] || exit 1
	;;
*) exit 1 ;;
esac

export GIT_NO_REPLACE_OBJECTS=1
[[ $(git rev-parse HEAD) == "$GITHUB_SHA" ]]
version=$(read_workspace_version Cargo.toml)
build=$(read_build_number build.json)
[[ $RELEASE_TAG == "v$version" ]]
if (($# < 3)); then
	[[ $distribution != mac-app-store ]] || fail 'missing private request'
	input=$(mktemp)
	trap 'rm -f "$input"' EXIT
	jq -n --arg target "$target" --arg platform "$platform" --arg distribution "$distribution" \
		--arg app_id "$app_id" --arg commit "$GITHUB_SHA" --arg version "$version" --argjson build "$build" '
		{app_id:$app_id, $target, $platform, $distribution, intent:"bootstrap",
			candidate:{$commit, $version, $build}, shipped:null}' >"$input"
	lk release plan --input "$input" | jq -es --slurpfile request "$input" '
		length == 1 and (.[0] |
			.route == "store" and (.release_id | type == "string" and test("\\S")) and
			has("shipped") and
			({app_id, target, platform, distribution, intent, candidate, shipped} == $request[0])
		)' >/dev/null || fail 'a matching store bootstrap plan is required; OTA is disabled'
	exit 0
fi

[[ $# == 3 && $distribution != direct && ${STORE_REQUEST_SHA256:-} =~ ^[a-f0-9]{64}$ ]] ||
	fail 'expected a destination-specific approved request digest'
if compgen -e | grep -E '^(OP_SERVICE_ACCOUNT_TOKEN|GH_TOKEN|GITHUB_TOKEN|LEPTOSKIT_PUBLISH_.*|IOS_DISTRIBUTION_.*|MAS_PROVISIONING_PROFILE_BASE64)$' >/dev/null; then
	fail 'unexpected credentials in protected planner'
fi
[[ $(git rev-parse --is-shallow-repository) == false &&
	$(git rev-parse "refs/tags/$RELEASE_TAG") == "$GITHUB_SHA" ]] || fail 'full tagged release history required'
git diff --quiet HEAD -- Cargo.toml build.json leptoskit.toml || fail 'modified release metadata'
tree=$(git rev-parse 'HEAD^{tree}')
volume=$3
checkout=$(pwd -P)
archive="$volume/requests/$distribution/$STORE_REQUEST_SHA256"
[[ $volume == /* && $volume != "$checkout" && $volume != "$checkout/"* &&
	$(cd "$volume" && pwd -P) == "$volume" ]] || fail 'unsafe or missing private volume'
for directory in "$volume/requests" "$volume/requests/$distribution" "$archive"; do
	[[ ! -L $directory && -d $directory ]] || fail 'unsafe or missing request archive'
done
check_digest() {
	[[ ! -L $1 && -f $1 && -s $1 && $(shasum -a 256 <"$1" | awk '{print $1}') == "$2" ]] ||
		fail 'missing or changed approved bytes'
}
input="$archive/request.json"
check_digest "$input" "$STORE_REQUEST_SHA256"

# Check release identity and containment here. The pinned planner owns the
# native/guest compatibility policy and decides how to treat unknown evidence.
jq -es --arg target "$target" --arg platform "$platform" --arg distribution "$distribution" \
	--arg app_id "$app_id" --arg commit "tree:$tree" --arg version "$version" --argjson build "$build" '
	def evidence:
		.evidence == null or (.evidence |
			keys == ["path","sha256"] and
			(.path | test("\\A[A-Za-z0-9][A-Za-z0-9_-]*(?:\\.[A-Za-z0-9][A-Za-z0-9_-]*)*/receipt\\.json\\z")) and
			(.sha256 | test("\\A[a-f0-9]{64}\\z")));
	def ancestor: (.commit | test("\\A[a-f0-9]{40}\\z")) and evidence;
	length == 1 and (.[0] |
		(keys - ["app_id","target","platform","distribution","intent","candidate","shipped","previous"] == []) and
		.app_id == $app_id and .target == $target and .platform == $platform and
		.distribution == $distribution and .candidate == {$commit,$version,$build} and has("shipped") and
		if .intent == "bootstrap" then .shipped == null and .previous == null
		else
			(.intent | IN("patch","minor","major","breaking")) and
			(.shipped | ancestor and (.version | test("\\A[0-9]+\\.[0-9]+\\.[0-9]+\\z")) and
				(.build | type == "number" and floor == . and . > 0 and . < $build)) and
			(.previous == null or (.previous | ancestor)) and
			([.shipped.evidence.path, .previous.evidence.path] |
				map(select(. != null) | ascii_downcase) | length == (unique | length))
		end
	)' "$input" >/dev/null || fail 'invalid request or stale release identity'
ancestor=$GITHUB_SHA
for field in previous shipped; do
	ref=$(jq -r --arg field "$field" '.[$field].commit // ""' "$input")
	[[ -n $ref ]] || continue
	[[ $ref != "$GITHUB_SHA" && $(git cat-file -t "$ref") == commit ]] || fail 'invalid ancestor'
	git merge-base --is-ancestor "$ref" "$ancestor" || fail 'missing or unrelated release ancestor'
	ancestor=$ref
	evidence=$(jq -r --arg field "$field" '.[$field].evidence.path // ""' "$input")
	if [[ -n $evidence ]]; then
		# The SDK opens the receipt's companion files relative to this directory.
		directory="$archive/${evidence%/*}"
		[[ ! -L $directory && -d $directory ]] || fail 'unsafe or missing evidence directory'
		links=$(find -P "$directory" -type l -print)
		[[ -z $links ]] || fail 'symlink in archived evidence'
		check_digest "$archive/$evidence" "$(jq -r --arg field "$field" '.[$field].evidence.sha256' "$input")"
	fi
done

lk release plan --input "$input" --request-sha256 "$STORE_REQUEST_SHA256" --merged-commit "$GITHUB_SHA" |
	jq -es --slurpfile request "$input" --arg commit "$GITHUB_SHA" '
		# The SDK omits absent previous and evidence fields when serializing.
		def identity:
			{app_id, target, platform, distribution, intent, candidate, shipped, previous} |
			(.shipped, .previous) |=
				if type == "object" and .evidence == null then del(.evidence) else . end;
		($request[0] | .candidate.commit = $commit | identity) as $expected |
		length == 1 and (.[0] |
			.route == "store" and (.release_id | type == "string" and test("\\S")) and
			(.reasons | type == "array") and has("shipped") and
			(identity == $expected))
	' >/dev/null || fail 'matching store plan required for the approved request and merge'
check_digest "$input" "$STORE_REQUEST_SHA256"
