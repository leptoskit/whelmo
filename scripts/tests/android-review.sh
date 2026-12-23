#!/usr/bin/env bash
# Sourced in a subshell by test-android-store.sh after both mock builds.
# Fixture variables come from the parent suite.
set -euo pipefail
: "${build_repo:?}" "${cert_a:?}" "${cert_b:?}" "${play_stage:?}" "${solana_stage:?}" "${build_env_common[0]:?}" "${bundletool_sha256:?}"
review="$ROOT/scripts/store/android/review.sh"
dir=$(cd "$WORK" && pwd -P)/private
mkdir -p "$dir/bin"
bin=$dir/bin
cat >"$bin/stat" <<'EOF'
#!/usr/bin/env bash
[[ $1 == -c ]] || exit 1
if [[ $3 == "$STORE_VOLUME"/*/attempted* ]]; then
	if [[ $(uname -s) == Darwin ]]; then
		case $2 in
		'%u:%a') exec /usr/bin/stat -f '%u:%Lp' "$3" ;;
		'%u:%a:%h') exec /usr/bin/stat -f '%u:%Lp:%l' "$3" ;;
		esac
	fi
	exec /usr/bin/stat "$@"
fi
[[ $2 == '%u:%a' ]] || exit 1
if [[ -d $3 ]]; then echo "$EUID:700"; else echo '0:555'; fi
EOF
cat >"$bin/date" <<'EOF'
#!/usr/bin/env bash
[[ $* == +%s ]] || exec /bin/date "$@"
if [[ ${EXPIRE_BEFORE_SECRET:-} == yes && -e $LOG/checked || ${EXPIRED_IN_CHILD:-} == yes ]]; then
	echo 1800604800
else
	echo "${NOW:-1800000000}"
fi
EOF
cat >"$bin/mountpoint" <<'EOF'
#!/usr/bin/env bash
[[ $1 == -q && $2 == "$STORE_VOLUME" && ${UNMOUNTED:-} != true ]]
EOF
cat >"$bin/sha256sum" <<'EOF'
#!/usr/bin/env bash
if [[ ${1:-} == "$BUNDLETOOL_JAR" ]]; then
	echo "$MOCK_BUNDLETOOL_SHA  $1"
else
	shasum -a 256 "$@"
fi
EOF
cat >"$bin/gh" <<'EOF'
#!/usr/bin/env bash
set -eu
case "$2" in
repos/leptoskit/whelmo/releases/tags/v0.1.0)
	jq -n --arg sha "$GITHUB_SHA" '{tag_name:"v0.1.0",target_commitish:$sha,draft:false,prerelease:false,
		published_at:"fixture",author:{id:41898282},body:"<!-- quant_app release run 42 -->"}'
	exit ;;
repos/leptoskit/whelmo/git/ref/tags/v0.1.0)
	jq -n --arg sha "${TAG_SHA:-$GITHUB_SHA}" '{ref:"refs/tags/v0.1.0",object:{type:"commit",sha:$sha}}'
	exit ;;
esac
[[ $* == "api repos/leptoskit/whelmo/actions/runs/42/jobs?filter=all&per_page=100 --paginate" ]]
echo '{"jobs":[{"run_attempt":1,"steps":[{"name":"Submit or resume Play review","conclusion":"failure"},{"name":"Submit or resume Solana review","conclusion":"skipped"}]}]}'
EOF
cat >"$bin/op" <<'EOF'
#!/usr/bin/env bash
[[ $* == --version ]] || exit 1
echo 2.41.1
EOF
# Intercept only the validation and claim helpers inside the MonoSecret child.
mkdir "$bin/helpers"
for helper in date jq mkdir; do
	cat >"$bin/helpers/$helper" <<'EOF'
#!/usr/bin/env bash
set -eu
helper=${0##*/}
if [[ -v OP_SERVICE_ACCOUNT_TOKEN || -n ${!LEPTOSKIT_PUBLISH_*} || -v credential ||
	$* == *fixture-key* || $* == *fixture-token* || $* == *'[0,1,2,'* ]]; then
	echo "$helper" >>"$LOG/leak"
	exit 1
fi
echo "$helper" >>"$LOG/helpers"
export PATH=${PATH#*:}
exec "$helper" "$@"
EOF
done
chmod +x "$bin/helpers"/*
cat >"$bin/monosecret" <<'EOF'
#!/usr/bin/env bash
set -eu
if [[ $1 == --version ]]; then echo 'monosecret 0.5.4'; exit 0; fi
[[ $1 == --file && $2 == */review.toml && $3 == --reason && $5 == run && $6 == --profile && $7 == "$STORE" ]]
[[ $OP_SERVICE_ACCOUNT_TOKEN == fixture-token && $* != *fixture-token* ]]
unset OP_SERVICE_ACCOUNT_TOKEN
shift 7
if [[ $STORE == play ]]; then
	[[ $1 == --include && $2 == LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT ]]
	export LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT='{"type":"service_account","private_key":"fixture-key","client_email":"fixture@example.invalid"}'
	if [[ ${SLOW_PROVIDER:-} == yes ]]; then export EXPIRED_IN_CHILD=yes; fi
	if [[ ${BAD_SECRET:-} == yes ]]; then export LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT=/bad/path; fi
	shift 2
else
	[[ $1 == --include && $2 == LEPTOSKIT_PUBLISH_SOLANA_API_KEY && $3 == --include && $4 == LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR ]]
	export LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR="$(jq -nc '[range(64)]')"
	export LEPTOSKIT_PUBLISH_SOLANA_API_KEY=fixture-key
	if [[ ${BAD_SECRET:-} == yes ]]; then export LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR='[1]'; fi
	shift 4
fi
[[ $1 == -- ]]
shift
echo "$STORE" >>"$LOG/ms"
export PATH="${0%/*}/helpers:$PATH"
# Even a shell with allexport enabled must keep the validation copy private.
[[ $1 == bash ]]
shift
exec bash -a "$@"
EOF
cat >"$bin/java" <<'EOF'
#!/usr/bin/env bash
set -eu
[[ $1 == -jar && $2 == "$BUNDLETOOL_JAR" && $# == 3 && $3 == version ]]
if [[ ${EXPIRE_BEFORE_SECRET:-} == yes ]]; then touch "$LOG/checked"; fi
echo "${BUNDLETOOL_VERSION:-1.18.3}"
EOF
cat >"$bin/lk" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${OP_SERVICE_ACCOUNT_TOKEN+x} && $* != *fixture-key* && $* != *fixture-token* ]]
if [[ " $* " == *" --submit "* ]]; then
	[[ ! -v credential && $* != *'[0,1,2,'* ]]
	if [[ $STORE == play ]]; then
		[[ ${!LEPTOSKIT_PUBLISH_*} == LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT &&
			$LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT == *fixture-key* ]]
	else
		[[ ${!LEPTOSKIT_PUBLISH_*} == 'LEPTOSKIT_PUBLISH_SOLANA_API_KEY LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR' &&
			$LEPTOSKIT_PUBLISH_SOLANA_API_KEY == fixture-key && $LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR == '[0,1,2,'*',63]' ]]
	fi
	# The fake SDK has received its profile. Keep its own fixtures secret-free.
	unset LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT LEPTOSKIT_PUBLISH_SOLANA_API_KEY LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR
	export PATH=${PATH#*:}
fi
if [[ $1 == --version ]]; then echo "leptoskit ${MOCK_VERSION:-9.8.7}"; exit 0; fi
[[ $LEPTOSKIT_APP_TARGET == android ]]
if [[ $1 == release ]]; then
	[[ $2 == plan && $3 == --input && $# == 8 &&
		$5 == --request-sha256 && $6 == "$STORE_REQUEST_SHA256" && $7 == --merged-commit && $8 == "$GITHUB_SHA" ]]
	if [[ $STORE == play ]]; then expected=google-play; else expected=solana-dapp-store; fi
	jq -e --arg expected "$expected" '.distribution == $expected and .target == "android" and
		.platform == "android" and .app_id == "dev.leptoskit.quant"' "$4" >/dev/null
	jq --arg route "${PLAN:-store}" --arg dist "${PLAN_DISTRIBUTION:-$expected}" \
		--arg app "${PLAN_APP:-dev.leptoskit.quant}" \
		'.candidate.commit=env.GITHUB_SHA | . + {release_id:"mock",reasons:[],route:$route,distribution:$dist,app_id:$app}' "$4"
	exit 0
fi
[[ $1 == publish && $2 == "$STORE-artifact" ]]
if [[ $STORE == play ]]; then
	[[ $PWD == "$RUNNER_TEMP/android-review"/play.* && -f leptoskit.toml ]]
	[[ $(command -v bundletool) == "$PWD/bin/bundletool" && $(bundletool version) == 1.18.3 ]]
	[[ " $* " == *" --track production "* ]]
	{ git -C "$QUANT_ROOT" show "$GITHUB_SHA:leptoskit.toml"; printf '\n[publish.play]\ntrack = "production"\n'; } |
		cmp -s - leptoskit.toml
	case ${BREAK_BUILD:-} in
	missing) rm build.json ;;
	mismatch) printf '{"build":124}\n' >build.json ;;
	esac
	git -C "$QUANT_ROOT" show "$GITHUB_SHA:build.json" | cmp -s - build.json
	jq -e '. == {build:123}' build.json >/dev/null
	printf '%s\n' "$PWD" >>"$LOG/projects"
fi
if [[ " $* " == *" --preflight "* ]]; then
	if [[ $STORE == play ]]; then echo 'fixture-provider-log' >&2; fi
	if compgen -e | grep '^LEPTOSKIT_PUBLISH_' >/dev/null; then exit 1; fi
	printf '%s\n' "$@" >"$LOG/preflight"
	[[ ${FAIL_PREFLIGHT:-} != yes ]]
	exit
fi
printf '%s\n' "$@" >"$LOG/submit"
echo 'fixture-key' >&2
echo 'fixture-provider-log'
resuming=false
if [[ " $* " == *" --resume "* ]]; then resuming=true; fi
digest=$6
while [[ $1 != --state-dir ]]; do shift; done
[[ -d $2 && $2 == /* ]]
if [[ $STORE == play ]]; then
	journal="$2/dev.leptoskit.quant-production-123.json"
	if [[ $resuming == true ]]; then
		[[ -s $journal ]]
	else
		[[ ! -e $journal ]]
		echo upload >>"$LOG/writes"
	fi
	# Model a crash between confirmation and the first read-only observation.
	jq -nc --arg sha "$digest" --arg observed "$OUTCOME" '
		{package:"dev.leptoskit.quant", track:"production", version:"0.1.0", build:123,
		sha256:$sha, edit:"fixture-edit", confirming:true, observed:$observed} |
		if $observed == "PENDING" then .observed=null else . end' >"$journal"
	case ${RECEIPT:-} in
	missing) rm "$journal" ;;
	malformed) echo '{fixture-edit' >"$journal" ;;
	multiple) echo '{}' >>"$journal" ;;
	duplicate) sed 's/^{/{"edit":"fixture-edit",/' "$journal" >"$2/new"; mv "$2/new" "$journal" ;;
	symlink) mv "$journal" "$2/other"; ln -s other "$journal" ;;
	hardlink) ln "$journal" "$2/other" ;;
	public) chmod 644 "$journal" ;;
	directory) chmod 755 "$2" ;;
	'') ;;
	*) jq "$RECEIPT" "$journal" >"$2/new"; mv "$2/new" "$journal" ;;
	esac
	[[ $OUTCOME != PENDING && ${CHILD_ERROR:-} != yes ]] || exit 7
	exit 0
fi
if [[ $resuming == true ]]; then [[ -s $2/progress ]]; else [[ ! -e $2/progress ]]; fi
echo "$OUTCOME" >"$2/progress"
[[ $STORE/$OUTCOME == solana/SUBMITTED ]] || exit 7
EOF
# An ambient bundletool must never shadow the pinned jar.
for tool in aapt jarsigner publisher bundletool; do echo 'exit 99' >"$bin/$tool"; done
chmod +x "$bin"/*
printf '[publish.play]\ntrack = "production"\n' >"$dir/play.toml"
revision=$(printf 'd%.0s' {1..40})
app_cert=$(printf 'c%.0s' {1..64})
mint=$(printf 'A%.0s' {1..32})
publisher=$(printf 'B%.0s' {1..32})
notes='Review this exact release'
tree=$(git -C "$build_repo" rev-parse 'HEAD^{tree}')
printf '%s' "$notes" >"$dir/notes"

run_review() {
	local phase=$1
	shift
	: >"$log/output"
	run_env "${review_env[@]}" RUNNER_TEMP="$temp" "$@" bash "$review" "$store" "$phase"
	[[ ! -e $log/leak ]] || fail "$store credential exposed to a helper"
	assert_not_contains "$OUTPUT" fixture-key 'review secret leak'
	assert_not_contains "$OUTPUT" fixture-token 'review provider token leak'
	assert_not_contains "$OUTPUT" fixture-edit 'private Play edit leaked'
	assert_not_contains "$OUTPUT" fixture-provider-log 'provider output leaked'
}
reject_review() {
	run_review "$@"
	[[ $STATUS -ne 0 ]] || fail "unexpected review success for $store $1"
}
fresh_job() {
	temp=$(mktemp -d "$dir/job.XXXXXX")
}

for store in play solana; do
	sign=$(extract_job_block "build-$store")
	send=$(extract_job_block "review-$store")
	assert_contains "$sign" "if: steps.route.outputs.review == 'false'" 'signed bytes stay private'
	assert_contains "$sign" "review.sh $store capture" 'capture exact signing output'
	assert_contains "$send" "needs: [validate, build-$store]" 'store-specific dependency'
	assert_contains "$send" "github.event_name == 'push'" 'automatic release only'
	assert_contains "$send" "needs.validate.outputs.$store == 'skip'" 'retry after successful signing'
	assert_contains "$send" "environment: android-$store-submit" 'separate protected environment'
	assert_contains "$send" "release-trigger.sh check $store" 'recheck release'
	assert_contains "$send" "review.sh $store preflight" 'preflight before submission'
	assert_contains "$send" "review.sh $store submit" 'submit protected release'
	assert_contains "$sign" 'fetch-depth: 0' 'full signing history'
	if [[ $store == play ]]; then prefix=ANDROID_PLAY; else prefix=ANDROID_SOLANA; fi
	assert_contains "$sign" "vars.${prefix}_REQUEST_SHA256" 'per-store request pin'
	assert_contains "$(extract_job_block validate)" "vars.${prefix}_REQUEST_SHA256 != ''" 'no inherited request'
	assert_contains "$(extract_job_block validate)" "vars.${prefix}_APPROVAL != ''" 'no inherited approval'
	assert_contains "$sign" "if: env.STORE_REVIEW != 'true'" 'no private CLI installation'
	assert_not_contains "$send" 'install-leptoskit-cli.sh' 'preinstalled CLI only'
	assert_not_contains "$send" 'upload-artifact' 'private custody'
	assert_not_contains "$send" 'build-and-verify' 'no signing in delivery'
	volume="$dir/$store"
	log="$dir/log-$store"
	mkdir -m 700 "$volume" "$log"
	lock=$dir/$store.json
	digest=$(sha_of "$bin/publisher")
	jq -n --arg lk "$(sha_of "$bin/lk")" --arg play "$(sha_of "$dir/play.toml")" --arg pub "$bin/publisher" \
		--arg digest "$digest" --arg revision "$revision" \
		'{lk_sha256:$lk, lk_version:"9.8.7",play_config_sha256:$play,publisher_bin:$pub,
		publisher_sha256:$digest,publisher_version:"1.2.3",publisher_revision:$revision}' >"$lock"
	approval="confirmed:$store:dev.leptoskit.quant:v0.1.0:123:tree:$tree:lock:$(sha_of "$lock")"
	slot="$volume/$store-123"
	state="$slot/attempted/state"
	if [[ $store == play ]]; then
		approval+=":$cert_a:production-exists:declarations:managed-publishing-on:review-only"
		file=quant-0.1.0-123.aab
		src="$play_stage/$file"
		base=(publish play-artifact --artifact "$slot/$file" --sha256 "$(sha_of "$src")" --bundle-id dev.leptoskit.quant --marketing-version 0.1.0 --build-number 123)
		preflight=("${base[@]}" --preflight --track production)
		submit=("${base[@]}" --submit --track production --declarations-confirmed --managed-publishing-confirmed --state-dir "$state")
		resume=("${submit[@]}" --resume)
		outcome=IN_REVIEW
	else
		approval+=":$cert_b:$cert_a:$app_cert:$mint:$publisher:$(sha_of "$dir/notes"):eligible:first-listing:kyb:wallet-funded:spend-approved:app-nft:release-approved:public-on-approval"
		file=quant-0.1.0-123.apk
		src="$solana_stage/$file"
		base=(--artifact "$slot/$file" --package dev.leptoskit.quant --version-name 0.1.0 --version-code 123 --sha256 "$(sha_of "$src")" --certificate-sha256 "$cert_b" --play-upload-sha256 "$cert_a" --play-app-signing-sha256 "$app_cert" --app-mint "$mint" --publisher "$publisher" --whats-new "$notes")
		preflight=(publish solana-artifact --preflight "${base[@]}")
		submit=(publish solana-artifact --submit "${base[@]}" --state-dir "$state" --publisher-bin "$bin/publisher" --publisher-sha256 "$digest" --publisher-version 1.2.3 --publisher-revision "$revision" --first-listing-confirmed --kyb-confirmed --wallet-funded --spend-approved --app-nft-confirmed --release-approved --public-on-approval-confirmed)
		resume=(publish solana-artifact --submit --resume "${submit[@]:3}")
		outcome=SUBMITTED
	fi
	if [[ $store == play ]]; then distribution=google-play; else distribution=solana-dapp-store; fi
	jq -n --arg distribution "$distribution" --arg tree "$tree" '
		{app_id:"dev.leptoskit.quant",target:"android",platform:"android",$distribution,intent:"bootstrap",
			candidate:{commit:("tree:"+$tree),version:"0.1.0",build:123},shipped:null}' >"$dir/request"
	request_digest=$(sha_of "$dir/request")
	archive="$volume/requests/$distribution/$request_digest"
	mkdir -p "$archive"
	cp "$dir/request" "$archive/request.json"
	approval+=":request:$request_digest"
	if [[ $store == play ]]; then
		approval+=":issued:1800000000:expires:1800604800"
		progress="$state/dev.leptoskit.quant-production-123.json"
	else
		progress="$state/progress"
	fi
	review_env=("${build_env_common[@]}" STORE_REQUEST_SHA256="$request_digest" PATH="$bin:$TEST_PATH" LOG="$log" STORE="$store"
		GITHUB_REPOSITORY=leptoskit/whelmo GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main LEPTOSKIT_APP_TARGET=desktop
		GITHUB_WORKFLOW_REF=leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main GITHUB_SHA="$BUILD_COMMIT"
		GITHUB_RUN_ID=42 GITHUB_RUN_ATTEMPT=1 RELEASE_TAG=v0.1.0 GITHUB_OUTPUT="$log/output" RUNNER_ENVIRONMENT=self-hosted
		STORE_REVIEW=true STORE_PRIVATE_RUNNER=true WHELMO_RELEASE_PLAN=true STORE_APPROVAL="$approval" STORE_LOCK="$lock" STORE_VOLUME="$volume"
		PLAY_APP_CERT_SHA256="$app_cert" SOLANA_APP_MINT="$mint" SOLANA_PUBLISHER="$publisher" SOLANA_WHATS_NEW="$notes"
		BUNDLETOOL_JAR="$(realpath "$BUNDLETOOL")" MOCK_BUNDLETOOL_SHA="$bundletool_sha256" OUTCOME="$outcome")
	# Run the delivery job's actual source guard against the mock release API.
	guard=$(awk '/^          set -euo pipefail/ {copy=1} copy && /^      - name:/ {exit} copy {sub(/^          /,"");print}' <<<"$send")
	for bad in GITHUB_RUN_ID=43 TAG_SHA="$revision" GITHUB_REPOSITORY=fork/whelmo GITHUB_EVENT_NAME=workflow_dispatch valid=true; do
		run_env "${review_env[@]}" GH_TOKEN=fixture GITHUB_REF_TYPE=branch GITHUB_REF_NAME=main "$bad" \
			bash -c "cd \"\$QUANT_ROOT\" && bash -c \"\$1\"" _ "$guard"
		if [[ $bad == valid=true ]]; then
			assert_status 0 "trusted $store delivery source"
		else
			[[ $STATUS -ne 0 ]] || fail "$store delivery accepted $bad"
		fi
	done
	token=OP_SERVICE_ACCOUNT_TOKEN=fixture-token
	fresh_job
	run_review history GITHUB_RUN_ATTEMPT=2 GH_TOKEN=fake
	assert_status 0 "$store history"
	if [[ $store == play ]]; then prior=true; else prior=false; fi
	assert_file_contains "$log/output" "submission=$prior" 'store-specific history'
	run_review route STORE_REVIEW= STORE_PRIVATE_RUNNER= WHELMO_RELEASE_PLAN=
	assert_status 0 "$store signing only"
	assert_file_contains "$log/output" review=false 'disabled by default'
	for invalid in GITHUB_REPOSITORY=fork/whelmo GITHUB_EVENT_NAME=workflow_dispatch GITHUB_WORKFLOW_REF=other \
		GITHUB_REF=refs/heads/dev RELEASE_TAG=v0.1.1 EXPECTED_COMMIT="$revision" STORE_APPROVAL= STORE_REQUEST_SHA256= STORE_REQUEST_SHA256="$app_cert" \
		STORE_APPROVAL="${approval/$tree/$revision}" STORE_APPROVAL="${approval%:*}" STORE_APPROVAL="${approval/:123:/:124:}" \
		STORE_PRIVATE_RUNNER=false STORE_REVIEW=false WHELMO_RELEASE_PLAN=false PLAN=ota PLAN=reject MOCK_VERSION=0.5.1 RUNNER_ENVIRONMENT=github-hosted UNMOUNTED=true \
		LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR=unexpected; do
		reject_review route "$invalid"
	done
	reject_review route STORE_REVIEW= STORE_PRIVATE_RUNNER= PREVIOUS_REVIEW=true
	reject_review route PLAN_APP=dev.leptoskit.quant.preview
	if [[ $store == solana ]]; then
		wrong_distribution=google-play
		reject_review route PLAY_APP_CERT_SHA256="$cert_b"
		reject_review route UPLOAD_CERT_SHA256="$cert_b"
		reject_review route SOLANA_WHATS_NEW=changed
		reject_review route STORE_APPROVAL="${approval/:spend-approved/}"
		reject_review route STORE_APPROVAL="${approval/:eligible/}"
		echo bad >>"$bin/publisher"
		reject_review route
		echo 'exit 99' >"$bin/publisher"
	else
		wrong_distribution=solana-dapp-store
		# Even a digest-matched lock cannot authorize an internal or partial rollout.
		for fragment in 'track = "internal"' $'track = "production"\nrollout = 0.1'; do
			printf '[publish.play]\n%s\n' "$fragment" >"$dir/other.toml"
			jq --arg sha "$(sha_of "$dir/other.toml")" '.play_config_sha256=$sha' "$lock" >"$dir/other.json"
			reject_review route STORE_LOCK="$dir/other.json" STORE_APPROVAL="${approval/$(sha_of "$lock")/$(sha_of "$dir/other.json")}"
			assert_contains "$OUTPUT" 'production track' 'wrong Play track rejected'
		done
		reject_review route STORE_APPROVAL="${approval/:managed-publishing-on/}"
		reject_review route STORE_APPROVAL="${approval/:production-exists/}"
		reject_review route STORE_APPROVAL="${approval%:issued:*}"
		reject_review route STORE_APPROVAL="${approval%:*}:1800604801"
		reject_review route STORE_APPROVAL="${approval%:*}:invalid"
		reject_review route NOW=1799999999
		reject_review route NOW=1800604800
	fi
	reject_review route PLAN_DISTRIBUTION="$wrong_distribution"
	assert_contains "$OUTPUT" 'matching store plan' 'cross-store signing plan rejected'
	fresh_job
	reject_review route PREVIOUS_REVIEW=true
	fresh_job
	run_review route
	assert_status 0 "$store approval"
	stage="$temp/android-store/$store"
	mkdir -p "$stage"
	cp "$src" "$stage"
	run_env "${review_env[@]}" bash "$PACKAGE" "$store" "$stage"
	assert_status 0 "$store release package"
	echo tampered >>"$stage/$file"
	reject_review capture
	cp "$src" "$stage"
	run_review capture
	assert_status 0 "$store private capture"
	cmp "$src" "$slot/$file"
	assert_file_contains "$slot/receipt" ":request:$request_digest:" 'receipt binds approved request'
	fresh_job
	printf '\n' >>"$archive/request.json"
	reject_review preflight
	# Even a fresh approval with semantically identical JSON cannot replace
	# the exact request already bound to this signing receipt.
	new_digest=$(sha_of "$archive/request.json")
	mkdir "$volume/requests/$distribution/$new_digest"
	cp "$archive/request.json" "$volume/requests/$distribution/$new_digest/request.json"
	fresh_job
	reject_review preflight STORE_REQUEST_SHA256="$new_digest" STORE_APPROVAL="${approval/$request_digest/$new_digest}"
	assert_contains "$OUTPUT" 'original release or digest mismatch' 'conflicting retry reached custody guard'
	cp "$dir/request" "$archive/request.json"
	fresh_job
	reject_review route GITHUB_RUN_ID=43
	fresh_job
	run_review route GITHUB_RUN_ATTEMPT=2 PREVIOUS_REVIEW=true
	assert_status 0 "$store reuse original"
	assert_file_contains "$log/output" build=false 'must not sign again'
	fresh_job
	reject_review preflight PLAN_DISTRIBUTION="$wrong_distribution"
	assert_contains "$OUTPUT" 'matching store plan' 'cross-store recovery plan rejected'
	if [[ $store == play ]]; then
		assert_file_contains "$slot/receipt" ":issued:1800000000:expires:1800604800:$BUILD_COMMIT:42" 'window bound to original commit'
		fresh_job
		reject_review preflight STORE_APPROVAL="${approval%:*}:1800604799"
		assert_contains "$OUTPUT" 'original release or digest mismatch' 'different window rejected'
		for invalid in BREAK_BUILD=missing BREAK_BUILD=mismatch BUNDLETOOL_VERSION=1.17.0; do
			fresh_job
			reject_review preflight "$invalid"
		done
	fi
	fresh_job
	reject_review preflight PREVIOUS_SUBMISSION=true
	fresh_job
	reject_review preflight FAIL_PREFLIGHT=yes
	reject_review submit "$token"
	[[ ! -e $log/ms ]] || fail 'credentials before preflight'
	fresh_job
	run_review preflight
	assert_status 0 "$store credential-free preflight"
	if [[ $store == play ]]; then
		# Submission must rebuild the verified inputs even after preflight files disappear.
		rm "$(tail -1 "$log/projects")/build.json"
		reject_review submit "$token" BUNDLETOOL_VERSION=1.17.0
		[[ ! -e $log/ms ]] || fail 'wrong submit bundletool reached MonoSecret'
		reject_review submit "$token" EXPIRE_BEFORE_SECRET=yes
		assert_contains "$OUTPUT" 'approval must be current' 'expired during submission checks'
		[[ -f $log/checked && ! -e $log/ms ]] || fail 'stale approval reached MonoSecret'
		reject_review submit "$token" SLOW_PROVIDER=yes
		[[ -s $log/ms && $(<"$log/helpers") == date && ! -e $slot/attempted && ! -e $log/submit ]] ||
			fail 'expiry after resolution must stop at the clock check'
		pass 'Play approval lasts at most seven days and is rechecked before and after MonoSecret resolution'
	fi
	printf '%s\n' "${preflight[@]}" | cmp - "$log/preflight" || fail 'wrong preflight'
	reject_review submit
	reject_review submit "$token" STORE_APPROVAL=expired
	reject_review submit "$token" BAD_SECRET=yes
	[[ ! -e $slot/attempted ]] || fail 'invalid credentials reached CLI'
	: >"$log/helpers"
	reject_review submit "$token" OUTCOME=PENDING
	if [[ $store == play ]]; then validators=$'date\njq'; else validators=jq; fi
	[[ $(<"$log/helpers") == "$validators"$'\nmkdir\nmkdir' ]] || fail "$store claim helper sequence"
	printf '%s\n' "${submit[@]}" | cmp - "$log/submit" || fail 'wrong submission'
	[[ ! -e $slot/completed && -s $progress ]] || fail 'unexpected completion'
	fresh_job
	mv "$progress" "$log/progress"
	reject_review preflight
	if [[ $store == play ]]; then
		jq '.sha256="wrong"' "$log/progress" >"$progress"
		chmod 600 "$progress"
		fresh_job
		reject_review preflight
		assert_contains "$OUTPUT" 'conflicting Play resume state' 'wrong resume digest'
	fi
	mv "$log/progress" "$progress"
	fresh_job
	cp "$slot/receipt" "$log/original"
	echo changed >>"$slot/receipt"
	reject_review preflight
	cp "$log/original" "$slot/receipt"
	fresh_job
	echo damaged >>"$slot/$file"
	reject_review preflight
	cp "$src" "$slot/$file"
	fresh_job
	run_review preflight GITHUB_RUN_ATTEMPT=2 PREVIOUS_SUBMISSION=true
	assert_status 0 "$store resume preflight"
	: >"$log/helpers"
	run_review submit "$token" GITHUB_RUN_ATTEMPT=2
	assert_status 0 "$store resumed"
	[[ $(<"$log/helpers") == "$validators" ]] || fail "$store resume must skip claim creation"
	pass "$store helpers receive no credentials and only the SDK receives the selected profile on submit and resume"
	if [[ $store == play ]]; then
		assert_contains "$OUTPUT" 'Play IN_REVIEW. Managed publishing' 'review held'
	fi
	printf '%s\n' "${resume[@]}" | cmp - "$log/submit" || fail 'must resume'
	fresh_job
	run_review preflight GITHUB_RUN_ATTEMPT=3
	assert_status 0 "$store duplicate"
	assert_file_contains "$log/output" submit=false 'completed release skipped'
	reject_review submit "$token" GITHUB_RUN_ATTEMPT=3
	if [[ $store == play ]]; then expected_calls=4; else expected_calls=3; fi
	[[ $(wc -l <"$log/ms") -eq $expected_calls ]] || fail 'unexpected credential resolution'
	if [[ $store == play ]]; then
		[[ $(sort -u "$log/projects" | wc -l) -eq 5 ]] || fail 'expected fresh Play roots for both phases and resume'
		pass 'isolated Play config, exact build.json, production track and pinned bundletool on PATH'
		cp -p "$progress" "$log/pristine"
		chmod 644 "$progress"
		fresh_job
		reject_review preflight GITHUB_RUN_ATTEMPT=3
		chmod 600 "$progress"
		rmdir "$slot/completed"
		fresh_job
		run_review preflight GITHUB_RUN_ATTEMPT=4
		assert_status 0 'Play observation recovery preflight'
		for bad in missing malformed multiple duplicate symlink hardlink public directory \
			'.package="other"' '.track="beta"' '.version="0.1.1"' '.build=124' '.build="123"' '.build=123.5' \
			'.sha256 |= ascii_upcase' '.edit=""' '.edit=1' '.confirming=false' '.extra=true' \
			'del(.observed)' '.observed=null' '.observed="UNKNOWN"'; do
			reject_review submit "$token" GITHUB_RUN_ATTEMPT=4 OUTCOME=PUBLISHED RECEIPT="$bad"
			assert_contains "$OUTPUT" 'invalid Play observation' "invalid receipt $bad"
			assert_not_contains "$OUTPUT" 'already live' 'unverified public status'
			[[ ! -e $slot/completed ]] || fail "completed with $bad"
			chmod 700 "$state"
			rm -f "$progress" "$state/other"
			cp -p "$log/pristine" "$progress"
		done
		reject_review submit "$token" GITHUB_RUN_ATTEMPT=4 OUTCOME=IN_REVIEW CHILD_ERROR=yes
		assert_not_contains "$OUTPUT" 'IN_REVIEW' 'reported a hold despite failure'
		reject_review submit "$token" GITHUB_RUN_ATTEMPT=4 OUTCOME=PUBLISHED CHILD_ERROR=yes
		assert_contains "$OUTPUT" '::warning::Play PUBLISHED. This build is already live' 'published despite error'
		assert_contains "$OUTPUT" 'submission failed' 'child failure preserved'
		[[ ! -e $slot/completed ]] || fail 'completed after child failure'
		pass 'Play rejects unsafe, malformed, conflicting and incomplete receipts and warns on PUBLISHED despite failure'
		for terminal in APPROVED_NOT_PUBLISHED PUBLISHED; do
			# Simulate loss of the response after the remote transition.
			if [[ -d $slot/completed ]]; then rmdir "$slot/completed"; fi
			fresh_job
			run_review preflight GITHUB_RUN_ATTEMPT=4
			assert_status 0 "Play reconcile $terminal"
			run_review submit "$token" GITHUB_RUN_ATTEMPT=4 OUTCOME="$terminal"
			assert_status 0 "Play $terminal"
			if [[ $terminal == PUBLISHED ]]; then
				assert_contains "$OUTPUT" '::warning::Play PUBLISHED. This build is already live' 'published warning'
				assert_not_contains "$OUTPUT" 'held' 'live build misreported'
			else
				assert_contains "$OUTPUT" 'APPROVED_NOT_PUBLISHED. Approved and held' 'approved manual hold'
			fi
			printf '%s\n' "${resume[@]}" | cmp - "$log/submit" || fail 'unexpected rollout'
		done
		[[ $(wc -l <"$log/writes") -eq 1 ]] || fail 'repeated Play upload'
		pass 'Play distinguishes IN_REVIEW, APPROVED_NOT_PUBLISHED and PUBLISHED with read-only retries and one upload'
	fi
	pass "$store independent Android distribution plan rejects cross-store authorization"
	pass "$store protected phone review, exact CLI, approval, private recovery and duplicate suppression"
done
