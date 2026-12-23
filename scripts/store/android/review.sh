#!/usr/bin/env bash
# Private release handoff. Never resolve store credentials in a signing job.
set -euo pipefail
umask 077
if [[ ${2:-} != submit && -n ${OP_SERVICE_ACCOUNT_TOKEN+x} ]]; then
	echo 'unexpected provider token' >&2
	exit 1
fi
provider=${OP_SERVICE_ACCOUNT_TOKEN:-}
unset OP_SERVICE_ACCOUNT_TOKEN
here=$(cd "$(dirname "$0")" && pwd -P)
# shellcheck source=scripts/store/android/common.sh
source "$here/common.sh"
fail() { android_store_die "$1"; }
store=${1:?store required}
phase=${2:?phase required}
[[ $store == play || $store == solana ]] || fail 'unknown store'
[[ $GITHUB_REPOSITORY == leptoskit/whelmo && $GITHUB_EVENT_NAME == push &&
	$GITHUB_REF == refs/heads/main && $GITHUB_WORKFLOW_REF == leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main &&
	$GITHUB_SHA =~ ^[0-9a-f]{40}$ && $GITHUB_SHA == "$EXPECTED_COMMIT" &&
	$GITHUB_RUN_ID =~ ^[1-9][0-9]*$ && $GITHUB_RUN_ATTEMPT =~ ^[1-9][0-9]*$ ]] ||
	fail 'expected the trusted release workflow on main'
if [[ $phase == history ]]; then
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		if [[ $store == play ]]; then name=Play; else name=Solana; fi
		gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -ers --arg name "$name" --argjson attempt "$GITHUB_RUN_ATTEMPT" '
				[.[].jobs[] | select(.run_attempt < $attempt)] | select(length > 0) |
				def ran($step): any(.[].steps[]?; .name == $step and .conclusion != "skipped");
				ran("Submit or resume \($name) review") as $submitted |
				"retained=\($submitted or ran("Retain the verified \($name) release privately"))",
				"submission=\($submitted)"' >>"$GITHUB_OUTPUT"
	fi
	exit 0
fi
if compgen -e | grep -E '^(LEPTOSKIT_(PUBLISH_|ANDROID_KEY|SOLANA_KEY)|GH_TOKEN$|GITHUB_TOKEN$)' >/dev/null; then
	fail 'unexpected credentials in review environment'
fi
root=$(android_store_root)
cd "$root"
android_store_assert_clean_commit "$root" "$GITHUB_SHA"
# LeptosKit's target selector otherwise defaults to desktop in this project.
export LEPTOSKIT_APP_TARGET=android
if [[ $store == play ]]; then distribution='google-play'; else distribution='solana-dapp-store'; fi
if [[ ${STORE_REVIEW:-false} == false ]]; then
	[[ $phase == route && ${PREVIOUS_REVIEW:-} != true && ${STORE_PRIVATE_RUNNER:-false} == false ]] || fail 'review is disabled'
	bash scripts/release-plan.sh android "$distribution"
	printf 'review=false\nbuild=true\n' >>"$GITHUB_OUTPUT"
	exit 0
fi

[[ $STORE_REVIEW == true && $STORE_PRIVATE_RUNNER == true && $WHELMO_RELEASE_PLAN == true && $RUNNER_ENVIRONMENT == self-hosted ]] ||
	fail 'protected opt-in, private runner and store planner required'
version=$(android_store_app_version "$root")
build=$(android_store_build_number "$root")
android_store_version_code "$build" >/dev/null
tree=$(git rev-parse 'HEAD^{tree}')
[[ $tree =~ ^[a-f0-9]{40}$ && $RELEASE_TAG == "v$version" && ($version != 1.0.0 || $build != 1) ]] ||
	fail 'wrong release or consumed baseline'
upload=$(android_store_normalize_sha256 "$UPLOAD_CERT_SHA256")
solana=$(android_store_normalize_sha256 "$SOLANA_UPLOAD_CERT_SHA256")
[[ $solana != "$upload" ]] || fail 'store certificates must differ'

# Store-specific, authenticated runner image. The reviewed lock pins both
# the installed CLI and any additional publisher inputs outside the checkout.
lock=${STORE_LOCK:?missing trusted runner lock}
volume=${STORE_VOLUME:?missing private volume}
trusted_file() {
	android_store_regular_file "$1" 'trusted runner file'
	[[ $1 == /* && $(realpath "$1") == "$1" && $(stat -c '%u:%a' "$1") =~ ^0:(444|555|644|755)$ ]] ||
		fail 'expected immutable runner provisioned file'
	android_store_assert_outside_repo "$root" "$1"
}
trusted_file "$lock"
field() { jq -ers --arg key "$1" 'select(length==1) | .[0][$key] | strings | select(test("^[!-~]+$") and (contains("\n")|not))' "$lock"; }
lk_bin=$(command -v lk)
[[ ${LEPTOSKIT_BIN:-leptoskit} == leptoskit ]] || fail 'unexpected signing CLI override'
[[ $lk_bin == /* && -f $lk_bin && ! -L $lk_bin && -x $lk_bin && $(android_store_sha256 "$lk_bin") == "$(field lk_sha256)" ]] ||
	fail 'unexpected LeptosKit binary'
pin=$(field lk_version)
[[ $pin =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $pin != 0.5.1 && $(lk --version) == "leptoskit $pin" ]] ||
	fail 'compatible pinned LeptosKit release required'
[[ $volume == /* && -d $volume && $(realpath "$volume") == "$volume" &&
	$(stat -c '%u:%a' "$volume") == "$EUID:700" ]] || fail 'invalid private volume'
android_store_assert_outside_repo "$root" "$volume"
mountpoint -q "$volume" || fail 'missing private mount'
candidate="$store:$ANDROID_STORE_PACKAGE:$RELEASE_TAG:$build:tree:$tree:lock:$(android_store_sha256 "$lock")"
if [[ $store == play ]]; then
	fragment="${lock%.json}.toml"
	trusted_file "$BUNDLETOOL_JAR"
	[[ $(android_store_sha256 "$BUNDLETOOL_JAR") == a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29 ]] ||
		fail 'wrong pinned bundletool'
	trusted_file "$fragment"
	[[ $(android_store_sha256 "$fragment") == "$(field play_config_sha256)" ]] || fail 'unexpected Play configuration'
	# Only the production review track is permitted. No rollout or other overrides.
	printf '[publish.play]\ntrack = "production"\n' | cmp -s - "$fragment" || fail 'expected only the Play production track'
	kind=aab
	cert=$upload
	approval="$candidate:$cert:production-exists:declarations:managed-publishing-on:review-only"
else
	kind=apk
	cert=$solana
	app_cert=$(android_store_normalize_sha256 "$PLAY_APP_CERT_SHA256")
	[[ $cert != "$app_cert" ]] || fail 'Solana certificate matches Play app signing'
	[[ $SOLANA_APP_MINT =~ ^[1-9A-HJ-NP-Za-km-z]{32,44}$ && $SOLANA_PUBLISHER =~ ^[1-9A-HJ-NP-Za-km-z]{32,44}$ &&
		$SOLANA_WHATS_NEW =~ [^[:space:]] ]] || fail 'missing mint, publisher or release notes'
	notes=$(printf '%s' "$SOLANA_WHATS_NEW" | sha256sum | awk '{print $1}')
	publisher_bin=$(field publisher_bin)
	publisher_digest=$(field publisher_sha256)
	revision=$(field publisher_revision)
	publisher_version=$(field publisher_version)
	trusted_file "$publisher_bin"
	[[ -x $publisher_bin && $revision =~ ^[0-9a-f]{40}$ && $publisher_version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ &&
		$(android_store_sha256 "$publisher_bin") == "$publisher_digest" ]] || fail 'untrusted Solana publisher'
	approval="$candidate:$cert:$upload:$app_cert:$SOLANA_APP_MINT:$SOLANA_PUBLISHER:$notes"
	approval+=":eligible:first-listing:kyb:wallet-funded:spend-approved:app-nft:release-approved:public-on-approval"
fi
[[ ${STORE_REQUEST_SHA256:-} =~ ^[a-f0-9]{64}$ ]] || fail 'missing protected request digest'
approval+=":request:$STORE_REQUEST_SHA256"
check_play_window() {
	local now
	now=$(date +%s)
	((issued <= now && now < expires && expires - issued <= 604800)) ||
		fail 'Play managed publishing approval must be current and valid for at most seven days'
}
if [[ $store == play ]]; then
	[[ ${STORE_APPROVAL:-} =~ :issued:([1-9][0-9]{9}):expires:([1-9][0-9]{9})$ ]] ||
		fail 'missing Play managed publishing approval window'
	issued=${BASH_REMATCH[1]}
	expires=${BASH_REMATCH[2]}
	approval+=":issued:$issued:expires:$expires"
	check_play_window
fi
[[ ${STORE_APPROVAL:-} == "confirmed:$approval" ]] || fail 'missing exact owner approval for this store and release'
identity="$approval:$GITHUB_SHA:$GITHUB_RUN_ID"
slot="$volume/$store-$build"
file="quant-$version-$build.$kind"
artifact="$slot/$file"
state="$slot/attempted/state"
work="$RUNNER_TEMP/android-review"
receipt() { printf '%s\n%s\n' "$identity" "$1"; }

# Authorize the selected distribution again before recovering retained bytes.
if [[ $phase == route || $phase == preflight ]]; then
	[[ $(monosecret --version) == 'monosecret 0.5.4' && $(op --version) == 2.41.1 ]] ||
		fail 'pinned runner tools required'
	bash scripts/release-plan.sh android "$distribution" "$volume"
	if [[ $store == play ]]; then check_play_window; fi
	mkdir "$work"
fi
if [[ $phase == route && ! -e $slot && ! -L $slot ]]; then
	[[ ${PREVIOUS_REVIEW:-} != true ]] || fail 'previous delivery missing from storage'
	receipt sign >"$work/plan"
	printf 'review=true\nbuild=true\n' >>"$GITHUB_OUTPUT"
	exit 0
fi
if [[ $phase == capture ]]; then
	receipt sign | cmp -s - "$work/plan" || fail 'missing signing plan'
	stage="$RUNNER_TEMP/android-store/$store"
	android_store_regular_file "$stage/$file" 'verified stage'
	sha=$(android_store_sha256 "$stage/$file")
	jq -es --arg name "$file" --arg sha "$sha" --arg cert "$cert" --arg commit "$GITHUB_SHA" \
		--arg package "$ANDROID_STORE_PACKAGE" --arg version "$version" --argjson build "$build" '
		length == 1 and (.[0] | .schema == 1 and .event == "push" and .commit == $commit and
		.signing == (if $name | endswith(".aab") then "google-play-upload" else "solana-dapp-store" end) and
		.package == $package and .app_version == $version and .version_code == $build and
		.release == ("v"+$version) and .artifact == $name and .sha256 == $sha and
		.certificate_sha256 == $cert)' "$stage/metadata.json" >/dev/null || fail 'mismatched signing evidence'
	mkdir "$slot" || fail 'already reserved release'
	cat "$stage/$file" >"$artifact"
	[[ $(android_store_sha256 "$artifact") == "$sha" ]] || fail 'retained bytes differ'
	receipt "$sha" >"$slot/receipt"
fi

[[ -d $slot && ! -L $slot && $(stat -c '%u:%a' "$slot") == "$EUID:700" ]] || fail 'invalid retained slot'
android_store_regular_file "$artifact" 'retained phone artifact'
android_store_regular_file "$slot/receipt" 'immutable signing receipt'
sha=$(android_store_sha256 "$artifact")
receipt "$sha" | cmp -s - "$slot/receipt" || fail 'original release or digest mismatch'
case $phase in
capture) exit 0 ;;
route)
	((GITHUB_RUN_ATTEMPT > 1)) || fail 'unexpected duplicate release'
	printf 'review=true\nbuild=false\n' >>"$GITHUB_OUTPUT"
	exit 0
	;;
preflight | submit) ;;
*) fail 'unknown review phase' ;;
esac

# Only a bound, private SDK journal can authorize a read-only retry. An
# interrupted confirmation may have no observation yet, never a completion.
play_observation() {
	local journal="$state/$ANDROID_STORE_PACKAGE-production-$build.json"
	[[ -d $slot/attempted && ! -L $slot/attempted && -d $state && ! -L $state &&
		$(stat -c '%u:%a' "$slot/attempted") == "$EUID:700" &&
		$(stat -c '%u:%a' "$state") == "$EUID:700" &&
		-f $journal && ! -L $journal && -s $journal &&
		$(stat -c '%u:%a:%h' "$journal") == "$EUID:600:1" ]] || return 1
	# Count stream events before decoding so duplicate keys cannot silently
	# overwrite an earlier observation. Expect one event per field and one end.
	jq --stream -ers --arg package "$ANDROID_STORE_PACKAGE" --arg version "$version" \
		--argjson build "$build" --arg sha "$sha" --arg mode "$1" '
		length as $events | [fromstream(.[])] | select(length == 1) | .[0] |
		select(type == "object" and $events == length + 1) |
		select(del(.edit, .observed) == {package:$package,track:"production",version:$version,
			build:$build,sha256:$sha,confirming:true}) |
		select((.build | tostring) == ($build | tostring)) |
		select(.edit | type == "string" and test("\\S")) |
		if $mode == "resume" and .observed == null then "unconfirmed"
		else .observed | select(IN("IN_REVIEW","APPROVED_NOT_PUBLISHED","PUBLISHED")) end
	' "$journal"
}

report_play() {
	case $1 in
	IN_REVIEW) echo 'Play IN_REVIEW. Managed publishing holds public release for the owner.' ;;
	APPROVED_NOT_PUBLISHED) echo 'Play APPROVED_NOT_PUBLISHED. Approved and held for manual publication.' ;;
	PUBLISHED) echo '::warning::Play PUBLISHED. This build is already live. Check managed publishing immediately.' ;;
	esac
}

if [[ -e $slot/completed || -L $slot/completed ]]; then
	[[ $phase == preflight && -d $slot/completed && ! -L $slot/completed ]] || fail 'invalid or completed release'
	if [[ $store == play ]]; then
		play_observation completed >/dev/null 2>&1 || fail 'missing or invalid completed Play receipt'
	fi
	echo 'submit=false' >>"$GITHUB_OUTPUT"
	exit 0
fi
operation=submit
if [[ -e $slot/attempted || -L $slot/attempted ]]; then
	[[ -d $slot/attempted && ! -L $slot/attempted && -d $state && ! -L $state &&
		$(stat -c '%u:%a' "$state") == "$EUID:700" && -n $(find "$state" -type f -size +0c -print -quit) &&
		-z $(find "$state" -type l -print -quit) ]] || fail 'ambiguous submission without trusted resume state'
	if [[ $store == play ]]; then
		play_observation resume >/dev/null 2>&1 || fail 'missing or conflicting Play resume state'
	fi
	operation=resume
elif [[ ${PREVIOUS_SUBMISSION:-} == true ]]; then
	fail 'missing prior submission claim'
fi

if [[ $store == play ]]; then
	args=(publish play-artifact --artifact "$artifact" --sha256 "$sha" --bundle-id "$ANDROID_STORE_PACKAGE"
		--marketing-version "$version" --build-number "$build")
else
	args=(publish solana-artifact)
	if [[ $phase == preflight ]]; then
		args+=(--preflight)
	else
		args+=(--submit)
		if [[ $operation == resume ]]; then args+=(--resume); fi
	fi
	args+=(--artifact "$artifact" --package "$ANDROID_STORE_PACKAGE"
		--version-name "$version" --version-code "$build" --sha256 "$sha" --certificate-sha256 "$cert"
		--play-upload-sha256 "$upload" --play-app-signing-sha256 "$app_cert"
		--app-mint "$SOLANA_APP_MINT" --publisher "$SOLANA_PUBLISHER" --whats-new "$SOLANA_WHATS_NEW")
fi
if [[ $store == play ]]; then
	# The CLI reads build.json beside the nearest leptoskit.toml. Recreate
	# both from the approved commit on every invocation, including resume.
	project=$(mktemp -d "$work/play.XXXXXXXX")
	git show "$GITHUB_SHA:build.json" >"$project/build.json"
	git show "$GITHUB_SHA:leptoskit.toml" >"$project/leptoskit.toml"
	[[ $(android_store_build_number "$project") == "$build" ]] || fail 'wrong isolated Play build'
	printf '\n' >>"$project/leptoskit.toml"
	cat "$fragment" >>"$project/leptoskit.toml"

	# The Java verifier consumes a jar. The publishing CLI looks up an
	# executable on PATH. Use the same pinned tool for both.
	command -v jarsigner >/dev/null || fail 'missing jarsigner'
	mkdir "$project/bin"
	printf '#!/usr/bin/env bash\nexec java -jar %q "$@"\n' "$BUNDLETOOL_JAR" >"$project/bin/bundletool"
	chmod 700 "$project/bin/bundletool"
	export PATH="$project/bin:$PATH"
	cd "$project"
	[[ $(command -v bundletool) == "$project/bin/bundletool" && $(bundletool version) == 1.18.3 ]] ||
		fail 'unexpected bundletool executable or version'
fi
if [[ $phase == preflight ]]; then
	if [[ $store == solana ]]; then
		command -v aapt >/dev/null || fail 'missing aapt'
		command -v apksigner >/dev/null || fail 'missing apksigner'
	fi
	bash "$here/verify-artifacts.sh" "$kind" "$artifact" "$build" "$version" "$cert"
	if [[ $store == play ]]; then
		"$lk_bin" "${args[@]}" --preflight --track production >/dev/null 2>&1 || fail 'Play preflight failed'
	else
		"$lk_bin" "${args[@]}"
	fi
	receipt "$operation:$sha:$GITHUB_RUN_ATTEMPT" >"$work/preflight"
	echo 'submit=true' >>"$GITHUB_OUTPUT"
	exit 0
fi

receipt "$operation:$sha:$GITHUB_RUN_ATTEMPT" | cmp -s - "$work/preflight" || fail 'missing matching preflight'
[[ -n $provider ]] || fail 'missing protected provider token'
if [[ $store == play ]]; then
	fields=(--include LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT)
	args+=(--submit --track production --declarations-confirmed --managed-publishing-confirmed --state-dir "$state")
	if [[ $operation == resume ]]; then args+=(--resume); fi
else
	fields=(--include LEPTOSKIT_PUBLISH_SOLANA_API_KEY --include LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR)
	args+=(--state-dir "$state" --publisher-bin "$publisher_bin" --publisher-sha256 "$publisher_digest"
		--publisher-version "$publisher_version" --publisher-revision "$revision"
		--first-listing-confirmed --kyb-confirmed --wallet-funded --spend-approved --app-nft-confirmed
		--release-approved --public-on-approval-confirmed)
fi
submitted=false
if [[ $store == play ]]; then check_play_window; fi
if OP_SERVICE_ACCOUNT_TOKEN="$provider" monosecret --file "$here/review.toml" \
	--reason "whelmo $store review for $GITHUB_SHA build $build" run --profile "$store" "${fields[@]}" -- \
	bash "$here/submit.sh" "$store" "$operation" "$slot" "$lk_bin" "${args[@]}" >/dev/null 2>&1; then
	submitted=true
fi
if [[ $store == play ]]; then
	if observed=$(play_observation completed 2>/dev/null); then
		if [[ $submitted == true || $observed == PUBLISHED ]]; then report_play "$observed"; fi
	elif [[ $submitted == true ]]; then
		fail 'missing or invalid Play observation, reconcile the private state before retrying'
	fi
fi
[[ $submitted == true ]] || fail 'submission failed, reconcile the private state before retrying'
mkdir "$slot/completed"
