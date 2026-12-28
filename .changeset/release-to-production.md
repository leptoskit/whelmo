---
quant_app: patch
---

# Deploy authenticated releases to production

After a verified MonoChange publication, deploy that exact released commit to the website and relay through the shared, main-only production workflow. Manual main-only deployments remain available, each target keeps its own protected environment and token, and reruns skip completed targets while retrying failed ones.
