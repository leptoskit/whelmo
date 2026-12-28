#!/usr/bin/env bash
# Only for the reusable internal workflow on a fresh private Linux runner.
set -euo pipefail
umask 077
phase=${1:?missing phase}
token=${OP_SERVICE_ACCOUNT_TOKEN:-}
unset OP_SERVICE_ACCOUNT_TOKEN
export GIT_NO_REPLACE_OBJECTS=1
source scripts/release-common.sh
fail() {
	echo "internal delivery: $*" >&2; exit 1
}
hash() { shasum -a 256 | awk '{print $1}'; }
regular() { [[ ! -L $1 && -f $1 && -s $1 ]] || fail 'missing or linked input'; }
verify() {
	regular "$1"
	[[ $(hash <"$1") == "$2" ]] || fail 'digest mismatch'
}
safe_dir() {
	[[ $1 == /* && $1 != "$checkout" && $1 != "$checkout/"* && -d $1 && $(realpath "$1") == "$1" ]] ||
		fail 'unsafe directory'
}
private_mount() {
	safe_dir "$1"
	[[ $(stat -c '%u:%a' "$1") == "$EUID:700" ]] || fail 'expected private mount'
	findmnt -n -o VFS-OPTIONS --mountpoint "$1" | grep -Eq "(^|,)$2(,|$)" || fail 'missing mount or wrong access'
}
# Refuse symlinks, device nodes, pipes and hard-linked files before reading a tree.
safe_files() {
	local bad
	safe_dir "$1"
	bad=$(find -P "$1" ! -type d ! \( -type f -links 1 \) -print)
	[[ -z $bad ]] || fail 'unsafe private files'
}
target=${INTERNAL_TARGET:?}
pin=${INTERNAL_APPROVAL_SHA256:-}
[[ $target == ios-internal || $target == android-internal ]] || fail 'unknown target'
platform=${target%-internal}
if [[ $platform == ios ]]; then
	app_id=com.whelmo.app
else
	app_id=com.whelmo.android
fi
[[ ${INTERNAL_ENABLED:-} == true && $pin =~ ^[a-f0-9]{64}$ &&
	$GITHUB_EVENT_NAME == push && $GITHUB_REF == refs/heads/main && $GITHUB_REPOSITORY == leptoskit/whelmo &&
	$GITHUB_WORKFLOW_REF == leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main &&
	$RUNNER_ENVIRONMENT == self-hosted && $GITHUB_RUN_ID =~ ^[1-9][0-9]*$ && $GITHUB_RUN_ATTEMPT =~ ^[1-9][0-9]*$ &&
	$GITHUB_SHA =~ ^[a-f0-9]{40}$ && $(git rev-parse HEAD) == "$GITHUB_SHA" &&
	$(git rev-parse --is-shallow-repository) == false ]] || fail 'protected opt-in and full release checkout required'
[[ $phase == deliver || -z $token ]] || fail 'unexpected provider token'
if compgen -e | grep -E '^(LEPTOSKIT_|GITHUB_TOKEN$)' >/dev/null; then fail 'ambient SDK configuration or credentials'; fi
checkout=$(pwd -P)
version=$(read_workspace_version Cargo.toml)
build=$(read_build_number build.json)
tree=$(git rev-parse 'HEAD^{tree}')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $RELEASE_TAG == "v$version" && $build != 1 &&
	$(git rev-parse "refs/tags/$RELEASE_TAG") == "$GITHUB_SHA" ]] || fail 'wrong release'
git merge-base --is-ancestor "$GITHUB_SHA" origin/main
status=$(git status --porcelain --ignored)
[[ -z $status ]] || fail 'fresh release checkout required'
identity="$target:$GITHUB_SHA:$GITHUB_RUN_ID:$pin"
safe_dir "${RUNNER_TEMP:?}"
job="$RUNNER_TEMP/whelmo-$target"
proof() { printf '%s\n' "$identity:$GITHUB_RUN_ATTEMPT:$1"; }
if [[ $phase == history ]]; then
	bash scripts/release-trigger.sh check
	mkdir "$job"
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -ers --arg target "$target" --argjson attempt "$GITHUB_RUN_ATTEMPT" '
				[.[].jobs[] | select(.run_attempt < $attempt)] | select(length > 0) |
				def ran($name): any(.[].steps[]?; .name == $name and .conclusion != "skipped");
				[ran("Prepare private evidence for "+$target), ran("Deliver internal revision for "+$target)] | @tsv
			' >"$job/prior"
	else
		printf 'false\tfalse\n' >"$job/prior"
	fi
	proof source >"$job/source"
	exit 0
fi
[[ -z ${GH_TOKEN:-} && ($phase == prepare || $phase == preflight || $phase == deliver) ]] || fail 'invalid phase'
safe_dir "$job"
proof source | cmp -s - "$job/source" || fail 'current release verification required'
read -r prepared attempted <"$job/prior"
[[ $prepared =~ ^(true|false)$ && $attempted =~ ^(true|false)$ ]] || fail 'unknown prior attempt'

# These absolute roots are fixed in the workflow, never read from an app or request.
root=${INTERNAL_ROOT:?}
safe_dir "$root"
[[ $root == */"$target" ]] || fail 'wrong private destination'
tools="$root/tools"
transfer="$root/transfer"
state="$root/state"
store="$root/origin"
private_mount "$root/approvals" ro
private_mount "$tools" ro
if [[ $phase == prepare ]]; then
	private_mount "$transfer" rw
	[[ ! -e $store && ! -L $store && ! -e $state && ! -L $state ]] || fail 'preparation must have no origin or ledger'
else
	private_mount "$transfer" ro
	private_mount "$state" rw
	private_mount "$store" rw
	safe_files "$store"
fi
archive="$root/approvals/$pin"
safe_files "$archive"
approval="$archive/approval.json"
verify "$approval" "$pin"
jq -es --arg target "$target" --arg tree "$tree" --argjson now "$(date +%s)" '
	def integer: type=="number" and floor==. and .>0 and .<=9007199254740991;
	length==1 and (.[0] |
		.target==$target and .tree==$tree and .policy=="private-opt-in" and
		(.channel | test("\\A[a-z0-9][a-z0-9_-]{0,62}\\z")) and
		(.server | test("\\Ahttps://[^\\s/?#@]+(?:/[^\\s?#]*)?\\z")) and
		(.revision | integer) and (.expires_unix | integer and .>$now) and
		(.basis_points | integer and .<10000) and
		([.request_sha256,.data_sha256,.lk_sha256,.monosecret_sha256,.taplo_sha256] |
			all(.[]; test("\\A[0-9a-f]{64}\\z"))))
' "$approval" >/dev/null || fail 'invalid or expired policy'
field() { jq -er --arg name "$1" '.[$name]' "$approval"; }
revision=$(field revision)
expiry=$(field expires_unix)
points=$(field basis_points)
logical_channel=$(field channel)
server=$(field server)
app=quant
request_pin=$(field request_sha256)
request="$archive/request.json"
data="$archive/data.json"
verify "$request" "$request_pin"
verify "$data" "$(field data_sha256)"
lk="$tools/lk"
verify "$lk" "$(field lk_sha256)"
verify "$tools/taplo" "$(field taplo_sha256)"
# A target-specific channel is required even if a repository default is configured.
"$tools/taplo" get -f leptoskit.toml -o json | jq -e --arg target "$target" --arg platform "$platform" \
	--arg app "$app" --arg app_id "$app_id" --arg channel "$logical_channel" --arg server "$server" --arg version "$version" '
	.app.name==$app and .app.version==$version and .codepush.enabled==false and
	(.targets[$target] | .platform==$platform and .native.package_id==$app_id and
		(.codepush | .enabled==true and .channel==$channel and .native_track.distribution=="internal" and
			.mandatory!=true and .allow_http!=true and .server==$server))
' >/dev/null || fail 'dedicated internal target is not provisioned'

jq -es --arg target "$target" --arg platform "$platform" --arg app_id "$app_id" --arg commit "tree:$tree" \
	--arg version "$version" --argjson build "$build" '
	def baseline($dir):
		(.commit | test("\\A[a-f0-9]{40}\\z")) and
		(.evidence | keys==["path","sha256"] and .path==($dir+"/receipt.json") and
			(.sha256 | test("\\A[a-f0-9]{64}\\z")));
	length==1 and (.[0] |
		(keys-["app_id","target","platform","distribution","intent","candidate","shipped","previous"]==[]) and
		.app_id==$app_id and .target==$target and .platform==$platform and
		.distribution=="internal" and (.intent | IN("minor","patch")) and
		.candidate=={$commit,$version,$build} and
		(.shipped | baseline("shipped") and (.version | test("\\A[0-9]+\\.[0-9]+\\.[0-9]+\\z")) and
			(.build | type=="number" and floor==. and .>0 and .<$build)) and
		(.previous==null or (.previous | baseline("previous"))))
' "$request" >/dev/null || fail 'wrong internal request or missing baseline'
work=$(mktemp -d "$job/plan.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
ancestor=$GITHUB_SHA
for name in previous shipped; do
	ref=$(jq -r --arg name "$name" '.[$name].commit // ""' "$request")
	[[ -n $ref ]] || continue
	[[ $ref != "$ancestor" && $(git cat-file -t "$ref") == commit ]] || fail 'invalid revision'
	git merge-base --is-ancestor "$ref" "$ancestor" || fail 'unrelated revision'
	ancestor=$ref
	verify "$archive/$name/receipt.json" "$(jq -r --arg name "$name" '.[$name].evidence.sha256' "$request")"
	cp -R "$archive/$name" "$work/"
done
# The SDK verifies the shipped receipt. Its native channel is distinct from
# the logical channel selected by the owner and the target's TOML.
codepush="$work/shipped/codepush.json"
regular "$codepush"
codepush_sha=$(hash <"$codepush")
verify "$archive/shipped/codepush.json" "$codepush_sha"
native_channel=$(jq -ers --slurpfile request "$request" --arg app "$app" \
	--arg logical "$logical_channel" --arg server "$server" '
	$request[0] as $r | select(length==1) | .[0] |
	select(.enabled==true and .app==$app and .server==$server and
		.track.package_id==$r.app_id and .track.distribution=="internal" and
		.track.native_version==$r.shipped.version and .track.native_build==$r.shipped.build and
		.track.logical_channel==$logical) |
	.channel | strings | select(test("\\Anative-v1-[a-f0-9]{64}\\z"))
' "$codepush") || fail 'shipped native track does not match approved target and server'

# Do not give SDK subprocesses GitHub control files, tokens or inherited overrides.
sdk() {
	env -i HOME="$HOME" PATH="$tools:/usr/bin:/bin" GIT_NO_REPLACE_OBJECTS=1 CARGO_NET_OFFLINE=true \
		LEPTOSKIT_APP_TARGET="$target" "$lk" release "$@"
}
resolved="$work/resolved.json"
complete="$work/complete.json"
jq -cS --arg sha "$GITHUB_SHA" '.candidate.commit=$sha' "$request" >"$resolved"
release_id=$(sdk plan --input "$request" --request-sha256 "$request_pin" --merged-commit "$GITHUB_SHA" |
	jq -ers --slurpfile expected "$resolved" '
		($expected[0] | if .previous==null then del(.previous) else . end) as $echo |
		select(length==1) | .[0] |
		select(.route=="store" and .reasons==["missing_evidence"] and
			(del(.release_id,.route,.reasons)==$echo)) |
		.release_id | strings | select(test("\\A[a-f0-9]{64}\\z"))
	') || fail 'expected only pending candidate evidence'

slot="$transfer/build-$build"
if [[ $phase == prepare && ! -e $slot && ! -L $slot ]]; then
	[[ $prepared == false && $attempted == false ]] || fail 'lost evidence claim'
	mkdir "$slot"
	sdk evidence --input "$resolved" --data "$data" --out candidate >"$work/pin"
	safe_files "$work/candidate"
	regular "$work/candidate/receipt.json"
	jq -es --arg sha "$(hash <"$work/candidate/receipt.json")" '
		.==[{path:"candidate/receipt.json",sha256:$sha}]' "$work/pin" >/dev/null || fail 'bad candidate pin'
	fresh=true
else
	safe_files "$slot"
	regular "$slot/handoff"
	cp -R "$slot/candidate" "$work/"
	fresh=false
fi
candidate="$work/candidate"
safe_files "$candidate"
# Bind the transferred bytes as well as the SDK receipt. The SDK independently
# checks the receipt against its companions when planning and delivering.
candidate_digest() {
	local file
	for file in receipt.json native/inputs.json host.json runtime.json app.wasm data.json codepush.json; do
		regular "$1/$file"
		hash <"$1/$file"
	done | hash
}
evidence_digest=$(candidate_digest "$candidate")
jq -es 'length==2 and .[0]==.[1]' "$data" "$candidate/data.json" >/dev/null || fail 'wrong candidate data contract'
receipt=$(hash <"$candidate/receipt.json")
jq -cS --arg sha256 "$receipt" '.candidate.evidence={path:"candidate/receipt.json",$sha256}' "$resolved" >"$complete"
verify "$codepush" "$codepush_sha"
runtime_sha=$(hash <"$candidate/runtime.json")
wasm_sha=$(hash <"$candidate/app.wasm")
sdk plan --input "$complete" | jq -es --slurpfile expected "$complete" \
	--arg id "$release_id" --arg app "$app" --arg channel "$native_channel" \
	--arg codepush "$codepush_sha" --arg runtime "$runtime_sha" --arg wasm "$wasm_sha" '
	($expected[0] | if .previous==null then del(.previous) else . end) as $echo |
	length==1 and (.[0] | .release_id==$id and .route=="ota" and .reasons==["verified_guest_change"] and
		(del(.release_id,.route,.reasons,.ota)==$echo) and
		.ota=={$app,$channel,
			codepush:{path:"shipped/codepush.json",sha256:$codepush},
			runtime:{path:"candidate/runtime.json",sha256:$runtime},
			wasm:{path:"candidate/app.wasm",sha256:$wasm}})
' >/dev/null || fail 'complete matching OTA plan required'
digest=$(hash <"$complete")
handoff=$(printf '%s\n' "$identity" "$digest" "$release_id" "$codepush_sha" "$evidence_digest" | hash)
if [[ $fresh == true ]]; then
	cp -R "$candidate" "$slot/"
	[[ $(candidate_digest "$slot/candidate") == "$evidence_digest" ]] || fail 'incomplete evidence transfer'
	(
		set -C
		echo "$handoff" >"$slot/handoff"
	)
fi
printf '%s\n' "$handoff" | cmp -s - "$slot/handoff" || fail 'conflicting private handoff'
if [[ $phase == prepare ]]; then
	echo "handoff=$handoff" >>"$GITHUB_OUTPUT"
	exit 0
fi
[[ $handoff == "${INTERNAL_HANDOFF:-}" ]] || fail 'wrong preparation digest'

# The ledger is separate from the SDK's local store and retry journal.
# Lock across the check and delivery even when another run is queued.
ms="$tools/monosecret"
verify "$ms" "$(field monosecret_sha256)"
safe_files "$state"
regular "$state/floor"
exec 9<"$state/floor"
flock -n 9 || fail 'another delivery holds the ledger'
latest=$(cat "$state/floor")
[[ $latest =~ ^(0|[1-9][0-9]{0,15})$ ]] || fail 'invalid origin revision floor'
((revision > latest)) || fail 'revision below provisioned floor'
claim="$state/$revision"
for entry in "$state"/*; do
	[[ $entry != "$state/floor" ]] || continue
	number=${entry##*/}
	[[ -d $entry && $number =~ ^[1-9][0-9]{0,15}$ ]] || fail 'unknown ledger state'
	((number <= revision)) || fail 'stale revision'
	if [[ $entry != "$claim" ]]; then
		regular "$entry/identity"
		regular "$entry/completed"
		cmp -s "$entry/identity" "$entry/completed" && [[ ! -e $entry/ambiguous ]] || fail 'unresolved earlier revision'
	fi
done
if [[ -d $claim ]]; then
	printf '%s\n' "$handoff" | cmp -s - "$claim/identity" || fail 'conflicting retry'
	[[ ! -e $claim/ambiguous ]] || fail 'reconcile ambiguous delivery'
	# A previous call may have written to the SDK journal. Never retry into
	# an empty replacement origin, even with the exact approved arguments.
	origin_file=$(find -P "$store" -type f -print -quit)
	[[ -n $origin_file ]] || fail 'reconcile missing origin data before retry'
	if [[ -e $claim/completed ]]; then
		printf '%s\n' "$handoff" | cmp -s - "$claim/completed" || fail 'invalid completion marker'
		exit 0
	fi
else
	[[ $attempted == false ]] || fail 'lost attempt claim'
fi
if [[ $phase == preflight ]]; then
	proof "$handoff" >"$job/authorized"
	echo deliver=true >>"$GITHUB_OUTPUT"
	exit 0
fi
proof "$handoff" | cmp -s - "$job/authorized" || fail 'fresh signing preflight required'
[[ -n $token && $expiry -gt $(date +%s) ]] || fail 'missing token or expired policy'
if [[ ! -d $claim ]]; then
	mkdir "$claim"
	(
		set -C
		echo "$handoff" >"$claim/identity"
	)
fi
# An interrupted SDK invocation may retry only with the identical arguments.
# Never print provider or delivery output, including malformed responses.
# shellcheck disable=SC2016
result=$(OP_SERVICE_ACCOUNT_TOKEN="$token" PATH="$tools:/usr/bin:/bin" "$ms" run \
	--file scripts/store/internal/monosecret.toml --profile internal --scope internal \
	--reason "whelmo $target $GITHUB_SHA revision $revision" -- /bin/bash -euc '
		[[ -z ${OP_SERVICE_ACCOUNT_TOKEN:-} && -n ${LEPTOSKIT_CODEPUSH_SIGNING_KEY:-} ]] || exit 1
		for name in $(compgen -e); do
			case $name in LEPTOSKIT_CODEPUSH_SIGNING_KEY|PATH|HOME|GIT_NO_REPLACE_OBJECTS) ;; *) export -n "$name" ;; esac
		done
		export LEPTOSKIT_APP_TARGET="$1"
		shift
		exec "$@"
	' internal "$target" "$lk" release deliver --input "$complete" --request-sha256 "$digest" \
	--store "$store" --revision "$revision" --expires-unix "$expiry" --basis-points "$points" \
	--policy-approved 2>/dev/null) || fail 'delivery interrupted, retain the SDK journal'
if ! jq -es --arg release_id "$release_id" --arg app "$app" --arg channel "$native_channel" \
	--arg version "$version" --argjson build "$build" --argjson revision "$revision" \
	--argjson expires_unix "$expiry" --argjson basis_points "$points" '
	length==1 and (.[0] | (.bundle_hash | test("\\A[0-9a-f]{64}\\z")) and
		del(.bundle_hash)=={$release_id,$app,$channel,$version,$build,
			rollout:{$revision,$expires_unix,$basis_points,status:"running",requirement:"optional"}})
' <<<"$result" >/dev/null 2>&1; then
	mkdir "$claim/ambiguous"
	fail 'unexpected delivery receipt, reconcile before retry'
fi
(
	set -C
	echo "$handoff" >"$claim/completed"
)
