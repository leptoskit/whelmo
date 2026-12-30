#!/usr/bin/env bash
# Run the iPhone UI tests with the given xcodebuild arguments. Repeat them once,
# and only when the test runner timed out waiting for the simulator's
# accessibility service before any test ran. RESULTS keeps a log and a result
# bundle for each attempt.
set -uo pipefail

if [ "$#" -lt 2 ]; then
	echo "Usage: scripts/run-ios-ui-tests.sh RESULTS XCODEBUILD_ARGUMENT..." >&2
	exit 2
fi

results=$1
shift
mkdir -p "$results" || exit 1

startup_timeout=$'Testing failed:\n\tAppUITests-Runner (PID) encountered an error (The test runner failed to initialize for UI testing. (Underlying Error: Timed out waiting for AX loaded notification))\n\n** TEST FAILED **'

# xcodebuild -quiet can hide a failed test, so a matching log does not prove
# that none ran. The result bundle must list the runner's error and nothing else.
only_startup_timed_out() {
	local log=$1 bundle=$2 summary
	if grep -Eq 'error:|Failing tests:' "$log"; then
		return 1
	fi
	summary=$(grep -A 3 '^Testing failed:$' "$log" | sed -E 's/^(.AppUITests-Runner )\([0-9]+\)/\1(PID)/')
	[ "$summary" = "$startup_timeout" ] || return 1
	xcrun xcresulttool get test-results tests --path "$bundle" | jq -e '
		[.. | objects | select(.nodeType == "Test Case") | .name] |
		length == 1 and (.[0] | test("^AppUITests-Runner \\([0-9]+\\) encountered an error$"))
	' >/dev/null
}

# Without this, Bash carries on when an interrupted xcodebuild exits normally.
trap 'exit 130' INT

for attempt in 1 2; do
	log="$results/attempt-$attempt.log"
	bundle="$results/attempt-$attempt.xcresult"
	xcodebuild -resultBundlePath "$bundle" "$@" 2>&1 | tee "$log"
	status=("${PIPESTATUS[@]}")
	if [ "${status[1]}" -ne 0 ]; then
		echo "Could not save the xcodebuild output to $log" >&2
		exit 1
	fi
	if [ "${status[0]}" -ne 65 ] || [ "$attempt" -eq 2 ] || ! only_startup_timed_out "$log" "$bundle"; then
		exit "${status[0]}"
	fi
	echo "::warning::The iOS UI test runner timed out before any test ran. Repeating the tests once."
done
