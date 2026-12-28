#!/usr/bin/env bash
# Disposable Git history, local mounts, synthetic contracts, no live provider or SDK.
set -euo pipefail
if [[ ${1:-} != fixture ]]; then exec env -i PATH="$PATH" bash "$0" fixture; fi
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
tmp=$(cd "$tmp" && pwd -P)
trap 'rm -rf "$tmp"' EXIT
fail() {
	echo "FAIL: $*" >&2; exit 1
}
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
workflow="$root/.github/workflows/internal-codepush.yml"
[[ $(grep -Fc 'uses: ./.github/workflows/internal-codepush.yml' "$root/.github/workflows/release.yml") == 1 ]]
grep -Fq 'target: [ios-internal, android-internal]' "$root/.github/workflows/release.yml"
# shellcheck disable=SC2016 # Match literal GitHub expressions.
for guard in 'workflow_call:' 'fetch-depth: 0' 'persist-credentials: false' 'cancel-in-progress: false' \
	'group: whelmo-internal-codepush-${{ inputs.target }}' 'vars.INTERNAL_APPROVAL_SHA256 !=' \
	'environment: ${{ inputs.target }}-prepare' 'environment: ${{ inputs.target }}-sign' \
	'if: steps.plan.outputs.deliver ==' 'needs.prepare.outputs.handoff'; do grep -Fq "$guard" "$workflow"; done
[[ $(grep -c 'secrets\.' "$workflow") == 1 ]]
if grep -Eq '(workflow_dispatch|artifacts?|secrets: inherit|curl |wget )' "$workflow"; then fail 'unexpected delivery route'; fi
taplo get -f "$root/leptoskit.toml" -o json | jq -e '
	.codepush.enabled==false and .targets["ios-internal"]==null and .targets["android-internal"]==null' >/dev/null
export HOME="$tmp/home" PATH="$tmp/bin:$PATH" GITHUB_OUTPUT="$tmp/output"
mkdir "$HOME" "$tmp/bin" "$tmp/repo"
if command -v monosecret >/dev/null; then
	monosecret manifest --file "$root/scripts/store/internal/monosecret.toml" |
		jq -e '.scopes.internal.secrets==["LEPTOSKIT_CODEPUSH_SIGNING_KEY"]' >/dev/null
fi
echo 'ok - reusable release-only workflow, private runner split, one secret scope and disabled app defaults'
cat >"$tmp/bin/gh" <<'MOCK'
#!/bin/bash
set -eu
case "$2" in
*/releases/tags/v1.1.0)
	printf '{"tag_name":"v1.1.0","target_commitish":"%s","draft":false,"prerelease":false,"published_at":"now","author":{"id":41898282},"body":"<!-- quant_app release run 42 -->"}\n' "$GITHUB_SHA" ;;
*/git/ref/tags/v1.1.0) printf '{"ref":"refs/tags/v1.1.0","object":{"type":"commit","sha":"%s"}}\n' "$GITHUB_SHA" ;;
*/actions/runs/42/jobs*)
	printf '{"jobs":[{"run_attempt":1,"steps":[{"name":"Prepare private evidence for %s","conclusion":"success"},{"name":"Deliver internal revision for %s","conclusion":"failure"}]}]}\n' "$INTERNAL_TARGET" "$INTERNAL_TARGET" ;;
*) exit 1 ;;
esac
MOCK
cat >"$tmp/bin/findmnt" <<'MOCK'
#!/bin/bash
[[ $4 == --mountpoint && -d $5 ]] || exit 1
case "$5" in
*/tools|*/approvals) echo ro,nosuid ;;
*/transfer) echo "$TRANSFER_MODE,nosuid" ;;
*/origin|*/state) echo rw,nosuid ;;
*) exit 1 ;;
esac
MOCK
cat >"$tmp/bin/stat" <<'MOCK'
#!/bin/bash
echo "$EUID:700"
MOCK
cat >"$tmp/bin/flock" <<'MOCK'
#!/bin/bash
[[ $1 == -n && $2 == 9 ]]
MOCK
chmod +x "$tmp"/bin/*
cat >"$tmp/lk" <<'MOCK'
#!/bin/bash
set -euo pipefail
dir=$(dirname "$(dirname "$0")")
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
[[ $1 == release && $3 == --input && $4 == /* && -z ${GH_TOKEN:-} && -z ${OP_SERVICE_ACCOUNT_TOKEN:-} &&
	-z ${GITHUB_OUTPUT:-} && $LEPTOSKIT_APP_TARGET == "${dir##*/}" && $* != *fixture-key* ]] || exit 1
if [[ $2 != deliver ]]; then [[ -z ${LEPTOSKIT_CODEPUSH_SIGNING_KEY:-} ]] || exit 1; fi
work=$(dirname "$4")
release_id=$(hash "$dir/request.json")
channel=$(jq -r .channel "$dir/shipped/codepush.json")
case "$2" in
plan)
	[[ $(jq -r .fixture_codepush_sha256 "$work/shipped/receipt.json") == "$(hash "$work/shipped/codepush.json")" ]] || exit 1
	if [[ $# == 8 ]]; then
		[[ $5 == --request-sha256 && $6 == "$(hash "$4")" && $7 == --merged-commit && $8 == "$(git rev-parse HEAD)" ]] || exit 1
		jq --arg commit "$8" --arg release_id "$release_id" '
			.candidate.commit=$commit | if .previous==null then del(.previous) else . end |
			. + {route:"store",$release_id,reasons:["missing_evidence"]}' "$4" |
			jq -f "$dir/initial"
	else
		[[ $# == 4 && -s $work/shipped/receipt.json && -s $work/candidate/receipt.json ]] || exit 1
		[[ $(jq -r '.candidate.evidence.sha256' "$4") == "$(hash "$work/candidate/receipt.json")" ]] || exit 1
		cmp "$work/candidate/data.json" "$dir/data.json"
		jq --arg release_id "$release_id" --arg channel "$channel" \
			--arg codepush "$(hash "$work/shipped/codepush.json")" --arg wasm "$(hash "$work/candidate/app.wasm")" \
			--arg runtime "$(hash "$work/candidate/runtime.json")" '
			if .previous==null then del(.previous) else . end |
			. + {route:"ota",$release_id,reasons:["verified_guest_change"],
				ota:{app:"quant",$channel,codepush:{path:"shipped/codepush.json",sha256:$codepush},
					runtime:{path:"candidate/runtime.json",sha256:$runtime},
					wasm:{path:"candidate/app.wasm",sha256:$wasm}}}' "$4" | jq -f "$dir/final"
	fi ;;
evidence)
	[[ $# == 8 && $5 == --data && $7 == --out && $8 == candidate && ! -e $dir/origin ]] || exit 1
	jq -e --arg sha "$(git rev-parse HEAD)" '.candidate.commit==$sha and (.candidate|has("evidence")|not)' "$4" >/dev/null
	echo built >>"$dir/builds"
	mkdir -p "$work/candidate/native"
	for file in native/inputs.json host.json runtime.json app.wasm codepush.json; do
		echo "$file" >"$work/candidate/$file"
	done
	cp "$6" "$work/candidate/data.json"
	echo '{"fixture":true}' >"$work/candidate/receipt.json"
	jq -n --arg sha256 "$(hash "$work/candidate/receipt.json")" '{path:"candidate/receipt.json",$sha256}' ;;
deliver)
	[[ $# == 15 && ${LEPTOSKIT_CODEPUSH_SIGNING_KEY:-} == fixture-key &&
		$5 == --request-sha256 && $6 == "$(hash "$4")" && $7 == --store && $8 == "$dir/origin" &&
		$9 == --revision && ${10} == 7 && ${11} == --expires-unix && ${12} == "$(cat "$dir/expiry")" &&
		${13} == --basis-points && ${14} == 200 && ${15} == --policy-approved ]] || exit 1
	# Exercise the SDK journal after a simulated lost response.
	if [[ -e $8/journal ]]; then
		[[ $(cat "$8/journal") == "$6" ]] || exit 1
	else
		echo "$6" >"$8/journal"
		echo write >>"$dir/writes"
		exit 77
	fi
	jq -n --arg release_id "$release_id" --arg channel "$channel" --arg bundle_hash "$6" \
		--argjson expires_unix "${12}" '
		{$release_id,app:"quant",$channel,version:"1.1.0",build:3,$bundle_hash,
			rollout:{revision:7,$expires_unix,basis_points:200,status:"running",requirement:"optional"}}' |
		jq -f "$dir/result" ;;
*) exit 1 ;;
esac
MOCK
cat >"$tmp/monosecret" <<'MOCK'
#!/bin/bash
set -eu
[[ $1 == run && $2 == --file && $3 == scripts/store/internal/monosecret.toml &&
	$4 == --profile && $5 == internal && $6 == --scope && $7 == internal && $8 == --reason && ${10} == -- &&
	$OP_SERVICE_ACCOUNT_TOKEN == fixture-token && $* != *fixture-token* ]] || exit 1
echo provider >>"$(dirname "$(dirname "$0")")/calls"
echo "$OP_SERVICE_ACCOUNT_TOKEN fixture-key" >&2
unset OP_SERVICE_ACCOUNT_TOKEN
export LEPTOSKIT_CODEPUSH_SIGNING_KEY=fixture-key
shift 10
exec "$@"
MOCK
chmod +x "$tmp/lk" "$tmp/monosecret"
cd "$tmp/repo"
git init -q -b main
export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
mkdir -p scripts/store
cp -R "$root/scripts/store/internal" scripts/store/
cp "$root"/scripts/{release-trigger,release-common}.sh scripts/
printf '[workspace.package]\nversion = "1.1.0"\n' >Cargo.toml
printf '{"build":3}\n' >build.json
printf '[app]\nname = "quant"\nversion = "1.1.0"\n[codepush]\nenabled=false\n' >leptoskit.toml
for os in ios android; do
	if [[ $os == ios ]]; then app_id=com.whelmo.app; else app_id=com.whelmo.android; fi
	cat >>leptoskit.toml <<TOML
[targets.$os-internal]
platform="$os"
[targets.$os-internal.native]
package_id="$app_id"
[targets.$os-internal.codepush]
enabled=true
channel="$os-internal"
server="https://internal.invalid"
[targets.$os-internal.codepush.native_track]
distribution="internal"
TOML
done
git add .
git commit -qm native
git commit --allow-empty -qm guest
git commit --allow-empty -qm release
git update-ref refs/remotes/origin/main HEAD
git update-ref refs/tags/v1.1.0 HEAD
export GITHUB_REPOSITORY=leptoskit/whelmo GITHUB_REF=refs/heads/main GITHUB_EVENT_NAME=push
export GITHUB_WORKFLOW_REF=leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main
GITHUB_SHA=$(git rev-parse HEAD)
export GITHUB_SHA GITHUB_RUN_ID=42 RUNNER_ENVIRONMENT=self-hosted RELEASE_TAG=v1.1.0 INTERNAL_ENABLED=true
run() { bash scripts/store/internal/delivery.sh "$@" >>"$tmp/log" 2>&1 || {
	cat "$tmp/log" >&2; exit 1
}; }
reject() { if bash scripts/store/internal/delivery.sh "$@" >>"$tmp/log" 2>&1; then fail "unexpected success: $*"; fi; }
job() {
	RUNNER_TEMP=$(mktemp -d "$tmp/job.XXXXXXXX")
	export RUNNER_TEMP
	: >"$GITHUB_OUTPUT"
}
approve() {
	jq "$1" "$dir/request" >"$dir/request.json"
	jq --arg request_sha256 "$(hash "$dir/request.json")" '.request_sha256=$request_sha256' "$dir/approval" |
		jq "${2:-.}" >"$dir/approval.json"
	INTERNAL_APPROVAL_SHA256=$(hash "$dir/approval.json")
	export INTERNAL_APPROVAL_SHA256
	archive="$dir/approvals/$INTERNAL_APPROVAL_SHA256"
	mkdir -p "$archive"
	cp "$dir"/{request,approval,data}.json "$archive/"
	cp -R "$dir"/{shipped,previous} "$archive/"
	job
	run history
}
for target in ios-internal android-internal; do
	if [[ $target == ios-internal ]]; then app_id=com.whelmo.app; else app_id=com.whelmo.android; fi
	dir="$tmp/$target"
	export INTERNAL_ROOT="$dir" INTERNAL_TARGET="$target" GITHUB_RUN_ATTEMPT=1 TRANSFER_MODE=rw
	mkdir -p "$dir"/{tools,approvals,transfer,shipped,previous}
	cp "$tmp"/{lk,monosecret} "$dir/tools/"
	cp -L "$(command -v taplo)" "$dir/tools/taplo"
	for filter in initial final result; do echo . >"$dir/$filter"; done
	echo '{}' >"$dir/data.json"
	jq -n --arg logical "$target" --arg app_id "$app_id" --arg channel "native-v1-$(hash /dev/stdin <<<"$target")" '
		{app:"quant",$channel,enabled:true,server:"https://internal.invalid",
			track:{package_id:$app_id,native_version:"1.0.0",native_build:1,
				distribution:"internal",logical_channel:$logical}}' >"$dir/shipped/codepush.json"
	jq -n --arg sha "$(hash "$dir/shipped/codepush.json")" '{fixture_codepush_sha256:$sha}' >"$dir/shipped/receipt.json"
	echo guest >"$dir/previous/receipt.json"
	echo "$(($(date +%s) + 3600))" >"$dir/expiry"
	jq -n --arg target "$target" --arg platform "${target%-internal}" --arg app_id "$app_id" --arg commit "tree:$(git rev-parse 'HEAD^{tree}')" \
		--arg shipped "$(git rev-parse HEAD~2)" --arg previous "$(git rev-parse HEAD~1)" \
		--arg native "$(hash "$dir/shipped/receipt.json")" --arg guest "$(hash "$dir/previous/receipt.json")" '
		{app_id:$app_id,$platform,$target,distribution:"internal",intent:"minor",
		shipped:{commit:$shipped,version:"1.0.0",build:1,evidence:{path:"shipped/receipt.json",sha256:$native}},
		previous:{commit:$previous,version:"1.0.1",build:2,evidence:{path:"previous/receipt.json",sha256:$guest}},
		candidate:{$commit,version:"1.1.0",build:3}}' >"$dir/request"
	jq -n --arg target "$target" --arg tree "$(git rev-parse 'HEAD^{tree}')" --argjson expires_unix "$(cat "$dir/expiry")" \
		--arg lk_sha256 "$(hash "$dir/tools/lk")" --arg monosecret_sha256 "$(hash "$dir/tools/monosecret")" \
		--arg taplo_sha256 "$(hash "$dir/tools/taplo")" --arg data_sha256 "$(hash "$dir/data.json")" '
		{$target,$tree,policy:"private-opt-in",channel:$target,server:"https://internal.invalid",revision:7,$expires_unix,basis_points:200,
			$lk_sha256,$monosecret_sha256,$taplo_sha256,$data_sha256}' >"$dir/approval"
	approve .
	job
	INTERNAL_ENABLED=false reject history
	GITHUB_REPOSITORY=fork/whelmo reject history
	GITHUB_REF=refs/heads/topic reject history
	GITHUB_EVENT_NAME=pull_request reject history
	GITHUB_RUN_ID=43 reject history
	RELEASE_TAG=v2.0.0 reject history
	INTERNAL_APPROVAL_SHA256='' reject history
	git update-ref refs/remotes/origin/main HEAD~1
	reject history
	git update-ref refs/remotes/origin/main HEAD
	reject prepare
	if [[ $target == ios-internal ]]; then
		for edit in '.target="ios"' '.app_id="wrong"' '.platform="android"' '.distribution="app-store"' \
			'.intent="bootstrap"' '.candidate.commit="tree:wrong"' '.candidate.build=4' '.candidate.version="2.0.0"' \
			'.shipped=null' 'del(.previous.evidence)' '.shipped.evidence.path="../receipt.json"' '.shipped.commit=env.GITHUB_SHA'; do
			approve "$edit"
			reject prepare
		done
		for edit in '.tree="old"' '.policy="public"' '.expires_unix=1' '.basis_points=10000' '.channel="stable"' '.revision=0' \
			'.server="https://other.invalid"' '.server="http://internal.invalid"' 'del(.server)'; do
			approve . "$edit"
			reject prepare
		done
		approve .
		echo changed >>"$dir/tools/lk"
		reject prepare
		cp "$tmp/lk" "$dir/tools/"
		mv "$archive/shipped" "$archive/original"
		ln -s "$dir/shipped" "$archive/shipped"
		reject prepare
		rm "$archive/shipped"
		mv "$archive/original" "$archive/shipped"
		echo changed >>"$archive/data.json"
		reject prepare
		cp "$dir/data.json" "$archive/"
		echo bad >>"$archive/previous/receipt.json"
		reject prepare
		cp "$dir/previous/receipt.json" "$archive/previous/"
		echo bad >>"$archive/shipped/receipt.json"
		reject prepare
		cp "$dir/shipped/receipt.json" "$archive/shipped/"
		for edit in '.app="other-app"' 'del(.channel)' '.channel="ios-internal"' '.enabled=false' \
			'.server="https://other.invalid"' '.track.package_id="quant"' '.track.package_id="com.whelmo.android"' '.track.logical_channel="other"' \
			'.track.distribution="app-store"' '.track.native_version="1.1.0"' '.track.native_build=3'; do
			jq "$edit" "$dir/shipped/codepush.json" >"$archive/shipped/codepush.json"
			reject prepare
			tail -n 1 "$tmp/log" | grep -q 'shipped native track' || fail "wrapper accepted $edit"
		done
		# A well-formed channel still has to belong to the pinned shipped receipt.
		jq '.channel=("native-v1-"+("b"*64))' "$dir/shipped/codepush.json" >"$archive/shipped/codepush.json"
		reject prepare
		cp "$dir/shipped/codepush.json" "$archive/shipped/"
		for edit in '.route="ota"' '.route="reject"' '.reasons=["unknown"]' '.reasons+=["native_change"]' '.shipped.build=2' \
			'.ota=null' '.ota={}' '.release_id="pending"' '.release_id|=ascii_upcase'; do
			echo "$edit" >"$dir/initial"
			reject prepare
		done
		echo . >"$dir/initial"
		[[ ! -e $dir/builds && ! -e $dir/calls ]]
		echo 'ok - disabled, fork, duplicate, stale approval, wrong identity, missing pins and blocked initial plans rejected'
		echo 'ok - shipped application, derived channel, logical track, HTTPS server and native identity required'
	else
		approve '.previous=null | .intent="patch"'
	fi
	run prepare
	INTERNAL_HANDOFF=$(sed -n 's/^handoff=//p' "$GITHUB_OUTPUT")
	export INTERNAL_HANDOFF
	[[ $INTERNAL_HANDOFF =~ ^[a-f0-9]{64}$ ]]
	run prepare
	[[ $(cat "$dir/builds") == built && ! -e $dir/calls ]]
	mkdir "$dir"/{origin,state}
	echo 6 >"$dir/state/floor"
	export TRANSFER_MODE=ro
	job
	run history
	INTERNAL_HANDOFF=stale reject preflight
	for edit in '.route="store"' '.route="reject"' '.route="unknown"' '.candidate.evidence.sha256="other"' \
		'.reasons=["missing_evidence"]' '.reasons=["unknown"]' '.target="public"' '.candidate.commit="wrong"' '.,.' \
		'.release_id=("0"*64)' 'del(.ota)' '.ota.app="other-app"' 'del(.ota.channel)' \
		'.ota.channel=.target' '.ota.channel=("native-v1-"+("a"*64))' '.ota.codepush.sha256=.ota.wasm.sha256' \
		'.ota.wasm.sha256=.ota.runtime.sha256' '.ota.runtime.sha256=.ota.codepush.sha256' \
		'.ota.codepush.path="candidate/codepush.json"' '.ota.wasm.path="../app.wasm"' 'del(.ota.runtime)' \
		'.shipped.evidence.sha256=.candidate.evidence.sha256'; do
		echo "$edit" >"$dir/final"
		reject preflight
	done
	echo . >"$dir/final"
	slot="$dir/transfer/build-3"
	mv "$slot/candidate" "$dir/original"
	ln -s "$dir/original" "$slot/candidate"
	reject preflight
	rm "$slot/candidate"
	mv "$dir/original" "$slot/candidate"
	echo changed >>"$slot/candidate/receipt.json"
	reject preflight
	echo '{"fixture":true}' >"$slot/candidate/receipt.json"
	echo altered >"$slot/candidate/app.wasm"
	reject preflight
	echo app.wasm >"$slot/candidate/app.wasm"
	echo changed >>"$dir/tools/monosecret"
	reject preflight
	cp "$tmp/monosecret" "$dir/tools/"
	ln -s "$tmp" "$dir/origin/unsafe"
	reject preflight
	rm "$dir/origin/unsafe"
	echo 7 >"$dir/state/floor"
	reject preflight
	echo 6 >"$dir/state/floor"
	OP_SERVICE_ACCOUNT_TOKEN=fixture-token reject deliver
	[[ ! -e $dir/calls && ! -s $GITHUB_OUTPUT ]]
	echo "ok - $target requires the same release ID, exact OTA paths and hashes, native channel and fresh preflight before secrets"
	run preflight
	[[ $(cat "$GITHUB_OUTPUT") == deliver=true ]]
	for edit in '.route="store"' 'del(.ota)' '.ota.channel=.target' '.ota.runtime.sha256=.ota.wasm.sha256'; do
		echo "$edit" >"$dir/final"
		OP_SERVICE_ACCOUNT_TOKEN=fixture-token reject deliver
	done
	[[ ! -e $dir/calls ]]
	echo . >"$dir/final"
	OP_SERVICE_ACCOUNT_TOKEN=fixture-token reject deliver
	[[ -e $dir/origin/journal && ! -e $dir/state/7/completed ]]
	export GITHUB_RUN_ATTEMPT=2
	job
	run history
	mv "$dir/state/7" "$dir/saved"
	reject preflight
	mv "$dir/saved" "$dir/state/7"
	mv "$dir/origin/journal" "$dir/saved-journal"
	reject preflight
	mv "$dir/saved-journal" "$dir/origin/journal"
	run preflight
	expected_calls=2
	if [[ $target == android-internal ]]; then
		# Each negative starts from its own copy of the interrupted fixture.
		mv "$dir/state/7" "$dir/interrupted"
		for edit in '.channel="android-internal"' 'del(.channel)' '.app="other-app"' \
			'.rollout=200' '.rollout.revision=8' '.rollout.expires_unix+=1' '.rollout.basis_points=201' \
			'.rollout.status="paused"' '.rollout.requirement="mandatory"' '.rollout.extra=true' \
			'.bundle_hash="invalid"' '.release_id=("a"*64)' '.version="2.0.0"' '.build="3"'; do
			cp -R "$dir/interrupted" "$dir/state/7"
			echo "$edit" >"$dir/result"
			OP_SERVICE_ACCOUNT_TOKEN=fixture-token reject deliver
			[[ -d $dir/state/7/ambiguous && ! -e $dir/state/7/completed ]]
			mv "$dir/state/7" "$dir/rejected-$expected_calls"
			((expected_calls += 1))
		done
		cp -R "$dir/rejected-2" "$dir/state/7"
		reject preflight
		mv "$dir/state/7" "$dir/blocked"
		mv "$dir/interrupted" "$dir/state/7"
		echo . >"$dir/result"
		echo 'ok - wrong delivery identity, malformed bundle hash and mismatched or scalar rollout block completion'
	fi
	OP_SERVICE_ACCOUNT_TOKEN=fixture-token run deliver
	[[ -s $dir/state/7/completed ]]
	job
	run history
	run preflight
	[[ ! -s $GITHUB_OUTPUT ]]
	[[ $(cat "$dir/writes") == write && $(grep -c '^provider$' "$dir/calls") == "$expected_calls" ]]
	echo "ok - $target retries identical journaled bytes after interruption and blocks duplicate or ambiguous delivery"
done
if grep -Eq 'fixture-key|fixture-token' "$tmp/log"; then fail 'credential exposure'; fi
echo 'all internal CodePush tests passed'
