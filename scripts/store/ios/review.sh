#!/usr/bin/env bash
# Only the protected release job may use the private, write-once review volume.
set -euo pipefail
umask 077
source scripts/release-common.sh

fail() {
	echo "iOS review: $*" >&2; exit 1
}
phase=${1:?missing phase}
provider=${OP_SERVICE_ACCOUNT_TOKEN:-}
unset OP_SERVICE_ACCOUNT_TOKEN
mode=${IOS_REVIEW_MODE:-disabled}
[[ $GITHUB_EVENT_NAME == push && $GITHUB_REPOSITORY == leptoskit/whelmo &&
	$GITHUB_REF == refs/heads/main &&
	$GITHUB_WORKFLOW_REF == "$GITHUB_REPOSITORY/.github/workflows/release.yml@refs/heads/main" &&
	$GITHUB_RUN_ID =~ ^[1-9][0-9]*$ && $GITHUB_RUN_ATTEMPT =~ ^[1-9][0-9]*$ &&
	$GITHUB_SHA =~ ^[0-9a-f]{40}$ && $(git rev-parse HEAD) == "$GITHUB_SHA" ]] ||
	fail 'expected the verified release workflow and checkout'

# A changed environment must not silently downgrade a delivery rerun to signing.
if [[ $phase == history ]]; then
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -ers --argjson attempt "$GITHUB_RUN_ATTEMPT" '
				[.[].jobs[] | select(.run_attempt < $attempt)] |
				select(length > 0) |
				def ran($name): any(.[].steps[]?; .name == $name and .conclusion != "skipped");
				ran("Submit verified iOS IPA for review") as $submission |
				"retained=\($submission or ran("Preflight retained iOS IPA"))",
				"submission=\($submission)"' >>"$GITHUB_OUTPUT"
	fi
	exit 0
fi

if [[ $phase == route && $mode == disabled ]]; then
	[[ ${PREVIOUS_REVIEW:-} != true ]] || fail 'previous delivery requires recovery'
	bash scripts/release-plan.sh ios
	echo 'sign=true' >>"$GITHUB_OUTPUT"
	exit 0
fi

[[ $mode == auto || $mode == submit || $mode == resume ]] || fail 'invalid protected review mode'
[[ $WHELMO_RELEASE_PLAN == true ]] || fail 'review requires the store planner'
[[ $RUNNER_ENVIRONMENT == self-hosted ]] || fail 'private review runner required'
version=$(read_workspace_version Cargo.toml)
build=$(read_build_number build.json)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $RELEASE_TAG == "v$version" &&
	$BUILD_NUMBER == "$build" && $build != 1 && $IOS_REVIEW_TEAM_ID =~ ^[A-Z0-9]{10}$ ]] ||
	fail 'invalid release identity or consumed Apple build'
app=6848247378
bundle=dev.leptoskit.quant
tree=$(git rev-parse 'HEAD^{tree}')
[[ $tree =~ ^[0-9a-f]{40}$ ]] || fail 'invalid release tree'
[[ ${STORE_REQUEST_SHA256:-} =~ ^[0-9a-f]{64}$ && ${IOS_REVIEW_LK_SHA256:-} =~ ^[0-9a-f]{64}$ ]] ||
	fail 'missing protected request or CLI digest'
candidate="ios:$app:$bundle:$IOS_REVIEW_TEAM_ID:$RELEASE_TAG:$build"
pins="lk:$IOS_REVIEW_LK_SHA256:request:$STORE_REQUEST_SHA256"
identity="$candidate:tree:$tree:$pins:$GITHUB_SHA:$GITHUB_RUN_ID"
# The reviewed PR and squash commit share a tree. Custody additionally binds
# the actual merge commit and originating publication, even on automatic retries.
if [[ $mode == auto ]]; then
	approval="confirmed:$candidate:tree:$tree"
else
	approval="confirmed:$candidate:$GITHUB_SHA:$GITHUB_RUN_ID"
fi
[[ ${IOS_REVIEW_DECLARATIONS:-} == "$approval:$pins" ]] ||
	fail 'owner confirmation required for this exact release'

# A missing mount must never turn into a fresh local ledger on a new runner.
volume=${IOS_REVIEW_VOLUME:?private volume required}
[[ $volume == /* && -d $volume && $(cd "$volume" && pwd -P) == "$volume" &&
	$volume != "$PWD" && $volume != "$PWD/"* ]] || fail 'invalid private volume'
volume_stat() { stat -f '%d %Lp %u' "$1"; }
read -r device perms owner <<<"$(volume_stat "$volume")"
parent=$(volume_stat "$volume/..")
[[ $device =~ ^[0-9]+$ && $parent =~ ^[0-9]+ && $device != "${parent%% *}" && $perms == 700 && $owner == "$EUID" ]] ||
	fail 'expected a private mounted volume'
slot="$volume/build-$build"
ipa="$slot/verified.ipa"
digest() { shasum -a 256 <"$1" | awk '{print $1}'; }
receipt() { printf '%s\n%s\n' "$identity" "$1"; }

# Temporary proofs belong to one protected job attempt. Only the IPA and
# durable receipt survive runner cleanup.
proof="${RUNNER_TEMP:?}/quant-ios-review-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
if [[ $phase != retain ]]; then
	lk_bin=$(command -v lk)
	[[ $lk_bin == /* && $LEPTOSKIT_VERSION != 0.5.1 && $(digest "$lk_bin") == "$IOS_REVIEW_LK_SHA256" &&
		$(lk --version) == "leptoskit $LEPTOSKIT_VERSION" ]] || fail 'lk does not match the pinned CLI'
fi
if [[ $phase == route || $phase == preflight ]]; then
	[[ -z $provider ]] || fail 'credential-free plan required'
	bash scripts/release-plan.sh ios app-store "$volume"
fi
if [[ $phase == route ]]; then
	mkdir "$proof"
	if [[ ! -e $slot && ! -L $slot ]]; then
		[[ $mode != resume && -z ${IOS_REVIEW_SHA256:-} && ${PREVIOUS_REVIEW:-} != true ]] ||
			fail 'missing retained release'
		receipt "$mode/submit" >"$proof/plan"
		printf 'sign=true\nreview=true\n' >>"$GITHUB_OUTPUT"
		exit 0
	fi
fi

if [[ $phase == retain ]]; then
	# Called only after build.sh verifies the archive, signature and exported IPA.
	receipt "$mode/submit" | cmp -s - "$proof/plan" || fail 'current signing plan required'
	[[ $mode != resume && $2 == "$IOS_REVIEW_TEAM_ID" && -f $3 && ! -L $3 &&
		$4 =~ ^[a-f0-9]{64}$ ]] || fail 'invalid signing handoff'
	mkdir "$slot" || fail 'Apple build already reserved'
	cat "$3" >"$ipa"
	[[ $(digest "$ipa") == "$4" ]] || fail 'copy digest mismatch'
	receipt "$4" >"$slot/receipt"
	receipt "$4" | cmp -s - "$slot/receipt" || fail 'could not verify retained receipt'
	echo "digest=$4" >>"$GITHUB_OUTPUT"
	exit 0
fi

[[ -d $slot && ! -L $slot && -f $ipa && -s $ipa && ! -L $ipa &&
	-f $slot/receipt && ! -L $slot/receipt && ! -e $slot/completed && ! -L $slot/completed ]] ||
	fail 'missing, invalid or completed custody record'
sha=$(digest "$ipa")
[[ $sha =~ ^[0-9a-f]{64}$ ]] || fail 'invalid IPA digest'
# Compare the entire immutable receipt, including the original signing digest.
receipt "$sha" | cmp -s - "$slot/receipt" || fail 'receipt mismatch'
if [[ $phase == route && $mode == auto ]]; then
	((GITHUB_RUN_ATTEMPT > 1)) || fail 'unexpected existing slot on first attempt'
	[[ -z ${IOS_REVIEW_SHA256:-} || $sha == "$IOS_REVIEW_SHA256" ]] || fail 'conflicting recovery digest'
else
	[[ $sha == "${IOS_REVIEW_SHA256:-}" ]] || fail 'trusted digest mismatch'
fi
# Select the iOS app configuration even when the manifest defaults to desktop.
args=(--app-target ios publish apple --platform ios --artifact "$ipa" --sha256 "$sha"
	--team-id "$IOS_REVIEW_TEAM_ID" --app-id "$app" --bundle-id "$bundle"
	--marketing-version "$version" --build-number "$build")
operation=submit
if [[ -e $slot/attempted || -L $slot/attempted ]]; then
	[[ $mode != submit && -d $slot/attempted && ! -L $slot/attempted ]] ||
		fail 'upload may have started, resume only'
	operation=resume
else
	[[ $mode != resume ]] || fail 'no prior upload attempt'
	# An earlier submission step could have failed before or after contacting
	# Apple. Never infer permission to upload from a missing marker alone.
	[[ $mode != auto || ${PREVIOUS_SUBMISSION:-} != true ]] ||
		fail 'previous submission without an attempt marker requires owner reconciliation'
fi
if [[ $phase == route ]]; then
	receipt "$mode/$operation" >"$proof/plan"
else
	receipt "$mode/$operation" | cmp -s - "$proof/plan" || fail 'current matching store plan required'
fi

case "$phase" in
route)
	printf 'sign=false\nreview=true\ndigest=%s\n' "$sha" >>"$GITHUB_OUTPUT"
	;;
preflight)
	unset OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
		IOS_DISTRIBUTION_CERTIFICATE_PASSWORD IOS_APP_STORE_PROVISIONING_PROFILE_BASE64 \
		LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID LEPTOSKIT_PUBLISH_APPLE_KEY_ID LEPTOSKIT_PUBLISH_APPLE_KEY
	lk "${args[@]}" --preflight
	receipt "$sha" >"$proof/preflight"
	echo "digest=$sha" >>"$GITHUB_OUTPUT"
	;;
submit)
	receipt "$sha" | cmp -s - "$proof/preflight" || fail 'current credential-free preflight required'
	[[ -n $provider ]] || fail 'missing protected service token'
	args+=(--submit --declarations-confirmed)
	if [[ $operation == resume ]]; then args+=(--resume); fi
	# Claim the upload only after credential resolution, before any Apple call.
	# shellcheck disable=SC2016 # The scoped child checks its own environment.
	OP_SERVICE_ACCOUNT_TOKEN="$provider" monosecret run --file scripts/store/ios/monosecret.toml --profile submission --scope submission \
		--reason "whelmo iOS review for $GITHUB_SHA build $build" -- \
		bash -euo pipefail -c '
			slot=$1 mode=$2
			shift 2
			[[ -n ${LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID:-} && -n ${LEPTOSKIT_PUBLISH_APPLE_KEY_ID:-} &&
				-n ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} && -z ${OP_SERVICE_ACCOUNT_TOKEN:-} &&
				-z ${APPLE_TEAM_ID:-} && -z ${IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64:-} &&
				-z ${IOS_DISTRIBUTION_CERTIFICATE_PASSWORD:-} && -z ${IOS_APP_STORE_PROVISIONING_PROFILE_BASE64:-} ]]
			if [[ $mode == submit ]]; then mkdir "$slot/attempted"; fi
			exec lk "$@"
		' review "$slot" "$operation" "${args[@]}" >/dev/null 2>&1 ||
		fail 'submission failed, inspect private attempt state before recovery'
	mkdir "$slot/completed"
	;;
*) fail 'unknown review phase' ;;
esac
