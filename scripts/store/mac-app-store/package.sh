#!/usr/bin/env bash
# MonoSecret signing child. Identities are public certificate labels.
set -euo pipefail
umask 077
work=$1 slot=$2 build=$3 team=$4 app_identity=$5 installer_identity=$6
profile_hash=$7 entitlements_hash=$8 expires=$9
[[ -z ${OP_SERVICE_ACCOUNT_TOKEN:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID:-} &&
	-z ${LEPTOSKIT_PUBLISH_APPLE_KEY_ID:-} && -z ${LEPTOSKIT_PUBLISH_APPLE_KEY:-} ]]
profile="$work/profile.provisionprofile"
decoded="$work/decoded.plist"
trap 'rm -f "$profile" "$decoded"' EXIT
encoded=${MAS_PROVISIONING_PROFILE_BASE64:?}
unset MAS_PROVISIONING_PROFILE_BASE64
printf '%s' "$encoded" | /usr/bin/base64 -D >"$profile"
unset encoded
[[ $(shasum -a 256 <"$profile" | awk '{print $1}') == "$profile_hash" &&
	$(shasum -a 256 <"$work/Store.entitlements" | awk '{print $1}') == "$entitlements_hash" ]]
security cms -D -i "$profile" -o "$decoded"
profile_expiry=$(plutil -extract ExpirationDate raw -expect date -o - "$decoded")
[[ $profile_expiry > $(date -u +%FT%TZ) ]]
plutil -extract TeamIdentifier json -o - "$decoded" | jq -e --arg team "$team" '. == [$team]' >/dev/null
plutil -extract Entitlements json -o - "$decoded" | jq -e --arg team "$team" '
	."com.apple.application-identifier" == ($team+".dev.leptoskit.quant") and
	."com.apple.developer.team-identifier" == $team and
	(."com.apple.security.get-task-allow" // false) == false and (."get-task-allow" // false) == false
' >/dev/null
if plutil -extract ProvisionedDevices json -o - "$decoded" >/dev/null 2>&1 ||
	[[ $(plutil -extract ProvisionsAllDevices raw -o - "$decoded" 2>/dev/null) == true ]]; then
	exit 1
fi
# Check that the runner has exactly one valid private-key identity per label.
require_identity() {
	local label=$1
	shift
	security find-identity -v "$@" | awk -F '"' -v label="$label" '$2 == label {n++} END {exit n != 1}'
}
require_identity "$app_identity" -p codesigning
require_identity "$installer_identity"
[[ $expires -gt $(date +%s) ]]
# Reserve before the first signing action. Never recycle a partial slot.
mkdir "$slot"
lk --app-target desktop native package-mac-app-store --app .leptoskit/macos/App.app \
	--build-number "$build" --approved-entitlements "$work/Store.entitlements" \
	--provisioning-profile "$profile" --team-id "$team" --app-identity "$app_identity" \
	--installer-identity "$installer_identity" --out "$work/whelmo.pkg"
