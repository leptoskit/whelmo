# Android store CI

By default the workflow signs and verifies whelmo phone artifacts. It leaves
the app's Gradle build and `leptoskit.toml` unchanged. In this mode it
never calls a Google Play or Solana store API.
[Protected phone review](#protected-phone-review) is a separate,
disabled opt-in per store. [Solana dApp Store updates](#solana-dapp-store-updates)
are another, for `com.whelmo.android` after its first listing.

- **Google Play:** build the signed phone AAB and verify package, version, SDK
  levels, ABI, archive contents and upload certificate with the pinned
  LeptosKit CLI, `scripts/VerifyAndroidBundle.java` and bundletool. The verified
  AAB, checksum and secret-free metadata are uploaded as a GitHub Actions
  artifact for manual submission. The default path does not create a Play draft,
  submit for review, touch the store listing or icon, create a production
  release or perform any public rollout.
- **Solana dApp Store:** build the phone APK signed with a dedicated Solana
  dApp Store keystore (distinct from the Google Play upload key), verify it,
  and upload the APK, checksum and secret-free metadata as a GitHub Actions
  artifact. The default path does **not** submit to the Solana Publisher Portal.
  The eligibility, policy and signing-chain questions in
  [`solana-dapp-store.md`](solana-dapp-store.md) remain open, including the
  fact that the base revision has no Solana functionality; do not cross-list
  until the owner resolves them.

The workflow is `.github/workflows/android-store.yml`. Its scripts live under
`scripts/store/android/`, and its offline tests are
`scripts/tests/test-android-store.sh`. All helpers use Bash, jq, Android SDK
and JDK tools.

## Trigger, Trusted inline guard and source guarantees

Signed store work runs through [release.yml](../release.md) after publication.

- The only automatic trigger is `workflow_call` from the main release workflow.
  The caller and release guard check the GitHub release and exact main SHA.
  Independent release events, tag pushes and pull requests cannot start signing.
- The release must be non-draft and non-prerelease. Its tag must be a stable
  `vMAJOR.MINOR.PATCH` tag matching `[app].version` in `leptoskit.toml` and
  `Cargo.toml` `workspace.package.version`. The signed Android build uses the
  checked-in `build.json` counter as `versionCode` instead of an independent
  workflow input or repository variable.
- Before any repository script or candidate build executes, a trusted inline
  guard shell step in the workflow verifies that the published stable release tag
  resolves to `GITHUB_SHA` and that the commit is carried by the default branch
  (`main`). The trusted inline guard rejects mismatched refs, missing tags
  and non-main commits. A separate API check rejects drafts and prereleases. The published stable
  release tag resolves to main before candidate code runs. The subsequent
  credential-free `validate-release.sh` step also checks the checked-in
  `build.json` counter and workspace/application version match before any
  protected signing environment is used.
- Every checkout uses the immutable event commit `ref: ${{ github.sha }}` with
  `persist-credentials: false`. The workflow never checks out a release tag,
  branch name, workflow input or other arbitrary input ref. Only after the
  inline guard succeeds does it run `scripts/store/android/validate-release.sh`
  and the build jobs.
- The two signing jobs run on separate runners from the validated commit, with
  no Gradle or Cargo cache shared with another branch, and in separate
  protected environments.
- `workflow_dispatch` is **main-only and unsigned credential-free dry run
  only**. It must run from `refs/heads/main` and requires `dry_run: true` (the
  default). It has no protected environment, no secrets, no MonoSecret step,
  no signing credentials and no build or artifact upload; it validates the
  package, version, versionCode and Gradle signing/build contract for both
  targets and exits. A manual run from another ref or with `dry_run: false`
  fails before checkout.

The workflow grants `contents: read` and `actions: read` for retry checks. It never
writes GitHub contents, releases, pull requests or packages. The `android-store`
group serializes runs per event type and SHA with `cancel-in-progress: false`.
All `uses:` actions are pinned to full commit SHAs.

## Actual build and signing path

The supported phone release build in this repository is:

```sh
BUILD_VERSION_CODE=$(jq -r '.build' build.json)
leptoskit --app-target android build --release --build-number "$BUILD_VERSION_CODE"
```

`platforms/android/app/build.gradle.kts` reads `versionName` from the generated
`.leptoskit/android/version.properties`, takes `versionCode` from
`leptoskit.versionCode` (the checked-in `build.json` counter passed as the
`--build-number` value), and defines the release
signing config from `LEPTOSKIT_ANDROID_KEYSTORE`,
`LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD`, `LEPTOSKIT_ANDROID_KEY_ALIAS` and
`LEPTOSKIT_ANDROID_KEY_PASSWORD`. The pinned LeptosKit CLI 0.5.2 accepts
`LEPTOSKIT_ANDROID_KEYSTORE_BASE64` instead of a keystore path and writes the
decoded keystore to a private temporary file for that build, so no keystore is
placed in the checkout. Gradle writes the signed AAB to
`platforms/android/app/build/outputs/bundle/release/app-release.aab` and the
signed APK to
`platforms/android/app/build/outputs/apk/release/app-release.apk`.

The scripts refuse to continue if `platforms/android/app/build.gradle.kts` no
longer carries that signing contract, the package id
`com.whelmo.android`, `minSdk = 26`, `targetSdk = 36` or `compileSdk = 36`.
The Solana job gives the same supported build only its isolated
`LEPTOSKIT_SOLANA_*` values, remapped to Gradle's `LEPTOSKIT_ANDROID_*`
inputs for that one child process; it does not reuse the Play upload key and
rejects Play signing variables. The Play job rejects Solana signing variables.
If the supported build or signing contract
needs a change outside this workflow's scope, stop and update the build/Gradle
code deliberately rather than adding a second build path here.

The toolchain is pinned:

- LeptosKit CLI `0.5.2` from `scripts/install-leptoskit-cli.sh`, which checks
  the published release archive SHA-256 and repository SDK pin.
- JDK 17 via `actions/setup-java`, Rust targets `aarch64-linux-android` and
  `wasm32-unknown-unknown` from `rust-toolchain.toml`.
- Android SDK platform 36, build-tools 36.0.0, NDK `27.1.12297006`, CMake
  `3.22.1` (the pinned LeptosKit 0.5.2 Android release setup).
- bundletool `1.18.3` for `scripts/VerifyAndroidBundle.java`.
- Monosecret `0.5.4` and 1Password CLI `2.41.1` (the installer script is
  fetched from Monosecret commit `3412d329b0fa1faa3fd2ef9f2866da2924404c21`
  and checked against its pinned SHA-256).

## MonoSecret scopes and protected environments

The signing jobs use the isolated
[`scripts/store/android/monosecret.toml`](../../scripts/store/android/monosecret.toml).
It uses the 1Password provider `onepassword+token://quant` and reads the
signing values from the item **`android-store`** in the **`quant`** vault.
Profiles use `inherit = false` with `required = true` defaults, so no profile
inherits another profile's values or declarations. There are exactly two
isolated signing scopes. Neither can resolve publishing fields.

| Profile | Job/step | Fields resolved from `quant/android-store` |
| --- | --- | --- |
| `play_build` | Play AAB signing build | `LEPTOSKIT_ANDROID_KEYSTORE_BASE64`, `LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD`, `LEPTOSKIT_ANDROID_KEY_ALIAS`, `LEPTOSKIT_ANDROID_KEY_PASSWORD` |
| `solana_build` | Solana APK signing build | `LEPTOSKIT_SOLANA_KEYSTORE_BASE64`, `LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD`, `LEPTOSKIT_SOLANA_KEY_ALIAS`, `LEPTOSKIT_SOLANA_KEY_PASSWORD` |

Each profile also declares `OP_SERVICE_ACCOUNT_TOKEN` as an optional
(`required = false`), env-only (`providers = ["env"]`) ephemeral
(`ephemeral = true`) secret. It is not a `quant/android-store` field and is
never fetched from 1Password.

The workflow calls `monosecret --file scripts/store/android/monosecret.toml
--reason ... run --profile <profile> --include ... -- <script>` with explicit
`--include` flags naming only the four intended signing fields for that job.
The 1Password service account token is present only in the environment of
those `monosecret run` steps, never in a script argument, artifact, metadata
file, log or checkout file. Because `OP_SERVICE_ACCOUNT_TOKEN` is ephemeral and
excluded from `--include`, MonoSecret scrubs it from the build subprocess
environment even though the token was present on the parent `monosecret`
process. `scripts/store/android/build-and-verify.sh` also fails closed at
entry if `OP_SERVICE_ACCOUNT_TOKEN` is present at all, before sourcing
`common.sh` or any other script. Monosecret resolves only the selected profile
and the explicitly included fields, and the build scripts also reject
credential variables belonging to the other signer.

Configure two **protected GitHub environments** before enabling signing:

| Environment | Used by | Required protection |
| --- | --- | --- |
| `android-play-review` | Play AAB signing build job | Required reviewers (owner/release approver); deployment branches/tags limited to `main` only; environment secret `OP_SERVICE_ACCOUNT_TOKEN` |
| `android-solana` | Solana APK signing build job | Required reviewers; deployment branches/tags limited to `main` only; environment secret `OP_SERVICE_ACCOUNT_TOKEN` |

Use a 1Password service account token that can read only the `quant` vault's
`android-store` item (or one dedicated token per environment for rotation).
Do not put vault values in repository secrets, variables, environment files
or workflow files. The environment secret's name is `OP_SERVICE_ACCOUNT_TOKEN`.
The `workflow_dispatch` dry-run job uses no environment and no secret.

## Credential and release checklist

Set these **non-secret repository variables** (or pass the corresponding
certificate inputs for a manual dry run):

| Variable | Must be |
| --- | --- |
| `ANDROID_UPLOAD_CERT_SHA256` | Expected SHA-256 fingerprint of the Play upload certificate (64 hex characters; colons/spaces are normalized). Required for a release signing run only. |
| `ANDROID_SOLANA_UPLOAD_CERT_SHA256` | Expected SHA-256 fingerprint of the dedicated Solana dApp Store signing certificate. It must differ from the Play fingerprint. Required for a release signing run only. |

The version code is not a repository variable or workflow input. The scripts
read the checked-in `build.json` `build` counter from the validated commit and
require it to be a positive integer `1..2,100,000,000`; preparation and manual
replacement increments update that file as described in the
[release runbook](../release.md). Keep the Play code history: codes are
consumed permanently per package listing. The phone app's listing is
`com.whelmo.android`; the separate Wear OS host keeps the legacy
`dev.leptoskit.quant` package for now, so record each package's consumed codes
and never retag an existing release. A replacement build must use a higher
unused counter value for its listing. The Wear OS watch AAB is built separately
with its own `WATCH_VERSION_CODE` reserved in the release record; keep separate
Wear OS codes from the phone code.

Populate these fields in the `quant` vault's `android-store` item (field labels
must match the environment variable names Monosecret injects):

| Field label | What to store | Check before first run |
| --- | --- | --- |
| `LEPTOSKIT_ANDROID_KEYSTORE_BASE64` | Base64 of the Play upload keystore (single base64 string; `base64 -w0 upload.jks`). | Same package `com.whelmo.android` and upload identity as Play App Signing; keystore lives outside the repository. |
| `LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD` | Play upload keystore password. | Password matches the keystore; not a debug-key password. |
| `LEPTOSKIT_ANDROID_KEY_ALIAS` | Play upload key alias. | Not `androiddebugkey`; matches the keystore entry. |
| `LEPTOSKIT_ANDROID_KEY_PASSWORD` | Play upload key password. | Matches the alias's key entry. |
| `LEPTOSKIT_SOLANA_KEYSTORE_BASE64` | Base64 of a **separate** Solana dApp Store signing keystore (`base64 -w0 dappstore.jks`). | Keystore is distinct from the Play upload key; expected fingerprint is `ANDROID_SOLANA_UPLOAD_CERT_SHA256`; Solana store eligibility is confirmed before any portal submission. |
| `LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD` | Solana signing keystore password. | Matches the keystore; rotate independently of the Play key. |
| `LEPTOSKIT_SOLANA_KEY_ALIAS` | Solana signing key alias. | Not `androiddebugkey`; matches the keystore. |
| `LEPTOSKIT_SOLANA_KEY_PASSWORD` | Solana signing key password. | Matches the alias's key entry. |

Also check:

- [ ] `docs/store/google-play.md` and `docs/store/solana-dapp-store.md`
  prerequisites are not silently treated as complete; the workflow fails
  closed on missing or malformed `build.json`, workspace/application version
  mismatch, missing or equal certificate fingerprints, missing credential
  fields, wrong package/version, wrong tag/main ancestry or an unexpected
  signing certificate before secrets.
- [ ] The release record contains the exact commit, `app.version`, checked-in
  `build.json` version code, Play code history, upload certificate
  fingerprints, artifact SHA-256 values and a reference to the GitHub Actions
  signing run. Keep signing material and vault credentials out of logs,
  metadata and artifacts.
- [ ] No keystore, keystore password, vault token, local `.env`,
  `keystore.properties`, `*.jks`, `*.keystore`, `*.p12` or temporary signing
  file is committed or included in an artifact. Artifact staging accepts only
  the expected signed `.aab`/`.apk`, its `SHA256SUMS` and `metadata.json`;
  `scripts/store/android/check-archive.sh` also rejects duplicate ZIP entries,
  path traversal and signing-material filenames using the JDK jar tool.
- [ ] Protected environment reviewers are set and the deployment branch/tag
  rules allow only `main`. A manual dry run does
  not use either environment or any signing credential.

## Verification safeguards

`scripts/store/android/verify-artifacts.sh` checks:

- Archive: readable ZIP/JAR, non-empty, no duplicate entries, no path
  traversal, no signing-material filenames.
- AAB: runs `scripts/VerifyAndroidBundle.java` with bundletool 1.18.3, which
  validates the bundle manifest and signatures, requires one verified signer
  with the expected SHA-256 fingerprint, package `com.whelmo.android`,
  matching version name/versionCode, min SDK 26, target SDK 36, non-debuggable,
  `arm64-v8a` only, the expected guest container and no duplicate archive/
  guest entries; the script also binds the reported hash to the file bytes.
- APK: runs `apksigner verify --verbose --print-certs` and `aapt2 dump
  badging`, requires APK Signature Scheme v2/v3, exactly one signer matching
  the expected fingerprint, the expected package/version/versionCode, min SDK
  26, target SDK 36, non-debuggable and only `arm64-v8a`.
- Both: the pinned build command actually ran, the repository is clean, the
  staged artifact is outside the checkout and byte-identical to the verified
  build output, and packaging refuses extra files, symlinks or secret
  environment variables.

`scripts/store/android/build-and-verify.sh --dry-run` validates the package,
workspace/application version, checked-in `build.json` versionCode, clean
commit, Gradle signing/build contract and empty external output directory while
requiring that no signing credential variable is present. It invokes no build,
no signing tool and no artifact staging.

## Manual dry run and release

To rehearse the preflight, run the workflow by hand from `main` with the
default `dry_run: true` and the certificate fingerprints configured. No
credentials, environments or secrets are needed or exposed; it validates both
targets' contract and uploads no artifacts. `dry_run: false` and non-main refs
are rejected.

To release, review the MonoChange PR with the next unused code and verify
the configured certificates. Merge to `main` and let the trusted release
workflow publish `v<app.version>`. Approve only the intended signing jobs. Never
retag an existing release to replace a published build. See the
[release runbook](../release.md) for changeset preparation, tags, manual
replacement increments, separate Wear OS codes and Play code history. The
trusted inline guard verifies the published tag resolves to the validated main
commit before repository code runs. Signing alone never authorizes submission.
For the first Play release, follow the closed test procedure below. If a build
or verification fails, fix the inputs or signing setup and use a fresh higher
version code where applicable. Do not
reuse a consumed code or roll back by tagging an older commit. Keep the failed
run's public evidence and rotate any exposed credential.

### First Play release (Closed testing only)

Google does not offer a [managed publishing hold](https://support.google.com/googleplay/android-developer/answer/9859654?hl=en)
for the first release. Approval can make the build available to the selected
audience without another owner action. **Do not use Production or promote the
build publicly.** If Closed testing is unavailable or the owner cannot confirm
the track and its limited tester list, stop. There is no fallback track.

1. Complete the [listing and release gates](google-play.md) with the owner.
   Check the existing `com.whelmo.android` package, Play App Signing upload
   certificate and a higher unused `build.json` versionCode across uploaded
   phone bundles and all tracks, including testing. The Wear OS host keeps
   `dev.leptoskit.quant` and is a separate listing history; do not mix them.
2. Leave `ANDROID_PLAY_REVIEW`, `ANDROID_PLAY_APPROVAL` and
   `ANDROID_PLAY_REQUEST_SHA256` unset in both `android-play-review` and
   `android-play-submit`. Leave the repository selector
   `ANDROID_PLAY_PRIVATE_RUNNER` unset. Approve only the protected
   `build-play` signing job in `android-play-review` for the verified GitHub
   release. The manual dry run cannot sign. Stop if submission is requested.
3. Download `quant-android-play-aab` from that run. Verify `SHA256SUMS` and
   match `metadata.json` to the release commit, tag, package, version, code,
   upload certificate and AAB digest. Use those exact signed bytes.
4. In Play Console select [Closed testing](https://support.google.com/googleplay/android-developer/answer/9845334?hl=en)
   for the phone app. Restrict access to the owner-approved testers and
   prepare the release there. In **Publishing overview**, check the track,
   versionCode and entire change set. Stop if Production, another track or
   unrelated changes are included, or if the audience is uncertain.
5. Send only those changes for review. Monitor **Publishing overview** and the
   closed track. Record review approval and availability to opted-in testers
   separately. Neither establishes a public release or production history.

## Protected phone review

**Inactive.** Keep both opt-ins and private runner selectors unset. A 0.5.1
CLI remains blocked. Before activation, review and pin a released
CLI and matching SDK on the protected images, verify the planner and both artifact
commands against fixtures, and test the runner trust and recovery policy.
The two stores can run together or independently. The manual dry run cannot
enter either path. Neither path handles Wear OS.

### Provision before enabling

1. Restrict ephemeral Linux x64 runner groups to this repository's protected
   Android workflow on main. Use unique signing labels
   `whelmo-android-play-sign` and `whelmo-android-solana-sign`, with separate
   submission groups `whelmo-android-play-submit` and
   `whelmo-android-solana-submit`. Deny PRs, untrusted jobs and general runners
   access to those groups and mounts. Authenticate each runner to its own
   store's encrypted persistent storage outside Actions. An ordinary local
   directory is insufficient. Mount `/mnt/whelmo-android-<store>` as a private
   mode 0700 volume owned by the runner UID. Require atomic exclusive creation,
   durable writes, immutable artifacts, receipts and attempt/completion
   markers, no rollback, and private mutable CLI state under `attempted/state`.
   Enforce this at the storage service. Give signing runners no write access
   to submission state and submission runners read-only access to captured
   bytes. Never export the mount or credentials as CI artifacts or caches.
2. Supply root-owned immutable `/etc/whelmo/play.json` or
   `/etc/whelmo/solana.json` on both runners for the store. The JSON lock
   contains `lk_version` (stable X.Y.Z) and `lk_sha256` of the installed
   executable. Preinstall identical `lk` and `leptoskit` executables, MonoSecret
   0.5.4 and 1Password CLI 2.41.1. Preinstall the pinned Rust and Android
   SDK components on signing runners, including the NDK with `ANDROID_NDK_HOME`
   set. Protected review skips the signing-only download steps. Pin JDK 17 with jar and jarsigner, Android build-tools 36.0.0
   with aapt, aapt2 and apksigner on PATH, and bundletool 1.18.3 with
   `BUNDLETOOL_JAR` pointing to the root-owned jar matching the workflow hash.
   For Play, pin `play_config_sha256` of root-owned `/etc/whelmo/play.toml`.
   The fragment must contain exactly the following two lines with LF endings
   and a final newline. Other tracks, rollout settings and extra keys fail
   before signing.

   ```toml
   [publish.play]
   track = "production"
   ```

   Play preflight, submission and resume each use a fresh private directory.
   They read `leptoskit.toml` and `build.json` from the verified Git commit,
   check the build counter and append the fragment only to the isolated
   manifest. The CLI resolves the nearest manifest from this directory.
   `LEPTOSKIT_APP_TARGET=android` selects the phone target even though the
   project defaults to desktop. A temporary `bundletool` executable first
   on PATH invokes the same checksum-verified jar used by the Java verifier.
   Its version must be 1.18.3. Default publishing remains unconfigured.
3. For Solana require a reviewed, hardened `pina-rs/solana_kit` pin. Build
   with `mbx build --locked` from the audited full revision on a trusted host.
   Pin the absolute root-owned executable path in `publisher_bin`, its digest
   in `publisher_sha256`, stable version in `publisher_version` and full
   40-character commit in `publisher_revision`. Verify provenance outside CI.
   Never follow a moving branch or use a floating binary.
4. Keep signing tokens isolated. Add protected main-only environments
   `android-play-submit` and `android-solana-submit` with required reviewers
   and distinct read-only `OP_SERVICE_ACCOUNT_TOKEN` scopes. Each submission
   invokes MonoSecret once using [review.toml](../../scripts/store/android/review.toml).
   The Play item `quant/android-play-review` provides only
   `LEPTOSKIT_PUBLISH_PLAY_SERVICE_ACCOUNT` (service account JSON contents).
   The Solana item `quant/android-solana-review` provides only
   `LEPTOSKIT_PUBLISH_SOLANA_API_KEY` and `LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR`
   (JSON array of 64 bytes). Never supply paths or pass values on the command
   line. Preflight runs without the provider token or publishing credentials.

### Exact owner approval before merge

Review the listing, declarations, unused phone code, prior release and
[deployment gates](../deployment-plan.md) for each destination. Keep Play
review disabled unless the owner independently verifies a previously published
production release in Play Console. A closed test cannot satisfy
`production-exists`. For each later production review, keep managed publishing
**on** from submission through approval until the owner chooses to publish.
For Solana, confirm eligibility first, including the absence
of Solana functionality, first listing, KYB, the funded wallet, app NFT, mint,
publisher, spend and release text. **Approval makes Solana public.** Leave
the store disabled whenever any confirmation is unavailable.

For each approved store set the matching repository runner selector
`ANDROID_PLAY_PRIVATE_RUNNER` or `ANDROID_SOLANA_PRIVATE_RUNNER` to `true`.
It only selects infrastructure. Set the following variables identically in
that store's signing and submission environments. Repository or organization
review opt-ins and approvals are rejected.

- Set `WHELMO_RELEASE_PLAN=true` and either `ANDROID_PLAY_REVIEW=true` or
  `ANDROID_SOLANA_REVIEW=true`. Before signing and again at delivery each
  store requires a matching approved plan for `com.whelmo.android`, target
  and platform `android`, and its own distribution. Play requires
  `google-play` and Solana requires `solana-dapp-store`. The CLI pin must
  support the selected distribution. Cross-store plans fail closed.
- Follow [approved store requests](../release.md#approved-store-requests).
  Set `ANDROID_PLAY_REQUEST_SHA256` or `ANDROID_SOLANA_REQUEST_SHA256` in
  both environments for that store. Use the same digest as REQUEST_SHA256
  in its approval and retain the request archive beside the custody slots.
- For Solana set `ANDROID_PLAY_APP_CERT_SHA256`,
  `ANDROID_SOLANA_APP_MINT`, `ANDROID_SOLANA_PUBLISHER` and
  `ANDROID_SOLANA_WHATS_NEW`. The APK signer must differ from both Play
  certificates.
- The owner sets `ANDROID_PLAY_APPROVAL` or `ANDROID_SOLANA_APPROVAL` to
  the corresponding exact line below. Replace placeholders with the stable
  version, decimal build, reviewed release PR tree from
  `git rev-parse 'HEAD^{tree}'`, SHA-256 of the store's JSON lock, normalized
  certificate fingerprints and exact Solana values. Hash the release text
  as UTF-8 with no added newline. Use lowercase hex throughout for digests.
  Revoke stale approvals and clear both the opt-in and selector to disable
  a store after reconciliation. Never generate consent automatically.
- For Play, record the owner's actual confirmation time and expiry as
  ten-digit Unix seconds in UTC. The window starts at `ISSUED`, ends just
  before `EXPIRES` and cannot exceed 604800 seconds (seven days). Both
  environments must use the same window. The signing receipt binds it to
  the reviewed tree, package, version, build, request, final commit, run and
  AAB digest. Delivery checks it immediately before MonoSecret runs and
  again in the child before using the service account.

```text
confirmed:play:com.whelmo.android:v<VERSION>:<BUILD>:tree:<TREE>:lock:<LOCK>:<UPLOAD>:production-exists:declarations:managed-publishing-on:review-only:request:<REQUEST_SHA256>:issued:<ISSUED>:expires:<EXPIRES>
confirmed:solana:com.whelmo.android:v<VERSION>:<BUILD>:tree:<TREE>:lock:<LOCK>:<APK>:<UPLOAD>:<PLAY_APP>:<MINT>:<PUBLISHER>:<NOTES_SHA256>:eligible:first-listing:kyb:wallet-funded:spend-approved:app-nft:release-approved:public-on-approval:request:<REQUEST_SHA256>
```

### Retry and recovery

The signed job captures the verified artifact and receipt in
`<store>-<build>` before staging cleanup. The receipt binds approval, final
commit, original run ID and digest. Keep the release record and store-side
status separately. On failure rerun the original workflow for that SHA.
The release guard rechecks the immutable tag and originating publication.
Successful signing is skipped. Credential-free preflight rechecks the receipt,
artifact signature, package, version, code, digest and plan. A completed slot
skips delivery. An existing attempt requires the original nonempty private
state and `--resume`. A missing or conflicting receipt, missing prior attempt
or ambiguous state stops delivery. Preserve all evidence and reconcile with
the store and owner. Never delete a claim, re-sign, re-upload, or spend again
to clear an uncertain outcome.

Play completion requires CLI success and a private SDK receipt at
`attempted/state/com.whelmo.android-production-<BUILD>.json`. Keep both
directories at 0700 and the single regular receipt at 0600, owned by the
runner. Links are forbidden. The receipt must match the package, production
track, version, integer build and lowercase AAB SHA-256, contain a nonempty
edit ID, confirm the attempt and record one of these observations.

- `IN_REVIEW` means review is underway with managed publishing enabled.
- `APPROVED_NOT_PUBLISHED` means the owner still controls publication.
- `PUBLISHED` means **already live**. Check Play Console immediately.
  A valid receipt triggers this warning even on CLI failure. The failed
  job stays failed.

Never print the receipt, edit ID or provider logs. A confirmed attempt
without an observation can only resume with the pinned CLI's read-only
`--resume`. Missing, conflicting or unsafe state blocks recovery. If the
approval expires after capture, stop and reconcile manually with the owner.
Do not change the original window or replace the retained bytes. A completed
retry validates the saved observation and skips delivery without querying
Play again. Check current status in Play Console before taking any action.
The workflow never requests public Play rollout.

Solana review has no equivalent manual release gate. Offline
tests exercise these contracts with mocks, including interrupted attempts.
They provide no evidence of live eligibility, account state or deployment.

## Solana dApp Store updates

**Disabled.** Only for `com.whelmo.android`, after the owner has published
its first listing by hand or through
[protected phone review](#protected-phone-review). An approved update spends
from the publisher wallet and is public once the store approves it. Play is
unaffected.

Updates use `solana-kit-publisher` 0.1.5 from `pina-rs/solana_kit` commit
`d96d82f28a328bc8f2689a87f8bd0a57297608d6`, the merge of #241 on main.
[update.sh](../../scripts/store/android/update.sh) refuses any other version
or revision, even with the same binary, before anything changes. Repin both
there and in the runner lock together; the owner then approves the new lock.

The pinned publisher reads a local APK of up to 256 MiB (268,435,456 bytes).
That is its local ceiling only. It says nothing about the size the store
accepts.

### What gets submitted

[classify-changes.sh](../../scripts/store/android/classify-changes.sh)
compares the release with the confirmed shipped one.

| Route | Examples | Store action |
| --- | --- | --- |
| `native` | `platforms/android`, crates the phone host builds, the locked crates Cargo compiles for it, the icons and splash Android draws, the Android target and `[codepush]` in `leptoskit.toml`, the Rust toolchain, `.cargo`, the CLI pin, the build script, and the build jobs' runner, Rust, Android SDK, NDK, build-tools, JDK, CLI and build steps | Update, after approval |
| `guest` | `quant_app` and its own dependencies, `assets/app`, assets the guest loads | None |
| `unrelated` | Docs, other CI, other platforms and services, release version bumps, desktop-only assets and locked crates, other platforms' icon tables, CI-only build steps | None |

What counts follows what the Android build actually reaches:

- **Locked crates.** A lock entry that no platform's edges reach from the
  phone host is settled at once. One they do reach is native only if
  `cargo metadata --filter-platform aarch64-linux-android --all-features`
  from `platforms/android` compiles it, or a build script or proc macro on
  the way pulls it in on the build machine. A macOS-only crate such as
  `leptoskit_appkit` is not native. Only the signing job's route step asks
  Cargo, which may download crate manifests to answer. If it cannot answer,
  the run stops, unless another change is native anyway. The submission
  runner never runs Cargo: for these lock entries only, it relies on the
  signing job's native route (see [Approve each update](#approve-each-update)).
- **Assets.** A file under `assets` reaches what names it or one of its
  directories: a `leptoskit.toml` key, or a file whose own route applies,
  such as the phone host or a crate it builds. Android draws
  `[app.icons.android]`, else `[app.icons].image`, else `app.icon`, so
  `[app.icons.macos]` and other platforms' icon tables never reach it. The
  desktop tray icon and `assets/brand/readme.md` are not native.
  Documentation loads nothing, and a file that nothing names reaches nothing.
- **Build jobs.** The `build-play` and `build-solana` jobs count through the
  signed build step. Step and job names are ignored. A checkout that only
  sets `ref`, `fetch-depth`, `fetch-tags` or `persist-credentials` is CI
  only. So is a step that only runs repository scripts that reach nothing
  (the approval gates and the Monosecret and 1Password setup), a read-only
  check, or a verifier whose `$GITHUB_ENV` exports only code that reaches
  nothing reads, such as bundletool. Steps that set up Rust, the SDK, NDK,
  JDK or CLI, write `$GITHUB_PATH`, or build are native, as are the job's
  runner and environment.

A path, manifest key, lock entry, build step or shipped link without a rule,
or an asset named by a file without one, stops the run. So does a step
nothing recognizes or an export nothing in the repository reads. Add the rule
in the change that needs it; an unclassified change never spends.

**CodePush does not reach store installs.** `[codepush]` is off and the only
delivery path is the disabled [internal cohort](internal-codepush.md). A
guest-only change reaches Solana dApp Store users with the next native release.

On a pull request, the `check (ubuntu-latest)` job in
[ci.yml](../../.github/workflows/ci.yml) fails a native change unless the
pull request adds or edits a changeset whose front matter is
`quant_app: major`, `quant_app: breaking`, or the object form with
`bump: major`. Malformed front matter in such a pull request fails as well.
At release a native change also needs a higher major version and, since the
shipped release, a MonoChange release record that consumed such a changeset.
The version alone is not proof. **Keep `check (ubuntu-latest)` required in
the `main` ruleset**; the workflow alone cannot block a merge.

### Enable it

1. Keep `ANDROID_SOLANA_REVIEW` and `ANDROID_SOLANA_PRIVATE_RUNNER` unset.
   Updates refuse to run alongside first-listing review, or for a version
   code that review already holds.
2. Provision the `whelmo-android-solana-submit` runner group,
   `/mnt/whelmo-android-solana` volume and `/etc/whelmo/solana.json` lock as
   under [provisioning](#provision-before-enabling). The lock pins
   `publisher_bin`, `publisher_sha256`, `publisher_version` and
   `publisher_revision`, exactly `0.1.5` and the commit above. The runner
   also needs git, gh, jq, `mountpoint`, JDK 17 `jar`, and build-tools 36.0.0
   `apksigner` and `aapt2`. Keep Cargo and crate registry access off it.
   MonoSecret 0.5.4 resolves the two `quant/android-solana-review` fields
   through [review.toml](../../scripts/store/android/review.toml).
3. In both `android-solana` and `android-solana-submit` set
   `ANDROID_SOLANA_UPDATE=true` and `ANDROID_SOLANA_SHIPPED` to the release
   live on the store, `live:com.whelmo.android:v<VERSION>:<BUILD>:<COMMIT>`,
   with the full SHA of its published tag. In `android-solana-submit`, with
   required reviewers and deployments limited to `main`, also set
   `ANDROID_SOLANA_APP_MINT`, `ANDROID_SOLANA_PUBLISHER` (the signing wallet),
   `ANDROID_SOLANA_WHATS_NEW` and `ANDROID_PLAY_APP_CERT_SHA256`. Repository
   or organization values are rejected.

### Approve each update

The signing job routes the release without credentials. For a native release
its summary shows the APK SHA-256, and the protected job waits for review.
Before approving the deployment, set `ANDROID_SOLANA_UPDATE_APPROVAL` in
`android-solana-submit` to exactly this line. Hash the release notes as UTF-8
with no added newline, take the lock digest of `/etc/whelmo/solana.json`,
and use lowercase hex. Never generate the line automatically.

```text
confirmed:solana-update:com.whelmo.android:v<VERSION>:<BUILD>:<COMMIT>:shipped:v<SHIPPED_VERSION>:<SHIPPED_BUILD>:<SHIPPED_COMMIT>:apk:<APK_SHA256>:cert:<SOLANA_CERT>:mint:<MINT>:publisher:<PUBLISHER>:notes:<NOTES_SHA256>:lock:<LOCK_SHA256>:spend-approved:public-on-approval
```

The signing job also passes on a native route as its own job output,
`native:<PACKAGE>:<SHIPPED_COMMIT>:<COMMIT>:<APK_SHA256>:<RUN_ID>`. Nothing
else supplies it: no artifact, variable or input. Preflight and submission
each require exactly that line for this package, shipped release, release,
build digest and run.

Before it touches the volume, the job rechecks the publication, release,
shipped release, classification and MonoChange evidence, and the downloaded
APK against the build digest, signer, package, version and ABI. It classifies
every change again itself. Only lock entries that Cargo would decide take the
signing job's route instead, and an unknown change still stops it. It also
requires that exact approval. Only then does MonoSecret resolve the API key
and keypair, once. The key is piped and the keypair passed on a file
descriptor to the publisher, in an empty environment. Publisher and
MonoSecret output is discarded: it is never logged or stored.

### Retry and recovery

Each version code has one slot, `solana-update-<BUILD>`, created exclusively
just before the publisher starts and never removed. Completion needs the
publisher's success and its strict checkpoint reporting `submitted: true` for
the expected release. A rerun skips a completed slot. **Nothing resumes.** A
failed, interrupted or unconfirmed attempt stops every rerun, as does a
submission step that ran without leaving a slot. Reconcile with the Publisher
Portal and the checkpoints under the slot's `state`. Never delete a slot,
retry or spend again to clear an uncertain outcome.

After the store publishes an update, set `ANDROID_SOLANA_SHIPPED` to that
release in both environments. Until then the next update refuses to start.
After reconciling a rejected or abandoned slot by hand, create `closed` in it
to release the next version code.

The mocked tests are `bash scripts/tests/test-android-solana-update.sh`; they
need cargo, and resolve the fixture from a local registry without network. They
show nothing about the live portal, its certificate format, the wallet or the
runner.

## Offline tests

Run the offline test suite without credentials, network, downloads, builds or
real store actions:

```sh
bash scripts/tests/test-android-store.sh
```

The tests use temporary fixture repositories, synthetic archives created with
JDK tools and mocked Java/apksigner/aapt2/leptoskit tools. They check workflow
policies and action pins, the trusted inline guard ordering and checkout
restrictions, explicit per-job `--include` lists, the isolated two-profile
MonoSecret manifest and its optional env-only ephemeral
`OP_SERVICE_ACCOUNT_TOKEN` declaration, main-only credential-free unsigned dry
runs, release/tag/main gating, package/version/signer failures, artifact
duplicate/signing-material checks, build/sign staging isolation, packaging
metadata, and that staged artifacts and logs contain no signing secrets. When
the `monosecret` CLI is available, an offline dummy fixture using only the
`env` provider (no 1Password, network or real secrets) runs the real CLI to
prove that the excluded ephemeral `OP_SERVICE_ACCOUNT_TOKEN` is scrubbed from
the child environment while only the intended signing fields remain.
