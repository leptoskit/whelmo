# whelmo iOS signed IPA verification and optional App Review

`.github/workflows/ios-store.yml` defaults to verification only. After publication,
[release.yml](../release.md) uses `workflow_call` to run the signed
verification job inside the protected `ios-store` environment. A manual
`workflow_dispatch` run on `refs/heads/main` is credential-free and unsigned
only. There is no upload by default. Only the protected job can opt in to
[App Review](#protected-app-review) for a single published release. The shared
iOS/macOS record `6848247378` accepted the app name `whelmo`. Both drafts are
manual release. Verify the record's current review or availability status in
App Store Connect before submission.

The product release gates and listing draft remain in
[`apple-app-store.md`](apple-app-store.md) and
[`../deployment-plan.md`](../deployment-plan.md). Passing this workflow does
not claim those gates are complete.

## Triggers and guards

- **Automatic signed verification:** only the `release.yml` call for the
  verified main merge can sign. Independent release events and tag pushes
  cannot start a second job. The release must not be a draft and must not be a
  pre-release (`draft == false`, `prerelease == false`).
- **Stable release only:** the release tag must be an explicit stable
  `vMAJOR.MINOR.PATCH` tag. The caller must be the release
  workflow on `refs/heads/main`. The tag must resolve to an immutable peeled
  40-character commit SHA equal to the exact main push commit; that commit
  must be on `main` (main ancestry) and `app.version` (`[app].version` in
  `leptoskit.toml`) at that commit must equal the tag version and the root
  `Cargo.toml` `workspace.package.version`.
- **Manual only, unsigned only:** `workflow_dispatch` has no build-number or
  signing inputs. It must run on `refs/heads/main`; it has no signed input or
  release-tag input, no GitHub environment, no secrets, no keychain and no
  IPA. Both manual and release builds read the checked-in `build.json`
  counter as `CFBundleVersion`; the build step invokes
  `leptoskit --app-target ios build --release --unsigned --without-widgets --build-number ...`
  with that value and verifies the generated project, app bundle and iOS 17.0
  minimum.
- **Trusted inline guard:** the `preflight` job checks out the event commit
  with full history and tags and runs inline Bash from the workflow, not
  candidate scripts. All input values are rejected if they contain newline or
  multiline `CR`/`LF` characters before validation or any `GITHUB_OUTPUT`
  write. The guard resolves the stable release tag to its exact commit, checks
  main ancestry, verifies the main ref, `app.version`,
  `workspace.package.version` and the checked-in `build.json` counter, and
  writes the verified commit, signing flag, release tag and build number as
  single-line outputs. Version or build counter mismatches fail before any
  protected secret is used. Build jobs check out that resolved SHA, never a
  moving branch or tag name.
- **Protected signing:** only the `signed` job uses `environment: ios-store`
  and receives `OP_SERVICE_ACCOUNT_TOKEN`. Configure that environment with
  required reviewers, a deployment branch policy restricted to `main`, and the
  environment secret `OP_SERVICE_ACCOUNT_TOKEN`. The unsigned job has no
  environment or secret access.
- **Read-only workflow:** top-level and per-job permissions are
  `contents: read` with `actions: read` for retry checks.
  `actions/checkout` is pinned to a full commit SHA and uses
  `persist-credentials: false`. Runs are serialized per event type and SHA
  with `concurrency.cancel-in-progress: false`.

## Pinned tooling and deployment target

By default both macOS build jobs run on `macos-26` after the trusted inline guard on
`ubuntu-24.04`. The tool check rejects Xcode 16.4 and anything below the
required floors:

- **Xcode 26 minimum:** `xcodebuild -version` major version must be at least
  `26` (`XCODE_MIN_MAJOR: '26'`).
- **iOS SDK 26 minimum:** `xcrun --sdk iphoneos --show-sdk-version` major
  version must be at least `26` (`IOS_SDK_MIN_MAJOR: '26'`).
- **Rust target:** `aarch64-apple-ios` from the repository's pinned
  `rust-toolchain.toml`.
- **LeptosKit CLI:** `0.5.1`, matching the workspace SDK pin.
- **MonoSecret CLI:** `0.5.4`, signed-job only.
- **1Password CLI:** `2.43.0`, installed by the signed job before
  `check-tools.sh --signed`. `scripts/store/ios/install-op.sh --bin-dir
  "$RUNNER_TEMP/quant-ios-op"` selects the verified architecture archive from
  `https://cache.agilebits.com/dist/1P/op2/pkg/v2.43.0/`:
  arm64 `op_darwin_arm64_v2.43.0.zip` (SHA-256
  `daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e`) or amd64
  `op_darwin_amd64_v2.43.0.zip` (SHA-256
  `6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e`). It
  verifies the checksum before any extraction, allows only the `op` and
  `op.sig` archive entries, installs both, and requires `op --version` to be
  exactly `2.43.0`. The workflow adds the install directory to `GITHUB_PATH`,
  `check-tools.sh --signed` enforces the pin, and the signed job verifies
  `command -v op` and `op --version` before secret injection. The unsigned job
  does not install or require it.

`scripts/store/ios/check-tools.sh` enforces these versions and required tools.
The app's deployment target is deliberately **preserved at iOS 17.0**:
`scripts/store/ios/build.sh` exports `IPHONEOS_DEPLOYMENT_TARGET=17.0` with the
Rust deployment flag, and `scripts/store/ios/verify.sh` rejects any generated
`IPHONEOS_DEPLOYMENT_TARGET` or `MinimumOSVersion` other than `17.0`. The
existing `scripts/check-ios-minimum.sh` gate also checks the linked archive and
executable against iOS 17.0.

## MonoSecret isolated manifest and credentials

The only manifest is
[`scripts/store/ios/monosecret.toml`](../../scripts/store/ios/monosecret.toml).
It has no `extends`, literal values or defaults. The provider is
`onepassword+token://quant`; every value is a field of the **`ios-store`** item
in the **`quant`** vault. The signing profile is standalone (`inherit = false`,
`required = true`) and the `build` scope contains only the four signing fields
needed for this verification:

- `APPLE_TEAM_ID`
- `IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64`
- `IOS_DISTRIBUTION_CERTIFICATE_PASSWORD`
- `IOS_APP_STORE_PROVISIONING_PROFILE_BASE64`

`OP_SERVICE_ACCOUNT_TOKEN` is declared in the `ci` profile as an **optional,
env-only, ephemeral** value (`required = false`, `providers = ["env"]`,
`ephemeral = true`). It is deliberately **excluded from the `build` scope**, so
Monosecret never exports it to the build child process even though the token is
supplied to the `monosecret run` step from the protected environment. The signed
step invokes
`monosecret run --file scripts/store/ios/monosecret.toml --profile ci --scope build --reason ... -- bash scripts/store/ios/build.sh ...`.
`OP_SERVICE_ACCOUNT_TOKEN` is present only in the scoped signing and optional submission steps, never in
workflow/job `env`, command arguments, logs or artifacts. `build.sh` also
unsets it and passes `env -u OP_SERVICE_ACCOUNT_TOKEN` to the build subprocess;
the offline test's build mock asserts that the token and all four signing values
are absent in the build subprocess. No raw build output or credential is
echoed. The offline test suite also runs the actual MonoSecret 0.5.4 binary
with dummy env-only fixtures for both profiles. Each child receives its scoped
values with token scrubbing, without network access or real credentials.

`scripts/store/ios/build.sh` also rejects newline or multiline input values
before validation or output, validates the workspace version from `Cargo.toml`
and the checked-in `build.json` counter, and rejects a mismatched `BUILD_NUMBER`
environment value. `scripts/store/ios/verify.sh` reads `build.json` from the
repository, checks the workspace/application version agreement, and requires
the generated project, built app, archive and IPA `CFBundleVersion` to match
the checked-in counter. `scripts/store/ios/check-tools.sh` applies the same
single-line input rule. Mismatches are reported before protected signing
secrets are used.

The separate `submission` profile and scope resolve only
`LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID`, `LEPTOSKIT_PUBLISH_APPLE_KEY_ID` and
`LEPTOSKIT_PUBLISH_APPLE_KEY` through MonoSecret. The optional env-only token
is excluded from both scopes. Signing-only runs never resolve the API fields.
The submission child rejects a provider token or signing material in its environment.

### Owner/operator checklist

1. Create the protected GitHub environment `ios-store` with required
   reviewers and deployment branches restricted to `main`; add the
   `OP_SERVICE_ACCOUNT_TOKEN` environment secret scoped to read only the
   `quant` vault's `ios-store` item.
2. The signed `macos-26` job installs the pinned 1Password CLI `2.43.0`
   (`op` and `op.sig`) with `scripts/store/ios/install-op.sh` before
   `check-tools.sh --signed`; no preinstalled `op` is required, but `curl`,
   `unzip` and a SHA-256 tool (`shasum` or `sha256sum`) must be available on
   the runner. The workflow fails closed on architecture, checksum, archive
   entry or version mismatch before secret injection, and removes
   `$RUNNER_TEMP/quant-ios-op` during cleanup.
3. Populate `quant` → `ios-store` with the four signing fields above. Use an
   Apple Distribution certificate with its private key and an App Store
   distribution provisioning profile for `dev.leptoskit.quant` with HealthKit,
   `get-task-allow=false` and no development devices.
4. Optionally check availability with a value-free
   `monosecret check --file scripts/store/ios/monosecret.toml --profile ci --scope build --reason ... --json`.
   Never paste credential values into commands, issues, logs or artifacts.

## What the signed build verifies and cleans up

`scripts/store/ios/build.sh --mode signed` creates an ephemeral keychain
(`security create-keychain`, `security import`, `security set-key-partition-list`)
and installs the decoded profile under
`~/Library/MobileDevice/Provisioning Profiles`, backing up an existing file.
It configures manual signing through
`LEPTOSKIT_IOS_SIGNING_STYLE=manual`, the ephemeral identity SHA-1, the profile
UUID and `LEPTOSKIT_IOS_TEAM_ID`, then runs the repository's supported
`leptoskit --app-target ios build --release --export-method app-store-connect --build-number ...`
inside the protected environment using the checked-in `build.json` value.
Raw build output is suppressed.

`scripts/store/ios/verify.sh` uses Bash with `plutil`, `codesign` and
`security` (no other language runtime) to check:

- generated `Host.xcodeproj/project.pbxproj`: both app configurations use
  `dev.leptoskit.quant`, the UI test target stays separate, every
  `IPHONEOS_DEPLOYMENT_TARGET` is `17.0`, `MARKETING_VERSION` matches the
  candidate version, `CFBundleVersion` matches the checked-in `build.json`
  counter, and `CODE_SIGN_ENTITLEMENTS` points at
  `.leptoskit/ios/App.entitlements`;
- generated `Info.plist`: bundle id, executable `App`, version placeholders,
  the `quant` URL scheme, all five usage descriptions and background modes
  `location` and `bluetooth-central`; generated `App.entitlements` contains
  only `com.apple.developer.healthkit = true`;
- built, archive and extracted IPA app bundles: bundle id, marketing version,
  build number, `MinimumOSVersion = 17.0`, `DTPlatformName = iphoneos`,
  capabilities and non-empty executable;
- archive `Info.plist` application properties: bundle id, version, build,
  matching team and App Store distribution identity;
- signed app and IPA app: `codesign --verify --deep --strict`, signed
  entitlements require HealthKit and `get-task-allow=false`, match the team,
  bundle id and application identifier, reject unexpected entitlements, and
  require an Apple Distribution authority (non-ad-hoc);
- embedded provisioning profile bytes match the supplied profile; decoded
  profile requires matching team, bundle id, HealthKit, distribution
  (`get-task-allow=false`, no `ProvisionedDevices`/`ProvisionsAllDevices`),
  future expiry and allowed entitlements only;
- IPA zip entries stay under `Payload/App.app`, include `Info.plist`, `App`
  and `embedded.mobileprovision`, and reject path traversal, symlinks,
  unexpected provisioning profiles and credential-looking files.

Traps on `EXIT INT TERM` restore the existing keychain search list/default,
restore or remove the installed provisioning profile, delete the ephemeral
keychain and remove private temporary material and
`.leptoskit/release/ios` on success or failure. Cleanup failures fail the run
and cleanup is verified; no build, IPA, evidence, logs or credentials are
uploaded as artifacts; the workflow has no `actions/upload-artifact` step.

## Protected App Review

**Disabled by default.** Keep `IOS_REVIEW_MODE` unset or `disabled` for normal
verification. Do not enable it on the strength of the offline fixtures. The
owner must first complete the device, privacy, export and listing gates, supply
the actual listing and review information in App Store Connect, approve all
declarations for this release, and verify manual release on record `6848247378`.
Never derive answers from the app, permissions or draft. Review submission
does not authorize customer release, phased rollout, macOS delivery or CodePush.

1. Require a published, compatible LeptosKit CLI at the reviewed workflow pin.
   Verify both the [approved request contract](../release.md#approved-store-requests) and `lk publish apple` with credential-free
   `--preflight`, `--submit --declarations-confirmed` and upload-free
   `--resume`. Check the existing API fields in the isolated profile with the
   owner. Do not create credentials or substitute a development CLI.
2. Provision an ephemeral, dedicated Mac with the pinned tools and a runner
   group restricted to the trusted iOS reusable workflow on main. Only the
   approved signing job may mount private storage. Preinstall the pinned
   Rust toolchain and iOS target, MonoSecret, 1Password CLI and identical
   `lk` and `leptoskit` binaries. The current 0.5.1 pin blocks review. Deny PR, fork, manual,
   other workflow and interactive access. Never attach a generic runner.
   Require authenticated, encrypted, durable write-once storage mounted at
   `/Volumes/whelmo-ios-review` (distinct device, runner-owned mode 0700,
   BSD stat). Require atomic exclusive directory creation, read-after-write,
   immutable closed files, no deletion or rollback by jobs, and the same
   ledger across every runner and run. Enforce these properties outside CI.
   Withhold activation if the infrastructure cannot guarantee them.
3. Before the release, set repository variable `IOS_PRIVATE_RUNNER=true` to
   select the restricted `whelmo-ios-review` runner. This only selects hardware.
   Restrict administration of the protected `ios-store` environment to the
   account owner. Set `WHELMO_RELEASE_PLAN=true` and the approved signing team
   in `IOS_REVIEW_TEAM_ID` there. The guard outside the environment rejects
   organization or repository values for the mode, team, declarations or digests.
   Set `IOS_REVIEW_LK_SHA256` to the reviewed CLI binary hash and
   `IOS_REVIEW_REQUEST_SHA256` to the raw request hash from the private
   `app-store` archive. Substitute both lowercase digests below. Keep them
   unchanged for automatic or manual recovery.
4. **Before merging the MonoChange release PR**, verify the reviewed head and
   its successful CI. Read its tree with `git rev-parse 'HEAD^{tree}'` on the
   exact reviewed checkout. Check the proposed version and shared build in
   that tree. The account owner must explicitly confirm the approved listing
   and declarations for these exact contents. In `ios-store` set
   `IOS_REVIEW_MODE=auto`, leave `IOS_REVIEW_SHA256` unset and set
   `IOS_REVIEW_DECLARATIONS` to the following value with the exact team,
   stable tag, build and full lowercase tree ID substituted.

   ```text
   confirmed:ios:6848247378:dev.leptoskit.quant:TEAM:vMAJOR.MINOR.PATCH:BUILD:tree:TREE:lk:LK_SHA256:request:REQUEST_SHA256
   ```

A changed tree requires fresh owner review. The trusted release workflow
verifies the bot PR and its tree against the final merge. The protected job
rechecks the published tag, final commit and originating run and compares
`HEAD^{tree}` with the preapproval. Existing GitHub environment protections
still apply. No variable change or per-build storage provisioning is needed
after merge. A matching `store` plan is mandatory before credentials.

The signing script creates the exclusive `build-BUILD` slot on the existing
volume. It reads back the retained `verified.ipa` and two-line `receipt`
before normal cleanup. The first line binds the approved iOS identity and tree
to the actual final commit SHA and originating run ID. The second line is the
original signed IPA SHA-256. No standalone
profile, keychain, signing key or API secret belongs there. The job compares
the digest again before credential-free preflight and submission. Only after
preflight succeeds can the submission scope run. It claims `attempted` before
the first Apple call and marks `completed` on success. Record the release
identity, plan result, signing digest, review status and recovery evidence
privately. Retire the approval and opt-in after delivery or abandonment.

### Recovery on the original release run

Rerun the failed job on the original release only. In `auto` mode keep the
tree approval unchanged. Recovery compares the entire immutable receipt,
including the original SHA-256, against the current release identity and
freshly hashed IPA. The job skips signing, preflights the same bytes and
uses only `--resume` after an upload attempt. A completed slot, a different
run ID, a conflicting digest, missing custody after preflight or a previous
submission step without its attempt marker stops automatic delivery.

For **manual reconciliation** on that same trusted workflow, use the original
signing evidence to set the protected `IOS_REVIEW_SHA256` and have the owner
reconfirm the final release in `IOS_REVIEW_DECLARATIONS` using the format
below. The manual modes still require the planner, receipt and preflight.
There is no manual signed dispatch.

```text
confirmed:ios:6848247378:dev.leptoskit.quant:TEAM:vMAJOR.MINOR.PATCH:BUILD:SHA:RUN_ID:lk:LK_SHA256:request:REQUEST_SHA256
```

If the original mount failed, the owner may present an
authenticated immutable backup at the same mount point. It must contain the
original signed `verified.ipa`, receipt and complete attempt history, including
the `attempted` marker for any possibly started upload. Use `resume` in that
case. An IPA and an unauthenticated replacement receipt are insufficient.
Never copy recovery material into the checkout or attach it to a CI run.

- Without an `attempted` marker, a preflight or credential failure can retry
  in `IOS_REVIEW_MODE=submit` after fixing the cause and independently
  confirming no upload began.
- With `attempted`, treat the upload as ambiguous. Reconcile App Store Connect
  and use only `IOS_REVIEW_MODE=resume` with the original digest. The CLI must
  never upload on resume. A completed record rejects another attempt.
- On a missing or partial record, digest mismatch, unconfirmed upload or
  inaccessible storage, stop and reconcile with the owner. Never delete a
  claim, switch to an empty volume, retag or regenerate the IPA for retry.
  Retain the ledger even after the owner retires the private IPA. A replacement
  requires a fresh release with a higher shared Apple build number.

## Manual runs and offline checks

Default manual unsigned dry run on `main` (the only manual mode; it never
receives credentials, an environment, a keychain or signing material):

```sh
gh workflow run ios-store.yml --ref main
```

Both manual and signed builds use the checked-in `build.json` counter; there
is no independent workflow build-number input. Follow
[the release runbook](../release.md) for changesets, preparation, tags, manual
replacement increments and the Apple 1.0 build 1 exception. Never retag an
existing release. Signed verification
runs automatically after the verified MonoChange release. There is no
manual signed dispatch path.

The offline test suite uses Bash fixtures and mock tools; it performs no
builds, downloads, network calls or real signing. It exercises the pinned
1Password installer (arm64 and amd64 URLs, checksum-before-extraction order,
archive entry restrictions and version verification) and runs the actual
MonoSecret 0.5.4 binary against a dummy env-only fixture for the scoped build
run, including `OP_SERVICE_ACCOUNT_TOKEN` scrubbing, when available:

```sh
bash scripts/tests/test-ios-store.sh
actionlint .github/workflows/ios-store.yml
git diff --check
```

The suite mocks the planner, mount, secret provider and Apple CLI. It covers
ambiguous uploads, duplicate runs and recovery with the original digest.
It cannot certify runner isolation, storage durability, Apple acceptance or
the owner's declarations.
