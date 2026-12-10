"""Conservatively select CI validation scope and runner matrix."""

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
FULL_OS_MATRIX = ("macos-15", "windows-latest", "ubuntu-latest")
DEV_PR_OS_MATRIX = ("ubuntu-latest",)


def ignored_by_ci(path: str) -> bool:
    if path.startswith(("crates/", "reference/")) or path in TEST_DOCUMENTS:
        return False
    return path.startswith("docs/") or path.endswith(".md") or path in WORKFLOW_LINT_ONLY


def is_workflow_only(paths: list[str]) -> bool:
    """True when changes only touch workflow/Dependabot config linted in `detect`."""
    return (
        bool(paths)
        and any(path in WORKFLOW_LINT_ONLY for path in paths)
        and all(ignored_by_ci(path) for path in paths)
    )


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
    fuzz_exists: bool = False,
    event_name: str,
    base_ref: str,
) -> dict[str, object]:
    """Compute job enables and OS matrix from changed paths and PR target."""
    if paths is None:
        rust = True
        app = app_exists
    elif app_exists and is_workflow_only(paths):
        rust = False
        app = False
    else:
        rust = not app_exists or requires_rust(paths)
        app = app_exists
    os_list = DEV_PR_OS_MATRIX if (event_name == "pull_request" and base_ref == "dev") else FULL_OS_MATRIX
    return {
        "rust": rust,
        "app": app,
        "fuzz": rust and fuzz_exists,
        "os_matrix": json.dumps(list(os_list), separators=(",", ":")),
    }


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
    event_name = os.environ.get("GITHUB_EVENT_NAME", "")
    base_ref = os.environ.get("GITHUB_BASE_REF", "")
    app_exists = Path("app/package.json").is_file()
    fuzz_exists = Path("fuzz/Cargo.toml").is_file()
    if not base or not base.strip("0"):
        paths = None
        print("::notice::Running full CI: manual run or no previous revision.")
    else:
        paths = changed_paths(base)
    scoped = select_scope(
        paths,
        app_exists=app_exists,
        fuzz_exists=fuzz_exists,
        event_name=event_name,
        base_ref=base_ref,
    )
    if paths is not None:
        print(f"Changed paths: {len(paths)}; rust={scoped['rust']}; app={scoped['app']}; fuzz={scoped['fuzz']}; matrix={scoped['os_matrix']}")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"rust={str(scoped['rust']).lower()}\n")
        output.write(f"app={str(scoped['app']).lower()}\n")
        output.write(f"fuzz={str(scoped['fuzz']).lower()}\n")
        output.write(f"os_matrix={scoped['os_matrix']}\n")


if __name__ == "__main__":
    main()
