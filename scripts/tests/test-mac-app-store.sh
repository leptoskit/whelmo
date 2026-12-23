#!/usr/bin/env bash
# macOS only. Use native plist tools with disposable Git data and fake delivery tools.
set -euo pipefail
if [[ ${1:-} != fixture ]]; then
	exec env -i PATH="$PATH" bash "$0" fixture
fi
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
fixture=$(mktemp -d)
fixture=$(cd "$fixture" && pwd -P)
trap 'rm -rf "$fixture"' EXIT
fail() {
	echo "FAIL: $*" >&2; exit 1
}
pass() { echo "ok - $*"; }
hash() { shasum -a 256 <"$1" | awk '{print $1}'; }
workflow="$ROOT/.github/workflows/mac-app-store.yml"
grep -Fq "needs.release.outputs.tag != '' && vars.MAS_PRIVATE_RUNNER == 'true'" "$ROOT/.github/workflows/release.yml"
[[ $(grep -Fc 'uses: ./.github/workflows/mac-app-store.yml' "$ROOT/.github/workflows/release.yml") == 1 ]]
grep -q '^  workflow_call:$' "$workflow"
grep -Fq "vars.MAS_REVIEW != '' || vars.MAS_APPROVAL != ''" "$workflow"
grep -Fq "vars.MAS_REQUEST_SHA256 != ''" "$workflow"
grep -Fq "vars.MAS_LK_SHA256 != ''" "$workflow"
for env in sign review; do grep -q "environment: mac-app-store-$env$" "$workflow"; done
for step in 'Sign and retain Mac App Store package' 'Submit or resume verified Mac App Store package'; do
	grep -Fq "name: $step" "$workflow"
done
if grep -Eq 'workflow_dispatch|upload-artifact|download-artifact|secrets: inherit|macos-store.yml' "$workflow"; then fail 'unsafe handoff'; fi
pass 'one opt-in reusable route, protected environments, no public artifacts'

export HOME="$fixture/home" PATH="$fixture/bin:$PATH" RUNNER_TEMP="$fixture/job"
export MAS_VOLUME="$fixture/private" MAS_ENTITLEMENTS="$fixture/Store.entitlements"
export GITHUB_OUTPUT="$fixture/output" LOG="$fixture/actions" PROFILE="$fixture/profile"
mkdir "$HOME" "$fixture/bin" "$RUNNER_TEMP" "$MAS_VOLUME" "$fixture/repo"
if command -v monosecret >/dev/null 2>&1; then
	monosecret manifest --file "$ROOT/scripts/store/mac-app-store/monosecret.toml" | jq -e '
		.scopes.signing.secrets == ["MAS_PROVISIONING_PROFILE_BASE64"] and
		.scopes.submission.secrets == ["LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID",
			"LEPTOSKIT_PUBLISH_APPLE_KEY_ID","LEPTOSKIT_PUBLISH_APPLE_KEY"]' >/dev/null
fi
cd "$fixture/repo"
mkdir -p scripts/store platforms/macos
cp "$ROOT"/scripts/{release-common.sh,release-trigger.sh,release-plan.sh,leptoskit_sdk.py} scripts/
cp -R "$ROOT/scripts/store/mac-app-store" scripts/store/
cp -P "$ROOT"/platforms/macos/{Info.plist,quant-macos-info} platforms/macos/
printf '[workspace.package]\nversion = "1.0.0"\n[workspace.dependencies]\nleptoskit = { version = "=99.0.0" }\n' >Cargo.toml
printf '[app]\nversion = "1.0.0"\ndefault_target = "desktop"\n[targets.desktop.native]\npackage_id = "dev.leptoskit.quant"\n' >leptoskit.toml
export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
git init -q -b main
printf '{"build":1}\n' >build.json
git add .
git commit -qm baseline
printf '{"build":2}\n' >build.json
sed -i '' 's/1\.0\.0/1.0.1/g' Cargo.toml leptoskit.toml
git add build.json Cargo.toml leptoskit.toml
git commit -qm fixture
git update-ref refs/remotes/origin/main HEAD
git update-ref refs/tags/v1.0.1 HEAD
export GITHUB_REPOSITORY=leptoskit/whelmo GITHUB_REF=refs/heads/main GITHUB_EVENT_NAME=push
export GITHUB_WORKFLOW_REF=leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main
GITHUB_SHA=$(git rev-parse HEAD)
export GITHUB_SHA RELEASE_TAG=v1.0.1 GITHUB_RUN_ID=42 GITHUB_RUN_ATTEMPT=1 RUNNER_ENVIRONMENT=self-hosted
export WHELMO_RELEASE_PLAN=true MAS_REVIEW=true MAS_CATEGORY=public.app-category.utilities
export MAS_ENCRYPTION=false MAS_NETWORK_CLIENT=true MAS_TEAM_ID=3DM9TGDHP3
export MAS_APP_IDENTITY="Apple Distribution: Fixture ($MAS_TEAM_ID)"
export MAS_INSTALLER_IDENTITY="3rd Party Mac Developer Installer: Fixture ($MAS_TEAM_ID)"
cat >"$MAS_ENTITLEMENTS" <<EOF
<plist version="1.0"><dict>
<key>com.apple.application-identifier</key><string>$MAS_TEAM_ID.dev.leptoskit.quant</string>
<key>com.apple.developer.team-identifier</key><string>$MAS_TEAM_ID</string>
<key>com.apple.security.app-sandbox</key><true/>
<key>com.apple.security.network.client</key><true/>
</dict></plist>
EOF
cat >"$PROFILE" <<EOF
<plist version="1.0"><dict>
<key>ExpirationDate</key><date>2099-01-01T00:00:00Z</date>
<key>TeamIdentifier</key><array><string>$MAS_TEAM_ID</string></array>
<key>Entitlements</key><dict>
<key>com.apple.application-identifier</key><string>$MAS_TEAM_ID.dev.leptoskit.quant</string>
<key>com.apple.developer.team-identifier</key><string>$MAS_TEAM_ID</string>
</dict></dict></plist>
EOF
cat >"$fixture/bin/gh" <<'MOCK'
#!/usr/bin/env bash
set -eu
case "$2" in
*/releases/tags/v1.0.1)
	printf '{"tag_name":"v1.0.1","target_commitish":"%s","draft":false,"prerelease":false,"published_at":"now","author":{"id":41898282},"body":"<!-- quant_app release run %s -->"}\n' "$GITHUB_SHA" "${ORIGIN_RUN:-42}" ;;
*/git/ref/tags/v1.0.1)
	printf '{"ref":"refs/tags/v1.0.1","object":{"type":"commit","sha":"%s"}}\n' "$GITHUB_SHA" ;;
*/actions/runs/42/jobs*)
	echo '{"jobs":[{"run_attempt":1,"steps":[{"name":"Sign and retain Mac App Store package","conclusion":"success"},{"name":"Submit or resume verified Mac App Store package","conclusion":"failure"}]}]}' ;;
*) exit 1 ;;
esac
MOCK
cat >"$fixture/bin/stat" <<'MOCK'
#!/usr/bin/env bash
if [[ $3 == "$MAS_VOLUME" ]]; then echo "2 700 $EUID"; else echo "${PARENT_DEVICE:-1}"; fi
MOCK
cat >"$fixture/bin/file" <<'MOCK'
#!/usr/bin/env bash
if [[ $2 == */MacOS/App ]]; then echo 'Mach-O 64-bit executable arm64'; else /usr/bin/file "$@"; fi
MOCK
cat >"$fixture/bin/security" <<'MOCK'
#!/usr/bin/env bash
set -eu
case "$1" in
cms)
	cp "$4" "$6"
	if [[ ${OLD_PROFILE:-} == true ]]; then sed -i '' 's/2099-/2000-/' "$6"; fi ;;
find-identity)
	[[ ${NO_KEY:-} != true ]] || exit 1
	printf '  1) ABC "%s"\n  2) DEF "%s"\n' "$MAS_APP_IDENTITY" "$MAS_INSTALLER_IDENTITY" ;;
*) exit 1 ;;
esac
MOCK
cat >"$fixture/bin/monosecret" <<'MOCK'
#!/usr/bin/env bash
set -eu
if [[ $1 == --version ]]; then echo 'monosecret 0.5.4'; exit 0; fi
[[ $OP_SERVICE_ACCOUNT_TOKEN == fake-token && $* != *fake-token* &&
	$1 == run && $2 == --file && $3 == scripts/store/mac-app-store/monosecret.toml &&
	$4 == --profile && $5 == "$7" && $6 == --scope && $8 == --reason && ${10} == -- ]]
unset OP_SERVICE_ACCOUNT_TOKEN
echo "scope $5" >>"$LOG"
case "$5" in
signing) MAS_PROVISIONING_PROFILE_BASE64=$(/usr/bin/base64 -i "$PROFILE"); export MAS_PROVISIONING_PROFILE_BASE64 ;;
submission)
	export LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID=issuer LEPTOSKIT_PUBLISH_APPLE_KEY_ID=kid
	if [[ ${NO_CREDENTIAL:-} != true ]]; then export LEPTOSKIT_PUBLISH_APPLE_KEY=fake-api-key; fi ;;
*) exit 1 ;;
esac
shift 10
echo 'fake-secret-output' >&2
exec "$@"
MOCK
cat >"$fixture/bin/lk" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${OP_SERVICE_ACCOUNT_TOKEN:-} && -z ${MAS_PROVISIONING_PROFILE_BASE64:-} && $* != *fake-api-key* ]]
if [[ $1 == --version ]]; then echo 'leptoskit 99.0.0'; exit 0; fi
if [[ $* != *--submit* ]]; then [[ -z ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} ]]; fi
if [[ $1 == release ]]; then
	[[ $# == 8 && $2 == plan && $3 == --input && $5 == --request-sha256 &&
		$6 == "$STORE_REQUEST_SHA256" && $7 == --merged-commit && $8 == "$GITHUB_SHA" ]]
	jq -e '.target=="desktop" and .platform=="macos" and .distribution=="mac-app-store" and .candidate.build==2' "$4" >/dev/null
	jq --arg dist "${DIST:-mac-app-store}" '.candidate.commit=env.GITHUB_SHA | . + {release_id:"fixture", reasons:[], route:"store", distribution:$dist}' "$4"
	echo plan >>"$LOG"
	exit 0
fi
[[ $1 == --app-target && $2 == desktop ]]
shift 2
work=$RUNNER_TEMP/whelmo-mas
case "$1 $2" in
'native build')
	[[ $* == 'native build macos --release --unsigned --without-widgets --build-number 2' ]]
	plist=platforms/macos/Info.plist
	[[ $(plutil -extract CFBundleSupportedPlatforms.0 raw -o - "$plist") == MacOSX &&
		$(plutil -extract LSApplicationCategoryType raw -o - "$plist") == public.app-category.utilities &&
		$(plutil -extract ITSAppUsesNonExemptEncryption raw -expect bool -o - "$plist") == false ]]
	app=.leptoskit/macos/App.app/Contents
	mkdir -p "$app/MacOS"
	cp "$plist" "$app/Info.plist"
	echo fake >"$app/MacOS/App"
	chmod +x "$app/MacOS/App"
	if [[ ${HELPER:-} == true ]]; then cp "$app/MacOS/App" "$app/MacOS/quant-daemon"; fi
	if [[ ${PERMISSION:-} == true ]]; then plutil -insert NSCameraUsageDescription -string forbidden "$app/Info.plist"; fi
	echo build >>"$LOG" ;;
'native package-mac-app-store')
	[[ $* == "native package-mac-app-store --app .leptoskit/macos/App.app --build-number 2 --approved-entitlements $work/Store.entitlements --provisioning-profile $work/profile.provisionprofile --team-id $MAS_TEAM_ID --app-identity $MAS_APP_IDENTITY --installer-identity $MAS_INSTALLER_IDENTITY --out $work/whelmo.pkg" ]]
	[[ -d $MAS_VOLUME/build-2 ]]
	echo package >>"$LOG"
	[[ ${INTERRUPT:-} != package ]] || exit 1
	echo 'original package' >"$work/whelmo.pkg" ;;
'publish apple')
	pkg=$MAS_VOLUME/build-2/whelmo.pkg
	sha=$(shasum -a 256 <"$pkg" | awk '{print $1}')
	[[ ${*:1:18} == "publish apple --platform macos --artifact $pkg --sha256 $sha --team-id 3DM9TGDHP3 --app-id 6848247378 --bundle-id dev.leptoskit.quant --marketing-version 1.0.1 --build-number 2" ]]
	shift 18
	case "$*" in
	--preflight) echo preflight >>"$LOG"; [[ ${INTERRUPT:-} != preflight ]] ;;
	'--submit --declarations-confirmed' | '--submit --declarations-confirmed --resume')
		[[ $LEPTOSKIT_PUBLISH_APPLE_KEY == fake-api-key && -d $MAS_VOLUME/build-2/attempted ]]
		echo "$*" >>"$LOG"
		[[ ${INTERRUPT:-} != submit ]] ;;
	*) exit 1 ;;
	esac ;;
*) exit 1 ;;
esac
MOCK
chmod +x "$fixture/bin/"*
tree=$(git rev-parse 'HEAD^{tree}')
MAS_PROFILE_SHA256=$(hash "$PROFILE")
MAS_ENTITLEMENTS_SHA256=$(hash "$MAS_ENTITLEMENTS")
MAS_LK_SHA256=$(hash "$fixture/bin/lk")
labels=$(printf '%s\n%s\n' "$MAS_APP_IDENTITY" "$MAS_INSTALLER_IDENTITY" | shasum -a 256 | awk '{print $1}')
export MAS_PROFILE_SHA256 MAS_ENTITLEMENTS_SHA256 MAS_LK_SHA256
jq -n --arg tree "$tree" --arg shipped "$(git rev-parse HEAD^)" '
	{app_id:"dev.leptoskit.quant",target:"desktop",platform:"macos",distribution:"mac-app-store",intent:"patch",
		candidate:{commit:("tree:"+$tree),version:"1.0.1",build:2},
		shipped:{commit:$shipped,version:"1.0.0",build:1}}' >"$fixture/request"
STORE_REQUEST_SHA256=$(hash "$fixture/request")
export STORE_REQUEST_SHA256
archive_request() {
	local archive="$MAS_VOLUME/requests/mac-app-store/$STORE_REQUEST_SHA256"
	mkdir -p "$archive"
	cp "$fixture/request" "$archive/request.json"
}
archive_request
approve() {
	export MAS_EXPIRES=${1:-4070908800}
	export MAS_APPROVAL="confirmed:mac-app-store:desktop:macos:6848247378:dev.leptoskit.quant:3DM9TGDHP3:v1.0.1:2:tree:$tree:$MAS_CATEGORY:false:true:$MAS_PROFILE_SHA256:$MAS_ENTITLEMENTS_SHA256:$labels:$MAS_LK_SHA256:$MAS_EXPIRES:sandbox-capture-audited:no-daemon:mac-screenshots:manual-release:request:$STORE_REQUEST_SHA256"
}
approve
slot="$MAS_VOLUME/build-2"
run() {
	local token=''
	case "$1" in package | submit) token=fake-token ;; esac
	OP_SERVICE_ACCOUNT_TOKEN=$token bash scripts/store/mac-app-store/review.sh "$1"
}
reject() {
	if run "$1" >"$fixture/error" 2>&1; then fail "unexpected acceptance of $1 ($2)"; fi
	if grep -q 'fake-secret-output' "$fixture/error"; then fail 'credential output leaked'; fi
}
job() {
	rm -rf "$RUNNER_TEMP/whelmo-mas" .leptoskit
	: >"$GITHUB_OUTPUT"
	run history
}
: >"$LOG"
GITHUB_REPOSITORY=fork/whelmo reject history fork
GITHUB_EVENT_NAME=pull_request reject history PR
GITHUB_WORKFLOW_REF=other reject history caller
RELEASE_TAG=v1.0.2 reject history tag
GITHUB_RUN_ID=43 reject history duplicate
RUNNER_ENVIRONMENT=github-hosted reject history runner
MAS_REVIEW=false reject history disabled
WHELMO_RELEASE_PLAN=false reject history disabled-planner
STORE_REQUEST_SHA256='' reject history missing-request
STORE_REQUEST_SHA256="$MAS_PROFILE_SHA256" reject history conflicting-request
MAS_APPROVAL='' reject history declarations
MAS_APPROVAL=${MAS_APPROVAL/sandbox-capture-audited/unaudited} reject history sandbox-audit
MAS_APPROVAL=${MAS_APPROVAL/6848247378/1000000000} reject history record
MAS_APPROVAL=${MAS_APPROVAL/$tree/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} reject history tree
MAS_APP_IDENTITY='Developer ID Application: Fixture (3DM9TGDHP3)' reject history identity
MAS_TEAM_ID=OTHER reject history team
MAS_ENCRYPTION=true reject history encryption
approve 1000000000
reject history expired
approve
[[ ! -s $LOG ]]
pass 'untrusted callers, duplicate publication, inactive mode, stale tree, identities and declarations rejected'
jq -n --arg root "$PWD" '{hook:"generate",context:{platform:"macos",$root}}' | platforms/macos/quant-macos-info >/dev/null
if grep -q 'LSApplicationCategoryType\|ITSAppUsesNonExemptEncryption\|CFBundleSupportedPlatforms' platforms/macos/Info.plist; then fail 'store metadata leaked'; fi
job
PARENT_DEVICE=2 reject build unmounted
DIST=direct reject build direct
HELPER=true reject build daemon
job
PERMISSION=true reject build privacy
job
cp "$MAS_ENTITLEMENTS" "$fixture/good"
plutil -insert com\\.apple\\.security\\.files\\.user-selected\\.read-write -bool true "$MAS_ENTITLEMENTS"
reject build digest
MAS_ENTITLEMENTS_SHA256=$(hash "$MAS_ENTITLEMENTS")
approve
job
reject build entitlement
mv "$fixture/good" "$MAS_ENTITLEMENTS"
MAS_ENTITLEMENTS_SHA256=$(hash "$MAS_ENTITLEMENTS")
approve
if grep -q scope "$LOG"; then fail 'resolved credentials before validation'; fi
pass 'separate plist, mount, independent plan, single executable, privacy and sandbox allowlist'
job
run build
grep -qx package=true "$GITHUB_OUTPUT"
echo changed >>.leptoskit/macos/App.app/Contents/MacOS/App
reject package altered
job
run build
NO_KEY=true reject package missing-identity
OLD_PROFILE=true reject package expired-profile
[[ ! -e $slot ]]
cp "$PROFILE" "$fixture/good"
echo changed >>"$PROFILE"
reject package profile
mv "$fixture/good" "$PROFILE"
INTERRUPT=package reject package interrupted
[[ -d $slot && ! -f $slot/receipt && ! -f $RUNNER_TEMP/whelmo-mas/profile.provisionprofile ]]
job
reject build incomplete
pass 'changed app, missing key, wrong profile and interrupted signing fail closed'

# Start an independent fixture with an unused build slot.
MAS_VOLUME="$fixture/fresh"
mkdir "$MAS_VOLUME"
archive_request
slot="$MAS_VOLUME/build-2"
: >"$LOG"
job
run build
run package
grep -Fq ":request:$STORE_REQUEST_SHA256:" "$slot/receipt"
[[ -s $slot/receipt && ! -e $RUNNER_TEMP/whelmo-mas/whelmo.pkg ]]
job
DIST=direct reject preflight plan
cp "$slot/receipt" "$fixture/receipt"
echo forged >"$slot/receipt"
reject preflight receipt
mv "$fixture/receipt" "$slot/receipt"
INTERRUPT=preflight reject preflight rejected
reject submit no-preflight
run preflight
grep -qx submit=true "$GITHUB_OUTPUT"
NO_CREDENTIAL=true reject submit credentials
[[ ! -e $slot/attempted ]]
INTERRUPT=submit reject submit ambiguous
[[ -d $slot/attempted && ! -e $slot/completed ]]
reject submit stale-proof
pass 'exact native and Apple arguments, separate scopes, preflight and durable attempt claim'
GITHUB_RUN_ATTEMPT=2
job
run build
[[ ! -s $GITHUB_OUTPUT ]]
job
mv "$slot/attempted" "$fixture/attempted"
reject preflight missing-attempt
mv "$fixture/attempted" "$slot/attempted"
cp "$slot/whelmo.pkg" "$fixture/good"
echo corrupted >>"$slot/whelmo.pkg"
reject preflight digest
mv "$fixture/good" "$slot/whelmo.pkg"
run preflight
run submit
[[ -d $slot/completed ]]
job
run preflight
[[ ! -s $GITHUB_OUTPUT && $(grep -cx package "$LOG") == 1 && $(grep -cx -- '--submit --declarations-confirmed' "$LOG") == 1 &&
	$(grep -cx -- '--submit --declarations-confirmed --resume' "$LOG") == 1 ]]
mv "$slot" "$fixture/lost"
reject build lost-custody
pass 'replay uses original bytes and resume only, completed runs skip, missing state blocks signing'
echo 'all Mac App Store tests passed'
