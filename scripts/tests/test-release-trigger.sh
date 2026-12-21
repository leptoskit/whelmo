#!/usr/bin/env bash
# Disposable Git history, no remotes, credentials, release or store requests.
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() {
	echo "FAIL: $*" >&2; exit 1
}

for platform in ios android macos; do
	workflow="$ROOT/.github/workflows/$platform-store.yml"
	[[ $(grep -Fc "uses: ./.github/workflows/$platform-store.yml" "$ROOT/.github/workflows/release.yml") == 1 ]] ||
		fail "expected exactly one call for $platform"
	grep -q '^  workflow_call:$' "$workflow" || fail "missing $platform call"
	! grep -Eq '^  (release|push|workflow_run):' "$workflow" || fail "duplicate $platform trigger"
	grep -Fqx "  group: $platform-store-\${{ github.event_name }}-\${{ github.sha }}" "$workflow" ||
		fail "$platform must isolate manual runs and each release SHA"
done

cd "$work"
mkdir bin home scripts .changeset
export HOME="$work/home" PATH="$work/bin:$PATH"
cp "$ROOT/scripts/release-common.sh" scripts/
export GITHUB_REPOSITORY=leptoskit/whelmo GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main
export GITHUB_WORKFLOW_REF="$GITHUB_REPOSITORY/.github/workflows/release.yml@refs/heads/main"
export GITHUB_OUTPUT="$work/output" GITHUB_RUN_ID=42 GITHUB_RUN_ATTEMPT=1 RELEASE_TAG=v1.0.1
export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
git init -q -b main
metadata() {
	printf '[workspace.package]\nversion = "%s"\n' "$1" >Cargo.toml
	printf '[app]\nname = "quant"\nversion = "%s"\n' "$1" >leptoskit.toml
	printf '{"build": %s}\n' "$2" >build.json
}
commit_fixture() {
	git commit -qm fixture
	GITHUB_SHA=$(git rev-parse HEAD)
	export GITHUB_SHA
	git update-ref refs/remotes/origin/main HEAD
}
trigger() {
	: >"$GITHUB_OUTPUT"
	bash "$ROOT/scripts/release-trigger.sh" "$@"
}
reject() {
	if trigger "$@" >log 2>&1; then fail "accepted invalid $*"; fi
	[[ ! -s $GITHUB_OUTPUT ]] || fail 'output before rejection'
}

cat >bin/gh <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ $1 == api ]]
case "$2" in
repos/leptoskit/whelmo/pulls/7)
	if [[ -e dispatched && -e changed ]]; then cat changed; else cat open-pr; fi ;;
repos/leptoskit/whelmo/actions/workflows/ci.yml/dispatches)
	[[ $* == *"-f ref=chore/monochange-quant-app -f inputs[ref]=$HEAD_SHA -F return_run_details=true"* ]]
	echo dispatch >>dispatched
	echo 17 ;;
repos/leptoskit/whelmo/actions/runs/17) cat ci-run ;;
"repos/leptoskit/whelmo/commits/$GITHUB_SHA/pulls") cat pr ;;
"repos/leptoskit/whelmo/commits/$HEAD_SHA") cat head ;;
repos/leptoskit/whelmo/releases)
	[[ $* == *"tag_name=v1.0.1"* && $* == *"target_commitish=$GITHUB_SHA"* &&
		$* == *'<!-- quant_app release run 42 -->'* ]]
	echo create >>writes
	git tag v1.0.1 HEAD ;;
repos/leptoskit/whelmo/releases/tags/v1.0.1) cat release ;;
repos/leptoskit/whelmo/git/ref/tags/v1.0.1) cat ref ;;
repos/leptoskit/whelmo/actions/runs/42/jobs\?filter=all*) cat jobs ;;
*) echo "unexpected API $2" >&2; exit 1 ;;
esac
MOCK
chmod +x bin/gh
metadata 1.0.0 1
git add Cargo.toml leptoskit.toml build.json
commit_fixture
export BEFORE="$GITHUB_SHA"
echo ordinary >ordinary
git add ordinary
commit_fixture
trigger route
[[ ! -s $GITHUB_OUTPUT ]] || fail 'ordinary main opened a release'
BEFORE=$GITHUB_SHA
echo intent >.changeset/example.md
git add .changeset
commit_fixture
trigger route
[[ $(cat output) == prepare=true ]] || fail 'missing prepare'
RELEASE_TAG=v1.0.0 reject check ios
grep -q 'already been consumed' log || fail 'Apple build 1 guard'
echo 'ok - ordinary main, changeset preparation and consumed Apple baseline'

BEFORE=$GITHUB_SHA
metadata 1.0.1 2
git rm -q .changeset/example.md
record=.monochange/releases/abcd/release.json
mkdir -p "$(dirname "$record")"
cat >"$record" <<'JSON'
{"kind":"monochange.releaseRecord","command":"prepare","version":"1.0.1",
 "versions":{"quant_app":"1.0.1"},"released_packages":["quant_app"],
 "values":{"quant_app.build":"2"},"deleted_changesets":[".changeset/example.md"],
 "release_targets":[{"id":"quant_app","version":"1.0.1","version_format":"primary",
 "tag":true,"release":true,"tag_name":"v1.0.1"}]}
JSON
git add Cargo.toml leptoskit.toml build.json "$record"
commit_fixture
export HEAD_SHA=1111111111111111111111111111111111111111
cat >"pr" <<JSON
[{"state":"closed","merged_at":"date","user":{"id":41898282},"merge_commit_sha":"$GITHUB_SHA",
  "base":{"repo":{"full_name":"leptoskit/whelmo"},"ref":"main"},
  "head":{"repo":{"full_name":"leptoskit/whelmo"},"ref":"chore/monochange-quant-app","sha":"$HEAD_SHA"}}]
JSON
cat >"head" <<JSON
{"sha":"$HEAD_SHA","parents":[{"sha":"$BEFORE"}],"author":{"id":41898282},"committer":{"id":41898282},
 "commit":{"verification":{"verified":true},"tree":{"sha":"$(git rev-parse 'HEAD^{tree}')"}}}
JSON
cat >release <<JSON
{"author":{"id":41898282},"target_commitish":"$GITHUB_SHA","tag_name":"v1.0.1","draft":false,
 "prerelease":false,"published_at":"date","body":"<!-- quant_app release run 42 -->"}
JSON
echo "{\"ref\":\"refs/tags/v1.0.1\",\"object\":{\"type\":\"commit\",\"sha\":\"$GITHUB_SHA\"}}" >ref

# Exercise the actual dispatch step with no checkout or live Actions access.
awk '
	/^  dispatch-ci:$/ { found=1 }
	found && /^        run: \|$/ { script=1; next }
	script && !/^          / { exit }
	script { sub(/^          /, ""); print }
' "$ROOT/.github/workflows/release.yml" >dispatch.sh
[[ -s dispatch.sh ]] || fail 'CI dispatch step missing'
export GITHUB_SERVER_URL=https://example.invalid PR_NUMBER=7
jq '.[0] | .state="open" | .merged_at=null' pr >open-pr
echo '{"event":"workflow_dispatch","path":".github/workflows/ci.yml",
 "head_branch":"chore/monochange-quant-app","head_sha":"other"}' >ci-run
if HEAD_SHA=$GITHUB_SHA bash dispatch.sh >log 2>&1; then fail 'stale PR head accepted'; fi
jq '.head.repo.full_name="fork/whelmo"' open-pr >fork
mv open-pr trusted
mv fork open-pr
if bash dispatch.sh >log 2>&1; then fail 'fork PR dispatched'; fi
[[ ! -e dispatched ]] || fail 'dispatched before verifying PR'
mv trusted open-pr
if bash dispatch.sh >log 2>&1; then fail 'CI attached to wrong SHA'; fi
[[ $(cat dispatched) == dispatch ]] || fail 'CI was never dispatched'
jq --arg sha "$HEAD_SHA" '.head_sha=$sha' ci-run >valid
mv valid ci-run
jq '.head.sha="moved"' open-pr >changed
rm dispatched
if bash dispatch.sh >log 2>&1; then fail 'PR moved during dispatch'; fi
rm changed dispatched
bash dispatch.sh >log
[[ $(cat dispatched) == dispatch ]] || fail 'expected one CI dispatch'
grep -Fq "$HEAD_SHA" log || fail 'CI did not verify exact head'
echo 'ok - exact PR head CI dispatch, stale branch, fork and wrong run SHA'

reject_edits() {
	local file=$1 edit
	shift
	cp "$file" original
	for edit in "$@"; do
		jq "$edit" original >"$file"
		reject route
	done
	mv original "$file"
}
GITHUB_REPOSITORY=fork/whelmo reject route
GITHUB_REF=refs/heads/topic reject route
GITHUB_WORKFLOW_REF=other reject route
GITHUB_EVENT_NAME=release reject route
reject_edits pr '[]' '.[0].user.id=1' '.[0].head.repo.full_name="fork/whelmo"' \
	'.[0].base.ref="other"' '.[0].merged_at=null' '.[0].merge_commit_sha="other"' '.[0].head.ref="spoof"'
reject_edits head '.author.id=1' '.committer.id=1' '.commit.verification.verified=false' '.commit.tree.sha="edited"' '.parents=[]'
reject_edits "$record" '.release_targets[0].id="other"' '.values["quant_app.build"]="1"' '.deleted_changesets=[]'
[[ ! -e writes ]] || fail 'spoofed input published a release'
echo 'ok - fork, spoofed PR, stale or edited head and mismatched MonoChange record rejected'

trigger route
[[ $(cat output) == tag=v1.0.1 ]] || fail 'missing tag output'
trigger check ios macos play solana
[[ $(grep -c '=sign$' output) == 4 ]] || fail 'missing first signing job'
GITHUB_RUN_ID=43 reject route
reject_edits release '.draft=true' '.prerelease=true' '.published_at=null' '.author.id=1' \
	'.tag_name="v1.0.1-rc.1"' '.target_commitish="main"' '.body="foreign release"'
reject_edits ref '.object.sha="other"' '.ref="refs/tags/v1.0.2"'
RELEASE_TAG=v2.0.0 reject check ios
GITHUB_RUN_ATTEMPT=2
trigger route
[[ $(cat writes) == create && $(cat output) == tag=v1.0.1 ]] || fail 'duplicate or lost release'
cat >"jobs" <<'JSON'
{"jobs":[{"name":"ios / protected signed IPA build verification","conclusion":"success"},
         {"name":"android / build and verify signed Play AAB","conclusion":"failure"}]}
{"jobs":[{"name":"android / build and verify signed Solana APK","conclusion":"success"}]}
JSON
trigger check ios macos play solana
[[ $(cat output) == $'ios=skip\nmacos=sign\nplay=sign\nsolana=skip' ]] || fail 'retry repeated or lost jobs'
reject resume ios
trigger resume play
echo 'ok - immutable release, mismatches, duplicate runs, paginated retries and independent Solana recovery'

cat >bin/lk <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ $# == 4 && $1 == release && $2 == plan && $3 == --input ]]
cp "$4" request
if [[ -f response ]]; then cat response; else jq -f filter "$4"; fi
MOCK
chmod +x bin/lk
plan() { bash "$ROOT/scripts/release-plan.sh" "$1"; }
WHELMO_RELEASE_PLAN=false plan ios
[[ ! -e request ]] || fail 'disabled planner was called'
export WHELMO_RELEASE_PLAN=true
echo '. + {"release_id":"r1","route":"store","extra":"allowed"}' >filter
for row in 'ios ios app-store' 'android android google-play' 'desktop macos direct'; do
	read -r target platform distribution <<<"$row"
	plan "$target"
	jq -e --arg target "$target" --arg platform "$platform" --arg distribution "$distribution" --arg commit "$GITHUB_SHA" '
		. == {app_id:"dev.leptoskit.quant",$target,$platform,$distribution,intent:"bootstrap",
			candidate:{$commit,version:"1.0.1",build:2},shipped:null}' request >/dev/null
done
for edit in '.candidate.commit="other"' '.candidate.version="1.0.2"' '.candidate.build=3' \
	'.candidate.build="2"' '.app_id="other"' '.target="ios"' '.platform="ios"' \
	'.distribution="app-store"' '.intent="update"' '.shipped={}' 'del(.shipped)' \
	'del(.release_id)' '.release_id=" "' '.route="ota"' '.route="reject"' '.,.'; do
	printf '. + {"release_id":"r1","route":"store"} | %s\n' "$edit" >filter
	if plan desktop 2>log; then fail "accepted changed plan $edit"; fi
done
for bad in '{"route":"store","release_id":"x"}' 'bad' ''; do
	echo "$bad" >response
	if plan desktop 2>log; then fail "accepted plan $bad"; fi
done
echo 'exit 127' >bin/lk
if plan ios 2>log; then fail 'missing CLI did not fail closed'; fi
echo 'ok - exact bootstrap echoes, unavailable CLI, OTA, rejection and invalid plans'
