#!/usr/bin/env bash
# MonoSecret child. Validate only the selected profile, without printing values
# or passing credentials on the command line. All command output stays private.
set -euo pipefail
umask 077
store=$1
operation=$2
slot=$3
lk_bin=$4
shift 4
[[ ! -v OP_SERVICE_ACCOUNT_TOKEN && $STORE_REVIEW == true && $GITHUB_EVENT_NAME == push &&
	$RUNNER_ENVIRONMENT == self-hosted && $1 == publish && $2 == "$store-artifact" ]]
case $store in
play)
	[[ ! -v LEPTOSKIT_PUBLISH_SOLANA_API_KEY && ! -v LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR ]]
	printf '%s' "$LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT" | jq -es '
		length == 1 and (.[0] | .type == "service_account" and
		([.client_email, .private_key] | all(type == "string" and test("\\S"))))' >/dev/null
	;;
solana)
	[[ ! -v LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT && $LEPTOSKIT_PUBLISH_SOLANA_API_KEY =~ [^[:space:]] ]]
	printf '%s' "$LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR" | jq -es '
		length == 1 and (.[0] | type == "array" and length == 64 and
		all(type == "number" and . >= 0 and . <= 255 and . == floor))' >/dev/null
	;;
*) exit 1 ;;
esac
# mkdir is exclusive even if another run races us after preflight. Never
# remove the claim, including after a timeout or a crash before the first write.
if [[ $operation == submit ]]; then
	mkdir "$slot/attempted"
	mkdir "$slot/attempted/state"
else
	[[ $operation == resume && (${!#} == --resume || $4 == --resume) ]]
fi
exec "$lk_bin" "$@"
