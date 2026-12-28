#!/usr/bin/env bash
# Called only from release.yml on the protected main branch and its reusable jobs.
set -euo pipefail
source scripts/release-common.sh

fail() {
	printf 'release: %s\n' "$*" >&2; exit 1
}
api() { gh api "repos/$GITHUB_REPOSITORY/$1" "${@:2}"; }

[[ $GITHUB_REPOSITORY == leptoskit/whelmo && $GITHUB_EVENT_NAME == push &&
	$GITHUB_REF == refs/heads/main && $GITHUB_SHA =~ ^[0-9a-f]{40}$ &&
	$GITHUB_WORKFLOW_REF == "$GITHUB_REPOSITORY/.github/workflows/release.yml@refs/heads/main" ]] ||
	fail 'expected the whelmo release workflow on main'
[[ $(git rev-parse HEAD) == "$GITHUB_SHA" ]] || fail 'wrong checkout'
# Protected jobs recheck the release from a shallow checkout after approval.
if [[ $1 != resume ]]; then
	git merge-base --is-ancestor "$GITHUB_SHA" origin/main || fail 'commit is not on main'
fi

version=$(read_workspace_version Cargo.toml)
tag=v$version
[[ $tag =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail 'unstable version'
[[ $(awk -F '"' '/^\[app\]$/{app=1;next} /^\[/{app=0} app && /^version = /{print $2}' leptoskit.toml) == "$version" ]] ||
	fail 'app version mismatch'
build=$(read_build_number build.json)
marker="<!-- quant_app release run $GITHUB_RUN_ID -->"

require_unused_build() {
	[[ $version != 1.0.0 || $build != 1 ]] || fail 'Apple 1.0 build 1 has already been consumed'
}

verify_release() {
	require_unused_build
	api "releases/tags/$tag" | jq -e --arg sha "$GITHUB_SHA" --arg tag "$tag" --arg marker "$marker" '
		.tag_name == $tag and .target_commitish == $sha and .draft == false and
		.prerelease == false and .published_at != null and .author.id == 41898282 and
		(.body | endswith($marker))' >/dev/null || fail 'wrong, unpublished or duplicate release'
	api "git/ref/tags/$tag" | jq -e --arg sha "$GITHUB_SHA" --arg tag "$tag" '
		.ref == ("refs/tags/" + $tag) and .object.type == "commit" and .object.sha == $sha' >/dev/null ||
		fail 'release tag moved or points elsewhere'
}

verify_current_release() {
	local latest
	latest=$(api "releases/latest") || fail 'could not verify current stable app release'
	jq -e --arg tag "$tag" --arg sha "$GITHUB_SHA" '
		.tag_name == $tag and .target_commitish == $sha and .draft == false and
		.prerelease == false and .published_at != null
	' >/dev/null <<<"$latest" || fail 'release has been superseded; it is not the current stable app release'
}

verify_pr() {
	local head tree
	# A branch name, PR title or commit trailer alone is forgeable. Require
	# github-actions[bot] as both opener and verified release commit author.
	head=$(api "commits/$GITHUB_SHA/pulls" | jq -er --arg sha "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY" '
		[.[] | select(.merged_at != null and .state == "closed" and .merge_commit_sha == $sha
			and .base.repo.full_name == $repo and .head.repo.full_name == $repo
			and .base.ref == "main" and .head.ref == "chore/monochange-quant-app"
			and .user.id == 41898282)] | select(length == 1) | .[0].head.sha') ||
		fail 'expected one merged same-repository MonoChange PR'
	[[ $head =~ ^[0-9a-f]{40}$ ]] || fail 'invalid PR head'
	tree=$(git rev-parse 'HEAD^{tree}')
	api "commits/$head" | jq -e --arg head "$head" --arg base "$BEFORE" --arg tree "$tree" '
		.sha == $head and .author.id == 41898282 and .commit.verification.verified == true
		and (.committer.id == 41898282 or .committer.login == "web-flow")
		and [.parents[].sha] == [$base] and .commit.tree.sha == $tree' >/dev/null ||
		fail 'release PR was edited, stale or merged with different contents'
}

route() {
	local record previous changesets path changed
	[[ $BEFORE =~ ^[0-9a-f]{40}$ ]] || fail 'invalid base'
	record=$(git diff --no-renames --name-only --diff-filter=A "$BEFORE" HEAD -- .monochange/releases)
	if [[ -z $record ]]; then
		if git ls-files --error-unmatch '.changeset/*.md' >/dev/null 2>&1; then
			echo prepare=true >>"$GITHUB_OUTPUT"
		fi
		return 0
	fi
	[[ $record =~ ^\.monochange/releases/[0-9a-f]+/release\.json$ && -f $record && ! -L $record ]] ||
		fail 'expected exactly one new release record'
	[[ $(git rev-parse HEAD^1) == "$BEFORE" ]] || fail 'expected a single main update'
	verify_pr
	changed=$(git diff --no-renames --name-only "$BEFORE" HEAD --)
	while IFS= read -r path; do
		case "$path" in
		Cargo.toml | Cargo.lock | build.json | leptoskit.toml | "$record" | .changeset/*.md) ;;
		*) fail 'unexpected file in release merge' ;;
		esac
	done <<<"$changed"
	require_unused_build
	previous=$(git show "$BEFORE:build.json" | jq -er .build)
	[[ $previous =~ ^[1-9][0-9]*$ && $build == "$((previous + 1))" ]] || fail 'build must advance once'
	previous=$(git show "$BEFORE:Cargo.toml" | awk -F '"' '/^\[workspace\.package\]$/{p=1;next} /^\[/{p=0} p && /^version = /{print $2}')
	changesets=$(git diff --no-renames --name-only --diff-filter=D "$BEFORE" HEAD -- '.changeset/*.md' | jq -Rs 'split("\n") | map(select(length > 0))')
	jq -e --arg previous "$previous" --argjson changesets "$changesets" --arg version "$version" --arg tag "$tag" --arg build "$build" '
		.kind == "monochange.releaseRecord" and .command == "prepare" and
		.version == $version and .versions == {quant_app:$version} and
		.released_packages == ["quant_app"] and .values["quant_app.build"] == $build and
		($previous | test("^[0-9]+[.][0-9]+[.][0-9]+$")) and
		(($previous | split(".") | map(tonumber)) < ($version | split(".") | map(tonumber))) and
		($changesets | length > 0) and (.deleted_changesets | sort) == ($changesets | sort) and (.release_targets | length == 1) and
		(.release_targets[0] | .id == "quant_app" and .version == $version and
			.version_format == "primary" and .tag == true and .release == true and .tag_name == $tag)
	' "$record" >/dev/null || fail 'record does not describe this quant_app release'
	if ! git show-ref --verify --quiet "refs/tags/$tag"; then
		# One create-only API operation. Never retarget a tag or edit a release.
		api releases -f "tag_name=$tag" -f "target_commitish=$GITHUB_SHA" -f "name=$tag" \
			-f "body=whelmo $version (build $build)"$'\n\n'"$marker" >/dev/null
	fi
	verify_release
	echo "tag=$tag" >>"$GITHUB_OUTPUT"
}

# Re-running a failed workflow must not repeat a successful signing job.
check_jobs() {
	local jobs='[]' job name
	[[ $RELEASE_TAG == "$tag" ]] || fail 'wrong caller tag'
	verify_release
	if ((GITHUB_RUN_ATTEMPT > 1)); then
		jobs=$(api "actions/runs/$GITHUB_RUN_ID/jobs?filter=all&per_page=100" --paginate |
			jq -es 'select(length > 0) | [.[].jobs[] | select(.conclusion == "success") | .name]') || fail 'could not verify prior jobs'
	fi
	for job in "$@"; do
		case "$job" in
		ios) name='protected signed IPA build verification' ;;
		macos) name='protected signed Developer ID release verification' ;;
		play) name='build and verify signed Play AAB' ;;
		solana) name='build and verify signed Solana APK' ;;
		website) name='deploy website' ;;
		relay) name='deploy relay' ;;
		*) fail 'unknown release job' ;;
		esac
		jq -er --arg name "$name" --arg job "$job" '
			if any(.[]; . == $name or endswith(" / " + $name)) then $job + "=skip"
			else $job + "=sign" end' <<<"$jobs"
	done
}

case "$1" in
route) route ;;
check)
	shift
	check_jobs "$@" >>"$GITHUB_OUTPUT"
	;;
resume)
	# Individual job reruns can reuse successful preflight outputs.
	decision=$(check_jobs "$2")
	if [[ $decision != "$2=sign" ]]; then
		case "$2" in
		website | relay) fail 'production deployment already completed' ;;
		*) fail 'signing already completed' ;;
		esac
	fi
	# Automatic production deployments must still be the current stable app
	# release immediately after environment approval, before packaging/deploy.
	case "$2" in
	website | relay) verify_current_release ;;
	esac
	;;
*) fail 'expected route, check or resume' ;;
esac
