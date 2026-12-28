# Internal mobile delivery

**Disabled.** The app-wide `[codepush]` stays off. Neither internal target is
provisioned. This workflow never updates a store binary, uploads to a public
host or deploys a server. Existing signing and store review jobs run independently.

## Before opting in

1. Review the released SDK and CLI together. Verify the planner, evidence,
   signing, expiry, cohort and journal behavior against disposable fixtures.
   Exercise the exact response formats below before approving credentials.
   Provision tools offline. Never download or build a CLI in these jobs.
2. In a separate reviewed change add only `ios-internal` or `android-internal`
   with its matching platform and native package (`com.whelmo.app` for
   `ios-internal`, `com.whelmo.android` for `android-internal`).
   Keep the root `app.name` as `quant`. Give the target its own enabled
   `[targets.<name>.codepush]`, a private HTTPS server, an owner-approved
   logical channel and an internal verification key. Set
   `distribution = "internal"` in `[targets.<name>.codepush.native_track]`.
   Require voluntary updates and authenticated opt-in membership at the
   origin. Do not reuse a public
   store channel, signing key, native track or guest. Keep global CodePush off.
3. Ship that dedicated native to the internal cohort first. Confirm the
   installed native and any previous installed guest from the private ledger.
   Retain their original SDK evidence and digests. Tags, pending uploads and
   guessed baselines are insufficient. Bootstrap goes through native delivery.
4. Restrict both runner groups to this reusable workflow from protected main.
   Use separate fresh Linux x64 runners and protected main-only environments
   with required owner review. For target `T`, groups are `whelmo-T-prepare`
   and `whelmo-T-sign`, environments are `T-prepare` and `T-sign`.
   Pin the runner image, dependencies, Git, gh, Bash, jq, util-linux, shasum
   and provider tooling. Keep a clean offline build cache on preparation
   only. Give neither runner general deployment access. Isolate preparation
   from provider access, signing infrastructure and origin storage. Restrict
   network access to checkout, read-only GitHub checks and, on signing only,
   the approved provider. No remote CodePush delivery is invoked.
5. Bind the signing environment's provider access solely to the internal key
   referenced in `scripts/store/internal/monosecret.toml`. Provision the
   existing `OP_SERVICE_ACCOUNT_TOKEN` mechanism only in that environment.
   Never place it in organization or repository defaults. The sole MonoSecret
   scope is `internal`. Only the signing key reaches the delivery process.
   Never copy credentials into evidence, GitHub outputs or logs.

## Private mounts and approval

Provision authenticated, persistent, target-specific mounts at the following
fixed paths under `/srv/whelmo/T/`. Each mount root must be owned by the runner
UID with mode 0700. Use canonical paths without symlinks or shared writable
parents. Storage must enforce immutable inputs, atomic exclusive creation,
durable writes, locking and protection against replacement or rollback.

| Mount | Preparation | Signing | Contents |
| --- | --- | --- | --- |
| `tools` | read-only | read-only | Preinstalled regular executables `lk` and `taplo`, plus `monosecret` on signing |
| `approvals` | read-only | read-only | Owner-provisioned, immutable digest directories |
| `transfer` | create once | read-only | One private `build-N` slot per release with `candidate/` and `handoff` |
| `state` | absent | read/write | Owner-seeded `floor` and append-only revision claims |
| `origin` | absent | read/write | Dedicated mounted local internal ReleaseStore including SDK retry journal |

Seed `state/floor` once with the highest existing revision, or 0 for a
verified empty origin. Use decimal integers and one exclusive writer per
destination. Never recreate missing mounts or seed a replacement ledger on retry.

Before merging the release PR, make one archive per target. Hash original
file bytes using `shasum -a 256`. Keep the following files together.

- `request.json` follows the [release request format](../release.md#approved-store-requests)
  with the matching app ID (`com.whelmo.app` for `ios-internal`,
  `com.whelmo.android` for `android-internal`), exact internal target,
  platform `ios` or `android`, distribution `internal`, and actual intent
  `minor` or `patch`.
  Candidate fields are the reviewed `tree:<full lowercase tree SHA>`, version
  and numeric build. Omit candidate evidence. Require the actual native
  `shipped` with its `shipped/receipt.json` pin and all companions. If a guest
  has shipped, include `previous` with its own `previous/receipt.json` pin
  and companions. Verify ancestry and SHA-256 for each. No null native.
- `data.json` is the owner-reviewed SDK data contract for this candidate.
- `approval.json` has string fields `target`, `tree` (bare full Git tree),
  `policy` (exactly `private-opt-in`), `channel` (the logical TOML channel),
  `server` (the exact private HTTPS URL in TOML and shipped evidence),
  and lowercase raw-byte hashes `request_sha256`, `data_sha256`,
  `lk_sha256`, `taplo_sha256`, `monosecret_sha256`. Include integer
  `revision` greater than all earlier revisions, future Unix seconds
  `expires_unix`, and `basis_points` from 1 through 9999. The owner chooses
  the limited cohort and expiry for each release. The cohort is a fraction
  of opted-in internal devices only.

Install the archive at `approvals/<SHA256 of approval.json>/`. Set that same
lowercase digest as `INTERNAL_APPROVAL_SHA256` and set `INTERNAL_ENABLED=true`
in both protected environments only. Repository or organization values
block the run. Only after all gates are ready, opt into scheduling with
`IOS_INTERNAL_RUNNER=true` or `ANDROID_INTERNAL_RUNNER=true` at repository
level. Leave the other target off unless independently approved.

## Verification and recovery

Only the originating published MonoChange merge can call this workflow.
Both jobs check out the exact SHA with full history and recheck the GitHub
release, main ancestry, original run and stable tag after approval. Check
`shipped/codepush.json` against the approved native receipt. It must be
enabled for SDK app `quant` and the approved HTTPS server. Its `track` must
match the target's package ID (`com.whelmo.app` or `com.whelmo.android`), the
shipped native version and build, internal distribution and the approved
`logical_channel`. Its `channel` is
the SDK-derived `native-v1-` followed by 64 lowercase hex digits. Keep that
value for planning and delivery. The SDK verifies the underlying evidence.

The first pinned plan must resolve the approved tree to that SHA and return
`store` with only `missing_evidence`, a 64-character lowercase hex release
ID and no `ota` field. This permits candidate preparation only.
The SDK generates `candidate/receipt.json` beside the resolved request with
`native/inputs.json`, `host.json`, `runtime.json`, `app.wasm`, `data.json`
and `codepush.json`. The private handoff binds their bytes, the run, merge,
approval, deterministic complete request and final plan ID. Only its digest
crosses GitHub jobs.

Signing reconstructs the request from the approved originals and the
retained candidate, then verifies the full plan before any secret resolution.
Both plans must echo their respective requests exactly, omitting absent
`previous`. The complete plan must retain the first release ID, return
`ota` with only `verified_guest_change`, and name `quant` and the derived
native channel in its `ota` object. The workflow independently hashes the
three exact files pinned there, `shipped/codepush.json`,
`candidate/runtime.json` and `candidate/app.wasm`. The handoff includes
the shipped CodePush file digest so it cannot change between jobs.

The delivery receipt must match the release ID, SDK app, native channel,
version and numeric build and include a lowercase SHA-256 `bundle_hash`.
The `rollout` object must match the approved `revision`, `expires_unix` and
`basis_points`, with status `running` and requirement `optional`. A mismatched
response blocks further use of the revision pending private reconciliation.

Rerun failed jobs on the original GitHub run. Keep the same approval,
revision, expiry, cohort, original claim, evidence and SDK journal. A completed
revision skips signing. An interrupted delivery can repeat only the exact
digest and parameters using the SDK's idempotent local journal. A missing,
partial or conflicting handoff, lost claim, expired policy, uncertain journal
or ambiguous response requires stopping and reconciling the private origin
and ledger with the owner. Never delete claims, change a digest, reset a
revision or substitute a new build to force a retry. Disable scheduling and
the protected opt-in to halt future delivery. Retain the approval, tag, merge,
run, handoff digest, revision and SDK receipt privately for recovery.
