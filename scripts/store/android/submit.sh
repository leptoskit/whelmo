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

# Keep the original profile only for exec. Until unset, use shell builtins only.
validate_and_claim() (
	set +a
	local +x credential
	case $store in
	play)
		[[ ! -v LEPTOSKIT_PUBLISH_SOLANA_API_KEY && ! -v LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR ]]
		credential=$LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT
		;;
	solana)
		[[ ! -v LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT && $LEPTOSKIT_PUBLISH_SOLANA_API_KEY =~ [^[:space:]] ]]
		credential=$LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR
		;;
	*) exit 1 ;;
	esac
	unset LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT LEPTOSKIT_PUBLISH_SOLANA_API_KEY LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR

	if [[ $store == play ]]; then
		# The parent verified the full approval. Resolution may have outlasted it.
		[[ $STORE_APPROVAL =~ :expires:([1-9][0-9]{9})$ ]]
		expires=${BASH_REMATCH[1]}
		now=$(date +%s)
		[[ $now =~ ^[1-9][0-9]{9}$ && $now -lt $expires ]]
		printf '%s' "$credential" | jq -es '
			length == 1 and (.[0] | .type == "service_account" and
			([.client_email, .private_key] | all(type == "string" and test("\\S"))))' >/dev/null
	else
		printf '%s' "$credential" | jq -es '
			length == 1 and (.[0] | type == "array" and length == 64 and
			all(type == "number" and . >= 0 and . <= 255 and . == floor))' >/dev/null
	fi
	# mkdir is exclusive even if another run races us after preflight. Never
	# remove the claim, including after a timeout or a crash before the first write.
	if [[ $operation == submit ]]; then
		mkdir "$slot/attempted"
		mkdir "$slot/attempted/state"
	else
		[[ $operation == resume && (${!#} == --resume || $4 == --resume) ]]
	fi
)
validate_and_claim "$@"
exec "$lk_bin" "$@"
