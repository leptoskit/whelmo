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
Keep one release intent per file and do not edit the version or build files by
hand for a normal release.

## Prepare

A push to `leptoskit/whelmo` main with a pending changeset runs
[release.yml](../.github/workflows/release.yml). It uses MonoChange 0.26.0 to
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
signing workflow once with `workflow_call`. This works with `GITHUB_TOKEN`
without relying on another release event. Tag pushes and independent GitHub
releases do not sign. Manual store dispatch stays unsigned on main.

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

Leave `WHELMO_RELEASE_PLAN` unset until the pinned CLI supports the contract.
Set it to `true` in each protected environment above to require
`lk release plan --input FILE` before signing. The request uses
`dev.leptoskit.quant`, the table's target/platform/distribution, bootstrap
intent, the checked-in candidate commit/version/build and `shipped: null`.
The CLI must return one JSON object with a nonblank `release_id`,
`route: "store"` and an exact echo of every request field, including the
explicit null `shipped`. Missing CLI support, malformed or mismatched output,
OTA and rejection stop the job. Each Android store must receive its own plan
before signing and again before submission or recovery. A Play plan cannot
authorize Solana or vice versa. A direct desktop plan cannot authorize the
Mac App Store package. Signing-only runs can leave the planner unset
or `false` to retain the existing bootstrap path.

### Verification and recovery

Keep the merge SHA, PR head, record, run ID, release URL, tag SHA, version,
build and per-job verification results with the private release evidence.
For transient failures, rerun failed jobs on the original run. Full reruns
check prior successful signing jobs independently, including Play and Solana.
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
codes are consumed permanently across the shared `dev.leptoskit.quant` listing,
including the phone and Wear OS tracks, test tracks and uploaded-but-unreleased
bundles. Before any Play or Wear OS upload (and before manually incrementing
`build.json` for a phone replacement), check the Play Console history and
record the consumed codes in the private release record. The next code must be
positive, at most 2,100,000,000, higher than every previous code for that form
factor, and unused across the entire listing. No Play code is recorded as
uploaded at the 1.0 baseline; if any test or manual upload has already consumed
a code, raise `build.json` above it manually before building and never retag an
existing release to replace a consumed build.
