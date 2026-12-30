#!/usr/bin/env bash
# Offline checks for the single iOS UI test retry. xcodebuild and xcrun are
# mocks, so this needs no Xcode, simulator or network.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/whelmo-ios-ui-startup.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
for tool in jq perl; do
	command -v "$tool" >/dev/null 2>&1 || fail "required tool is missing: $tool"
done

mkdir "$WORK/bin"
# Plays the outcome named on line N of $CASE/plan for call N.
cat >"$WORK/bin/xcodebuild" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "$1" = -resultBundlePath ] || exit 64
bundle=$2
shift 2
printf '%s\n' "$*" >>"$CASE/calls"
call=$(($(wc -l <"$CASE/calls")))
outcome=$(sed -n "${call}p" "$CASE/plan")
mkdir "$bundle"
echo "$call" >"$bundle/attempt"
echo "attempt $call"

runner="AppUITests-Runner ($((69722 + call))) encountered an error"
timeout="The test runner failed to initialize for UI testing. (Underlying Error: Timed out waiting for AX loaded notification)"
test_case() { printf '{"nodeType":"Test Case","name":"%s","result":"Failed"}' "$1"; }
record() { printf '{"testNodes":[{"nodeType":"UI test bundle","name":"AppUITests","children":[%s]}]}\n' "$1" >"$bundle/tests.json"; }
failed() { printf 'Testing failed:\n%s\n** TEST FAILED **\n\n' "$(printf '\t%s\n' "$@")"$'\n' >&2; }

record "$(test_case "$runner")"
case "$outcome" in
	pass) record '{"nodeType":"Test Case","name":"testA()","result":"Passed"}'; exit 0 ;;
	startup) failed "$runner ($timeout)" ;;
	# What -quiet prints for a failed assertion.
	assertion) record "$(test_case 'testA()')"; printf '** TEST FAILED **\n\n' >&2 ;;
	hidden-assertion) record "$(test_case 'testA()'),$(test_case "$runner")"; failed "$runner ($timeout)" ;;
	listed-assertion) failed "$runner ($timeout)" 'testA() failed: XCTAssertTrue failed' ;;
	repeated-summary) failed "$runner ($timeout)"; failed "$runner ($timeout)" ;;
	other-startup) failed "$runner (The test runner failed to initialize for UI testing. (Underlying Error: Timed out while enabling automation mode.))" ;;
	other-error) echo 'xcodebuild: error: The simulator stopped responding.' >&2; failed "$runner ($timeout)" ;;
	build) record ''; printf "App.swift:1:1: error: cannot find 'x' in scope\n** TEST FAILED **\n\n" >&2 ;;
	setup) failed "$runner ($timeout)"; exit 70 ;;
	unreadable-bundle) rm "$bundle/tests.json"; failed "$runner ($timeout)" ;;
	interrupted) kill -INT "$PPID"; failed "$runner ($timeout)" ;;
	*) echo "unexpected call $call" >&2; exit 99 ;;
esac
exit 65
MOCK
cat >"$WORK/bin/xcrun" <<'MOCK'
#!/usr/bin/env bash
[ "$#" -eq 6 ] && [ "$1 $2 $3 $4 $5" = "xcresulttool get test-results tests --path" ] || exit 64
exec cat "$6/tests.json"
MOCK
chmod +x "$WORK/bin/xcodebuild" "$WORK/bin/xcrun"

arguments=(-quiet -destination "id=A B" -derivedDataPath build test)

export CASE
# Plays $CASE/plan and sets $status and $calls.
run_case() {
	status=0
	# A background shell ignores INT, and Bash cannot undo that for its children.
	# shellcheck disable=SC2016
	PATH="$WORK/bin:$PATH" perl -e '$SIG{INT} = "DEFAULT"; exec @ARGV' \
		"$ROOT/scripts/run-ios-ui-tests.sh" "$CASE/results" "${arguments[@]}" \
		>"$CASE/output" 2>&1 || status=$?
	calls=$(($(wc -l <"$CASE/calls")))
}

# expect STATUS CALLS OUTCOME...: one outcome for each allowed attempt.
expect() {
	local want_status=$1 want_calls=$2 name attempt
	shift 2
	name="$*"
	CASE="$WORK/${name// /-then-}"
	mkdir "$CASE"
	printf '%s\n' "$@" >"$CASE/plan"
	run_case
	[ "$status" -eq "$want_status" ] || fail "$name: exit $status, expected $want_status"
	[ "$calls" -eq "$want_calls" ] || fail "$name: $calls attempts, expected $want_calls"
	[ "$(sort -u "$CASE/calls")" = "${arguments[*]}" ] || fail "$name: an attempt changed the xcodebuild arguments"
	for ((attempt = 1; attempt <= calls; attempt++)); do
		[ "$(cat "$CASE/results/attempt-$attempt.xcresult/attempt")" = "$attempt" ] ||
			fail "$name: attempt $attempt lost its result bundle"
		grep -qx "attempt $attempt" "$CASE/results/attempt-$attempt.log" || fail "$name: attempt $attempt lost its log"
	done
	[ "$(find "$CASE/results" -mindepth 1 -maxdepth 1 | wc -l)" -eq $((calls * 2)) ] || fail "$name: unexpected results"
	[ "$(cat "$CASE"/results/*.log)" = "$(grep -v '^::warning::' "$CASE/output" | grep -v '^cat: ')" ] ||
		fail "$name: the logs do not hold the complete output"
	printf 'ok - %s: exit %s after %s attempt(s)\n' "$name" "$status" "$calls"
}

expect 0 1 pass
expect 0 2 startup pass
expect 65 2 startup startup
expect 65 2 startup assertion
for outcome in assertion hidden-assertion listed-assertion repeated-summary other-startup other-error build unreadable-bundle; do
	expect 65 1 "$outcome"
done
expect 70 1 setup
expect 130 1 interrupted

# A directory in place of the log makes tee fail.
for outcome in pass startup; do
	CASE="$WORK/unsaved-$outcome"
	mkdir -p "$CASE/results/attempt-1.log"
	echo "$outcome" >"$CASE/plan"
	run_case
	[ "$status" -eq 1 ] && [ "$calls" -eq 1 ] || fail "unsaved $outcome: exit $status after $calls attempts"
	printf 'ok - unsaved %s output: exit 1 after 1 attempt\n' "$outcome"
done

# The upload skips a missing path, so it must name the directory the tests use.
workflow="$ROOT/.github/workflows/apps.yml"
# shellcheck disable=SC2016
grep -qF 'scripts/run-ios-ui-tests.sh "$RUNNER_TEMP/quant-ios-ui"' "$workflow" || fail "apps.yml does not run the script"
# shellcheck disable=SC2016
grep -qxF '          path: ${{ runner.temp }}/quant-ios-ui' "$workflow" || fail "apps.yml does not upload every attempt"
echo 'ok - apps.yml runs the script and uploads every attempt'
