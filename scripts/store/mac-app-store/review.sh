#!/usr/bin/env bash
# Only called by mac-app-store.yml after the protected main release.
set -euo pipefail
umask 077
token=${OP_SERVICE_ACCOUNT_TOKEN:-}
unset OP_SERVICE_ACCOUNT_TOKEN
source scripts/release-common.sh

fail() {
	echo "Mac App Store: $*" >&2; exit 1
}
digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
regular() { [[ -s $1 && -f $1 && ! -L $1 ]]; }
phase=${1:?missing phase}
[[ $GITHUB_EVENT_NAME == push && $GITHUB_REF == refs/heads/main &&
	$GITHUB_REPOSITORY == leptoskit/whelmo &&
	$GITHUB_WORKFLOW_REF == "$GITHUB_REPOSITORY/.github/workflows/release.yml@refs/heads/main" &&
	$GITHUB_RUN_ID =~ ^[1-9][0-9]*$ && $GITHUB_RUN_ATTEMPT =~ ^[1-9][0-9]*$ &&
	$GITHUB_SHA =~ ^[a-f0-9]{40}$ && $(git rev-parse HEAD) == "$GITHUB_SHA" &&
	${RUNNER_ENVIRONMENT:-} == self-hosted ]] || fail 'untrusted workflow or checkout'
[[ ${MAS_REVIEW:-} == true && ${WHELMO_RELEASE_PLAN:-} == true ]] || fail 'protected review and plan required'
[[ -z ${MAS_PROVISIONING_PROFILE_BASE64:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID:-} &&
	-z ${LEPTOSKIT_PUBLISH_APPLE_KEY_ID:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} ]] || fail 'ambient credentials'
version=$(read_workspace_version Cargo.toml)
build=$(read_build_number build.json)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $RELEASE_TAG == "v$version" && $build != 1 &&
	$(git rev-parse "refs/tags/$RELEASE_TAG") == "$GITHUB_SHA" ]] || fail 'wrong tag or consumed Apple build'
git diff --quiet HEAD -- || fail 'modified checkout'
tree=$(git rev-parse 'HEAD^{tree}')
team=3DM9TGDHP3
bundle=dev.leptoskit.quant
app=6848247378
[[ $MAS_TEAM_ID == "$team" && $MAS_CATEGORY =~ ^public\.app-category\.[a-z][a-z0-9-]*$ &&
	$MAS_ENCRYPTION =~ ^(true|false)$ && $MAS_NETWORK_CLIENT =~ ^(true|false)$ &&
	$MAS_PROFILE_SHA256 =~ ^[0-9a-f]{64}$ && $MAS_ENTITLEMENTS_SHA256 =~ ^[0-9a-f]{64}$ &&
	$MAS_LK_SHA256 =~ ^[0-9a-f]{64}$ && $MAS_EXPIRES =~ ^[1-9][0-9]{9}$ &&
	$MAS_EXPIRES -gt $(date +%s) ]] || fail 'missing, invalid or expired declarations'
[[ $MAS_APP_IDENTITY == "Apple Distribution: "?*" ($team)" &&
	$MAS_INSTALLER_IDENTITY == "3rd Party Mac Developer Installer: "?*" ($team)" &&
	$MAS_APP_IDENTITY$MAS_INSTALLER_IDENTITY != *[[:cntrl:]]* ]] || fail 'wrong signing identities'
labels=$(printf '%s\n%s\n' "$MAS_APP_IDENTITY" "$MAS_INSTALLER_IDENTITY" | shasum -a 256 | awk '{print $1}')
approval="confirmed:mac-app-store:desktop:macos:$app:$bundle:$team:$RELEASE_TAG:$build:tree:$tree"
approval+=":$MAS_CATEGORY:$MAS_ENCRYPTION:$MAS_NETWORK_CLIENT:$MAS_PROFILE_SHA256:$MAS_ENTITLEMENTS_SHA256"
approval+=":$labels:$MAS_LK_SHA256:$MAS_EXPIRES:sandbox-capture-audited:no-daemon:mac-screenshots:manual-release"
[[ ${STORE_REQUEST_SHA256:-} =~ ^[a-f0-9]{64}$ ]] || fail 'missing protected request digest'
approval+=":request:$STORE_REQUEST_SHA256"
[[ ${MAS_APPROVAL:-} == "$approval" ]] || fail 'owner approval required for this exact release'
identity="$approval:$GITHUB_SHA:$GITHUB_RUN_ID"
work="${RUNNER_TEMP:?}/whelmo-mas"
proof() { printf '%s\n%s\n%s\n' "$identity" "$GITHUB_RUN_ATTEMPT" "$1"; }

# Reruns cannot interpret a lost slot or upload claim as permission to start over.
if [[ $phase == history ]]; then
	bash scripts/release-trigger.sh check
	mkdir "$work"
	proof history >"$work/source"
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -ers --argjson attempt "$GITHUB_RUN_ATTEMPT" '
				[.[].jobs[] | select(.run_attempt < $attempt)] | select(length > 0) |
				def ran($name): any(.[].steps[]?; .name == $name and .conclusion != "skipped");
				[ran("Sign and retain Mac App Store package"), ran("Submit or resume verified Mac App Store package")] | @tsv
			' >"$work/previous"
	else
		printf 'false\tfalse\n' >"$work/previous"
	fi
	exit 0
fi
proof history | cmp -s - "$work/source" || fail 'current publication check required'
read -r packaged submitted <"$work/previous"
[[ $packaged =~ ^(true|false)$ && $submitted =~ ^(true|false)$ ]] || fail 'invalid run history'
lk_path=$(command -v lk)
sdk=$(python3 scripts/leptoskit_sdk.py version)
[[ $sdk != 0.5.1 && $lk_path == /* && $(digest "$lk_path") == "$MAS_LK_SHA256" &&
	$(lk --version) == "leptoskit $sdk" && $(monosecret --version) == 'monosecret 0.5.4' ]] ||
	fail 'reviewed CLI and matching SDK pins required'
volume=${MAS_VOLUME:?}
[[ $volume == /* && $(cd "$volume" && pwd -P) == "$volume" && $volume != "$PWD" && $volume != "$PWD/"* ]] ||
	fail 'invalid custody volume'
read -r device perms owner <<<"$(stat -f '%d %Lp %u' "$volume")"
parent=$(stat -f '%d' "$volume/..")
[[ $device =~ ^[0-9]+$ && $parent =~ ^[0-9]+$ && $device != "$parent" &&
	$perms == 700 && $owner == "$EUID" ]] || fail 'missing private mount'
slot="$volume/build-$build"
pkg="$slot/whelmo.pkg"
receipt() { printf '%s\n%s\n' "$identity" "$1"; }
retained() {
	[[ -d $slot && ! -L $slot ]] || fail 'invalid signing claim'
	regular "$pkg" || fail 'missing signed package'
	regular "$slot/receipt" || fail 'missing package receipt'
	sha=$(digest "$pkg")
	receipt "$sha" | cmp -s - "$slot/receipt" || fail 'conflicting release or package digest'
}
scoped() {
	local scope=$1
	shift
	[[ -n $token ]] || fail 'missing protected provider token'
	OP_SERVICE_ACCOUNT_TOKEN="$token" monosecret run --file scripts/store/mac-app-store/monosecret.toml \
		--profile "$scope" --scope "$scope" --reason "whelmo Mac App Store $scope $GITHUB_SHA build $build" \
		-- "$@" >/dev/null 2>&1 || fail "$scope failed, inspect private claims before recovery"
}

if [[ $phase == build || $phase == preflight ]]; then
	[[ -z $token ]] || fail 'credential-free step required'
	bash scripts/release-plan.sh desktop mac-app-store "$volume"
fi
case "$phase" in
build)
	if [[ -e $slot || -L $slot ]]; then
		retained
		exit 0
	fi
	[[ $packaged == false && $submitted == false ]] || fail 'lost signing claim'
	source scripts/store/mac-app-store/build.sh
	build_unsigned
	fingerprint=$(inspect_app)
	proof "$fingerprint" >"$work/build"
	echo package=true >>"$GITHUB_OUTPUT"
	exit 0
	;;
package)
	source scripts/store/mac-app-store/build.sh
	fingerprint=$(inspect_app)
	proof "$fingerprint" | cmp -s - "$work/build" || fail 'current unsigned build required'
	[[ $packaged == false && $submitted == false ]] || fail 'signing already attempted'
	trap 'rm -f "$work/profile.provisionprofile" "$work/decoded.plist" "$work/whelmo.pkg"' EXIT
	scoped signing bash scripts/store/mac-app-store/package.sh "$work" "$slot" "$build" "$team" \
		"$MAS_APP_IDENTITY" "$MAS_INSTALLER_IDENTITY" "$MAS_PROFILE_SHA256" "$MAS_ENTITLEMENTS_SHA256" "$MAS_EXPIRES"
	regular "$work/whelmo.pkg" || fail 'missing signed package'
	sha=$(digest "$work/whelmo.pkg")
	(
		set -C
		cat "$work/whelmo.pkg" >"$pkg"
	)
	[[ $(digest "$pkg") == "$sha" ]] || fail 'package copy mismatch'
	(
		set -C
		receipt "$sha" >"$slot/receipt"
	)
	retained
	exit 0
	;;
preflight | submit) ;;
*) fail 'unknown phase' ;;
esac

retained
operation=submit
if [[ -e $slot/attempted || -L $slot/attempted ]]; then
	[[ -d $slot/attempted && ! -L $slot/attempted ]] || fail 'invalid attempt claim'
	operation=resume
else
	[[ $submitted == false ]] || fail 'lost submission claim'
fi
if [[ -e $slot/completed || -L $slot/completed ]]; then
	[[ $operation == resume && -d $slot/completed && ! -L $slot/completed ]] || fail 'invalid completion'
	exit 0
fi
args=(--app-target desktop publish apple --platform macos --artifact "$pkg" --sha256 "$sha"
	--team-id "$team" --app-id "$app" --bundle-id "$bundle" --marketing-version "$version" --build-number "$build")
if [[ $phase == preflight ]]; then
	lk "${args[@]}" --preflight
	proof "$operation:$sha" >"$work/preflight"
	echo submit=true >>"$GITHUB_OUTPUT"
	exit 0
fi
proof "$operation:$sha" | cmp -s - "$work/preflight" || fail 'current credential-free preflight required'
args+=(--submit --declarations-confirmed)
if [[ $operation == resume ]]; then args+=(--resume); fi
# shellcheck disable=SC2016
scoped submission bash -euo pipefail -c '
	slot=$1 operation=$2 expiry=$3
	shift 3
	[[ -z ${OP_SERVICE_ACCOUNT_TOKEN:-} && -z ${MAS_PROVISIONING_PROFILE_BASE64:-} &&
		-n ${LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID:-} && -n ${LEPTOSKIT_PUBLISH_APPLE_KEY_ID:-} &&
		-n ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} && $expiry -gt $(date +%s) ]]
	if [[ $operation == submit ]]; then mkdir "$slot/attempted"; fi
	exec lk "$@"
' mac-review "$slot" "$operation" "$MAS_EXPIRES" "${args[@]}"
mkdir "$slot/completed"
