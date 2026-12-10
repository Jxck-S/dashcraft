import unittest
from unittest.mock import mock_open, patch

from ci_scope import FULL_OS_MATRIX, main, requires_rust, select_scope


class ScopeTests(unittest.TestCase):
    def test_frontend_changes_with_release_notes(self):
        self.assertFalse(requires_rust([
            "app/src/components/report/Canvas.svelte",
            "app/src/lib/client.ts",
            "app/src/app.css",
            "app/static/icon.svg",
            "app/tests/markdown.test.ts",
            "app/package-lock.json",
            "app/vite.config.ts",
            "CHANGELOG.md",
            "docs/DEVLOG.md",
        ]))

    def test_generated_contracts_keep_rust_validation(self):
        for path in ("app/src/lib/ops.gen.ts", "app/src/lib/bindings.ts"):
            with self.subTest(path=path):
                self.assertTrue(requires_rust(["app/src/App.svelte", path]))

    def test_core_dependencies_fixtures_and_unknown_paths_keep_rust(self):
        for path in (
            "Cargo.lock",
            "Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "crates/pbi-ai/prompts/explain.md",
            "reference/examples/acme-outfitters/expected.json",
            "app/src-tauri/src/lib.rs",
            ".github/workflows/ci.yml",
            ".github/scripts/ci_scope.py",
            "scripts/license-inventory.py",
            "docs/COMMANDS.md",
            "docs/AI.md",
            "THIRD_PARTY_NOTICES.md",
            "app/new-build-config.json",
        ):
            with self.subTest(path=path):
                self.assertTrue(requires_rust(["app/src/App.svelte", path]))

    def test_requires_rust_without_relevant_paths_is_conservative(self):
        self.assertTrue(requires_rust([]))
        self.assertTrue(requires_rust(["docs/DEVLOG.md"]))

    def test_renamed_core_file_is_not_hidden_by_frontend_destination(self):
        self.assertTrue(requires_rust([
            "crates/pbi-model/src/example.rs",
            "app/src/example.ts",
        ]))

    def test_docs_and_workflow_config_only_skip_build_jobs(self):
        for paths in (
            ["docs/DEVLOG.md", "CHANGELOG.md"],
            [".github/workflows/release.yml"],
            [".github/workflows/fuzz.yml", "docs/ci.md"],
            [".github/dependabot.yml"],
            [".github/actionlint.yaml"],
        ):
            with self.subTest(paths=paths):
                self.assertEqual(
                    select_scope(paths, app_exists=True, fuzz_exists=True),
                    {"rust": False, "app": False, "fuzz": False, "os_matrix": FULL_OS_MATRIX},
                )

    def test_build_affecting_changes_keep_build_jobs(self):
        for paths in (
            [".github/workflows/ci.yml"],
            [".github/workflows/screen-reader.yml", "docs/ci.md"],
            ["docs/COMMANDS.md"],
            ["crates/pbi-dax/FUNCTIONS.md"],
            ["fuzz/fuzz_targets/xpress9.rs"],
            [],
        ):
            with self.subTest(paths=paths):
                self.assertEqual(
                    select_scope(paths, app_exists=True, fuzz_exists=True),
                    {"rust": True, "app": True, "fuzz": True, "os_matrix": FULL_OS_MATRIX},
                )
        self.assertEqual(
            select_scope(["app/src/App.svelte"], app_exists=True, fuzz_exists=True),
            {"rust": False, "app": True, "fuzz": False, "os_matrix": FULL_OS_MATRIX},
        )
        self.assertEqual(
            select_scope(None, app_exists=True, fuzz_exists=False),
            {"rust": True, "app": True, "fuzz": False, "os_matrix": FULL_OS_MATRIX},
        )

    def test_only_pull_requests_into_dev_run_on_ubuntu_only(self):
        rust = ["crates/pbi-dax/src/lib.rs"]
        for event_name, base_ref, matrix in (
            ("pull_request", "dev", ["ubuntu-latest"]),
            ("pull_request", "main", FULL_OS_MATRIX),
            ("push", "", FULL_OS_MATRIX),
            ("workflow_dispatch", "", FULL_OS_MATRIX),
        ):
            with self.subTest(event_name=event_name, base_ref=base_ref):
                scope = select_scope(
                    rust, app_exists=True, fuzz_exists=True, event_name=event_name, base_ref=base_ref
                )
                self.assertEqual(scope["os_matrix"], matrix)

    def test_missing_app_cannot_skip_both_validation_jobs(self):
        output = mock_open()
        with (
            patch.dict("os.environ", {"BASE_SHA": "a" * 40, "GITHUB_OUTPUT": "unused"}, clear=True),
            patch("ci_scope.changed_paths", return_value=["app/package.json"]),
            patch("ci_scope.Path.is_file", return_value=False),
            patch("builtins.open", output),
            patch("builtins.print"),
        ):
            main()
        output().write.assert_called_once_with(
            'rust=true\napp=false\nfuzz=false\nos_matrix=["macos-15","windows-latest","ubuntu-latest"]\n'
        )


if __name__ == "__main__":
    unittest.main()
