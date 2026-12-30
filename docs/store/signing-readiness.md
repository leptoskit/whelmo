# Store signing readiness

A release pull request should not look ready while an iOS or Play signing
environment has no `OP_SERVICE_ACCOUNT_TOKEN`. Two pieces report this for the
existing whelmo signing environments:

- [`signing-readiness.yml`](../../.github/workflows/signing-readiness.yml) runs on every main push
  and on manual dispatch from main. One job per required signing environment receives a boolean
  saying whether the token exists.
- The `Store signing readiness` check in [`ci.yml`](../../.github/workflows/ci.yml) passes at once
  for ordinary pull requests. For `chore/monochange-quant-app` it requires that the release commit's
  parent is current main and that the newest readiness run for that exact commit succeeded. This
  includes CI dispatched by `release.yml` on the release branch because GitHub can suppress or hold
  bot-created pull request events.

| Environment           | Checked when | Existing manifest contract                 |
| --------------------- | ------------ | ------------------------------------------ |
| `ios-store`           | always       | `quant` vault item `ios-store` (unchanged) |
| `android-play-review` | always       | `quant` vault item `android-store` (unchanged) |

The readiness workflow covers iOS and Google Play signing only. It does not
check `android-solana`, `macos-store`, `mac-app-store-sign`,
`mac-app-store-review`, review/submission environments, or internal CodePush
environments. It never reads or changes the `quant` vault field contracts in
[`scripts/store/ios/monosecret.toml`](../../scripts/store/ios/monosecret.toml)
and [`scripts/store/android/monosecret.toml`](../../scripts/store/android/monosecret.toml);
existing item names, profile names, scopes and field labels stay exactly as
documented for [iOS](ios-ci.md) and [Android](android-ci.md).

## Presence is not validity

A green check means GitHub holds a non-empty secret of the right name in each
required environment. It does **not** show that the token works, can read its
1Password item, or that the certificates, keys and profiles in that item are
complete or unexpired. It also does not cover:

- review and submission environments, or internal CodePush environments
- runner availability, such as a hosted macOS job that GitHub never assigns
- a secret changed after the check ran
- Solana, Developer ID macOS or Mac App Store signing environments

GitHub may send the secret to the runner to evaluate the boolean. No step receives its value, and
the readiness workflow has no checkout, third-party actions, outputs or token permissions. The CI
check job has no checkout, no secret reference, no environment and no write permission; it only
uses the read-only workflow token to read Actions and repository metadata.

Release signing stays unchanged: `release.yml` publishes the GitHub release
and calls the signed iOS and Android verification workflows with
`workflow_call`. Those workflows have no push, tag or release trigger, so a
stable release made by `GITHUB_TOKEN` still signs once and cannot start a
duplicate run. Signing readiness only records token presence and never signs or
publishes.

## Rollout

Do these in order. Steps 1, 2 and 5 are repository settings for the owner; no
workflow changes them.

1. **Restrict deployment branches** to `main` for `ios-store` and
   `android-play-review` before storing any token. Create either environment
   first if it is missing and restrict it before the first readiness run; a
   missing environment referenced by a job can be created without
   restrictions. An unrestricted environment lets a workflow on any branch use
   its secrets, and this workflow cannot prevent that. Under **Settings →
   Environments**, choose **Selected branches and tags** and add only the
   branch `main`.
2. Add a distinct `OP_SERVICE_ACCOUNT_TOKEN` to each environment as described
   for [iOS](ios-ci.md) and [Android](android-ci.md). Keep no repository or
   organization secret with that name: the first readiness job fails if one
   exists. Keep the existing `quant` vault field labels unchanged; the token
   only needs read access to the existing item.
3. Merge the workflows. Run `gh workflow run signing-readiness.yml --ref main`
   and confirm that both readiness jobs succeed and the fallback job rejects no
   inherited secret.
4. Confirm that the next `chore/monochange-quant-app` release pull request
   reports `Store signing readiness`.
5. Add `Store signing readiness` to the required status checks of the `main`
   protection ruleset. Until then a failure is visible but does not block
   merging. Open pull requests need a new CI run from a push, reopen or release
   workflow dispatch to report the check.

### Approval rules and deployment history

A required reviewer on a signing environment also holds its readiness job on
every main push. The pull request check waits ten minutes and then fails.
Approve the readiness run, then re-run the failed CI job. Each readiness job
also adds an entry to its environment's deployment history.

## Recovering from a failure

1. Read the failed job in the newest `signing-readiness` run and fix that environment.
2. Run `gh workflow run signing-readiness.yml --ref main` and wait for it to finish. Do not use
   **Re-run** on the old run; the check rejects results from re-runs.
3. Re-run the failed `Store signing readiness` job on the release pull request.

If the check says the release base is not current main, wait for the `release`
workflow to refresh `chore/monochange-quant-app`. It dispatches CI again. If no
readiness run exists for a base commit created by a token-made merge, dispatch
`signing-readiness.yml` on main and re-run the CI check.

Run `bash scripts/tests/test-signing-readiness.sh` for the offline fixtures.
