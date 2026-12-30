---
quant_app: minor
---

# The command is now `whelmo`

- Type `whelmo` where you typed `quant`: `whelmo status`, `whelmo rewind save 10m`, `whelmo approve <code>`. The apps and every message show the new name.
- The background program is `whelmod`; on Windows that is `whelmod.exe`.
- `quant` still works when you install with Cargo, so login services, agents and scripts you set up before carry on.
- If you use the Mac app's own copy of the command, run `/Applications/Quant.app/Contents/MacOS/whelmo service install` once after updating. macOS may ask for its permissions again.
- Your vault, settings and pairings stay where they are.
