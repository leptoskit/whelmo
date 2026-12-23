# Mac App Store review

**Disabled by default.** Leave `MAS_PRIVATE_RUNNER` unset until all gates below
are met. The current SDK pin `0.5.1` is blocked. The only caller is the verified
MonoChange publication in [release.yml](../../.github/workflows/release.yml).
The [Developer ID route](macos-ci.md) remains independent. This route has no
manual dispatch, download, notarization, public release or CodePush step.

## Before enabling

1. Review and pin a compatible LeptosKit SDK and matching CLI. Verify the exact
   installed binary against its trusted release digest on both runner images.
   Exercise the `desktop` / `macos` / `mac-app-store` approved request planner, native
   unsigned build, single-executable store packager and Apple PKG preflight,
   submission and resume contracts in isolation. Verify the packager validates
   the profile, executable sandbox, signatures and installer chain, and that
   Apple resume cannot upload. The offline mocks cannot establish those facts.
2. Audit **this release tree** for sandbox compatibility. Exercise capture,
   storage, networking and device access without the whelmo helper or daemon,
   including denied permissions and cold starts. Confirm there is no dependency
   on spawning a CLI, installing a service, unsandboxed access or an extension.
   If any feature needs these, or additional entitlements or privacy prompts,
   keep the route off and review the product change separately. An owner must
   sign off on this audit even if the bundle structure check passes.
3. The account owner must complete Apple onboarding and provide the actual
   macOS listing, localized metadata, description, release notes, Mac screenshots,
   review contact and access instructions, privacy answers, category and export
   declarations in App Store Connect. Confirm the macOS version on shared record
   `6848247378` uses **manual release**. Confirm team `3DM9TGDHP3`, bundle
   `dev.leptoskit.quant` and an unused shared `build.json` number. Build 1 is
   consumed. Never infer missing answers from the iOS listing or mock fixture.
4. Create main-only protected environments `mac-app-store-sign` and
   `mac-app-store-review` with required owner review. Restrict their dedicated
   Apple silicon runner groups `whelmo-mac-app-store-sign` and
   `whelmo-mac-app-store-review` to this reusable workflow on protected main.
   Deny PRs, forks, other workflows and interactive access. Use fresh job
   workspaces with Xcode 26+, the pinned SDK and CLI, Python 3.11+, the Apple
   system tools (BSD stat and find), jq, gh, MonoSecret 0.5.4 and the verified
   1Password CLI 2.43.0. Disable debug tracing and runner snapshots.
5. Mount authenticated private persistent storage at
   `/Volumes/whelmo-mac-app-store` on both groups. It must be a separate
   filesystem, mode 0700, owned by the job user. Enforce atomic exclusive mkdir,
   durable writes, immutable closed files and no deletion or rollback on the
   storage service. Allow only signing to create build slots, packages and
   receipts. Allow only review to add attempt and completion markers. Both must
   see the same state immediately. Local mount checks cannot enforce these ACLs.
6. Provision the two signing identities with private keys through MonoSecret
   on the signing runner only. Restrict key use to the trusted signing tools.
   Require exactly one valid match for each public certificate label. Place the
   reviewed `Store.entitlements` at
   `/Library/Application Support/whelmo/Store.entitlements`. It must contain
   only boolean `com.apple.security.app-sandbox=true`,
   `com.apple.application-identifier=3DM9TGDHP3.dev.leptoskit.quant`,
   `com.apple.developer.team-identifier=3DM9TGDHP3` and optionally boolean
   `com.apple.security.network.client=true`. Omit the network key when false.
7. Provide a separate least-privilege environment secret
   `OP_SERVICE_ACCOUNT_TOKEN` for each job. The
   [dedicated manifest](../../scripts/store/mac-app-store/monosecret.toml)
   uses the `quant` vault. The signing scope resolves only
   `MAS_PROVISIONING_PROFILE_BASE64` from `mac-app-store-signing`. The submission
   scope resolves only `LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID`,
   `LEPTOSKIT_PUBLISH_APPLE_KEY_ID` and `LEPTOSKIT_PUBLISH_APPLE_KEY` from
   `mac-app-store-submission`. Never expose keys to the build or preflight.
   Keep private keys, profiles and packages out of Actions artifacts and logs.

## Approval before merge

Use matching protected variables in both environments. Set `MAS_REVIEW=true`,
`WHELMO_RELEASE_PLAN=true` and `MAS_TEAM_ID=3DM9TGDHP3`. Set
`MAS_APP_IDENTITY` to the full public `Apple Distribution: … (3DM9TGDHP3)`
label and `MAS_INSTALLER_IDENTITY` to the corresponding
`3rd Party Mac Developer Installer: … (3DM9TGDHP3)` label.
Set `MAS_CATEGORY` to the approved `public.app-category.*` value and
`MAS_ENCRYPTION` to the approved boolean for `ITSAppUsesNonExemptEncryption`.
Set `MAS_NETWORK_CLIENT` to the approved outbound network boolean.
The two booleans must be literal `true` or `false`.

Set `MAS_PROFILE_SHA256`, `MAS_ENTITLEMENTS_SHA256` and `MAS_LK_SHA256` to the
lowercase SHA-256 of the decoded Mac App Store profile, reviewed entitlements
and CLI binary. For LABELS hash the exact two labels including final newline
with `printf '%s\n%s\n' "$MAS_APP_IDENTITY" "$MAS_INSTALLER_IDENTITY" | shasum -a 256`.
Choose a short approval window covering the expected run and recovery.
Set `MAS_EXPIRES` to its ten-digit Unix expiry time.

Follow [approved store requests](../release.md#approved-store-requests)
for the private `mac-app-store` archive. Set `MAS_REQUEST_SHA256` to its
raw request digest in both environments. Use that value for REQUEST_SHA256
and keep it unchanged through recovery.

Only after checking every declaration, the owner sets `MAS_APPROVAL` to this
single line with the placeholders replaced. TREE is the result of
`git rev-parse 'HEAD^{tree}'` on the exact reviewed release PR head. TAG
includes the leading v. Use the matching values above in order.

```text
confirmed:mac-app-store:desktop:macos:6848247378:dev.leptoskit.quant:3DM9TGDHP3:TAG:BUILD:tree:TREE:CATEGORY:ENCRYPTION:NETWORK:PROFILE_SHA256:ENTITLEMENTS_SHA256:LABELS:LK_SHA256:EXPIRES:sandbox-capture-audited:no-daemon:mac-screenshots:manual-release:request:REQUEST_SHA256
```

Never set `MAS_APPROVAL` or `MAS_REVIEW` at repository or organization level.
Set the repository routing switch `MAS_PRIVATE_RUNNER=true` last. After merge,
each job checks the original main publication, final commit, tag and tree and
requires a matching store plan. The dedicated generator writes approved Mac
metadata before the unsigned build. The signing job checks the single app,
reserves the build and retains the signed PKG. Review preflights those bytes
without credentials before resolving its submission scope. Apple approval
still requires a separate owner decision to release to customers.

## Evidence and recovery

Record the approved tree, expiry, pin hashes, release URL, final commit, run ID,
build, receipt SHA-256 value for the package and Apple review status privately.
Rerun failed jobs only on the originating run. Each `build-N` slot binds
`whelmo.pkg` and its digest to the exact approval, final SHA and run ID.
A complete receipt skips signing. An exclusive `attempted` directory precedes
any upload and forces `--resume` with the same verified package. A `completed`
marker skips submission. Missing or inconsistent evidence, expired approval,
a partial claim or an ambiguous attempt without a marker requires owner
reconciliation against trusted storage and Apple. Never delete a claim,
replace the package, retag or submit new bytes for that build. If recovery
cannot be proven, prepare a fresh release and higher build.

Run `bash scripts/tests/test-mac-app-store.sh` on macOS for the offline fixture.
It uses the real plist generator and fake delivery tools. It does not validate
production access, private storage guarantees, Apple acceptance or runtime
sandbox compatibility.
