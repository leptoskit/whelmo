#!/usr/bin/env python3
"""Stages the watch app's Swift packages from the pinned Leptoskit release.

Only a Mac can build the watch app, but the step that first breaks when the pin
moves is this copy and patch, which runs anywhere with Cargo, jq and rsync.
"""

import re
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
WATCH = ROOT / "platforms/watchos"
STAGED = re.compile(r'"\.\./\.\./\.leptoskit/watchos/swift-sdk/([^"]+)"')


class StageSdk(unittest.TestCase):
    def test_the_pinned_release_has_all_that_the_watch_project_links(self):
        linked = set(STAGED.findall((WATCH / "WatchHost.xcodeproj/project.pbxproj").read_text()))
        self.assertIn("leptoskit_plugin_health", linked)

        with tempfile.TemporaryDirectory() as folder:
            staged = Path(folder)
            run = subprocess.run(
                ["sh", WATCH / "stage-sdk.sh", staged], capture_output=True, text=True, check=False
            )
            self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
            missing = sorted(path for path in linked if not (staged / path).exists())
            self.assertEqual(missing, [])
            manifests = {path.parent.name for path in staged.glob("*/Package.swift")}
            self.assertLessEqual({path for path in linked if "/" not in path}, manifests)


if __name__ == "__main__":
    unittest.main()
