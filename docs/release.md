# Release version and build synchronization

whelmo has one application version and one checked-in build counter:

- `Cargo.toml` `[workspace.package].version` is the sole Cargo workspace
  version. Every workspace crate inherits it (`version.workspace = true` or
  `version = { workspace = true }` in `crates/quant_app/Cargo.toml`). Do not
  replace inherited crate versions with literals.
- `Cargo.lock` carries the matching version for every workspace package.
- `leptoskit.toml` `[app].version` matches the workspace version.
- `build.json` contains the positive integer `{"build": N}` used as the shared
  store build number for iOS/macOS `CFBundleVersion` and the phone Android
  `versionCode`. It never resets when the semantic version changes.

`monochange.toml` declares the private Cargo package `quant_app` as the sole
`primary` release owner. Its `versioned_files` stamp the root `Cargo.toml`
`workspace.package.version`, `leptoskit.toml` `app.version`, and every
inherited workspace entry in `Cargo.lock`; its `values.build` counter reads and
increments `build.json` by one on every prepared release with `reset = "never"`.

The Wear OS watch AAB is built outside the phone Android workflow and uses
separate reserved codes in the release record, never the phone's `build.json`
code.

## Changeset

Record release intent in `.changeset/<name>.md` targeting `quant_app`:

```md
---
quant_app: patch
---

# Summarize the user-visible fix

Explain what changed and why.
```

Use `patch`, `minor`, or `major` (or a configured type such as `fix`/`feat`).
A change to native Android code needs `quant_app: major` or `quant_app: breaking`,
and CI checks it. See [what counts as native](store/android-ci.md#what-gets-submitted).
Keep one release intent per file and do not edit the version or build files by
hand for a normal release.

## Prepare

A push to `leptoskit/whelmo` main with a pending changeset runs
[release.yml](../.github/workflows/release.yml). It uses MonoChange 0.27.1 to
prepare a rolling PR from `chore/monochange-quant-app` into `main`. Enable
GitHub Actions PR creation, protect main and reserve that branch for the
workflow. Require review of workflow changes. No package registry is involved.

GitHub can hold or suppress PR events created by `GITHUB_TOKEN`. The
`dispatch-ci` job uses only `pull-requests: read` and `actions: write` to
check the open bot PR, dispatch `ci.yml` on its branch with the immutable
head SHA as the `ref` input, and check the returned run and PR head again.
If the branch moved, check the latest preparation. Require the dispatched
CI checks to pass for that SHA before merging. A successful dispatch only
confirms the run was created for the expected commit.

To rehearse locally, use a disposable clean checkout with the same history.

```sh
monochange preview --diff
monochange prepare
bash scripts/tests/test-release-sync.sh
```

Review the actual planned version. Semantic analysis can increase the bump.
For a patch from `1.0.0` build `1`, the expected patch result is `1.0.1`
build `2`. Check the root manifests, lockfile, `build.json`, removed
changesets and new `.monochange/releases/<id>/release.json`. No crate manifest
should lose workspace inheritance. Check CI on the exact PR head and refresh
a stale preparation before merging. Use a maintainer merge that emits a push
to main. Merges made by `GITHUB_TOKEN` suppress that event.

## Tag and signed verification

The main push must add exactly one release record. The publishing job checks
the associated merged PR, both repositories, base and head branches, bot
opener, verified bot commit, single parent at the previous main SHA and tree
equality with the merge. The record must describe only `quant_app`, match the
consumed changesets, advance the stable version and increment the build once.
Ordinary pushes cannot publish. The consumed Apple baseline is rejected.

The workflow creates the GitHub release at the **merge SHA** with a stable
`vMAJOR.MINOR.PATCH` tag. It reads back the tag and published, non-prerelease
release and checks the bot author, SHA and run marker. It then calls each
signing workflow once with `workflow_call`, and calls the shared production
workflow for both website and relay once `needs.release.outputs.tag` is
authenticated and non-empty. This works with `GITHUB_TOKEN` without relying
on another release event. Tag pushes and independent GitHub releases do not
sign or deploy. Manual store dispatch stays unsigned on main.

| Target | Protected environment | Platform and distribution |
| --- | --- | --- |
| `ios` | `ios-store` | `ios`, `app-store` |
| `android` | `android-play-review` | `android`, `google-play` |
| `android` | `android-solana` | `android`, `solana-dapp-store` |
| `desktop` | `macos-store` | `macos`, `direct` (Developer ID) |
| `desktop` | `mac-app-store-sign` and `mac-app-store-review` | `macos`, `mac-app-store` |

Require reviewers and main-only deployment rules. Solana keeps its separate
`android-solana` signing job and key. Wear OS remains separate. Customer
rollout and CodePush remain disabled. Store submission is off by default.
[Mac App Store review](store/mac-app-store.md),
[protected iOS review](store/ios-ci.md#protected-app-review) and
[Android phone review](store/android-ci.md#protected-phone-review) have
independent opt-ins. Play keeps managed publishing on. Solana approval
makes the release public and needs separate owner consent for that and spend.
The owner can approve the exact reviewed
release PR tree and declarations before merge. Delivery requires the planner
below and private custody. Recovery verifies the original signing digest
against the immutable receipt for the final SHA and originating run.

### Production website and relay

After the release job authenticates the merged MonoChange PR, release record,
published release, tag SHA and run marker, `release.yml` calls the shared
[production.yml](../.github/workflows/production.yml) reusable workflow for
both production targets. It passes only the verified release tag and runs
only when `needs.release.outputs.tag` is non-empty, so an ordinary push, pull
request or failed publication cannot deploy. `production.yml` still supports
manual main-only `workflow_dispatch` deployments.

| Target | Protected environment | Production path |
| --- | --- | --- |
| `website` | `production-website` | Project `quant`, `--app-target landing`, isolated database-free export. |
| `relay` | `production-relay` | Project `quant-relay`, root SQLite manifest, one always-on replica. |

On the release path, `production.yml` requires `refs/heads/main`, a call from
`release.yml` on main, a stable release tag, and the exact released `github.sha`.
Its guard runs `scripts/release-trigger.sh check <target>` to re-verify the
published release author, non-draft/non-prerelease state, run marker and tag
SHA before the protected jobs start; the protected job repeats the check with
`scripts/release-trigger.sh resume <target>` after environment approval and
before packaging, deploy or reading any project token. That post-approval
check also reads GitHub's latest stable release metadata and requires this
release to still be the current stable app release at the exact commit, so a
failed older deployment rerun cannot roll production back after a newer app
release. Unrelated commits on main without a newer release do not block it.
Both jobs package the exact commit with the
existing isolated target packaging, inject each project-scoped
`LEPTOSKIT_CLOUD_TOKEN` only into the final deploy step, and refuse to submit
while Cloud reports an active deployment. Manual dispatch deploys the selected
main commit without a release tag. Concurrency group
`production-${{ inputs.target }}` with `cancel-in-progress: false` serializes
manual and release deployments per target. A full rerun skips a target whose
`deploy website` or `deploy relay` job already succeeded in the originating
run and retries only failed or missing targets; replaying a completed target
job directly fails at the post-approval recheck. Keep the production
environments restricted to `main`, add required reviewers, and give
`production-website` and `production-relay` separate secrets.

### Approved store requests

Keep store review disabled until a released, compatible CLI and matching SDK
are pinned and the owner completes the destination runbook. Provision the
pinned tools on the protected runners before enabling review. Signing-only
jobs retain the optional `WHELMO_RELEASE_PLAN` bootstrap check. That check
cannot authorize submission. Developer ID uses `desktop` / `direct` only.

For each destination, before merging the reviewed release PR:

1. Establish what customers can actually install. Check store availability
   and the private release ledger. A tag, signed artifact, upload, pending
   review or approval awaiting public release is insufficient. Select the
   last **shipped native** commit, version and build for this destination,
   plus the previous shipped guest if any. Verify their ancestry and the
   original receipt digests against the private archive. Resolve uncertainty
   with the owner. Never infer a baseline or reset to bootstrap on failure.
2. Prepare one ordinary planner request using the destination's application
   ID (`com.whelmo.app` for `ios`, `com.whelmo.android` for `android`, and
   `dev.leptoskit.quant` for `desktop`) and the exact target, platform and distribution from the
   table above. Read `candidate.version` and numeric `candidate.build`
   from the reviewed tree. Set `candidate.commit` to `tree:` followed by
   the full lowercase result of `git rev-parse 'HEAD^{tree}'` on that PR.
   Only an explicitly approved first release can use `"intent":"bootstrap"`
   with `"shipped":null` and no previous guest. For later releases choose the
   actual `patch`, `minor`, `major` or `breaking` intent. Supply `shipped`
   with full commit SHA, version and numeric build, and `previous` for any
   prior guest. Keep full history from the native release through the guest
   to the merge. The pinned planner determines compatibility, including
   rejection of invalid native patches. Unknown compatibility evidence can
   proceed only when the planner explicitly returns `store`.
3. Where available, use the original `lk release evidence` output for each
   shipped revision. For example, `--out shipped` produces the pin for
   `shipped/receipt.json`. Put its `path` and `sha256` in `shipped.evidence`.
   Use a separate folder such as `previous/receipt.json` for
   `previous.evidence`. Each path must have one folder and the literal
   filename `receipt.json`. Use ASCII letters, digits, underscores and hyphens
   in the folder name, starting with a letter or digit. Dots may separate
   segments that follow the same rule. Names must differ even ignoring case.
   Verify each receipt's original SHA-256 and retain its complete directory,
   including `native/inputs.json`, `host.json`, `runtime.json`, `app.wasm`,
   `data.json` and `codepush.json`. The pinned CLI verifies the companion
   files against that receipt. Exclude secrets and never invent a receipt.
4. Hash the exact request bytes with `shasum -a 256 request.json`. On the
   destination's authenticated private volume, provision
   `requests/DISTRIBUTION/REQUEST_SHA256/request.json` with the evidence
   directories beside it. Enforce owner-only provisioning and immutable,
   read-only access for both jobs. No checkout paths, symlinks or CI artifacts.
   Whitespace changes require a new digest. Keep the request through recovery.
5. In each named protected environment set `WHELMO_RELEASE_PLAN=true` and
   the same lowercase request digest for that destination. Include
   `:request:REQUEST_SHA256` in the exact owner approval as documented
   for the store. Do not set approvals or digests at organization or
   repository level.

| Distribution | Protected digest variable | Environments |
| --- | --- | --- |
| `app-store` | `IOS_REVIEW_REQUEST_SHA256` | `ios-store` |
| `mac-app-store` | `MAS_REQUEST_SHA256` | `mac-app-store-sign`, `mac-app-store-review` |
| `google-play` | `ANDROID_PLAY_REQUEST_SHA256` | `android-play-review`, `android-play-submit` |
| `solana-dapp-store` | `ANDROID_SOLANA_REQUEST_SHA256` | `android-solana`, `android-solana-submit` |

Before signing and again before delivery or recovery the protected jobs run
`lk release plan --input "$request" --request-sha256 "$approved_digest" --merged-commit "$final_sha"`
against the full checkout, without credentials. The CLI verifies the raw
bytes and resolves the reviewed tree to the actual merge. Require one flat
plan with a nonblank release ID, reasons, the exact echoed request with only
the candidate commit substituted, and route `store`. The SDK may omit
null `previous` and `evidence` fields. Every supplied pin must match.
OTA, rejection, stale plans and missing referenced evidence stop the job. Record
the request digest with the final SHA, run ID and signed artifact receipt.
A different request cannot recover an existing build. Store approval,
publication controls and CodePush remain separate from planning.

### Verification and recovery

Keep the merge SHA, PR head, record, run ID, release URL, tag SHA, version,
build and per-job verification results with the private release evidence.
For transient failures, rerun failed jobs on the original run. Full reruns
check prior successful signing and production jobs independently, including
Play, Solana, website and relay. Production reruns skip an already successful
target and retry only the failed or missing one.
A matching release can resume only for its originating run. A missing release
on an existing tag, foreign run marker, draft, prerelease or SHA mismatch
requires investigation. Never retag an existing release. For corrections,
prepare a fresh version and higher build.

## Manual replacement increments

Both Apple and Play reject reusing a consumed version/build pair or code. If a
build must be replaced before its semantic version is tagged, edit only
`build.json` and increment `build` to the next unused positive integer, then
commit it before tagging or rebuilding. Never reuse or decrement a value, and
do not prepare a release without a changeset just to bump the counter. The
same counter is shared by iOS/macOS and phone Android, so a manual increment
also advances the next prepared release's build number. Never retag an existing
release; after a tag is published, commit the higher counter and publish a new
tag without moving or recreating the existing one.

## Apple 1.0 exception

The uploaded Apple iOS and macOS 1.0 build 1 predates this checked-in counter
baseline. The repository records it as version `1.0.0` with `build.json`
`{"build": 1}`; that pair is already consumed and must not be uploaded again.
For any replacement of 1.0, manually increment `build.json` to `2` (or higher)
first. The first normal prepared release after this baseline increments the
counter automatically (for example, `1.0.1` gets build `2`).

## Play code history

Android phone `versionCode` is the checked-in `build.json` `build`, and the
phone store workflow, generation and verification read that value rather than
a workflow input or repository variable. The Wear OS watch AAB is built
separately using a separate `WATCH_VERSION_CODE` reserved in the release
record; keep separate Wear OS codes and the phone code in the release record
and Play code history, and never upload both targets with the same code. Play
codes are consumed permanently per package listing. The phone app uses
`com.whelmo.android`; the Wear OS watch keeps the legacy `dev.leptoskit.quant`
package for now, so keep each package's Play Console history separate,
including its phone or watch tracks, test tracks and uploaded-but-unreleased
bundles. Before any Play or Wear OS upload (and before manually incrementing
`build.json` for a phone replacement), check the Play Console history for that
package and record the consumed codes in the private release record. The next
code must be positive, at most 2,100,000,000, higher than every previous code
for that form factor, and unused across that package listing. No Play code is
recorded as uploaded at the 1.0 baseline; if any test or manual upload has
already consumed a code, raise `build.json` above it manually before building
and never retag an existing release to replace a consumed build.
