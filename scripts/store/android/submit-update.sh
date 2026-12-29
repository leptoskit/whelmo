#!/usr/bin/env bash
# MonoSecret child of update.sh. Secrets reach solana-kit-publisher on a pipe
# and a file descriptor, never argv, its environment or the disk.
set -euo pipefail
set +a
umask 077
slot=$1
publisher=$2
apk=$3
sha=$4
expected=$5
commit=$6
shift 6
[[ ! -v OP_SERVICE_ACCOUNT_TOKEN && ! -v LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT &&
	$SOLANA_UPDATE == true && $GITHUB_EVENT_NAME == push && $RUNNER_ENVIRONMENT == self-hosted ]]
api_key=$LEPTOSKIT_PUBLISH_SOLANA_API_KEY
keypair=$LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR
unset LEPTOSKIT_PUBLISH_SOLANA_API_KEY LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR
[[ $api_key =~ ^[!-~]+$ ]]
printf '%s' "$keypair" | jq -es '
	length == 1 and (.[0] | type == "array" and length == 64 and
	all(type == "number" and . >= 0 and . <= 255 and . == floor))' >/dev/null 2>&1

# mkdir is exclusive even against a concurrent run. The claim is permanent.
mkdir "$slot"
printf '%s\n' "$commit" >"$slot/commit"
cp "$expected" "$slot/release.json"
cat "$apk" >"$slot/app.apk"
chmod 400 "$slot/app.apk" "$slot/release.json" "$slot/commit"
[[ $(sha256sum "$slot/app.apk") == "$sha  $slot/app.apk" ]]
mkdir "$slot/state"
# The publisher keeps its checkpoints under the working directory.
cd "$slot/state"
printf '%s' "$api_key" | env -i HOME="$slot/state" PATH=/usr/bin:/bin "$publisher" \
	--apk-file "$slot/app.apk" --expect-release "$slot/release.json" "$@" --keypair <(printf '%s' "$keypair")
