#!/usr/bin/env bash
# Offline tests for the manual unsigned iOS dry run and automatic signed IPA
# verification workflow triggered by a published stable release. Uses Bash
# fixtures and mocks only: no build, download, network call, real credential,
# or protected environment is used.
set -euo pipefail

# These fixtures own their counters and never inherit a real handoff.
unset BUILD_NUMBER IOS_REVIEW_RETAIN IOS_REVIEW_MODE IOS_REVIEW_VOLUME IOS_REVIEW_SHA256 IOS_REVIEW_DECLARATIONS STORE_REQUEST_SHA256 IOS_REVIEW_LK_SHA256
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORKFLOW="$ROOT/.github/workflows/ios-store.yml"
DOC="$ROOT/docs/store/ios-ci.md"
IOS_DIR="$ROOT/scripts/store/ios"
MONOSECRET="$IOS_DIR/monosecret.toml"
INSTALL_OP="$IOS_DIR/install-op.sh"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/quant-ios-store-test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
MOCK_BIN="$WORK/bin"
mkdir -p "$MOCK_BIN" "$WORK/home" "$WORK/state" "$WORK/tmp" "$WORK/sdk"

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'ok - %s\n' "$*"; }
assert_status() { [ "$STATUS" -eq "$1" ] || fail "$2 (status $STATUS, expected $1; output: $OUTPUT)"; }
assert_contains() { case "$1" in *"$2"*) ;; *) fail "$3 (missing '$2')" ;; esac; }
assert_not_contains() { case "$1" in *"$2"*) fail "$3 (found '$2')" ;; esac; }
assert_file_contains() { grep -Fq -- "$2" "$1" || fail "$3 ($1 missing '$2')"; }
assert_file_not_contains() { if grep -Fq -- "$2" "$1"; then fail "$3 ($1 contains '$2')"; fi; }
expect_guard_rejected() {
	[ "$STATUS" -eq 1 ] || fail "guard rejection: $1 (status $STATUS; output: $OUTPUT)"
	[ ! -s "$guard_out" ] || fail "guard wrote output before rejecting: $1"
}

# Static workflow, manifest, documentation and allowed-file checks.
workflow=$(cat "$WORKFLOW")
doc_text=$(cat "$DOC")
manifest_text=$(cat "$MONOSECRET")
install_op_text=$(cat "$INSTALL_OP")
extract_job_block() {
	awk -v job="$1" '
		$0 == "  " job ":" { found = 1; next }
		found && /^  [A-Za-z0-9_-]+:$/ { exit }
		found { print }
	' "$WORKFLOW"
}
preflight_job=$(extract_job_block preflight)
assert_not_contains "$preflight_job" 'environment:' 'approval fallback guard must run outside ios-store'
assert_contains "$preflight_job" "vars.IOS_REVIEW_DECLARATIONS != ''" 'detect repository approval'
assert_contains "$preflight_job" "vars.IOS_REVIEW_MODE != ''" 'detect repository opt-in'
unsigned_job=$(extract_job_block unsigned)
signed_job=$(extract_job_block signed)
[ -n "$unsigned_job" ] || fail "could not extract unsigned job"
[ -n "$signed_job" ] || fail "could not extract signed job"

for required in \
	'workflow_call:' 'inputs.tag' 'workflow_dispatch:' \
	'build.json' 'workspace.package.version' \
	'runs-on: macos-26' 'environment: ios-store' 'contents: read' \
	'persist-credentials: false' 'cancel-in-progress: false' \
	'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' \
	'XCODE_MIN_MAJOR' 'IOS_SDK_MIN_MAJOR' 'OP_VERSION' \
	'scripts/store/ios/check-tools.sh --unsigned' 'scripts/store/ios/check-tools.sh --signed' \
	'scripts/store/ios/install-op.sh' '--bin-dir "$bin_dir"' 'GITHUB_PATH' \
	'quant-ios-op' 'Install pinned 1Password CLI 2.43.0' \
	'monosecret run' '--file scripts/store/ios/monosecret.toml' '--profile ci' '--scope build' \
	'scripts/store/ios/build.sh' 'bash scripts/tests/test-ios-store.sh' \
	'secrets.OP_SERVICE_ACCOUNT_TOKEN' 'if: always()' \
	'Resolve published stable release tag to immutable main SHA' \
	'refs/heads/main' 'git merge-base --is-ancestor' 'refs/tags/' \
	'git rev-parse --verify --quiet' \
	'GITHUB_WORKFLOW_REF' 'release.yml@refs/heads/main' \
	'scripts/release-trigger.sh check ios' 'scripts/release-trigger.sh resume ios' \
	'scripts/store/ios/review.sh history' 'scripts/store/ios/review.sh route' \
	'scripts/store/ios/review.sh preflight' 'scripts/store/ios/review.sh submit' \
	"if: steps.route.outputs.sign == 'true'" "if: steps.route.outputs.review == 'true' && steps.ipa.outcome == 'success'" \
	"needs.preflight.outputs.decision == 'sign'" 'EVENT_SHA' \
	'not the exact main push commit' 'app.version at the resolved commit' \
	'reject_multiline' 'must be a single line' \
	'command -v op' 'op --version' \
	'cargo install --locked leptoskit_cli --version "=${LEPTOSKIT_VERSION}"' \
	'cargo install --locked monosecret --version "=${MONOSECRET_VERSION}" --bin monosecret'; do
	assert_contains "$workflow" "$required" "workflow"
done
for forbidden in \
	'push:' 'pull_request:' 'types: [published]' 'macos-15' '16.4' 'contents: write' \
	'actions/upload-artifact' 'altool' 'notarytool' 'appstoreconnect' \
	'APP_STORE_CONNECT' '--scope publish' 'publish.py' 'set -x' \
	'inputs.signed' 'INPUT_SIGNED' 'inputs.release_tag' 'INPUT_RELEASE_TAG' \
	'run_number' 'RUN_NUMBER' 'INPUT_BUILD_NUMBER' 'inputs.build_number' \
	'--build-number' 'type: boolean'; do
	assert_not_contains "$workflow" "$forbidden" "workflow"
done
for forbidden in 'environment:' 'secrets.' 'monosecret' 'OP_SERVICE_ACCOUNT_TOKEN' \
	'--mode signed' '--export-method' 'keychain' 'IPA' 'review.sh' 'IOS_REVIEW'; do
	assert_not_contains "$unsigned_job" "$forbidden" "unsigned job credential/signing guard"
done
assert_contains "$unsigned_job" "github.event_name == 'workflow_dispatch'" "unsigned job event guard"
assert_contains "$signed_job" "github.event_name == 'push'" "signed job event guard"
assert_contains "$signed_job" 'environment: ios-store' "signed job protected environment"
assert_contains "$signed_job" 'secrets.OP_SERVICE_ACCOUNT_TOKEN' "signed job protected secret"
assert_not_contains "$signed_job" 'workflow_dispatch' "signed job does not allow manual dispatch"
assert_file_contains "$IOS_DIR/review.sh" 'bash scripts/release-plan.sh ios' "review uses the checked store plan"
preflight_step=$(printf '%s\n' "$signed_job" | sed -n '/- name: Preflight retained iOS IPA/,/- name: Submit verified iOS IPA/p')
assert_not_contains "$preflight_step" 'secrets.' 'preflight must not receive protected secrets'
assert_contains "$preflight_step" 'steps.build.outputs.digest || steps.route.outputs.digest' 'fresh or recovered digest'
assert_contains "$signed_job" 'steps.ipa.outputs.digest' 'submission bound to preflight'
assert_contains "$signed_job" 'steps.history.outputs.retained' 'approval history forwarded'
assert_contains "$preflight_job" "vars.IOS_REVIEW_REQUEST_SHA256 != ''" 'reject unprotected request'
assert_contains "$preflight_job" "vars.IOS_REVIEW_LK_SHA256 != ''" 'reject unprotected CLI'
assert_contains "$signed_job" 'fetch-depth: 0' 'full signing history'
assert_contains "$signed_job" "if: env.IOS_REVIEW_MODE == '' || env.IOS_REVIEW_MODE == 'disabled'" 'private runner uses preinstalled tools'
assert_contains "$signed_job" 'vars.IOS_REVIEW_DECLARATIONS' 'protected confirmation'
op_check_line=$(printf '%s\n' "$signed_job" | grep -nF 'command -v op' | head -n 1 | cut -d: -f1)
install_op_line=$(printf '%s\n' "$signed_job" | grep -nF 'scripts/store/ios/install-op.sh' | head -n 1 | cut -d: -f1)
check_tools_line=$(printf '%s\n' "$signed_job" | grep -nF 'scripts/store/ios/check-tools.sh --signed' | head -n 1 | cut -d: -f1)
secret_line=$(printf '%s\n' "$signed_job" | grep -nF 'secrets.OP_SERVICE_ACCOUNT_TOKEN' | head -n 1 | cut -d: -f1)
[ -n "$install_op_line" ] && [ -n "$check_tools_line" ] && [ -n "$op_check_line" ] && [ -n "$secret_line" ] &&
	[ "$install_op_line" -lt "$check_tools_line" ] && [ "$check_tools_line" -lt "$secret_line" ] &&
	[ "$op_check_line" -lt "$secret_line" ] ||
	fail "signed job must install pinned 1Password CLI before check-tools and secret injection"
[ "$(grep -c 'environment: ios-store' "$WORKFLOW")" -eq 1 ] || fail "expected one protected environment"
[ "$(grep -c 'persist-credentials: false' "$WORKFLOW")" -eq 3 ] || fail "expected three checkout credential guards"
[ "$(grep -c 'secrets.OP_SERVICE_ACCOUNT_TOKEN' "$WORKFLOW")" -eq 2 ] || fail "only signing and scoped submission can receive the provider token"
[ "$(grep -c 'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' "$WORKFLOW")" -eq 3 ] ||
	fail "expected three pinned checkout actions"
[ "$(grep -c "LEPTOSKIT_VERSION: '0.5.2'" "$WORKFLOW")" -eq 2 ] ||
	fail "expected both iOS store jobs to pin LeptosKit 0.5.2"
[ "$(grep -c 'command -v op' "$WORKFLOW")" -ge 1 ] || fail "expected 1Password CLI availability check"
[ -x "$INSTALL_OP" ] || fail "install-op.sh must be executable"
for required in \
	'OP_VERSION=2.43.0' \
	'OP_SHA256_ARM64=daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e' \
	'OP_SHA256_AMD64=6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e' \
	'https://cache.agilebits.com/dist/1P/op2/pkg/v${OP_VERSION}/op_darwin_${asset_arch}_v${OP_VERSION}.zip' \
	'verify_sha256' 'unzip -Z1' 'op | op.sig' 'unzip -qq "$archive" op op.sig' \
	'"$staged_version" = "$OP_VERSION"' '"$installed_version" = "$OP_VERSION"'; do
	assert_contains "$install_op_text" "$required" "install-op.sh"
done
verify_sha_line=$(printf '%s\n' "$install_op_text" | grep -nF 'verify_sha256 "1Password CLI' | head -n 1 | cut -d: -f1)
unzip_list_line=$(printf '%s\n' "$install_op_text" | grep -nF 'unzip -Z1' | head -n 1 | cut -d: -f1)
unzip_extract_line=$(printf '%s\n' "$install_op_text" | grep -nF 'unzip -qq "$archive" op op.sig' | head -n 1 | cut -d: -f1)
[ -n "$verify_sha_line" ] && [ -n "$unzip_list_line" ] && [ -n "$unzip_extract_line" ] &&
	[ "$verify_sha_line" -lt "$unzip_list_line" ] && [ "$verify_sha_line" -lt "$unzip_extract_line" ] ||
	fail "install-op.sh must verify SHA-256 before listing or extracting the archive"
for forbidden in 'sh -c' 'eval ' '--insecure' 'curl |' '/bin/sh' 'http://'; do
	assert_not_contains "$install_op_text" "$forbidden" "install-op.sh safety"
done
if find "$IOS_DIR" -type f -name '*.py' | grep -q .; then
	fail "no other language runtime files are allowed under scripts/store/ios"
fi

for required in \
	'[project]' 'name = "quant-ios-store"' 'require_reason = true' 'agent_access = "run_only"' \
	'quant = "onepassword+token://quant"' '[profiles.ci.defaults]' 'inherit = false' \
	'required = true' 'vault = "quant"' 'item = "ios-store"' 'APPLE_TEAM_ID' \
	'IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64' 'IOS_DISTRIBUTION_CERTIFICATE_PASSWORD' \
	'IOS_APP_STORE_PROVISIONING_PROFILE_BASE64' '[profiles.ci.OP_SERVICE_ACCOUNT_TOKEN]' \
	'required = false' 'providers = ["env"]' 'ephemeral = true' '[scopes.build]'; do
	assert_contains "$manifest_text" "$required" "monosecret manifest"
done
for forbidden in 'extends' 'APP_STORE_CONNECT' '[scopes.publish]' 'default = ' '-----BEGIN'; do
	assert_not_contains "$manifest_text" "$forbidden" "monosecret manifest"
done
build_scope=$(awk '
	/^\[scopes\.build\]$/ { in_build = 1; print; next }
	in_build && /^\[/ { exit }
	in_build { print }
' "$MONOSECRET")
[ -n "$build_scope" ] || fail "monosecret build scope is missing"
for secret in \
	APPLE_TEAM_ID \
	IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
	IOS_DISTRIBUTION_CERTIFICATE_PASSWORD \
	IOS_APP_STORE_PROVISIONING_PROFILE_BASE64; do
	assert_contains "$build_scope" "\"$secret\"" "monosecret build scope"
done
assert_not_contains "$build_scope" 'OP_SERVICE_ACCOUNT_TOKEN' "monosecret build scope excludes env-only token"
submission_scope=$(sed -n '/^\[scopes.submission\]$/,$p' "$MONOSECRET")
for field in LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID LEPTOSKIT_PUBLISH_APPLE_KEY_ID LEPTOSKIT_PUBLISH_APPLE_KEY; do
	assert_contains "$submission_scope" "\"$field\"" 'Apple submission scope'
	assert_not_contains "$build_scope" "$field" 'build excludes Apple API'
	assert_contains "$manifest_text" "[profiles.submission.$field]" 'separate Apple API profile'
done
for field in OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID IOS_DISTRIBUTION_CERTIFICATE IOS_APP_STORE_PROVISIONING; do
	assert_not_contains "$submission_scope" "$field" 'submission excludes signing credentials and token'
done
if command -v monosecret >/dev/null 2>&1; then
	manifest_output=$(monosecret manifest --file "$MONOSECRET")
	assert_contains "$manifest_output" '"quant-ios-store"' "monosecret manifest parse"
	assert_contains "$manifest_output" '"build"' "monosecret build scope parse"
	assert_contains "$manifest_output" '"OP_SERVICE_ACCOUNT_TOKEN"' "monosecret optional env-only token declaration"
	assert_not_contains "$manifest_output" 'APP_STORE_CONNECT' "monosecret manifest uses only the documented API names"
	assert_not_contains "$manifest_output" 'BEGIN PRIVATE KEY' "monosecret manifest value-free"
	manifest_scopes=$(printf '%s\n' "$manifest_output" | sed -n '/"scopes":/,$p')
	assert_contains "$manifest_scopes" '"APPLE_TEAM_ID"' "monosecret manifest build scope"
	assert_not_contains "$manifest_scopes" 'OP_SERVICE_ACCOUNT_TOKEN' "monosecret manifest build scope excludes service account token"
	manifest_profile=$(printf '%s\n' "$manifest_output" | sed -n '/"profiles":/,/"scopes":/p')
	printf '%s\n' "$manifest_profile" | grep -A2 '"OP_SERVICE_ACCOUNT_TOKEN"' |
		grep -Fq '"required": false' || fail "monosecret service account token must be optional"
	monosecret_version=$(monosecret --version 2>/dev/null || true)
	if [ "$monosecret_version" = "monosecret 0.5.4" ]; then
		env_fixture="$WORK/monosecret-env-fixture.toml"
		cat >"$env_fixture" <<'TOML'
[project]
name = "quant-ios-store-env-probe"
revision = "1.0"
require_reason = true
agent_access = "run_only"

[profiles.ci.defaults]
inherit = false
required = true
providers = ["env"]

[profiles.ci.OP_SERVICE_ACCOUNT_TOKEN]
description = "Dummy env-only service account token for offline scope test"
required = false
providers = ["env"]
ephemeral = true

[profiles.ci.APPLE_TEAM_ID]
description = "Dummy build team"
providers = ["env"]

[profiles.ci.IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64]
description = "Dummy build certificate"
providers = ["env"]

[profiles.ci.IOS_DISTRIBUTION_CERTIFICATE_PASSWORD]
description = "Dummy build certificate password"
providers = ["env"]

[profiles.ci.IOS_APP_STORE_PROVISIONING_PROFILE_BASE64]
description = "Dummy build profile"
providers = ["env"]

[scopes.build]
description = "Dummy build scope"
secrets = [
  "APPLE_TEAM_ID",
  "IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64",
  "IOS_DISTRIBUTION_CERTIFICATE_PASSWORD",
  "IOS_APP_STORE_PROVISIONING_PROFILE_BASE64",
]
TOML
		probe_token='OP-ENV-PROBE-TOKEN-CANARY'
		probe_team='TEAM-ENV-PROBE-CANARY'
		probe_p12='P12-ENV-PROBE-CANARY'
		probe_password='PASSWORD-ENV-PROBE-CANARY'
		probe_profile='PROFILE-ENV-PROBE-CANARY'
		probe_output=$(env -i PATH="$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
			IOS_REVIEW_RETAIN=true GITHUB_OUTPUT="$WORK/probe-output" \
			OP_SERVICE_ACCOUNT_TOKEN="$probe_token" \
			APPLE_TEAM_ID="$probe_team" \
			IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64="$probe_p12" \
			IOS_DISTRIBUTION_CERTIFICATE_PASSWORD="$probe_password" \
			IOS_APP_STORE_PROVISIONING_PROFILE_BASE64="$probe_profile" \
			monosecret run --file "$env_fixture" --profile ci --scope build \
			--reason "offline MonoSecret scoped run probe" -- \
			bash -c '
				[[ $IOS_REVIEW_RETAIN == true && -n $GITHUB_OUTPUT ]] || exit 1
				for name in OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID \
					IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
					IOS_DISTRIBUTION_CERTIFICATE_PASSWORD \
					IOS_APP_STORE_PROVISIONING_PROFILE_BASE64; do
					eval "value=\${$name-}"
					if [ -n "$value" ]; then
						printf "%s=present\n" "$name"
					else
						printf "%s=absent\n" "$name"
					fi
				done
			' 2>/dev/null)
		assert_contains "$probe_output" 'OP_SERVICE_ACCOUNT_TOKEN=absent' \
			"actual MonoSecret scoped run scrubs the env-only token"
		for secret in APPLE_TEAM_ID IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
			IOS_DISTRIBUTION_CERTIFICATE_PASSWORD IOS_APP_STORE_PROVISIONING_PROFILE_BASE64; do
			assert_contains "$probe_output" "$secret=present" \
				"actual MonoSecret scoped run injects $secret"
		done
		for canary in "$probe_token" "$probe_team" "$probe_p12" "$probe_password" "$probe_profile"; do
			assert_not_contains "$probe_output" "$canary" \
				"actual MonoSecret scoped run does not print values"
		done
		cat >>"$env_fixture" <<'TOML'
[profiles.submission.defaults]
inherit = false
required = true
providers = ["env"]

[profiles.submission.OP_SERVICE_ACCOUNT_TOKEN]
description = "Dummy env-only token"
required = false
providers = ["env"]
ephemeral = true

[profiles.submission.LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID]
description = "Fixture Apple issuer"
[profiles.submission.LEPTOSKIT_PUBLISH_APPLE_KEY_ID]
description = "Fixture Apple key ID"
[profiles.submission.LEPTOSKIT_PUBLISH_APPLE_KEY]
description = "Fixture Apple API key"

[scopes.submission]
description = "Dummy submission scope"
secrets = ["LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID", "LEPTOSKIT_PUBLISH_APPLE_KEY_ID", "LEPTOSKIT_PUBLISH_APPLE_KEY"]
TOML
		env -i PATH="$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
			OP_SERVICE_ACCOUNT_TOKEN="$probe_token" LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID=mock-issuer \
			LEPTOSKIT_PUBLISH_APPLE_KEY_ID=mock-id LEPTOSKIT_PUBLISH_APPLE_KEY=mock-key \
			monosecret run --file "$env_fixture" --profile submission --scope submission \
			--reason "offline MonoSecret submission probe" -- \
			bash -c '[[ -z $OP_SERVICE_ACCOUNT_TOKEN && $LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID == mock-issuer &&
				$LEPTOSKIT_PUBLISH_APPLE_KEY_ID == mock-id && $LEPTOSKIT_PUBLISH_APPLE_KEY == mock-key ]]' ||
			fail 'submission scope must pass API fields and scrub the provider token'
		pass "actual MonoSecret 0.5.4 env-only fixture verifies signing, submission and token scrubbing"
	fi
fi

root_ios_native=$(awk '
	/^\[targets\.ios\.native\]$/ { section = 1; next }
	/^\[/ { section = 0 }
	section { print }
' "$ROOT/leptoskit.toml")
root_watch_config=$(awk '
	/^\[targets\.watchos\.native\.watchos\]$/ { section = 1; next }
	/^\[/ { section = 0 }
	section { print }
' "$ROOT/leptoskit.toml")
assert_contains "$root_ios_native" 'package_id = "com.whelmo.app"' "root iOS native package id"
assert_contains "$root_watch_config" 'companion-bundle-id = "com.whelmo.app"' "root watchOS companion bundle id"
assert_contains "$(cat "$ROOT/platforms/ios/Info.plist")" '<key>CFBundleIdentifier</key><string>com.whelmo.app</string>' "iOS Info.plist bundle id"
assert_contains "$(cat "$ROOT/platforms/watchos/Info.plist")" '<key>WKCompanionAppBundleIdentifier</key><string>com.whelmo.app</string>' "watchOS Info.plist companion bundle id"
for required in \
	'com.whelmo.app' \
	'workflow_call' 'workflow_dispatch' 'refs/heads/main' \
	'unsigned' 'credential-free' 'signed' 'release tag' 'vMAJOR.MINOR.PATCH' \
	'Trusted inline guard' 'immutable' 'main ancestry' 'app.version' \
	'workspace.package.version' 'build.json' 'checked-in counter' \
	'exact main push commit' 'draft == false' 'prerelease == false' \
	'newline' 'multiline' 'ios-store' '1Password CLI' 'command -v op' 'op --version' \
	'env-only' 'ephemeral' 'excluded from the `build` scope' \
	'OP_SERVICE_ACCOUNT_TOKEN' 'macos-26' 'Xcode 26' 'iOS SDK 26' '16.4' '17.0' \
	'plutil' 'codesign' 'security' 'monosecret.toml' 'cleanup' 'no upload' \
	'actions/upload-artifact' 'scripts/tests/test-ios-store.sh' 'actionlint' \
	'install-op.sh' '2.43.0' 'op_darwin_arm64_v2.43.0.zip' 'op_darwin_amd64_v2.43.0.zip' \
	'daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e' \
	'6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e' \
	'checksum before any extraction' 'op.sig' 'token scrubbing'; do
	assert_contains "$doc_text" "$required" "documentation"
done
assert_not_contains "$doc_text" 'signed=true' "documentation has no manual signed dispatch"
for forbidden in 'run_number' 'workflow run number' 'build_number` input'; do
	assert_not_contains "$doc_text" "$forbidden" "documentation has no independent build counter"
done
pass "workflow, manifest, docs and allowed files satisfy structural invariants"

# Mocks: every command boundary is local and deterministic.
cat >"$MOCK_BIN/xcodebuild" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${MOCK_XCODE_FAIL:-0}" = 1 ] && exit 1
printf 'Xcode %s\nBuild version 17A000\n' "${MOCK_XCODE_VERSION:-26.0}"
MOCK
cat >"$MOCK_BIN/cargo" <<'MOCK'
#!/usr/bin/env bash
printf 'cargo 1.0.0\n'
MOCK
cat >"$MOCK_BIN/rustup" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
show) printf 'nightly-2026-10-21-aarch64-apple-darwin\n' ;;
target)
	[ "${2:-}" = list ] && [ "${3:-}" = --installed ] || exit 1
	if [ "${MOCK_NO_IOS_TARGET:-0}" = 1 ]; then
		printf 'aarch64-apple-darwin\n'
	else
		printf 'aarch64-apple-ios\naarch64-apple-darwin\n'
	fi
	;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/monosecret" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
printf 'monosecret %s\n' "${MOCK_MONOSECRET_VERSION:-0.5.4}"
MOCK
cat >"$MOCK_BIN/op" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
[ "${MOCK_OP_FAIL:-0}" = 1 ] && exit 1
printf '%s\n' "${MOCK_OP_VERSION:-2.43.0}"
MOCK
cat >"$MOCK_BIN/xcrun" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case " $* " in
*" --show-sdk-version "*) printf '%s\n' "${MOCK_IOS_SDK_VERSION:-26.0}" ;;
*" --show-sdk-path "*) printf '%s\n' "${MOCK_SDK_PATH:-/nonexistent}" ;;
*" lipo -archs "*) printf 'arm64\n' ;;
*" vtool -arch arm64 -show-build "*) printf 'platform IOS\nminos 17.0\n' ;;
*" otool -arch arm64 -l "*) printf 'mock.a(member.o):\ncmd LC_BUILD_VERSION\nplatform 2\nminos 17.0\n' ;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/plutil" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "-convert" ] || exit 1
shift
last=""
for arg in "$@"; do last=$arg; done
[ -f "$last" ] || exit 1
awk '{ gsub(/></, ">\n<", $0); print }' "$last"
MOCK
cat >"$MOCK_BIN/security" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
state=${MOCK_SECURITY_STATE:-/nonexistent}
[ -n "${MOCK_SECURITY_LOG:-}" ] && printf '%s\n' "${1:-}" >>"$MOCK_SECURITY_LOG"
last_arg() { for last in "$@"; do :; done; }
case "${1:-}" in
cms)
	[ "${MOCK_CMS_FAIL:-0}" = 1 ] && exit 1
	file=""
	prev=""
	for arg in "$@"; do
		[ "$prev" = "-i" ] && file=$arg
		prev=$arg
	done
	[ -n "$file" ] && [ -f "$file" ] || exit 1
	cat "$file"
	;;
create-keychain) last_arg "$@"; printf '' >"$last" ;;
set-keychain-settings | unlock-keychain) last_arg "$@"; [ -e "$last" ] ;;
import)
	path=""
	password=""
	prev=""
	for arg in "$@"; do
		case "$prev" in
		-k) path=$arg ;;
		-P) password=$arg ;;
		esac
		prev=$arg
	done
	[ -n "$path" ] && [ -e "$path" ] || exit 1
	[ -z "${MOCK_EXPECTED_P12_PASSWORD:-}" ] || [ "$password" = "$MOCK_EXPECTED_P12_PASSWORD" ]
	;;
set-key-partition-list) ;;
find-identity)
	if [ "${MOCK_NO_IDENTITY:-0}" = 1 ]; then
		printf '0 valid identities found\n'
		exit 0
	fi
	printf '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Apple Distribution: Quant Test (ABCDE12345)"\n'
	[ "${MOCK_MULTIPLE_IDENTITIES:-0}" != 1 ] ||
		printf '  2) FEDCBA9876543210FEDCBA9876543210FEDCBA98 "Apple Distribution: Other (ABCDE12345)"\n'
	;;
list-keychains)
	action=""
	prev=""
	for arg in "$@"; do
		[ "$prev" = "-s" ] && action=set
		prev=$arg
	done
	if [ "$action" = set ]; then
		: >"$state/keychains"
		seen=0
		for arg in "$@"; do
			[ "$seen" = 1 ] && printf '%s\n' "$arg" >>"$state/keychains"
			[ "$arg" = "-s" ] && seen=1
		done
	else
		if [ -f "$state/keychains" ]; then
			while IFS= read -r line; do [ -n "$line" ] && printf '"%s"\n' "$line"; done <"$state/keychains"
		fi
	fi
	:
	;;
default-keychain)
	action=""
	prev=""
	path=""
	for arg in "$@"; do
		[ "$prev" = "-s" ] && { action=set; path=$arg; }
		prev=$arg
	done
	if [ "$action" = set ]; then
		printf '%s\n' "$path" >"$state/default-keychain"
	else
		printf '"%s"\n' "$(cat "$state/default-keychain" 2>/dev/null || true)"
	fi
	;;
delete-keychain) last_arg "$@"; [ -e "$last" ] && rm -f "$last" ;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/codesign" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ -n "${MOCK_CODESIGN_LOG:-}" ] && printf '%s\n' "$*" >>"$MOCK_CODESIGN_LOG"
case "${1:-}" in
--verify) [ "${MOCK_CODESIGN_VERIFY_FAIL:-0}" != 1 ] ;;
-d|-dv)
	team=${MOCK_TEAM_ID:-ABCDE12345}
	[ "${MOCK_WRONG_SIGNED_TEAM:-0}" = 1 ] && team=ZZZZZ99999
	case " $* " in
	*" --entitlements "*)
		extra=""
		[ "${MOCK_EXTRA_ENTITLEMENT:-0}" = 1 ] && extra='<key>aps-environment</key><string>production</string>'
		cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>application-identifier</key><string>${team}.com.whelmo.app</string><key>com.apple.developer.team-identifier</key><string>${team}</string><key>get-task-allow</key><false/><key>keychain-access-groups</key><array><string>${team}.com.whelmo.app</string></array><key>com.apple.developer.healthkit</key><true/><key>beta-reports-active</key><true/>${extra}</dict></plist>
EOF
		;;
	*)
		cat <<EOF
Identifier=${MOCK_BUNDLE_ID:-com.whelmo.app}
TeamIdentifier=${MOCK_TEAM_ID:-ABCDE12345}
Authority=${MOCK_AUTHORITY:-Apple Distribution: Quant Test (ABCDE12345)}
Authority=Apple Worldwide Developer Relations Certification Authority
Authority=Apple Root CA
EOF
		[ "${MOCK_ADHOC:-0}" = 1 ] && printf 'Signature=adhoc\n'
		:
		;;
	esac
	;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/unzip" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "-Z1" ]; then
	dir=$(sed -n 's/^MOCK-ZIP-DIR=//p' "$2" | head -n 1)
	[ -d "$dir" ] || exit 1
	(cd "$dir" && find . \( -type f -o -type l \) -print | sed 's:^\./::' | sort)
	[ ! -f "$2.entries" ] || cat "$2.entries"
	exit 0
fi
archive=""
dest=""
prev=""
for arg in "$@"; do
	[ "$prev" = "-d" ] && dest=$arg
	case "$arg" in -*) ;; *) [ -z "$archive" ] && archive=$arg ;; esac
	prev=$arg
done
dir=$(sed -n 's/^MOCK-ZIP-DIR=//p' "$archive" | head -n 1)
[ -d "$dir" ] && [ -n "$dest" ] || exit 1
mkdir -p "$dest"
cp -R "$dir"/. "$dest"/
MOCK
cat >"$MOCK_BIN/leptoskit" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "--version" ]; then
	printf 'leptoskit %s\n' "${MOCK_LEPTOSKIT_VERSION:-0.5.2}"
	exit 0
fi
if [ -n "${MOCK_LEPTOSKIT_LOG:-}" ]; then
	{
		printf 'args=%s\n' "$*"
		for name in LEPTOSKIT_IOS_SIGNING_STYLE LEPTOSKIT_IOS_CODE_SIGN_IDENTITY \
			LEPTOSKIT_IOS_PROVISIONING_PROFILE LEPTOSKIT_IOS_TEAM_ID \
			IPHONEOS_DEPLOYMENT_TARGET OTHER_CODE_SIGN_FLAGS; do
			eval "value=\${$name:-}"
			printf '%s=%s\n' "$name" "$value"
		done
		printf 'OP_SERVICE_ACCOUNT_TOKEN=%s\n' "${OP_SERVICE_ACCOUNT_TOKEN:+present}"
	} >>"$MOCK_LEPTOSKIT_LOG"
fi
for name in OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
	IOS_DISTRIBUTION_CERTIFICATE_PASSWORD IOS_APP_STORE_PROVISIONING_PROFILE_BASE64; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf '%s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
if [ "${MOCK_LEPTOSKIT_FAIL:-0}" = 1 ]; then
	printf 'RAW-BUILD-OUTPUT-CANARY\n' >&2
	exit 1
fi
case " $* " in
*" --app-target ios build "*) ;;
*) printf 'unexpected mock leptoskit invocation: %s\n' "$*" >&2; exit 1 ;;
esac
app_name=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*name[[:space:]]*=/{print $2; exit}' leptoskit.toml)
app_version=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/{print $2; exit}' leptoskit.toml)
build_number=""
prev=""
for arg in "$@"; do
	[ "$prev" = "--build-number" ] && build_number=$arg
	prev=$arg
done
unsigned=no
case " $* " in *" --unsigned "*) unsigned=yes ;; esac

write_info() {
	local file=$1 mode=$2 short='$(MARKETING_VERSION)' bver='$(CURRENT_PROJECT_VERSION)' extra=''
	if [ "$mode" = concrete ]; then
		short=$app_version
		bver=$build_number
		extra='<key>MinimumOSVersion</key><string>17.0</string><key>DTPlatformName</key><string>iphoneos</string>'
	fi
	mkdir -p "$(dirname "$file")"
	cat >"$file" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>${MOCK_BUNDLE_ID:-com.whelmo.app}</string><key>CFBundleExecutable</key><string>App</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>${short}</string><key>CFBundleVersion</key><string>${bver}</string><key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array><string>quant</string></array></dict></array><key>UIBackgroundModes</key><array><string>location</string><string>bluetooth-central</string></array><key>NSLocationWhenInUseUsageDescription</key><string>Location in use</string><key>NSLocationAlwaysAndWhenInUseUsageDescription</key><string>Location always</string><key>NSHealthShareUsageDescription</key><string>Health</string><key>NSMotionUsageDescription</key><string>Motion</string><key>NSBluetoothAlwaysUsageDescription</key><string>Bluetooth</string>${extra}</dict></plist>
EOF
}

mkdir -p .leptoskit/ios/Host.xcodeproj .leptoskit/ios/lib
cat >.leptoskit/ios/Host.xcodeproj/project.pbxproj <<EOF
PRODUCT_BUNDLE_IDENTIFIER = ${MOCK_BUNDLE_ID:-com.whelmo.app};
PRODUCT_BUNDLE_IDENTIFIER = "${MOCK_BUNDLE_ID:-com.whelmo.app}";
PRODUCT_BUNDLE_IDENTIFIER = ${MOCK_BUNDLE_ID:-com.whelmo.app}.uitests;
PRODUCT_BUNDLE_IDENTIFIER = "${MOCK_BUNDLE_ID:-com.whelmo.app}.uitests";
IPHONEOS_DEPLOYMENT_TARGET = ${MOCK_DEPLOYMENT_TARGET:-17.0};
MARKETING_VERSION = ${app_version};
CODE_SIGN_ENTITLEMENTS = .leptoskit/ios/App.entitlements;
CODE_SIGN_ENTITLEMENTS = .leptoskit/ios/App.entitlements;
EOF
cat >.leptoskit/ios/App.entitlements <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.developer.healthkit</key><true/></dict></plist>
EOF
write_info .leptoskit/ios/Info.plist generated
printf 'static archive\n' >.leptoskit/ios/lib/libleptoskit_bridge_ffi.a

if [ "$unsigned" = yes ]; then
	app=.leptoskit/ios/build/Build/Products/Release-iphoneos/App.app
	mkdir -p "$app"
	write_info "$app/Info.plist" concrete
	printf 'mock app executable\n' >"$app/App"
	chmod +x "$app/App"
	exit 0
fi
case " $* " in *" --export-method app-store-connect "*) ;; *) exit 1 ;; esac
team=${LEPTOSKIT_IOS_TEAM_ID:-ABCDE12345}
archive_app=.leptoskit/release/ios/App.xcarchive/Products/Applications/App.app
mkdir -p "$archive_app" .leptoskit/release/ios/App.xcarchive
write_info "$archive_app/Info.plist" concrete
printf 'mock signed app executable\n' >"$archive_app/App"
chmod +x "$archive_app/App"
cp "${MOCK_PROFILE_FILE:?}" "$archive_app/embedded.mobileprovision"
cat >.leptoskit/release/ios/App.xcarchive/Info.plist <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>ApplicationProperties</key><dict><key>CFBundleIdentifier</key><string>${MOCK_BUNDLE_ID:-com.whelmo.app}</string><key>CFBundleShortVersionString</key><string>${app_version}</string><key>CFBundleVersion</key><string>${build_number}</string><key>Team</key><string>${team}</string><key>SigningIdentity</key><string>Apple Distribution: Quant Test (${team})</string></dict></dict></plist>
EOF
payload=.leptoskit/release/ios/ipa-payload
ipa_app="$payload/Payload/App.app"
mkdir -p "$ipa_app"
write_info "$ipa_app/Info.plist" concrete
printf 'mock signed app executable\n' >"$ipa_app/App"
chmod +x "$ipa_app/App"
cp "${MOCK_PROFILE_FILE:?}" "$ipa_app/embedded.mobileprovision"
printf 'MOCK-ZIP-DIR=%s\n' "$PWD/$payload" >".leptoskit/release/ios/${app_name}-${app_version}.ipa"
MOCK
chmod +x "$MOCK_BIN"/*

reset_mock_state() {
	rm -rf "${WORK:?}/home" "${WORK:?}/state" "${WORK:?}/tmp"
	mkdir -p "$WORK/home/Library/Keychains" "$WORK/state" "$WORK/tmp"
	for file in keychains default-keychain; do
		printf '%s\n' "$WORK/home/Library/Keychains/login.keychain-db" >"$WORK/state/$file"
	done
	rm -f "$WORK/security.log" "$WORK/codesign.log" "$WORK/leptoskit.log" "$WORK/secret-leak.log"
}

write_profile() {
	local file=$1 uuid=${2:-11111111-2222-3333-4444-555555555555}
	local team=${3:-ABCDE12345} get_task=${4:-false} allow_value='<false/>'
	[ "$get_task" = true ] && allow_value='<true/>'
	mkdir -p "$(dirname "$file")"
	cat >"$file" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>Name</key><string>Quant App Store</string><key>UUID</key><string>${uuid}</string><key>TeamIdentifier</key><array><string>${team}</string></array><key>ExpirationDate</key><date>2099-01-01T00:00:00Z</date><key>Entitlements</key><dict><key>application-identifier</key><string>${team}.com.whelmo.app</string><key>com.apple.developer.team-identifier</key><string>${team}</string><key>get-task-allow</key>${allow_value}<key>keychain-access-groups</key><array><string>${team}.com.whelmo.app</string></array><key>com.apple.developer.healthkit</key><true/><key>beta-reports-active</key><true/></dict></dict></plist>
EOF
}

make_fixture_repo() {
	local repo=$1 version=${2:-0.1.0} build=${3:-7}
	rm -rf "$repo"
	mkdir -p "$repo/scripts"
	cat >"$repo/leptoskit.toml" <<EOF
[app]
name = "quant"
version = "$version"
default_target = "desktop"
platforms = ["macos", "ios"]

[targets.desktop]
platform = "macos"

[targets.ios]
platform = "ios"

[targets.ios.native]
package_id = "com.whelmo.app"
EOF
	printf '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "%s"\n' "$version" >"$repo/Cargo.toml"
	printf '{"build": %s}\n' "$build" >"$repo/build.json"
	cp "$ROOT/scripts/release-common.sh" "$repo/scripts/release-common.sh"
	cp "$ROOT/scripts/check-ios-minimum.sh" "$repo/scripts/check-ios-minimum.sh"
	chmod +x "$repo/scripts/check-ios-minimum.sh"
	printf '.leptoskit/\n' >"$repo/.gitignore"
	git -C "$repo" init -q
	git -C "$repo" checkout -q -b main
	git -C "$repo" config user.name 'Quant Test'
	git -C "$repo" config user.email 'test@localhost'
	git -C "$repo" add -A
	git -C "$repo" commit -q -m fixture
	git -C "$repo" rev-parse HEAD
}

# Trusted inline guard tests (actual workflow run block, fixture git repo).
GUARD_SCRIPT=$(awk '
	/      - name: Resolve published stable release tag to immutable main SHA$/ { found = 1; next }
	found && /^        run: \|$/ { inrun = 1; next }
	inrun {
		if ($0 ~ /^          /) { sub(/^          /, "", $0); print; next }
		if ($0 ~ /^[[:space:]]*$/) { print; next }
		exit
	}
	found && /^      - name: / { exit }
' "$WORKFLOW")
[ -n "$GUARD_SCRIPT" ] || fail "could not extract trusted inline guard"
assert_not_contains "$GUARD_SCRIPT" 'scripts/store/ios' "inline guard must not execute candidate scripts"
assert_contains "$GUARD_SCRIPT" 'reject_multiline' "inline guard rejects multiline input"
assert_contains "$GUARD_SCRIPT" 'git merge-base --is-ancestor' "inline guard main ancestry check"
assert_contains "$GUARD_SCRIPT" 'refs/tags/' "inline guard tag resolution"
assert_contains "$GUARD_SCRIPT" 'not the exact main push commit' "inline guard exact tag SHA check"
assert_contains "$GUARD_SCRIPT" 'app.version at the resolved commit' "inline guard app version check"
assert_contains "$GUARD_SCRIPT" 'workspace.package.version' "inline guard workspace app version sync check"
assert_contains "$GUARD_SCRIPT" 'build.json' "inline guard checked-in build counter"
for forbidden in 'INPUT_BUILD_NUMBER' 'RUN_NUMBER' 'run_number'; do
	assert_not_contains "$GUARD_SCRIPT" "$forbidden" "inline guard has no independent build counter"
done
first_reject_line=$(printf '%s\n' "$GUARD_SCRIPT" | grep -nF 'reject_multiline EVENT_NAME' | head -n 1 | cut -d: -f1)
first_output_line=$(printf '%s\n' "$GUARD_SCRIPT" | grep -nF 'write_output commit' | head -n 1 | cut -d: -f1)
[ -n "$first_reject_line" ] && [ -n "$first_output_line" ] &&
	[ "$first_reject_line" -lt "$first_output_line" ] ||
	fail "inline guard must reject multiline inputs before writing outputs"

guard_repo="$WORK/guard-repo"
guard_main_sha=$(make_fixture_repo "$guard_repo" 0.1.0 17)
git -C "$guard_repo" tag -a v0.1.0 -m 'release 0.1.0' "$guard_main_sha"
git -C "$guard_repo" checkout -q -b feature
printf 'feature\n' >"$guard_repo/feature.txt"
sed 's/version = "0.1.0"/version = "0.2.0"/' "$guard_repo/leptoskit.toml" >"$guard_repo/leptoskit.toml.tmp"
mv "$guard_repo/leptoskit.toml.tmp" "$guard_repo/leptoskit.toml"
sed 's/version = "0.1.0"/version = "0.2.0"/' "$guard_repo/Cargo.toml" >"$guard_repo/Cargo.toml.tmp"
mv "$guard_repo/Cargo.toml.tmp" "$guard_repo/Cargo.toml"
git -C "$guard_repo" add -A
git -C "$guard_repo" commit -q -m feature
guard_feature_sha=$(git -C "$guard_repo" rev-parse HEAD)
git -C "$guard_repo" tag v0.2.0 "$guard_feature_sha"
git -C "$guard_repo" checkout -q main
git -C "$guard_repo" tag v0.9.0 "$guard_main_sha"

guard_out="$WORK/guard.out"
run_guard() {
	local repo=$1 event=$2 ref=$3 ref_type=$4 sha=$5
	shift 5
	local tag="" ref_name=""
	case "$ref" in
	refs/heads/*) ref_name=${ref#refs/heads/} ;;
	refs/tags/*) ref_name=${ref#refs/tags/} ;;
	esac
	if [ "$event" = push ]; then
		tag=$ref_name
		ref=refs/heads/main
		ref_name=main
		ref_type=branch
	fi
	: >"$guard_out"
	set +e
	OUTPUT=$(cd "$repo" && env \
		EVENT_NAME="$event" EVENT_SHA="$sha" \
		REF="$ref" REF_TYPE="$ref_type" REF_NAME="$ref_name" \
		RELEASE_TAG="$tag" UNPROTECTED_REVIEW=false \
		GITHUB_OUTPUT="$guard_out" \
		"$@" \
		bash -c "$GUARD_SCRIPT" 2>&1)
	STATUS=$?
	set -e
}
guard_value() { sed -n "s/^$1=//p" "$guard_out" | tail -n 1; }

run_guard "$guard_repo" workflow_dispatch refs/heads/main branch "$guard_main_sha" RUN_NUMBER=99 INPUT_BUILD_NUMBER=42
assert_status 0 "manual unsigned main guard"
[ "$(guard_value commit)" = "$guard_main_sha" ] || fail "manual unsigned guard did not keep main commit"
[ "$(guard_value signed)" = false ] || fail "manual unsigned guard signed flag"
[ "$(guard_value release_tag)" = '' ] || fail "manual unsigned guard release tag"
[ "$(guard_value build_number)" = 17 ] || fail "manual unsigned guard checked-in build number"
[ "$(wc -l <"$guard_out")" -eq 4 ] || fail "manual guard output must contain four single-line values"

run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" RUN_NUMBER=99 INPUT_BUILD_NUMBER=42
assert_status 0 "published stable release tag guard"
[ "$(guard_value commit)" = "$guard_main_sha" ] || fail "annotated release tag did not resolve to exact immutable commit SHA"
[ "$(guard_value signed)" = true ] || fail "release guard signed flag"
[ "$(guard_value release_tag)" = v0.1.0 ] || fail "release guard release tag"
[ "$(guard_value build_number)" = 17 ] || fail "release guard checked-in build number"

for bad in \
	'workflow_dispatch|refs/heads/feature|branch|feature=manual-off-main' \
	'release|refs/tags/v0.1.0|tag|release=unsupported-event'; do
	IFS='|' read -r event ref ref_type label <<<"$bad"
	run_guard "$guard_repo" "$event" "$ref" "$ref_type" "$guard_main_sha"
	expect_guard_rejected "$label"
done

run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" UNPROTECTED_REVIEW=true
expect_guard_rejected 'repository or organization approval'
run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" REF=refs/tags/v0.9.0
expect_guard_rejected "release event ref mismatch"
run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" REF_TYPE=tag
expect_guard_rejected "release event ref type mismatch"
run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" REF_NAME=v0.9.0
expect_guard_rejected "release event ref name mismatch"
run_guard "$guard_repo" push refs/tags/v0.1.0-rc1 tag "$guard_main_sha"
expect_guard_rejected "prerelease tag format"
run_guard "$guard_repo" push refs/tags/0.1.0 tag "$guard_main_sha"
expect_guard_rejected "tag without v"
run_guard "$guard_repo" push refs/tags/v0.3.0 tag "$guard_main_sha"
expect_guard_rejected "missing release tag"
run_guard "$guard_repo" push refs/tags/v0.9.0 tag "$guard_main_sha"
expect_guard_rejected "app version mismatch"
run_guard "$guard_repo" push refs/tags/v0.2.0 tag "$guard_main_sha"
expect_guard_rejected "tag resolves to a different commit"
run_guard "$guard_repo" workflow_dispatch refs/heads/main branch "$guard_main_sha" RELEASE_TAG=v0.1.0
expect_guard_rejected "manual dispatch with release tag"

git -C "$guard_repo" checkout -q feature
run_guard "$guard_repo" push refs/tags/v0.2.0 tag "$guard_feature_sha"
expect_guard_rejected "off-main release tag"
git -C "$guard_repo" checkout -q main

run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" RELEASE_TAG=$'v0.1.0\nrefs/heads/main'
expect_guard_rejected "multiline release tag input"
run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" EVENT_SHA=$'0123456789012345678901234567890123456789\nextra'
expect_guard_rejected "multiline event SHA input"
run_guard "$guard_repo" push refs/tags/v0.1.0 tag "$guard_main_sha" REF=$'refs/tags/v0.1.0\nrefs/heads/main'
expect_guard_rejected "multiline ref input"

make_guard_variant() {
	local repo=$1 file=$2 content=$3
	cp -a "$guard_repo" "$repo"
	if [ "$content" = DELETE ]; then
		rm -f "$repo/$file"
	else
		printf '%s' "$content" >"$repo/$file"
	fi
	git -C "$repo" add -A
	git -C "$repo" commit -q -m variant
	local sha
	sha=$(git -C "$repo" rev-parse HEAD)
	git -C "$repo" tag -f v0.1.0 "$sha" >/dev/null
	git -C "$repo" update-ref refs/remotes/origin/main "$sha"
	printf '%s\n' "$sha"
}
for severity_case in \
	'build-missing|build.json|DELETE' \
	'build-zero|build.json|{"build": 0}' \
	'build-extra-field|build.json|{"build": 17, "extra": 1}'; do
	IFS='|' read -r label file content <<<"$severity_case"
	bad_repo="$WORK/guard-$label"
	bad_sha=$(make_guard_variant "$bad_repo" "$file" "$content")
	run_guard "$bad_repo" push refs/tags/v0.1.0 tag "$bad_sha"
	expect_guard_rejected "$label"
done
bad_repo="$WORK/guard-build-multiline"
bad_sha=$(make_guard_variant "$bad_repo" build.json $'{"build": 17}\nextra')
run_guard "$bad_repo" push refs/tags/v0.1.0 tag "$bad_sha"
expect_guard_rejected "build-multiline"
bad_repo="$WORK/guard-workspace-version-mismatch"
bad_sha=$(make_guard_variant "$bad_repo" Cargo.toml $'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.2.0"\n')
run_guard "$bad_repo" push refs/tags/v0.1.0 tag "$bad_sha"
expect_guard_rejected "workspace-version-mismatch"
pass "trusted inline guard verifies release workflow pushes, exact tag SHA, main ancestry, app/workspace version, checked-in build.json and single-line inputs"

# check-tools.sh version floor and pin tests.
run_check_tools() {
	local mode=$1
	shift
	set +e
	OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" "$@" \
		bash "$ROOT/scripts/store/ios/check-tools.sh" "$mode" 2>&1)
	STATUS=$?
	set -e
}
run_check_tools --unsigned MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0
assert_status 0 "check-tools accepts Xcode 26 and iOS SDK 26"
assert_contains "$OUTPUT" 'verified Xcode' "check-tools success output"
run_check_tools --unsigned MOCK_XCODE_VERSION=26.4 MOCK_IOS_SDK_VERSION=26.2
assert_status 0 "check-tools accepts newer Xcode 26 and SDK 26"
run_check_tools --unsigned MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_OP_FAIL=1
assert_status 0 "check-tools unsigned does not require 1Password CLI"
for bad in \
	'MOCK_XCODE_VERSION=16.4 MOCK_IOS_SDK_VERSION=16.4|Xcode 16.4' \
	'MOCK_XCODE_VERSION=16.4 MOCK_IOS_SDK_VERSION=26.0|Xcode 16.4 with SDK 26' \
	'MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=25.4|iOS SDK below 26' \
	'MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_NO_IOS_TARGET=1|missing Rust iOS target' \
	'MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_LEPTOSKIT_VERSION=0.5.0|wrong LeptosKit version'; do
	IFS='|' read -r envs label <<<"$bad"
	# shellcheck disable=SC2086
	run_check_tools --unsigned $envs
	assert_status 1 "check-tools rejection: $label"
done
run_check_tools --signed MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_MONOSECRET_VERSION=0.5.3
assert_status 1 "check-tools signed rejects wrong MonoSecret version"
run_check_tools --signed MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_OP_FAIL=1
assert_status 1 "check-tools signed rejects unavailable 1Password CLI before secret injection"
run_check_tools --signed MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_OP_VERSION=2.41.1
assert_status 1 "check-tools signed rejects unpinned 1Password CLI version"
run_check_tools --signed MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0 MOCK_OP_VERSION=unexpected
assert_status 1 "check-tools signed rejects invalid 1Password CLI version output"
run_check_tools --signed MOCK_XCODE_VERSION=26.0 MOCK_IOS_SDK_VERSION=26.0
assert_status 0 "check-tools signed accepts pinned MonoSecret and 1Password CLI"
pass "check-tools enforces Xcode 26, iOS SDK 26, Rust target, pinned CLIs and 1Password CLI availability"

# Pinned 1Password CLI installer tests (mocked network, archive and checksum).
INSTALL_MOCK_BIN="$WORK/install-mock-bin"
INSTALL_ZIP_DIR="$WORK/install-zip"
mkdir -p "$INSTALL_MOCK_BIN" "$INSTALL_ZIP_DIR"
cat >"$INSTALL_MOCK_BIN/curl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
output=""
url=""
prev=""
for arg in "$@"; do
	[ "$prev" = "--output" ] && output=$arg
	case "$arg" in
	https://*) url=$arg ;;
	esac
	prev=$arg
done
[ -n "$output" ] && [ -n "$url" ] || exit 2
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'curl %s\n' "$url" >>"$MOCK_INSTALL_LOG"
[ "${MOCK_CURL_FAIL:-0}" = 1 ] && exit 22
printf 'mock-op-archive\n' >"$output"
MOCK
cat >"$INSTALL_MOCK_BIN/shasum" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
file=""
for arg in "$@"; do file=$arg; done
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'checksum\n' >>"$MOCK_INSTALL_LOG"
[ "${MOCK_SHA_COMMAND_FAIL:-0}" = 1 ] && exit 1
printf '%s  %s\n' "${MOCK_SHA256:-0000000000000000000000000000000000000000000000000000000000000000}" "$file"
MOCK
cat >"$INSTALL_MOCK_BIN/sha256sum" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
file=""
for arg in "$@"; do file=$arg; done
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'checksum\n' >>"$MOCK_INSTALL_LOG"
[ "${MOCK_SHA_COMMAND_FAIL:-0}" = 1 ] && exit 1
printf '%s  %s\n' "${MOCK_SHA256:-0000000000000000000000000000000000000000000000000000000000000000}" "$file"
MOCK
cat >"$INSTALL_MOCK_BIN/uname" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "-m" ] || exit 1
printf '%s\n' "${MOCK_UNAME_M:-arm64}"
MOCK
cat >"$INSTALL_MOCK_BIN/unzip" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "-Z1" ]; then
	archive=${2:-}
	[ -n "$archive" ] && [ -f "$archive" ] || exit 1
	[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'unzip-list\n' >>"$MOCK_INSTALL_LOG"
	[ "${MOCK_UNZIP_LIST_FAIL:-0}" = 1 ] && exit 1
	if [ -n "${MOCK_ZIP_LIST_FILE:-}" ]; then
		cat "$MOCK_ZIP_LIST_FILE"
	else
		printf 'op\nop.sig\n'
	fi
	exit 0
fi
archive=""
dest=""
requested=()
while [ "$#" -gt 0 ]; do
	case "$1" in
	-qq|-q) shift ;;
	-d)
		[ "$#" -ge 2 ] || exit 2
		dest=$2
		shift 2
		;;
	-*) exit 2 ;;
	*)
		if [ -z "$archive" ]; then
			archive=$1
		else
			requested+=("$1")
		fi
		shift
		;;
	esac
done
[ -n "$archive" ] && [ -f "$archive" ] && [ -n "$dest" ] || exit 1
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'unzip-extract %s\n' "${requested[*]}" >>"$MOCK_INSTALL_LOG"
[ "${MOCK_UNZIP_EXTRACT_FAIL:-0}" = 1 ] && exit 1
mkdir -p "$dest"
for name in "${requested[@]}"; do
	source="$MOCK_ZIP_DIR/$name"
	[ -f "$source" ] || exit 1
	cp -p "$source" "$dest/$name"
done
MOCK
chmod +x "$INSTALL_MOCK_BIN"/*
cat >"$INSTALL_ZIP_DIR/op" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
printf '%s\n' "${MOCK_INSTALLED_OP_VERSION:-2.43.0}"
MOCK
chmod 0755 "$INSTALL_ZIP_DIR/op"
printf 'mock op signature\n' >"$INSTALL_ZIP_DIR/op.sig"
printf 'op\nop.sig\n' >"$WORK/install-entries-ok"
printf 'op\nop.sig\nextra\n' >"$WORK/install-entries-extra"
printf 'op\n' >"$WORK/install-entries-missing-sig"
OP_SHA256_ARM64=daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e
OP_SHA256_AMD64=6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e
run_install_op() {
	local arch=$1 sha=$2 output_dir=$3
	shift 3
	: >"$WORK/install.log"
	set +e
	OUTPUT=$(env PATH="$INSTALL_MOCK_BIN:$PATH" HOME="$WORK/home" \
		TMPDIR="$WORK/tmp" RUNNER_TEMP="$WORK/tmp" \
		MOCK_INSTALL_LOG="$WORK/install.log" MOCK_ZIP_DIR="$INSTALL_ZIP_DIR" \
		MOCK_UNAME_M="$arch" MOCK_SHA256="$sha" \
		MOCK_ZIP_LIST_FILE="$WORK/install-entries-ok" "$@" \
		bash "$INSTALL_OP" --bin-dir "$output_dir" 2>&1)
	STATUS=$?
	set -e
}
assert_install_log_order() {
	local first=$1 second=$2 label=$3 first_line second_line
	first_line=$(grep -nF -- "$first" "$WORK/install.log" | head -n 1 | cut -d: -f1)
	second_line=$(grep -nF -- "$second" "$WORK/install.log" | head -n 1 | cut -d: -f1)
	[ -n "$first_line" ] && [ -n "$second_line" ] && [ "$first_line" -lt "$second_line" ] ||
		fail "$label ($first must precede $second in install.log)"
}

run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-arm64"
assert_status 0 "install-op installs pinned arm64 1Password CLI"
assert_contains "$OUTPUT" 'Installed pinned 1Password CLI 2.43.0 (arm64)' "install-op arm64 output"
[ -x "$WORK/op-arm64/op" ] && [ -f "$WORK/op-arm64/op.sig" ] ||
	fail "install-op did not install executable op and op.sig"
[ "$(cd "$WORK/op-arm64" && ls -A | sort | tr '\n' ' ')" = 'op op.sig ' ] ||
	fail "install-op installed entries other than op and op.sig"
assert_file_contains "$WORK/install.log" \
	'curl https://cache.agilebits.com/dist/1P/op2/pkg/v2.43.0/op_darwin_arm64_v2.43.0.zip' \
	"install-op arm64 verified URL"
assert_file_contains "$WORK/install.log" 'unzip-extract op op.sig' "install-op extracts only op and op.sig"
assert_install_log_order checksum unzip-list "install-op verifies checksum before listing"
assert_install_log_order checksum unzip-extract "install-op verifies checksum before extraction"

run_install_op x86_64 "$OP_SHA256_AMD64" "$WORK/op-amd64"
assert_status 0 "install-op installs pinned amd64 1Password CLI"
assert_contains "$OUTPUT" 'Installed pinned 1Password CLI 2.43.0 (amd64)' "install-op amd64 output"
[ -x "$WORK/op-amd64/op" ] && [ -f "$WORK/op-amd64/op.sig" ] ||
	fail "install-op amd64 did not install executable op and op.sig"
assert_file_contains "$WORK/install.log" \
	'curl https://cache.agilebits.com/dist/1P/op2/pkg/v2.43.0/op_darwin_amd64_v2.43.0.zip' \
	"install-op amd64 verified URL"

run_install_op arm64 0000000000000000000000000000000000000000000000000000000000000000 "$WORK/op-bad-sha"
assert_status 1 "install-op rejects checksum mismatch"
assert_contains "$OUTPUT" 'SHA-256 verification failed' "install-op checksum mismatch message"
[ ! -e "$WORK/op-bad-sha/op" ] && [ ! -e "$WORK/op-bad-sha/op.sig" ] ||
	fail "install-op left binaries after checksum failure"
assert_file_not_contains "$WORK/install.log" 'unzip' "install-op must not extract after checksum mismatch"

run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-curl-fail" MOCK_CURL_FAIL=1
assert_status 1 "install-op rejects download failure"
assert_contains "$OUTPUT" 'could not download pinned 1Password CLI' "install-op download failure message"
[ ! -e "$WORK/op-curl-fail/op" ] || fail "install-op left binaries after download failure"

run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-extra-entry" \
	MOCK_ZIP_LIST_FILE="$WORK/install-entries-extra"
assert_status 1 "install-op rejects unexpected archive entry"
assert_contains "$OUTPUT" 'unexpected entry: extra' "install-op unexpected entry message"
[ ! -e "$WORK/op-extra-entry/op" ] || fail "install-op installed from archive with unexpected entry"
assert_file_not_contains "$WORK/install.log" 'unzip-extract' "install-op must not extract archive with unexpected entry"

run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-missing-sig" \
	MOCK_ZIP_LIST_FILE="$WORK/install-entries-missing-sig"
assert_status 1 "install-op rejects archive missing op.sig"
assert_contains "$OUTPUT" 'archive must contain exactly op and op.sig' "install-op missing op.sig message"
[ ! -e "$WORK/op-missing-sig/op" ] || fail "install-op installed from incomplete archive"

run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-wrong-version" MOCK_INSTALLED_OP_VERSION=2.42.0
assert_status 1 "install-op rejects wrong op version"
assert_contains "$OUTPUT" "reported '2.42.0', expected '2.43.0'" "install-op wrong version message"
[ ! -e "$WORK/op-wrong-version/op" ] || fail "install-op installed wrong version"

run_install_op riscv64 "$OP_SHA256_ARM64" "$WORK/op-bad-arch"
assert_status 1 "install-op rejects unsupported architecture"
assert_contains "$OUTPUT" 'unsupported host architecture: riscv64' "install-op unsupported arch message"
assert_file_not_contains "$WORK/install.log" 'curl' "install-op must not download on unsupported arch"
pass "install-op verifies pinned 1Password 2.43.0 checksum before extraction, only op/op.sig, and version"

# Unsigned build verification (no signing calls or credentials).
token_canary='OP-TOKEN-CANARY-not-a-real-token'
unsigned_repo="$WORK/unsigned-repo"
unsigned_sha=$(make_fixture_repo "$unsigned_repo")
reset_mock_state
set +e
OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
	MOCK_SDK_PATH="$WORK/sdk" MOCK_SECURITY_LOG="$WORK/security.log" \
	MOCK_CODESIGN_LOG="$WORK/codesign.log" MOCK_LEPTOSKIT_LOG="$WORK/leptoskit.log" \
	MOCK_SECRET_LEAK_FILE="$WORK/secret-leak.log" \
	OP_SERVICE_ACCOUNT_TOKEN="$token_canary" \
	bash "$ROOT/scripts/store/ios/build.sh" \
	--mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha" 2>&1)
STATUS=$?
set -e
assert_status 0 "unsigned manual dry run"
assert_contains "$OUTPUT" 'Verified unsigned iOS release candidate' "unsigned success message"
assert_not_contains "$OUTPUT" "$token_canary" "unsigned output hides token"
assert_file_contains "$WORK/leptoskit.log" '--unsigned' "unsigned build uses --unsigned"
assert_file_contains "$WORK/leptoskit.log" '--without-widgets' "unsigned build leaves the widget out"
assert_file_contains "$WORK/leptoskit.log" 'IPHONEOS_DEPLOYMENT_TARGET=17.0' "unsigned build preserves deployment target"
assert_file_contains "$WORK/leptoskit.log" 'OP_SERVICE_ACCOUNT_TOKEN=' "unsigned build records token absence"
assert_file_not_contains "$WORK/leptoskit.log" 'OP_SERVICE_ACCOUNT_TOKEN=present' "unsigned build subprocess has no token"
assert_file_not_contains "$WORK/leptoskit.log" '--export-method' "unsigned build does not export signed IPA"
[ ! -e "$WORK/security.log" ] || fail "unsigned build must not touch security"
[ ! -e "$WORK/codesign.log" ] || fail "unsigned build must not run codesign"
[ ! -e "$unsigned_repo/.leptoskit/release/ios" ] || fail "unsigned build must not create release artifacts"
[ ! -e "$WORK/secret-leak.log" ] || fail "unsigned build leaked signing environment"
pass "unsigned manual dry run builds with --unsigned and no signing credentials"

# Signed and unsigned entries reject newline/multiline inputs before output.
reset_mock_state
run_newline_build_rejection() {
	local label=$1
	shift
	set +e
	OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_LEPTOSKIT_LOG="$WORK/leptoskit.log" \
		bash "$ROOT/scripts/store/ios/build.sh" "$@" 2>&1)
	STATUS=$?
	set -e
	assert_status 1 "build.sh multiline rejection: $label"
	assert_contains "$OUTPUT" 'must be a single line' "build.sh multiline message: $label"
	[ ! -e "$WORK/leptoskit.log" ] || fail "multiline input reached build subprocess: $label"
}
run_newline_build_rejection "commit" \
	--mode unsigned --repo "$unsigned_repo" --commit "${unsigned_sha}"$'\nextra'
run_newline_build_rejection "release tag" \
	--mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha" --release-tag $'v0.1.0\nextra'
run_build_rejection() {
	local label=$1 expected=$2
	shift 2
	set +e
	OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_LEPTOSKIT_LOG="$WORK/leptoskit.log" \
		bash "$ROOT/scripts/store/ios/build.sh" "$@" 2>&1)
	STATUS=$?
	set -e
	assert_status 1 "$label"
	assert_contains "$OUTPUT" "$expected" "$label message"
	[ ! -e "$WORK/leptoskit.log" ] || fail "$label reached build subprocess"
}

reset_mock_state
cp "$unsigned_repo/build.json" "$WORK/build.json.saved"
printf '{"build": 7}\nextra\n' >"$unsigned_repo/build.json"
run_build_rejection "build.sh rejects multiline build.json" 'build.json' \
	--mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha"
printf '{"build": 0}\n' >"$unsigned_repo/build.json"
run_build_rejection "build.sh rejects zero build.json" 'build.json' \
	--mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha"
cp "$WORK/build.json.saved" "$unsigned_repo/build.json"
cp "$unsigned_repo/Cargo.toml" "$WORK/Cargo.toml.saved"
sed 's/version = "0.1.0"/version = "0.2.0"/' "$unsigned_repo/Cargo.toml" >"$unsigned_repo/Cargo.toml.tmp"
mv "$unsigned_repo/Cargo.toml.tmp" "$unsigned_repo/Cargo.toml"
run_build_rejection "build.sh rejects workspace version mismatch" \
	'app.version must match Cargo.toml workspace.package.version' \
	--mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha"
cp "$WORK/Cargo.toml.saved" "$unsigned_repo/Cargo.toml"
pass "build.sh rejects newline/multiline inputs, bad build.json and workspace mismatch before build"

# Signed build verification happy path and cleanup.
profile_file="$WORK/profile.mobileprovision"
write_profile "$profile_file"
profile_uuid=11111111-2222-3333-4444-555555555555
profile_b64=$(openssl base64 -A -in "$profile_file")
p12_b64=$(printf 'mock-p12-bytes' | openssl base64 -A)
p12_password='P12-PASSWORD-CANARY-6f1f'
signed_repo="$WORK/signed-repo"
signed_sha=$(make_fixture_repo "$signed_repo" 0.1.0 42)
reset_mock_state

run_signed_build() {
	local repo=$1 sha=$2
	shift 2
	set +e
	OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_SECURITY_STATE="$WORK/state" \
		MOCK_SECURITY_LOG="$WORK/security.log" MOCK_CODESIGN_LOG="$WORK/codesign.log" \
		MOCK_LEPTOSKIT_LOG="$WORK/leptoskit.log" MOCK_SECRET_LEAK_FILE="$WORK/secret-leak.log" \
		MOCK_PROFILE_FILE="$profile_file" MOCK_TEAM_ID=ABCDE12345 \
		MOCK_EXPECTED_P12_PASSWORD="$p12_password" \
		OP_SERVICE_ACCOUNT_TOKEN="$token_canary" APPLE_TEAM_ID=ABCDE12345 \
		IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64="$p12_b64" \
		IOS_DISTRIBUTION_CERTIFICATE_PASSWORD="$p12_password" \
		IOS_APP_STORE_PROVISIONING_PROFILE_BASE64="$profile_b64" "$@" \
		bash "$ROOT/scripts/store/ios/build.sh" \
		--mode signed --repo "$repo" --commit "$sha" \
		--release-tag v0.1.0 2>&1)
	STATUS=$?
	set -e
}
assert_signed_cleanup() {
	[ ! -e "$WORK/home/Library/MobileDevice/Provisioning Profiles/$profile_uuid.mobileprovision" ] ||
		fail "signed build left temporary provisioning profile"
	[ "$(cat "$WORK/state/keychains")" = "$WORK/home/Library/Keychains/login.keychain-db" ] ||
		fail "signed build did not restore keychain search list"
	[ "$(cat "$WORK/state/default-keychain")" = "$WORK/home/Library/Keychains/login.keychain-db" ] ||
		fail "signed build did not restore default keychain"
	if find "$WORK/tmp" -name 'quant-ios-signing.*' | grep -q .; then
		fail "signed build left temporary signing directory"
	fi
}

run_signed_build "$signed_repo" "$signed_sha"
assert_status 0 "signed IPA build verification"
assert_contains "$OUTPUT" 'Verified signed iOS IPA' "signed success output"
assert_contains "$OUTPUT" 'IPA SHA-256' "signed output records IPA hash"
for secret in "$token_canary" "$p12_password" "$p12_b64" "$profile_b64"; do
	assert_not_contains "$OUTPUT" "$secret" "signed output hides credentials"
done
assert_file_not_contains "$WORK/leptoskit.log" '--unsigned' "signed build is signed"
assert_file_contains "$WORK/leptoskit.log" 'OP_SERVICE_ACCOUNT_TOKEN=' "signed build records token absence"
assert_file_not_contains "$WORK/leptoskit.log" 'OP_SERVICE_ACCOUNT_TOKEN=present' "signed build subprocess has no token"
assert_file_contains "$WORK/leptoskit.log" '--export-method app-store-connect' "signed build exports App Store IPA"
assert_file_contains "$WORK/leptoskit.log" '--without-widgets' "signed build leaves the widget out"
assert_file_contains "$WORK/leptoskit.log" 'LEPTOSKIT_IOS_SIGNING_STYLE=manual' "signed build uses manual signing"
assert_file_contains "$WORK/leptoskit.log" 'LEPTOSKIT_IOS_TEAM_ID=ABCDE12345' "signed build injects team"
assert_file_contains "$WORK/leptoskit.log" 'LEPTOSKIT_IOS_CODE_SIGN_IDENTITY=0123456789ABCDEF0123456789ABCDEF01234567' "signed build injects ephemeral identity"
assert_file_contains "$WORK/leptoskit.log" "LEPTOSKIT_IOS_PROVISIONING_PROFILE=$profile_uuid" "signed build injects profile UUID"
assert_file_contains "$WORK/leptoskit.log" 'IPHONEOS_DEPLOYMENT_TARGET=17.0' "signed build preserves deployment target"
[ ! -e "$WORK/secret-leak.log" ] || fail "signed build leaked credentials to leptoskit"
[ ! -e "$signed_repo/.leptoskit/release/ios" ] || fail "signed build did not clean release artifacts"
assert_signed_cleanup
assert_file_contains "$WORK/security.log" 'delete-keychain' "signed cleanup deletes ephemeral keychain"
assert_file_contains "$WORK/codesign.log" '--verify' "signed verification uses codesign --verify"
pass "signed IPA build verifies, hides credentials and cleans ephemeral state"

# Pre-existing provisioning profile is restored, and failures still clean up.
reset_mock_state
profile_target="$WORK/home/Library/MobileDevice/Provisioning Profiles/$profile_uuid.mobileprovision"
mkdir -p "$(dirname "$profile_target")"
printf 'PREEXISTING-PROFILE\n' >"$profile_target"
run_signed_build "$signed_repo" "$signed_sha"
assert_status 0 "signed build with pre-existing profile"
[ "$(cat "$profile_target")" = 'PREEXISTING-PROFILE' ] || fail "pre-existing provisioning profile was not restored"

reset_mock_state
run_signed_build "$signed_repo" "$signed_sha" MOCK_LEPTOSKIT_FAIL=1
assert_status 1 "signed build failure is rejected"
assert_contains "$OUTPUT" 'signed iOS release build failed' "signed failure message"
assert_not_contains "$OUTPUT" 'RAW-BUILD-OUTPUT-CANARY' "signed failure hides raw build output"
assert_not_contains "$OUTPUT" "$token_canary" "signed failure hides provider token"
assert_file_contains "$WORK/security.log" 'delete-keychain' "failed signed build deletes ephemeral keychain"
assert_signed_cleanup

reset_mock_state
set +e
OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
	MOCK_SDK_PATH="$WORK/sdk" MOCK_SECURITY_STATE="$WORK/state" \
	MOCK_SECURITY_LOG="$WORK/security.log" MOCK_PROFILE_FILE="$profile_file" \
	APPLE_TEAM_ID=ABCDE12345 IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64="$p12_b64" \
	IOS_APP_STORE_PROVISIONING_PROFILE_BASE64="$profile_b64" \
	bash "$ROOT/scripts/store/ios/build.sh" \
	--mode signed --repo "$signed_repo" --commit "$signed_sha" \
	--release-tag v0.1.0 2>&1)
STATUS=$?
set -e
assert_status 1 "signed build rejects missing MonoSecret field"
[ ! -e "$WORK/security.log" ] || fail "missing credential failed after touching keychain"

# Workspace/build mismatches fail before any secret-backed workflow step or keychain.
reset_mock_state
cp "$signed_repo/Cargo.toml" "$WORK/signed-Cargo.toml.saved"
sed 's/version = "0.1.0"/version = "0.2.0"/' "$signed_repo/Cargo.toml" >"$signed_repo/Cargo.toml.tmp"
mv "$signed_repo/Cargo.toml.tmp" "$signed_repo/Cargo.toml"
run_signed_build "$signed_repo" "$signed_sha"
assert_status 1 "signed build rejects workspace version mismatch"
assert_contains "$OUTPUT" 'app.version must match Cargo.toml workspace.package.version' "signed workspace mismatch message"
[ ! -e "$WORK/security.log" ] || fail "workspace mismatch touched keychain"
[ ! -e "$WORK/leptoskit.log" ] || fail "workspace mismatch reached signed build"
cp "$WORK/signed-Cargo.toml.saved" "$signed_repo/Cargo.toml"
reset_mock_state
run_signed_build "$signed_repo" "$signed_sha" BUILD_NUMBER=41
assert_status 1 "signed build rejects mismatched checked-in build env"
assert_contains "$OUTPUT" 'does not match build.json build 42' "signed build env mismatch message"
[ ! -e "$WORK/security.log" ] || fail "build mismatch touched keychain"
[ ! -e "$WORK/leptoskit.log" ] || fail "build mismatch reached signed build"
pass "signed cleanup restores pre-existing profiles and handles mismatches before secrets"

# verify.sh negative checks on signed archive/IPA fixtures.
verify_repo="$WORK/verify-repo"
verify_sha=$(make_fixture_repo "$verify_repo" 0.1.0 42)
reset_mock_state
populate_signed_fixture() {
	local repo=$1 profile=$2
	rm -rf "$repo/.leptoskit"
	(
		cd "$repo"
		env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
			MOCK_PROFILE_FILE="$profile" LEPTOSKIT_IOS_TEAM_ID=ABCDE12345 \
			leptoskit --app-target ios build --release \
			--export-method app-store-connect --build-number 42
	) >/dev/null
}
run_verify_signed() {
	local repo=$1 profile=$2
	shift 2
	set +e
	OUTPUT=$(env PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_TEAM_ID=ABCDE12345 MOCK_PROFILE_FILE="$profile" "$@" \
		bash "$ROOT/scripts/store/ios/verify.sh" \
		--mode signed --repo "$repo" --generated "$repo/.leptoskit/ios" \
		--archive "$repo/.leptoskit/release/ios/App.xcarchive" \
		--ipa "$repo/.leptoskit/release/ios/quant-0.1.0.ipa" \
		--profile "$profile" --team-id ABCDE12345 --commit "$verify_sha" \
		--version 0.1.0 2>&1)
	STATUS=$?
	set -e
}
populate_signed_fixture "$verify_repo" "$profile_file"
run_verify_signed "$verify_repo" "$profile_file"
assert_status 0 "verify.sh accepts valid signed archive and IPA"

populate_signed_fixture "$verify_repo" "$profile_file"
cp "$verify_repo/build.json" "$WORK/verify-build.json.saved"
printf '{"build": 43}\n' >"$verify_repo/build.json"
run_verify_signed "$verify_repo" "$profile_file"
assert_status 1 "verify.sh rejects build number mismatch"
assert_contains "$OUTPUT" 'CFBundleVersion is unexpected' "verify.sh build mismatch message"
cp "$WORK/verify-build.json.saved" "$verify_repo/build.json"

populate_signed_fixture "$verify_repo" "$profile_file"
sed 's/IPHONEOS_DEPLOYMENT_TARGET = 17.0/IPHONEOS_DEPLOYMENT_TARGET = 16.4/' \
	"$verify_repo/.leptoskit/ios/Host.xcodeproj/project.pbxproj" >"$verify_repo/project.tmp"
mv "$verify_repo/project.tmp" "$verify_repo/.leptoskit/ios/Host.xcodeproj/project.pbxproj"
run_verify_signed "$verify_repo" "$profile_file"
assert_status 1 "verify.sh rejects changed deployment target"

populate_signed_fixture "$verify_repo" "$profile_file"
printf 'Payload/App.app/AuthKey.p8\n' >>"$verify_repo/.leptoskit/release/ios/quant-0.1.0.ipa.entries"
run_verify_signed "$verify_repo" "$profile_file"
assert_status 1 "verify.sh rejects credential file in IPA"

populate_signed_fixture "$verify_repo" "$profile_file"
printf 'Payload/App.app/../../evil\n' >>"$verify_repo/.leptoskit/release/ios/quant-0.1.0.ipa.entries"
run_verify_signed "$verify_repo" "$profile_file"
assert_status 1 "verify.sh rejects IPA path traversal"

development_profile="$WORK/development.mobileprovision"
write_profile "$development_profile" 22222222-3333-4444-5555-666666666666 ABCDE12345 true
populate_signed_fixture "$verify_repo" "$development_profile"
run_verify_signed "$verify_repo" "$development_profile"
assert_status 1 "verify.sh rejects development provisioning profile"

for bad in \
	'MOCK_CODESIGN_VERIFY_FAIL=1|failed codesign verification' \
	'MOCK_AUTHORITY=Apple Development: Quant Test (ABCDE12345)|non-distribution signing authority' \
	'MOCK_EXTRA_ENTITLEMENT=1|unexpected signed entitlement' \
	'MOCK_ADHOC=1|ad-hoc signature'; do
	IFS='|' read -r envs label <<<"$bad"
	populate_signed_fixture "$verify_repo" "$profile_file"
	run_verify_signed "$verify_repo" "$profile_file" "$envs"
	assert_status 1 "verify.sh rejects $label"
done
pass "verify.sh inspects generated project, archive, profile, signature and IPA boundaries"

# Exercise the real plan validator, signed cleanup trap and protected handoff.
# No command below can reach GitHub, 1Password or Apple.
(
	reset_mock_state
	rm -f "$profile_target"
	cp "$ROOT/scripts/release-plan.sh" "$signed_repo/scripts/"
	cd "$signed_repo"
	export PATH="$MOCK_BIN:$PATH" GITHUB_OUTPUT="$WORK/review.out" RUNNER_TEMP="$WORK/tmp"
	export GITHUB_SHA="$signed_sha" GITHUB_EVENT_NAME=push GITHUB_REPOSITORY=leptoskit/whelmo
	export GITHUB_REF=refs/heads/main GITHUB_RUN_ID=77 GITHUB_RUN_ATTEMPT=1
	export GITHUB_WORKFLOW_REF=leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main
	export RELEASE_TAG=v0.1.0 BUILD_NUMBER=42 LEPTOSKIT_VERSION=9.8.7
	export RUNNER_ENVIRONMENT=self-hosted IOS_REVIEW_TEAM_ID=ABCDE12345
	export IOS_REVIEW_DECLARATIONS="confirmed:ios:6848247378:com.whelmo.app:ABCDE12345:v0.1.0:42:$signed_sha:77"
	mkdir -m 700 "$WORK/volume"
	IOS_REVIEW_VOLUME=$(cd "$WORK/volume" && pwd -P)
	export IOS_REVIEW_VOLUME
	slot="$IOS_REVIEW_VOLUME/build-42"
	export REVIEW_LOG="$WORK/review.log"
	unset OP_SERVICE_ACCOUNT_TOKEN GH_TOKEN LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID LEPTOSKIT_PUBLISH_APPLE_KEY_ID LEPTOSKIT_PUBLISH_APPLE_KEY
	cat >"$MOCK_BIN/stat" <<'MOCK'
#!/usr/bin/env bash
[[ $3 == "$IOS_REVIEW_VOLUME/.." ]] && echo "1 755 $EUID" || echo "${MOCK_DEVICE:-2} 700 $EUID"
MOCK
	cat >"$MOCK_BIN/gh" <<'MOCK'
#!/usr/bin/env bash
[[ $* == "api repos/leptoskit/whelmo/actions/runs/77/jobs?filter=all&per_page=100 --paginate" ]] || exit 1
echo '{"jobs":[{"run_attempt":2,"steps":[]}]}'
echo '{"jobs":[{"run_attempt":1,"steps":[{"name":"Preflight retained iOS IPA","conclusion":"success"},{"name":"Submit verified iOS IPA for review","conclusion":"failure"}]}]}'
MOCK
	cat >"$MOCK_BIN/monosecret" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ $OP_SERVICE_ACCOUNT_TOKEN == provider-canary &&
	$* == "run --file scripts/store/ios/monosecret.toml --profile submission --scope submission --reason "* ]]
echo scope >>"$REVIEW_LOG"
while [[ $1 != -- ]]; do shift; done
shift
unset OP_SERVICE_ACCOUNT_TOKEN
unset LEPTOSKIT_APP_TARGET
export LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID=mock-issuer LEPTOSKIT_PUBLISH_APPLE_KEY_ID=mock-id
if [[ ${MOCK_MISSING_KEY:-} != true ]]; then export LEPTOSKIT_PUBLISH_APPLE_KEY=private-canary; fi
exec "$@"
MOCK
	cat >"$MOCK_BIN/lk" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${OP_SERVICE_ACCOUNT_TOKEN:-} && -z ${APPLE_TEAM_ID:-} && -z ${IOS_DISTRIBUTION_CERTIFICATE_PASSWORD:-} ]]
case "$1" in
--version) echo "leptoskit ${MOCK_PIN:-9.8.7}"; exit ;;
release)
	[[ $# == 8 && $2 == plan && $3 == --input && $5 == --request-sha256 && $6 == "$STORE_REQUEST_SHA256" &&
		$7 == --merged-commit && $8 == "$GITHUB_SHA" && -z ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} ]]
	jq --arg route "${MOCK_ROUTE:-store}" '.candidate.commit=env.GITHUB_SHA | . + {release_id:"fixture", reasons:[], $route}' "$4"
	exit ;;
esac
# --platform selects the Apple destination, not the app configuration.
grep -Fxq 'default_target = "desktop"' leptoskit.toml
[[ $1 == --app-target && $2 == ios ]] || { echo 'expected explicit iOS app target' >&2; exit 1; }
shift 2
slot="$IOS_REVIEW_VOLUME/build-42"
sha=$(shasum -a 256 <"$slot/verified.ipa" | awk '{print $1}')
[[ ${*:1:18} == "publish apple --platform ios --artifact $slot/verified.ipa --sha256 $sha --team-id ABCDE12345 --app-id 6848247378 --bundle-id com.whelmo.app --marketing-version 0.1.0 --build-number 42" ]]
shift 18
if [[ $* == --preflight ]]; then
	[[ -z ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_KEY_ID:-} ]]
	echo "preflight $sha" >>"$REVIEW_LOG"
	[[ ${MOCK_PREFLIGHT_FAIL:-} != true ]]
else
	[[ $LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID == mock-issuer && $LEPTOSKIT_PUBLISH_APPLE_KEY_ID == mock-id &&
		$LEPTOSKIT_PUBLISH_APPLE_KEY == private-canary && -d $slot/attempted ]]
	case "$*" in
	'--submit --declarations-confirmed') echo "upload $sha" >>"$REVIEW_LOG" ;;
	'--submit --declarations-confirmed --resume') echo "resume $sha" >>"$REVIEW_LOG" ;;
	*) exit 1 ;;
	esac
	echo "$LEPTOSKIT_PUBLISH_APPLE_KEY" >&2
	[[ ${MOCK_AMBIGUOUS:-} != true ]]
fi
MOCK
	chmod +x "$MOCK_BIN"/{stat,gh,monosecret,lk}
	git update-ref refs/tags/v0.1.0 HEAD
	jq -n --arg tree "$(git rev-parse 'HEAD^{tree}')" '
		{app_id:"com.whelmo.app",target:"ios",platform:"ios",distribution:"app-store",intent:"bootstrap",
			candidate:{commit:("tree:"+$tree),version:"0.1.0",build:42},shipped:null}' >"$WORK/request"
	STORE_REQUEST_SHA256=$(shasum -a 256 <"$WORK/request" | awk '{print $1}')
	IOS_REVIEW_LK_SHA256=$(shasum -a 256 <"$MOCK_BIN/lk" | awk '{print $1}')
	export STORE_REQUEST_SHA256 IOS_REVIEW_LK_SHA256
	pins="lk:$IOS_REVIEW_LK_SHA256:request:$STORE_REQUEST_SHA256"
	IOS_REVIEW_DECLARATIONS+=":$pins"
	archive_request() {
		local archive="$IOS_REVIEW_VOLUME/requests/app-store/$STORE_REQUEST_SHA256"
		mkdir -p "$archive"
		cp "$WORK/request" "$archive/request.json"
	}
	archive_request
	review() {
		# Each route simulates a new isolated runner with the same durable volume.
		if [[ $1 == route ]]; then rm -rf "$WORK/tmp"/quant-ios-review-*; fi
		: >"$GITHUB_OUTPUT"
		bash "$IOS_DIR/review.sh" "$@"
	}
	reject_review() {
		if review "$1" >"$WORK/rejected" 2>&1; then fail "unexpected review success: $*"; fi
		[[ ! -s $GITHUB_OUTPUT ]] || fail "failure produced a successful output: $*"
		assert_file_not_contains "$WORK/rejected" canary 'review failure leaked credentials'
	}
	WHELMO_RELEASE_PLAN=false review route
	[[ $(cat "$GITHUB_OUTPUT") == sign=true ]] || fail 'default must only sign'
	# Approval is fixed before the final commit and GitHub run are known.
	# The only digest inputs after merge come from the workflow's own outputs.
	for scenario in success ambiguous; do
		(
			export IOS_REVIEW_MODE=auto WHELMO_RELEASE_PLAN=true
			approved_tree=$(git write-tree)
			approved="confirmed:ios:6848247378:com.whelmo.app:ABCDE12345:v0.1.0:42:tree:$approved_tree:$pins"
			export IOS_REVIEW_DECLARATIONS="$approved"
			mkdir -m 700 "$WORK/$scenario"
			IOS_REVIEW_VOLUME=$(cd "$WORK/$scenario" && pwd -P)
			slot="$IOS_REVIEW_VOLUME/build-42"
			archive_request
			REVIEW_LOG="$WORK/$scenario.log"
			STORE_REQUEST_SHA256='' reject_review route 'no implicit bootstrap'
			IOS_REVIEW_LK_SHA256='' reject_review route 'missing CLI digest'
			IOS_REVIEW_DECLARATIONS="${approved/$approved_tree/$signed_sha}" reject_review route 'commit cannot stand in for tree'
			IOS_REVIEW_DECLARATIONS="${approved/$approved_tree/0000000000000000000000000000000000000000}" reject_review route 'different tree'
			IOS_REVIEW_DECLARATIONS="${approved/ios:/macos:}" reject_review route 'wrong platform'
			IOS_REVIEW_DECLARATIONS="${approved/6848247378/123}" reject_review route 'wrong Apple record'
			IOS_REVIEW_DECLARATIONS="${approved/com.whelmo.app/com.whelmo.other}" reject_review route 'wrong bundle'
			IOS_REVIEW_DECLARATIONS="${approved/ABCDE12345/AAAAA11111}" reject_review route 'wrong team'
			IOS_REVIEW_DECLARATIONS="${approved/v0.1.0/v0.1.1}" reject_review route 'wrong version'
			IOS_REVIEW_DECLARATIONS="${approved/:42:/:41:}" reject_review route 'wrong shared build'
			MOCK_ROUTE=reject reject_review route 'tree approval cannot bypass the planner'
			[[ ! -e $slot && ! -e $REVIEW_LOG ]] || fail 'rejected review reached custody or credentials'
			review route
			[[ $(cat "$GITHUB_OUTPUT") == $'sign=true\nreview=true' ]] || fail 'preapproved tree must sign'
			: >"$GITHUB_OUTPUT"
			run_signed_build "$signed_repo" "$signed_sha" IOS_REVIEW_RETAIN=true
			assert_status 0 'preapproved signing and capture'
			assert_signed_cleanup
			sha=$(sed -n 's/^digest=//p' "$GITHUB_OUTPUT")
			[[ $sha == "$(shasum -a 256 <"$slot/verified.ipa" | awk '{print $1}')" &&
				! -e $signed_repo/.leptoskit/release/ios ]] || fail 'exact signed bytes did not survive cleanup'
			printf '%s\n%s\n' "${approved#confirmed:}:$signed_sha:77" "$sha" |
				cmp -s - "$slot/receipt" || fail 'receipt must bind tree, final SHA, run and signing digest'
			MOCK_ROUTE=ota IOS_REVIEW_SHA256="$sha" reject_review preflight 'stale route before review'
			IOS_REVIEW_SHA256="$sha" review preflight
			[[ $(cat "$GITHUB_OUTPUT") == "digest=$sha" ]] || fail 'unbound preflight digest'
			if [[ $scenario == success ]]; then
				IOS_REVIEW_SHA256="$sha" OP_SERVICE_ACCOUNT_TOKEN=provider-canary review submit
				[[ -d $slot/completed && $(grep -c "^upload $sha" "$REVIEW_LOG") == 1 ]] ||
					fail 'merge to submission did not complete once'
				GITHUB_RUN_ATTEMPT=2 reject_review route 'already completed auto delivery'
				pass 'preapproved release tree reaches submission without post-merge configuration'
				exit 0
			fi
			IOS_REVIEW_SHA256="$sha" OP_SERVICE_ACCOUNT_TOKEN=provider-canary MOCK_AMBIGUOUS=true reject_review submit 'uncertain auto upload'
			reject_review route 'first-attempt replay'
			export GITHUB_RUN_ATTEMPT=2 PREVIOUS_REVIEW=true PREVIOUS_SUBMISSION=true
			GITHUB_RUN_ID=78 reject_review route 'different publication of the same tree'
			IOS_REVIEW_SHA256=wrong reject_review route 'conflicting digest'
			mv "$slot/attempted" "$slot/attempted.saved"
			reject_review route 'missing upload marker after submission'
			mv "$slot/attempted.saved" "$slot/attempted"
			mv "$slot" "$slot.saved"
			reject_review route 'lost volume contents'
			ln -s "$slot.saved" "$slot"
			reject_review route 'linked slot'
			rm "$slot"
			mv "$slot.saved" "$slot"
			mv "$slot/receipt" "$slot/original"
			reject_review route 'missing receipt'
			sed '2s/.*/wrong/' "$slot/original" >"$slot/receipt"
			reject_review route 'changed receipt digest'
			sed "s/$signed_sha/other/" "$slot/original" >"$slot/receipt"
			reject_review route 'changed final commit'
			mv "$slot/original" "$slot/receipt"
			mv "$slot/verified.ipa" "$slot/original"
			echo altered >"$slot/verified.ipa"
			reject_review route 'changed bytes during automatic recovery'
			mv "$slot/original" "$slot/verified.ipa"
			review route
			[[ $(cat "$GITHUB_OUTPUT") == $'sign=false\nreview=true\ndigest='"$sha" ]] ||
				fail 'automatic recovery must skip signing and recover the original digest'
			IOS_REVIEW_SHA256="$sha" review preflight
			IOS_REVIEW_SHA256="$sha" OP_SERVICE_ACCOUNT_TOKEN=provider-canary review submit
			[[ $(grep -c "^upload $sha" "$REVIEW_LOG") == 1 && $(grep -c "^resume $sha" "$REVIEW_LOG") == 1 ]] ||
				fail 'automatic recovery must only resume the original upload'
			reject_review route 'auto resume completed'
			pass 'automatic recovery verifies immutable receipt, rejects conflicts and resumes without signing or uploading again'
		)
	done
	export IOS_REVIEW_MODE=submit WHELMO_RELEASE_PLAN=true
	for invalid in GITHUB_EVENT_NAME=workflow_dispatch GITHUB_REPOSITORY=fork/whelmo GITHUB_REF=refs/heads/other \
		GITHUB_SHA=other BUILD_NUMBER=41 RELEASE_TAG=v0.1.1 GITHUB_RUN_ID=78 WHELMO_RELEASE_PLAN=false \
		IOS_REVIEW_MODE=yes IOS_REVIEW_DECLARATIONS= IOS_REVIEW_DECLARATIONS=confirmed \
		RUNNER_ENVIRONMENT=github-hosted MOCK_DEVICE=1 MOCK_PIN=0.3.0 MOCK_ROUTE=ota MOCK_ROUTE=reject; do
		if env "$invalid" bash "$IOS_DIR/review.sh" route >"$WORK/rejected" 2>&1; then fail "accepted $invalid"; fi
	done
	[[ ! -e $REVIEW_LOG ]] || fail 'guard touched submission credentials'
	review route
	[[ $(cat "$GITHUB_OUTPUT") == $'sign=true\nreview=true' ]] || fail 'expected approved signing'
	: >"$GITHUB_OUTPUT"
	run_signed_build "$signed_repo" "$signed_sha" IOS_REVIEW_RETAIN=true
	assert_status 0 'signing with private custody'
	assert_signed_cleanup
	[[ ! -e $signed_repo/.leptoskit/release/ios && -s $slot/verified.ipa && -s $slot/receipt ]] ||
		fail 'custody must survive cleanup'
	[[ $(find "$slot" -type f | wc -l) -eq 2 ]] || fail 'unexpected signing material in custody'
	sha=$(shasum -a 256 <"$slot/verified.ipa" | awk '{print $1}')
	[[ $(cat "$GITHUB_OUTPUT") == "digest=$sha" ]] || fail 'wrong signing digest'
	reject_review route 'never sign again without a trusted digest'
	export IOS_REVIEW_SHA256="$sha" GITHUB_RUN_ATTEMPT=2
	review history
	[[ $(cat "$GITHUB_OUTPUT") == $'retained=true\nsubmission=true' ]] || fail 'missing prior delivery on paginated rerun'
	export PREVIOUS_REVIEW=true
	IOS_REVIEW_MODE=disabled reject_review route 'downgrade to signing'
	IOS_REVIEW_MODE=resume reject_review route 'premature resume'
	IOS_REVIEW_SHA256=other reject_review route 'incorrect digest'
	GITHUB_RUN_ID=78 IOS_REVIEW_DECLARATIONS="${IOS_REVIEW_DECLARATIONS/:77:/:78:}" reject_review route 'duplicate event with new run ID'
	mv "$slot" "$slot.saved"
	IOS_REVIEW_SHA256='' reject_review route 'missing custody after delivery'
	mv "$slot.saved" "$slot"
	review route
	assert_file_contains "$GITHUB_OUTPUT" sign=false 'existing custody must skip signing'
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary reject_review submit 'missing preflight'
	MOCK_PREFLIGHT_FAIL=true reject_review preflight 'failed preflight'
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary reject_review submit 'failed preflight cannot authorize submission'
	assert_file_not_contains "$REVIEW_LOG" scope 'preflight resolved credentials'
	review preflight
	[[ $(cat "$GITHUB_OUTPUT") == "digest=$sha" ]] || fail 'preflight digest'
	mv "$slot/verified.ipa" "$slot/original"
	echo tamper >"$slot/verified.ipa"
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary reject_review submit 'IPA changed after preflight'
	mv "$slot/original" "$slot/verified.ipa"
	assert_file_not_contains "$REVIEW_LOG" scope 'tampered IPA resolved credentials'
	reject_review submit 'missing provider token'
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary MOCK_MISSING_KEY=true reject_review submit 'incomplete credentials'
	[[ ! -e $slot/attempted ]] || fail 'credential failure claimed an upload'
	GITHUB_RUN_ATTEMPT=3 OP_SERVICE_ACCOUNT_TOKEN=provider-canary reject_review submit 'proof from another attempt'
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary MOCK_AMBIGUOUS=true reject_review submit 'uncertain upload'
	assert_file_contains "$REVIEW_LOG" "upload $sha" 'expected first upload'
	reject_review route 'ordinary rerun after ambiguous upload'
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary reject_review submit 'duplicate upload'
	export IOS_REVIEW_MODE=resume
	review route
	assert_file_contains "$GITHUB_OUTPUT" sign=false 'resume must skip signing'
	review preflight
	OP_SERVICE_ACCOUNT_TOKEN=provider-canary review submit
	reject_review route 'completed delivery'
	[[ $(grep -c "^upload $sha" "$REVIEW_LOG") == 1 && $(grep -c "^resume $sha" "$REVIEW_LOG") == 1 ]] ||
		fail 'expected one upload and one exact-byte resume'
	pass 'iOS target overrides desktop default in preflight, isolated submission and resume'
	pass 'protected review gates, private IPA custody, credential separation, duplicate rejection and resume'
)
printf 'all iOS store tests passed\n'
