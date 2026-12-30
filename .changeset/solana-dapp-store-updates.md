---
quant_app: patch
---

# Disabled Solana dApp Store updates after the first listing

Add an update path for `com.whelmo.android`, off by default. It submits a release to the Solana dApp Store only when native Android code changed since the release the owner confirmed is live, and only after the owner approves that exact APK. It never resumes or retries an uncertain attempt. A pull request with a native Android change now needs a `major` or `breaking` changeset.
