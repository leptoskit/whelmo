#!/usr/bin/env bash
# Solana dApp Store updates for com.whelmo.android once its first listing is
# live. Only native Android changes since the owner-confirmed shipped release
# are submitted, once, after the owner approves this exact APK.
#   route      signing job, credential-free: classify the release, with Cargo
#   history    submission job: did an earlier attempt of this run submit
#   preflight  submission job, credential-free: verify everything
#   submit     submission job: resolve the publisher secrets once and submit
# The submission runner has no Cargo or registry. For the lock entries only
# Cargo decides, it relies on the signing job's native route, bound to this
# package, the shipped and release commits, the verified APK and the run.
set -euo pipefail
umask 077
if [[ ${1:-} != submit && -n ${OP_SERVICE_ACCOUNT_TOKEN+x} ]]; then
	echo 'unexpected provider token' >&2
	exit 1
fi
provider=${OP_SERVICE_ACCOUNT_TOKEN:-}
unset OP_SERVICE_ACCOUNT_TOKEN
here=$(cd "$(dirname "$0")" && pwd -P)
# shellcheck source=scripts/store/android/common.sh
source "$here/common.sh"
fail() { android_store_die "$1"; }

package=com.whelmo.android
# solana-kit-publisher 0.1.5 from pina-rs/solana_kit, at the merge of #241 on
# main. The runner lock must name this exact version and revision; repin both
# together, here and in the lock.
publisher_version=0.1.5
publisher_revision=d96d82f28a328bc8f2689a87f8bd0a57297608d6
step_name='Submit the approved Solana dApp Store update'

phase=${1:?phase required}
[[ ${GITHUB_REPOSITORY:-} == leptoskit/whelmo && $GITHUB_EVENT_NAME == push &&
	$GITHUB_REF == refs/heads/main && $GITHUB_WORKFLOW_REF == leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main &&
	$GITHUB_SHA =~ ^[0-9a-f]{40}$ && $GITHUB_SHA == "$EXPECTED_COMMIT" &&
	$GITHUB_RUN_ID =~ ^[1-9][0-9]*$ && $GITHUB_RUN_ATTEMPT =~ ^[1-9][0-9]*$ ]] ||
	fail 'expected the trusted release workflow on main'
if [[ $phase == history ]]; then
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -ers --arg step "$step_name" --argjson attempt "$GITHUB_RUN_ATTEMPT" '
				[.[].jobs[] | select(.run_attempt < $attempt)] | select(length > 0) |
				"submitted=\(any(.[].steps[]?; .name == $step and .conclusion != "skipped"))"' >>"$GITHUB_OUTPUT"
	fi
	exit 0
fi
[[ $phase =~ ^(route|preflight|submit)$ ]] || fail 'unknown phase'
if compgen -e | grep -E '^(LEPTOSKIT_(PUBLISH_|ANDROID_KEY|SOLANA_KEY)|DAPP_STORE_|GH_TOKEN$|GITHUB_TOKEN$)' >/dev/null; then
	fail 'unexpected credentials or portal settings'
fi
root=$(android_store_root)
cd "$root"
android_store_assert_clean_commit "$root" "$GITHUB_SHA"
[[ $ANDROID_STORE_PACKAGE == "$package" ]] || fail "store updates are only for $package"
version=$(android_store_app_version "$root")
build=$(android_store_build_number "$root")
android_store_version_code "$build" >/dev/null
[[ $RELEASE_TAG == "v$version" ]] || fail 'wrong release'
[[ ${SOLANA_UPDATE:-} == true ]] || fail 'Solana dApp Store updates are disabled'
[[ ${STORE_REVIEW:-false} != true ]] || fail 'first-listing review and updates cannot both be enabled'

# The owner confirms the exact release live on the store. It must be an
# earlier published release of this package.
[[ ${SOLANA_SHIPPED:-} =~ ^live:com\.whelmo\.android:v([0-9]+\.[0-9]+\.[0-9]+):([1-9][0-9]*):([0-9a-f]{40})$ ]] ||
	fail 'ANDROID_SOLANA_SHIPPED must be live:com.whelmo.android:v<VERSION>:<BUILD>:<COMMIT>'
shipped_version=${BASH_REMATCH[1]}
shipped_build=${BASH_REMATCH[2]}
shipped=${BASH_REMATCH[3]}
if [[ $shipped == "$GITHUB_SHA" ]] || ! git merge-base --is-ancestor "$shipped" "$GITHUB_SHA" 2>/dev/null; then
	fail 'the shipped release is not an earlier release of this one'
fi
[[ $(git rev-parse --verify --quiet "refs/tags/v$shipped_version^{commit}") == "$shipped" ]] ||
	fail 'the shipped release is not its published tag'
manifests=$(mktemp -d)
for file in build.json Cargo.toml leptoskit.toml; do
	git show "$shipped:$file" >"$manifests/$file"
done
[[ $(android_store_app_version "$manifests") == "$shipped_version" &&
	$(android_store_build_number "$manifests") == "$shipped_build" && $shipped_build -lt $build ]] ||
	fail 'the shipped release does not match its confirmation'
rm -rf "$manifests"
bound() { printf 'native:%s:%s:%s:%s:%s' "$package" "$shipped" "$GITHUB_SHA" "$1" "$GITHUB_RUN_ID"; }
classify=(bash "$here/classify-changes.sh" release "$shipped" "$GITHUB_SHA")
if [[ $phase != route ]]; then
	[[ ${BUILD_SHA256:-} =~ ^[0-9a-f]{64}$ && ${BUILD_ROUTE:-} == "$(bound "$BUILD_SHA256")" ]] ||
		fail 'missing or mismatched native route from the signing job'
	classify+=(cargo-native)
fi
route=$("${classify[@]}") || fail 'refusing a store update: classification or release evidence failed'

if [[ $phase == route ]]; then
	case $route in
	native)
		sha=$(jq -er --arg package "$package" --arg version "$version" --argjson build "$build" '
			select(.package == $package and .app_version == $version and .version_code == $build) |
			.sha256 | select(test("^[0-9a-f]{64}$"))' "$RUNNER_TEMP/android-store/solana/metadata.json") ||
			fail 'missing verified Solana APK metadata'
		printf 'update=true\napk_sha256=%s\nroute=%s\n' "$sha" "$(bound "$sha")" >>"$GITHUB_OUTPUT"
		message="Native Android changes since v$shipped_version. Nothing is submitted until the owner approves APK $sha."
		;;
	guest) message='Guest-only changes: not submitted. CodePush does not reach store installs, so they ship with the next native release.' ;;
	unrelated) message='No Android app changes: not submitted.' ;;
	*) fail 'unknown route' ;;
	esac
	[[ $route == native ]] || echo 'update=false' >>"$GITHUB_OUTPUT"
	printf '%s\n' "$message" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
	exit 0
fi
[[ $route == native ]] || fail 'only native Android changes are submitted to the store'

[[ $RUNNER_ENVIRONMENT == self-hosted ]] || fail 'a private runner is required'
cert=$(android_store_normalize_sha256 "$SOLANA_UPLOAD_CERT_SHA256")
upload=$(android_store_normalize_sha256 "$UPLOAD_CERT_SHA256")
app_cert=$(android_store_normalize_sha256 "$PLAY_APP_CERT_SHA256")
[[ $cert != "$upload" && $cert != "$app_cert" ]] || fail 'the Solana certificate must differ from both Play certificates'
[[ ${SOLANA_APP_MINT:-} =~ ^[1-9A-HJ-NP-Za-km-z]{32,44}$ && ${SOLANA_PUBLISHER:-} =~ ^[1-9A-HJ-NP-Za-km-z]{32,44}$ &&
	${SOLANA_WHATS_NEW:-} =~ [^[:space:]] ]] || fail 'missing app mint, publisher or release notes'
notes=$(printf '%s' "$SOLANA_WHATS_NEW" | android_store_sha256 /dev/stdin)

lock=${STORE_LOCK:?missing trusted runner lock}
volume=${STORE_VOLUME:?missing private volume}
trusted_file() {
	android_store_regular_file "$1" 'trusted runner file'
	[[ $1 == /* && $(realpath "$1") == "$1" && $(stat -c '%u:%a' "$1") =~ ^0:(444|555|644|755)$ ]] ||
		fail 'expected immutable runner provisioned file'
	android_store_assert_outside_repo "$root" "$1"
}
trusted_file "$lock"
field() { jq -ers --arg key "$1" 'select(length == 1) | .[0][$key] | strings | select(test("^[!-~]+$"))' "$lock"; }
publisher_bin=$(field publisher_bin)
trusted_file "$publisher_bin"
[[ -x $publisher_bin && $(android_store_sha256 "$publisher_bin") == "$(field publisher_sha256)" &&
	$(field publisher_revision) == "$publisher_revision" && $(field publisher_version) == "$publisher_version" &&
	$(env -i "$publisher_bin" --version 2>/dev/null) == "solana-kit-publisher $publisher_version" ]] ||
	fail 'untrusted Solana publisher'
[[ $(monosecret --version) == 'monosecret 0.5.4' && $(op --version) == 2.41.1 ]] || fail 'pinned runner tools required'
[[ $volume == /* && -d $volume && ! -L $volume && $(realpath "$volume") == "$volume" &&
	$(stat -c '%u:%a' "$volume") == "$EUID:700" ]] || fail 'invalid private volume'
android_store_assert_outside_repo "$root" "$volume"
mountpoint -q "$volume" || fail 'missing private mount'

apk="$RUNNER_TEMP/android-solana-update/artifact/quant-$version-$build.apk"
android_store_regular_file "$apk" 'downloaded APK'
sha=$(android_store_sha256 "$apk")
[[ ${BUILD_SHA256:-} =~ ^[0-9a-f]{64}$ && $sha == "$BUILD_SHA256" ]] || fail 'the APK differs from the verified build'
# Nothing on the volume or the store changes before this exact approval.
approval="confirmed:solana-update:$package:v$version:$build:$GITHUB_SHA:shipped:v$shipped_version:$shipped_build:$shipped"
approval+=":apk:$sha:cert:$cert:mint:$SOLANA_APP_MINT:publisher:$SOLANA_PUBLISHER:notes:$notes"
approval+=":lock:$(android_store_sha256 "$lock"):spend-approved:public-on-approval"
[[ ${SOLANA_UPDATE_APPROVAL:-} == "$approval" ]] || fail 'missing exact owner approval for this update'
bash "$here/verify-artifacts.sh" apk "$apk" "$build" "$version" "$cert" >/dev/null

# One permanent slot per version code. Any earlier attempt, finished or not,
# blocks a new one: reconcile with the Publisher Portal by hand.
slot="$volume/solana-update-$build"
[[ ! -e $volume/solana-$build && ! -L $volume/solana-$build ]] || fail 'first-listing review already holds this version code'
for other in "$volume"/solana-update-*; do
	[[ $other != "$slot" && ( -e $other || -L $other ) && ! -e $other/closed ]] || continue
	[[ -d $other/completed && ! -L $other/completed ]] || fail "unresolved ${other##*/}: reconcile it with the portal first"
	previous=$(cat "$other/commit" 2>/dev/null || true)
	if [[ ! $previous =~ ^[0-9a-f]{40}$ ]] || ! git merge-base --is-ancestor "$previous" "$shipped" 2>/dev/null; then
		fail "${other##*/} is not live yet: confirm the new shipped release once the store publishes it"
	fi
done
if [[ -e $slot || -L $slot ]]; then
	[[ $phase == preflight && -d $slot/completed && ! -L $slot/completed &&
		$(cat "$slot/commit" 2>/dev/null) == "$GITHUB_SHA" ]] ||
		fail 'an earlier attempt exists: reconcile it with the portal, never retry it'
	echo 'submit=false' >>"$GITHUB_OUTPUT"
	echo 'Already submitted. Not submitting again.'
	exit 0
fi
[[ ${PREVIOUS_SUBMISSION:-} != true ]] || fail 'an earlier attempt of this run is missing from storage'

work="$RUNNER_TEMP/android-solana-update"
expected="$work/release.json"
jq -n --arg package "$package" --arg version "$version" --argjson build "$build" --arg sha "$sha" \
	--arg cert "$cert" --arg mint "$SOLANA_APP_MINT" --arg publisher "$SOLANA_PUBLISHER" \
	'{package:$package, version_name:$version, version_code:$build, apk_sha256:$sha,
	certificate_sha256:$cert, app_mint:$mint, publisher:$publisher}' >"$expected"
receipt="$approval:$GITHUB_RUN_ATTEMPT"
if [[ $phase == preflight ]]; then
	printf '%s\n' "$receipt" >"$work/preflight"
	echo 'submit=true' >>"$GITHUB_OUTPUT"
	exit 0
fi
printf '%s\n' "$receipt" | cmp -s - "$work/preflight" || fail 'missing matching preflight'
[[ -n $provider ]] || fail 'missing protected provider token'

idempotency=$(printf '%s' "$package:$build:$sha" | android_store_sha256 /dev/stdin)
# Publisher and MonoSecret output never reaches the log or the disk.
if ! OP_SERVICE_ACCOUNT_TOKEN="$provider" monosecret --file "$here/review.toml" \
	--reason "whelmo Solana update for $GITHUB_SHA build $build" run --profile solana \
	--include LEPTOSKIT_PUBLISH_SOLANA_API_KEY --include LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR -- \
	bash "$here/submit-update.sh" "$slot" "$publisher_bin" "$apk" "$sha" "$expected" "$GITHUB_SHA" \
	--whats-new "$SOLANA_WHATS_NEW" --idempotency-key "${idempotency:0:32}" \
	--portal-url https://publish.solanamobile.com --api-key-stdin >/dev/null 2>&1; then
	[[ -e $slot ]] || fail 'not submitted: no attempt was made'
	fail 'submission failed or is uncertain: reconcile it with the portal, never retry it'
fi
# Exit status alone is not enough: require the observed store submission.
jq -es --slurpfile release "$expected" 'length == 1 and .[0].submitted == true and .[0].expected == $release[0]' \
	"$slot/state/.solana-kit-publisher/strict.json" >/dev/null 2>&1 ||
	fail 'submission is uncertain: reconcile it with the portal, never retry it'
mkdir "$slot/completed"
echo 'Submitted to the Solana dApp Store for review. Approval makes it public.'
