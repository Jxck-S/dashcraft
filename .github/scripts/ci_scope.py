"""Conservatively select which CI jobs a change needs and on which runners."""

import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess


FRONTEND_CONFIG = {
    "app/index.html",
    "app/package.json",
    "app/package-lock.json",
    "app/svelte.config.js",
    "app/tsconfig.json",
    "app/tsconfig.app.json",
    "app/tsconfig.node.json",
    "app/vite.config.ts",
}
FRONTEND_SUFFIXES = {
    ".css", ".gif", ".ico", ".jpeg", ".jpg", ".js", ".mjs", ".otf",
    ".png", ".svelte", ".svg", ".ts", ".ttf", ".webp",
}
TEST_DOCUMENTS = {"docs/AI.md", "docs/COMMANDS.md", "THIRD_PARTY_NOTICES.md"}
WORKFLOW_LINT_ONLY = {
    ".github/actionlint.yaml",
    ".github/dependabot.yml",
    ".github/workflows/fuzz.yml",
    ".github/workflows/release.yml",
}
FULL_OS_MATRIX = ["macos-15", "windows-latest", "ubuntu-latest"]
DEV_PR_OS_MATRIX = ["ubuntu-latest"]


def ignored_by_ci(path: str) -> bool:
    if path.startswith(("crates/", "reference/")) or path in TEST_DOCUMENTS:
        return False
    return path.startswith("docs/") or path.endswith(".md") or path in WORKFLOW_LINT_ONLY


def requires_rust(paths: list[str]) -> bool:
    relevant = [path for path in paths if not ignored_by_ci(path)]
    if not relevant:
        return True
    for path in relevant:
        if path.endswith((".gen.ts", "/bindings.ts")):
            return True
        if path in FRONTEND_CONFIG:
            continue
        if (
            path.startswith(("app/src/", "app/static/", "app/tests/"))
            and PurePosixPath(path).suffix in FRONTEND_SUFFIXES
        ):
            continue
        return True
    return False


def select_scope(
    paths: list[str] | None,
    *,
    app_exists: bool,
    fuzz_exists: bool,
    event_name: str = "",
    base_ref: str = "",
) -> dict[str, object]:
    """Select the build jobs and OS matrix; `paths=None` (manual run or no previous revision)
    runs everything. Pull requests into `dev` run on Ubuntu only; everything else on all OSes."""
    if paths is None:
        rust, app = True, app_exists
    elif paths and all(ignored_by_ci(path) for path in paths):
        # Docs and release/fuzz/Dependabot configuration: `detect` (actionlint) and `deny` only.
        rust, app = False, False
    else:
        rust, app = not app_exists or requires_rust(paths), app_exists
    dev_pr = event_name == "pull_request" and base_ref == "dev"
    return {
        "rust": rust,
        "app": app,
        "fuzz": rust and fuzz_exists,
        "os_matrix": DEV_PR_OS_MATRIX if dev_pr else FULL_OS_MATRIX,
    }


def output_value(value: object) -> str:
    return json.dumps(value, separators=(",", ":")) if isinstance(value, list) else str(value).lower()


def changed_paths(base: str) -> list[str]:
    if not re.fullmatch(r"[0-9a-f]{40,64}", base):
        raise ValueError("BASE_SHA must be a Git object ID")
    result = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD", "--"],
        check=True,
        stdout=subprocess.PIPE,
    )
    return [os.fsdecode(path) for path in result.stdout.split(b"\0") if path]


def main() -> None:
    base = os.environ.get("BASE_SHA", "")
    if not base or not base.strip("0"):
        paths = None
        print("::notice::Running full CI: manual run or no previous revision.")
    else:
        paths = changed_paths(base)
    scope = select_scope(
        paths,
        app_exists=Path("app/package.json").is_file(),
        fuzz_exists=Path("fuzz/Cargo.toml").is_file(),
        event_name=os.environ.get("GITHUB_EVENT_NAME", ""),
        base_ref=os.environ.get("GITHUB_BASE_REF", ""),
    )
    if paths is not None:
        print(f"Changed paths: {len(paths)}; " + "; ".join(f"{k}={output_value(v)}" for k, v in scope.items()))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write("".join(f"{key}={output_value(value)}\n" for key, value in scope.items()))


if __name__ == "__main__":
    main()
