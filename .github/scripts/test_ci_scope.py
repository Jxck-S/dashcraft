import json
import unittest
from unittest.mock import mock_open, patch

from ci_scope import main, requires_rust, select_scope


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

    def test_empty_or_docs_only_ranges_default_to_full_validation(self):
        self.assertTrue(requires_rust([]))
        self.assertTrue(requires_rust(["docs/DEVLOG.md"]))

    def test_renamed_core_file_is_not_hidden_by_frontend_destination(self):
        self.assertTrue(requires_rust([
            "crates/pbi-model/src/example.rs",
            "app/src/example.ts",
        ]))

    def test_workflow_only_changes_skip_rust_and_app_builds(self):
        for paths in (
            [".github/workflows/release.yml"],
            [".github/workflows/fuzz.yml", "docs/ci.md"],
            [".github/dependabot.yml"],
            [".github/actionlint.yaml"],
        ):
            with self.subTest(paths=paths):
                scoped = select_scope(paths, app_exists=True, event_name="pull_request", base_ref="main")
                self.assertFalse(scoped["rust"])
                self.assertFalse(scoped["app"])

        # Pure docs without a workflow/config file remain conservative.
        docs_only = select_scope(["docs/DEVLOG.md"], app_exists=True, event_name="pull_request", base_ref="main")
        self.assertTrue(docs_only["rust"])
        self.assertTrue(docs_only["app"])

    def test_os_matrix_tiers_dev_pull_requests_to_ubuntu(self):
        pr_dev = select_scope(["crates/pbi-dax/src/lib.rs"], app_exists=True, event_name="pull_request", base_ref="dev")
        self.assertEqual(json.loads(pr_dev["os_matrix"]), ["ubuntu-latest"])

        pr_main = select_scope(["crates/pbi-dax/src/lib.rs"], app_exists=True, event_name="pull_request", base_ref="main")
        self.assertEqual(json.loads(pr_main["os_matrix"]), ["macos-15", "windows-latest", "ubuntu-latest"])

        push_dev = select_scope(["crates/pbi-dax/src/lib.rs"], app_exists=True, event_name="push", base_ref="")
        self.assertEqual(json.loads(push_dev["os_matrix"]), ["macos-15", "windows-latest", "ubuntu-latest"])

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
        written = "".join(call.args[0] for call in output().write.call_args_list)
        self.assertIn("rust=true\n", written)
        self.assertIn("app=false\n", written)
        self.assertIn("fuzz=false\n", written)
        self.assertIn("os_matrix=", written)


if __name__ == "__main__":
    unittest.main()
